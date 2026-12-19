use super::*;
use windows_sys::Win32::System::Registry::*;
pub(crate) struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
impl Key {
    pub(crate) unsafe fn open(parent: HKEY, name: &[u16]) -> Option<Self> {
        let mut h = null_mut();
        (RegOpenKeyExW(parent, name.as_ptr(), 0, KEY_READ, &mut h) == 0).then(|| Self(h))
    }
    pub(crate) unsafe fn read<T>(&self, key: &str, kind: u32, buf: &mut [T]) -> Option<usize> {
        let mut n = std::mem::size_of_val(buf) as u32;
        (RegGetValueW(
            self.0,
            null(),
            wide(key).as_ptr(),
            kind,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut n,
        ) == 0)
            .then_some(n as usize)
    }
    pub(crate) unsafe fn string(&self, key: &str) -> String {
        let mut buf = [0u16; 1024];
        self.read(key, RRF_RT_REG_SZ, &mut buf)
            .map(|_| {
                String::from_utf16_lossy(
                    &buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())],
                )
            })
            .unwrap_or_default()
    }
    pub(crate) unsafe fn number(&self, key: &str) -> Option<u32> {
        let mut buf = [0u32];
        self.read(key, RRF_RT_REG_DWORD, &mut buf)
            .filter(|&n| n == 4)
            .map(|_| buf[0])
    }

    pub(crate) fn children(&self) -> impl Iterator<Item = ([u16; 256], Key)> + '_ {
        (0..2048)
            .map_while(|i| unsafe {
                let mut child = [0u16; 256];
                let mut n = 256;
                if RegEnumKeyExW(
                    self.0,
                    i,
                    child.as_mut_ptr(),
                    &mut n,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                ) != 0
                {
                    return None;
                }
                Some(Self::open(self.0, &child).map(|k| (child, k)))
            })
            .flatten()
    }
}
