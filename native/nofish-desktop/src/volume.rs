//! Audio interfaces live on the UI apartment. Callbacks only mark state dirty.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};
use windows::Win32::{
    Foundation::PROPERTYKEY,
    Media::Audio::{Endpoints::*, *},
    System::Com::{CLSCTX_ALL, CoCreateInstance},
};
use windows_core::{PCWSTR, Result, implement};

const LEVEL: u8 = 1;
const DEVICE: u8 = 2;

#[implement(IAudioEndpointVolumeCallback, IMMNotificationClient)]
struct Listener {
    hwnd: usize,
    dirty: Arc<AtomicU8>,
}
impl Listener {
    fn signal(&self, change: u8) {
        if self.dirty.fetch_or(change, Ordering::Release) == 0 {
            unsafe {
                PostMessageW(self.hwnd as HWND, AUDIO_CHANGED, 0, 0);
            }
        }
    }
}
#[allow(non_snake_case)]
impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.signal(LEVEL);
        Ok(())
    }
}
#[allow(non_snake_case)]
impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eMultimedia {
            self.signal(DEVICE);
        }
        Ok(())
    }
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Endpoint {
    devices: IMMDeviceEnumerator,
    volume: IAudioEndpointVolume,
    level: Option<IAudioEndpointVolumeCallback>,
    device: Option<IMMNotificationClient>,
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        unsafe {
            if let Some(cb) = &self.level {
                let _ = self.volume.UnregisterControlChangeNotify(cb);
            }
            if let Some(cb) = &self.device {
                let _ = self.devices.UnregisterEndpointNotificationCallback(cb);
            }
        }
    }
}
impl Endpoint {
    fn connect(hwnd: HWND, dirty: &Arc<AtomicU8>) -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let endpoint = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let volume: IAudioEndpointVolume = endpoint.Activate(CLSCTX_ALL, None)?;
            let mut out = Self {
                devices,
                volume,
                level: None,
                device: None,
            };
            if !hwnd.is_null() {
                let listener = || Listener {
                    hwnd: hwnd as usize,
                    dirty: dirty.clone(),
                };
                let cb: IMMNotificationClient = listener().into();
                if out
                    .devices
                    .RegisterEndpointNotificationCallback(&cb)
                    .is_ok()
                {
                    out.device = Some(cb);
                }
                let cb: IAudioEndpointVolumeCallback = listener().into();
                if out.volume.RegisterControlChangeNotify(&cb).is_ok() {
                    out.level = Some(cb);
                }
            }
            Ok(out)
        }
    }
    fn update(&self, set: Option<i32>, toggle: bool) -> Result<(i32, bool)> {
        let v = &self.volume;
        unsafe {
            if let Some(value) = set {
                v.SetMasterVolumeLevelScalar(value.clamp(0, 100) as f32 / 100., null())?;
            }
            if toggle {
                v.SetMute(!v.GetMute()?.as_bool(), null())?;
            }
            Ok((
                (v.GetMasterVolumeLevelScalar()? * 100.).round() as i32,
                v.GetMute()?.as_bool(),
            ))
        }
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    dirty: Arc<AtomicU8>,
    endpoint: Option<Endpoint>,
}
impl Monitor {
    fn pending(&self, tick: Option<u64>) -> bool {
        let Some(tick) = tick else { return true };
        let interval = match &self.endpoint {
            None => 5,
            Some(e) if e.level.is_none() || e.device.is_none() => 2,
            _ => 30,
        };
        self.dirty.load(Ordering::Acquire) != 0 || tick.is_multiple_of(interval)
    }
    fn update(&mut self, hwnd: HWND, set: Option<i32>, toggle: bool) -> (i32, bool) {
        let changes = self.dirty.swap(0, Ordering::Acquire);
        if changes & DEVICE != 0 || self.endpoint.as_ref().is_some_and(|e| e.device.is_none()) {
            self.endpoint = None;
        }
        let failed = (-1, false);
        if self.endpoint.is_none() {
            self.endpoint = Endpoint::connect(hwnd, &self.dirty).ok();
        }
        let Some(endpoint) = &self.endpoint else {
            return failed;
        };
        match endpoint.update(set, toggle) {
            Ok(state) => state,
            Err(_) => {
                self.endpoint = None;
                failed
            }
        }
    }
}
impl Desk {
    pub(super) fn volume_event(&mut self, set: Option<i32>, toggle: bool) {
        let state = self.audio.update(self.main, set, toggle);
        if state == (self.volume, self.mute) {
            return;
        }
        (self.volume, self.mute) = state;
        if self.page == Center {
            self.redraw();
        }
        if self.status_visible() {
            self.redraw_bar();
        }
    }
    pub(super) fn sample_volume(&mut self, tick: Option<u64>) {
        if self.audio.pending(tick) {
            (self.volume, self.mute) = self.audio.update(self.main, None, false);
        }
    }
}

#[cfg(test)]
pub(super) fn check_live(bar: HWND) {
    let mut monitor = Monitor::default();
    let (level, _) = monitor.update(bar, None, false);
    assert!((0..=100).contains(&level));
    let current = monitor.endpoint.as_ref().unwrap();
    assert!(current.level.is_some() && current.device.is_some());
    assert!(!monitor.pending(Some(1)));
    assert!(monitor.pending(Some(30)));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_default_output_invalidates_the_endpoint() {
        let dirty = Arc::new(AtomicU8::new(0));
        let cb: IMMNotificationClient = Listener {
            hwnd: usize::MAX - 2,
            dirty: dirty.clone(),
        }
        .into();
        unsafe {
            cb.OnDefaultDeviceChanged(eCapture, eMultimedia, PCWSTR::null())
                .unwrap();
            cb.OnDefaultDeviceChanged(eRender, eCommunications, PCWSTR::null())
                .unwrap();
            assert_eq!(dirty.load(Ordering::Relaxed), 0);
            dirty.store(LEVEL, Ordering::Relaxed);
            cb.OnDefaultDeviceChanged(eRender, eMultimedia, PCWSTR::null())
                .unwrap();
            assert_eq!(dirty.load(Ordering::Relaxed), DEVICE | LEVEL);
        }
    }
}
