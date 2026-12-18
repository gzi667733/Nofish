use std::ptr::null;
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::{Audio::*, KernelStreaming::*},
        System::Com::{StructuredStorage::*, *},
    },
    core::{GUID, HRESULT, Interface, PCWSTR, PWSTR, Result},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub name: String,
    pub id: String,
    pub selected: bool,
    pub connected: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub volume: i32,
    pub mute: bool,
}

unsafe fn take(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let value = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0.cast()));
    value
}
unsafe fn devices() -> Result<IMMDeviceEnumerator> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
}
unsafe fn name(d: &IMMDevice) -> Result<String> {
    let mut v = d
        .OpenPropertyStore(STGM_READ)?
        .GetValue(&PKEY_Device_FriendlyName)?;
    let p = PropVariantToStringAlloc(&v);
    PropVariantClear(&mut v)?;
    Ok(take(p?))
}
pub fn current() -> Result<String> {
    unsafe { name(&devices()?.GetDefaultAudioEndpoint(eRender, eMultimedia)?) }
}
unsafe fn filter(d: &IMMDevice) -> Result<String> {
    let topology: IDeviceTopology = d.Activate(CLSCTX_ALL, None)?;
    Ok(take(topology.GetConnector(0)?.GetDeviceIdConnectedTo()?))
}
pub fn outputs(bluetooth: bool) -> Result<Vec<Output>> {
    unsafe {
        let en = devices()?;
        let selected = en
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .and_then(|d| d.GetId())
            .map(|p| take(p))
            .unwrap_or_default();
        let mask = if bluetooth {
            DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0)
        } else {
            DEVICE_STATE_ACTIVE
        };
        let list = en.EnumAudioEndpoints(eRender, mask)?;
        let mut result = vec![];
        for i in 0..list.GetCount()? {
            let Ok(d) = list.Item(i) else { continue };
            let Ok(title) = name(&d) else {
                continue;
            };
            let Ok(id) = d.GetId() else {
                continue;
            };
            let id = take(id);
            if bluetooth {
                let Ok(f) = filter(&d) else { continue };
                let f = f.to_ascii_uppercase();
                if !["BTHENUM", "BTHHFENUM", "BTHLEAUDIO"]
                    .iter()
                    .any(|tag| f.contains(tag))
                {
                    continue;
                }
            }
            result.push(Output {
                name: title,
                selected: id == selected,
                id,
                connected: d.GetState() == Ok(DEVICE_STATE_ACTIVE),
            });
        }
        result.sort_by_key(|d| !d.selected);
        Ok(result)
    }
}
// PolicyConfig is an optional Windows desktop COM interface. Only change
// console and multimedia defaults, leaving dedicated call devices alone.
windows::core::imp::define_interface!(Policy, PolicyVtbl, 0xf8679f50_850a_41cf_9c72_430f290290c8);
#[repr(C)]
pub struct PolicyVtbl {
    base: windows::core::IUnknown_Vtbl,
    format_period_share_and_property_methods: [usize; 10],
    set: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT,
}
unsafe fn policy() -> Result<Policy> {
    CoCreateInstance(
        &GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9),
        None,
        CLSCTX_ALL,
    )
}
pub fn switch(id: &str) -> Result<()> {
    unsafe {
        let s = super::wide(id);
        let id = PCWSTR(s.as_ptr());
        let en = devices()?;
        if en.GetDevice(id)?.GetState()? != DEVICE_STATE_ACTIVE {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        let policy = policy()?;
        for role in [eConsole, eMultimedia] {
            (policy.vtable().set)(policy.as_raw(), id, role).ok()?;
        }
        Ok(())
    }
}
unsafe fn bluetooth_control(id: &str) -> Result<IKsControl> {
    let en = devices()?;
    let d = en.GetDevice(PCWSTR(super::wide(id).as_ptr()))?;
    let filter_id = filter(&d)?;
    let f = en.GetDevice(PCWSTR(super::wide(filter_id).as_ptr()))?;
    f.Activate(CLSCTX_ALL, None)
}
#[cfg(test)]
pub fn read_interfaces() {
    unsafe {
        println!("Output switch interface {:?}", policy().map(|_| ()));
        for endpoint in outputs(true).unwrap_or_default() {
            println!(
                "BT audio interface {:?}",
                bluetooth_control(&endpoint.id).map(|_| ())
            );
        }
    }
}
pub fn link(id: &str, connect: bool) -> Result<()> {
    unsafe {
        let ks = bluetooth_control(id)?;
        let op = if connect {
            KSPROPERTY_ONESHOT_RECONNECT
        } else {
            KSPROPERTY_ONESHOT_DISCONNECT
        };
        let prop = KSIDENTIFIER {
            Anonymous: KSIDENTIFIER_0 {
                Anonymous: KSIDENTIFIER_0_0 {
                    Set: KSPROPSETID_BtAudio,
                    Id: op.0 as u32,
                    Flags: KSPROPERTY_TYPE_GET,
                },
            },
        };
        let mut count = 0;
        ks.KsProperty(
            &prop,
            size_of::<KSIDENTIFIER>() as u32,
            std::ptr::null_mut(),
            0,
            &mut count,
        )
    }
}
pub(super) fn process_name(pid: u32) -> String {
    if pid == 0 {
        return "系统声音".into();
    }
    process_path(pid)
        .and_then(|path| {
            std::path::Path::new(&path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| format!("应用 {pid}"))
}
pub(super) fn process_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            let mut buf = [0u16; 1024];
            let mut n = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n);
            CloseHandle(h);
            if ok != 0 {
                return Some(String::from_utf16_lossy(&buf[..n as usize]));
            }
        }
    }
    None
}
pub fn sessions(change: Option<(&str, Option<i32>, bool)>) -> Result<Vec<Session>> {
    unsafe {
        let endpoint = devices()?.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let manager: IAudioSessionManager2 = endpoint.Activate(CLSCTX_ALL, None)?;
        let list = manager.GetSessionEnumerator()?;
        let mut result = vec![];
        for i in 0..list.GetCount()? {
            let Ok(s) = list.GetSession(i) else { continue };
            if s.GetState() == Ok(AudioSessionStateExpired) {
                continue;
            }
            let (Ok(s), Ok(v)) = (
                s.cast::<IAudioSessionControl2>(),
                s.cast::<ISimpleAudioVolume>(),
            ) else {
                continue;
            };
            let Ok(id) = s.GetSessionInstanceIdentifier() else {
                continue;
            };
            let id = take(id);
            if let Some((target, value, toggle)) = change
                && id == target
            {
                if let Some(value) = value {
                    v.SetMasterVolume(value.clamp(0, 100) as f32 / 100., null())?;
                }
                if toggle {
                    v.SetMute(!v.GetMute()?.as_bool(), null())?;
                }
            }
            let mut name = s.GetDisplayName().map(|p| take(p)).unwrap_or_default();
            if name.is_empty() || name.starts_with('@') {
                name = process_name(s.GetProcessId().unwrap_or_default());
            }
            if let (Ok(volume), Ok(mute)) = (v.GetMasterVolume(), v.GetMute()) {
                result.push(Session {
                    id,
                    name,
                    volume: (volume * 100.).round() as i32,
                    mute: mute.as_bool(),
                });
            }
        }
        result.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Ok(result)
    }
}
