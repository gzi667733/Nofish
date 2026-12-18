use windows_sys::Win32::{
    Foundation::FILETIME,
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    System::{Power::*, SystemInformation::*, Threading::GetSystemTimes},
};

#[derive(Default, Copy, Clone)]
struct Times {
    idle: u64,
    kernel: u64,
    user: u64,
}

fn cpu(old: Times, now: Times) -> Option<i32> {
    if old.kernel == 0 && old.user == 0 {
        return None;
    }
    let total = now
        .kernel
        .checked_sub(old.kernel)?
        .checked_add(now.user.checked_sub(old.user)?)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(now.idle.checked_sub(old.idle)?);
    Some((busy as f64 * 100.0 / total as f64).round_ties_even() as i32)
}
fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

#[derive(Default)]
pub struct Sampler(Times);
impl Sampler {
    pub fn load(&mut self) -> (i32, i32) {
        let (mut i, mut k, mut u) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let mut m = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GetSystemTimes(&mut i, &mut k, &mut u) } == 0
            || unsafe { GlobalMemoryStatusEx(&mut m) } == 0
        {
            return (-1, -1);
        }
        let now = Times {
            idle: ticks(i),
            kernel: ticks(k),
            user: ticks(u),
        };

        let load = cpu(self.0, now).unwrap_or(-1);
        self.0 = now;
        (load, m.dwMemoryLoad.min(100) as i32)
    }
}
pub fn battery() -> (i32, bool) {
    let mut p = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut p) } == 0
        || (p.BatteryFlag != 255 && p.BatteryFlag & 128 != 0)
    {
        return (-1, false);
    }
    let percent = if p.BatteryLifePercent == 255 {
        -1
    } else {
        p.BatteryLifePercent.min(100).into()
    };
    (percent, p.ACLineStatus == 1)
}
pub fn network() -> i32 {
    let mut table = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
        return -1;
    }
    let mut result = 0;
    unsafe {
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for row in rows {
            if row.OperStatus != IfOperStatusUp
                || matches!(row.Type, IF_TYPE_SOFTWARE_LOOPBACK | IF_TYPE_TUNNEL)
                || row.InterfaceAndOperStatusFlags._bitfield & 2 != 0
            {
                continue;
            }
            if row.Type == IF_TYPE_IEEE80211 {
                result = 2;
                break;
            }
            result = 1;
        }
        FreeMibTable(table.cast());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loads() {
        let old = Times {
            idle: 5,
            kernel: 10,
            user: 7,
        };
        let new = Times {
            idle: 35,
            kernel: 35,
            user: 22,
        };
        assert_eq!(cpu(old, new), Some(25));
        assert_eq!(cpu(new, new), None);
        assert_eq!(cpu(new, old), None);
        assert_eq!(cpu(Times::default(), old), None);
    }
}
