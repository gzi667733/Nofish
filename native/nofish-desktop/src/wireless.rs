use windows::{
    Devices::{Bluetooth::*, Enumeration::DeviceInformation, Radios::*, WiFi::*},
    Networking::Connectivity::{NetworkAuthenticationType, NetworkInformation},
    Security::Credentials::PasswordCredential,
    core::{HSTRING, Result},
};

pub fn radios() -> Result<[Option<bool>; 2]> {
    let mut states = [None, None];
    for r in Radio::GetRadiosAsync()?.join()? {
        let i = match r.Kind()? {
            RadioKind::WiFi => 0,
            RadioKind::Bluetooth => 1,
            _ => continue,
        };
        if let Ok(state) = r.State()
            && matches!(state, RadioState::On | RadioState::Off)
        {
            states[i] = Some(states[i].unwrap_or(false) || state == RadioState::On);
        }
    }
    Ok(states)
}
fn denied() -> windows::core::Error {
    windows::core::Error::from(windows::Win32::Foundation::E_ACCESSDENIED)
}
pub fn radio_job(index: usize, on: bool) -> Result<impl FnOnce() -> Result<()> + Send> {
    // Start the access request on the window thread, await it off the UI thread.
    let access = Radio::RequestAccessAsync()?;
    Ok(move || {
        if access.join()? != RadioAccessStatus::Allowed {
            return Err(denied());
        }
        let kind = [RadioKind::WiFi, RadioKind::Bluetooth][index];
        let mut found = false;
        for r in Radio::GetRadiosAsync()?.join()? {
            if r.Kind()? != kind || r.State()? == RadioState::Disabled {
                continue;
            }
            found = true;
            let target = if on { RadioState::On } else { RadioState::Off };
            if r.State()? != target
                && r.SetStateAsync(target)?.join()? != RadioAccessStatus::Allowed
            {
                return Err(denied());
            }
        }
        if found { Ok(()) } else { Err(denied()) }
    })
}
#[derive(Default, Clone, PartialEq)]
pub struct Network {
    pub name: String,
    pub bars: u8,
    pub secure: bool,
    pub saved: bool,
    pub connected: bool,
    source: Option<(WiFiAdapter, WiFiAvailableNetwork)>,
    auth: i32,
}
fn ssid(a: &WiFiAdapter) -> String {
    a.NetworkAdapter()
        .and_then(|a| {
            a.GetConnectedProfileAsync()?
                .join()?
                .WlanConnectionProfileDetails()?
                .GetConnectedSsid()
        })
        .unwrap_or_default()
        .to_string()
}
// 只读取 Windows 已有的报告，不触发无线扫描，也不把网络列表写入本地。
pub fn last_report() -> Result<Vec<Network>> {
    networks(false)
}
pub fn scan() -> Result<Vec<Network>> {
    networks(true)
}
fn networks(refresh: bool) -> Result<Vec<Network>> {
    let mut saved = vec![];
    if let Ok(profiles) = NetworkInformation::GetConnectionProfiles() {
        for profile in profiles {
            if let Ok(details) = profile.WlanConnectionProfileDetails()
                && let Ok(n) = details.GetConnectedSsid()
            {
                saved.push(n.to_string());
            }
        }
    }
    let mut rows: Vec<Network> = vec![];
    for a in WiFiAdapter::FindAllAdaptersAsync()?.join()? {
        if refresh {
            a.ScanAsync()?.join()?;
        }
        let current = ssid(&a);
        for n in a.NetworkReport()?.AvailableNetworks()? {
            let name = n.Ssid()?.to_string();
            if name.is_empty() {
                continue;
            }
            let bars = n.SignalBars()?;
            let auth = n.SecuritySettings()?.NetworkAuthenticationType()?;
            let connected = current == name;
            if let Some(old) = rows
                .iter_mut()
                .find(|old| old.name == name && old.auth == auth.0)
            {
                if (connected, bars) > (old.connected, old.bars) {
                    old.connected = connected;
                    old.bars = bars;
                    old.source = Some((a.clone(), n));
                }
                continue;
            }
            rows.push(Network {
                source: Some((a.clone(), n)),
                connected,
                saved: saved.contains(&name),
                name,
                bars,
                secure: auth != NetworkAuthenticationType::Open80211,
                auth: auth.0,
            });
        }
    }
    rows.sort_by_key(|n| (!n.connected, !n.saved, std::cmp::Reverse(n.bars)));
    Ok(rows)
}
pub fn wifi(n: &Network, password: &str) -> Result<bool> {
    // Keep the exact adapter and AP from the user's selection. A second scan
    // would stall the action and could target a different AP with the same name.
    let Some((a, net)) = &n.source else {
        return Ok(false);
    };
    if n.connected {
        if ssid(a) != n.name {
            return Ok(false);
        }
        a.Disconnect()?;
        return Ok(true);
    }
    if net.Ssid()? != n.name.as_str()
        || net.SecuritySettings()?.NetworkAuthenticationType()?.0 != n.auth
    {
        return Ok(false);
    }
    let reconnect = WiFiReconnectionKind::Automatic;
    let result = if password.is_empty() {
        a.ConnectAsync(net, reconnect)?.join()?
    } else {
        let credential = PasswordCredential::new()?;
        credential.SetPassword(&HSTRING::from(password))?;
        a.ConnectWithPasswordCredentialAsync(net, reconnect, &credential)?
            .join()?
    };
    Ok(result.ConnectionStatus()? == WiFiConnectionStatus::Success)
}
pub fn bt_devices() -> Result<Vec<super::sound::Output>> {
    let mut rows = super::sound::outputs(true).unwrap_or_default();
    let connected = BluetoothConnectionStatus::Connected;
    for (paired, live) in [
        (
            BluetoothDevice::GetDeviceSelectorFromPairingState(true)?,
            BluetoothDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
        ),
        (
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?,
            BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(connected)?,
        ),
    ] {
        let mut ids = vec![];
        for device in DeviceInformation::FindAllAsyncAqsFilter(&live)?.join()? {
            ids.push(device.Id()?);
        }
        for device in DeviceInformation::FindAllAsyncAqsFilter(&paired)?.join()? {
            let name = device.Name()?.to_string();
            if name.trim().is_empty() {
                continue;
            }
            let connected = ids.contains(&device.Id()?);
            if let Some(row) = rows
                .iter_mut()
                .find(|row| row.name == name || (!row.id.is_empty() && row.name.contains(&name)))
            {
                if row.id.is_empty() {
                    row.connected |= connected;
                }
            } else {
                rows.push(super::sound::Output {
                    name,
                    connected,
                    ..Default::default()
                });
            }
        }
    }
    rows.sort_by_key(|d| (!d.connected, d.id.is_empty()));
    Ok(rows)
}

#[cfg(test)]
#[test]
#[ignore = "Local, read-only hardware integration test"]
fn device_readback() {
    use super::sound;
    use windows::Win32::System::WinRT::*;
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).unwrap();
    }
    println!("Radios {:?}", radios());
    println!(
        "outputs {:?}, default {:?}, sessions {:?}",
        sound::outputs(false).map(|a| a.len()),
        sound::current().map(|s| !s.is_empty()),
        sound::sessions(None).map(|a| a.len())
    );
    println!(
        "BT audio {:?}, BT list {:?}",
        sound::outputs(true).map(|a| a.len()),
        bt_devices().map(|a| a.len())
    );
    println!(
        "Wi-Fi {:?}",
        scan().map(|a| (a.len(), a.iter().filter(|n| n.connected).count()))
    );
    unsafe {
        sound::read_interfaces();
        RoUninitialize();
    }
}
