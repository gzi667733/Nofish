//! Compact per-volume snapshots. Only names and parent references are indexed.
//! Never create/resize a USN journal or open a volume for writing.
use super::*;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
};
use windows_sys::Win32::{
    Storage::FileSystem::*,
    System::{IO::DeviceIoControl, Ioctl::*},
};

const MAGIC: &[u8; 8] = b"NFIDX003";
fn invalid() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}
fn word(b: &[u8]) -> usize {
    u16::from_le_bytes(b[..2].try_into().unwrap()) as usize
}
fn dword(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}
fn quad(b: &[u8]) -> u64 {
    u64::from_le_bytes(b[..8].try_into().unwrap())
}
fn valid_name(s: &str) -> bool {
    !s.is_empty() && !matches!(s, "." | "..") && !s.contains(['/', '\\', ':', '\0'])
}
#[derive(Default)]
pub(super) struct Volume {
    pub letter: u8,
    pool: Vec<u8>,
    dirs: HashMap<u64, usize>,
    journal: u64,
    cursor: i64,
    serial: u32,
}
type Changes = HashMap<u64, Option<(u64, bool, String)>>;
struct Entry<'a> {
    id: u64,
    parent: u64,
    dir: bool,
    name: &'a str,
    folded: &'a str,
}
fn entry(b: &[u8]) -> Option<Entry<'_>> {
    if b.len() < 21 {
        return None;
    }
    let n = word(&b[19..]);
    let name = std::str::from_utf8(b.get(21..21 + n)?).ok()?;
    let folded = if b.len() == 21 + n {
        name
    } else {
        std::str::from_utf8(&b[21 + n..]).ok()?
    };
    Some(Entry {
        id: quad(&b[2..]),
        parent: quad(&b[10..]),
        dir: b[18] != 0,
        name,
        folded,
    })
}
impl Volume {
    pub(super) fn add(&mut self, id: u64, parent: u64, dir: bool, name: &str) {
        if !valid_name(name) || name.len() > 1024 {
            return;
        }
        let mut folded = name.to_lowercase();
        if !name.is_ascii() {
            let (full, short) = data::pinyin(&folded);
            folded.push('\0');
            folded.push_str(&full);
            folded.push('\0');
            folded.push_str(&short);
        }
        let extra = if folded == name { "" } else { folded.as_str() };
        let size = 21 + name.len() + extra.len();
        if dir {
            self.dirs.insert(id, self.pool.len());
        }
        self.pool.extend_from_slice(&(size as u16).to_le_bytes());
        self.pool.extend_from_slice(&id.to_le_bytes());
        self.pool.extend_from_slice(&parent.to_le_bytes());
        self.pool.push(dir as u8);
        self.pool
            .extend_from_slice(&(name.len() as u16).to_le_bytes());
        self.pool.extend_from_slice(name.as_bytes());
        self.pool.extend_from_slice(extra.as_bytes());
    }
    fn at(&self, pos: usize) -> Option<Entry<'_>> {
        let b = self.pool.get(pos..)?;
        entry(b.get(..word(b.get(..2)?))?)
    }
    fn full_path(&self, e: &Entry<'_>) -> Option<String> {
        let mut parent = e.parent;
        let mut parts = vec![e.name];
        // NTFS root has record number 5. The upper bits are the sequence number.
        while parent & 0xffff_ffff_ffff != 5 {
            let next = self.at(*self.dirs.get(&parent)?)?;
            if parts.len() > 512 || next.parent == parent {
                return None;
            }
            parts.push(next.name);
            parent = next.parent;
        }
        parts.reverse();
        Some(format!("{}:\\{}", self.letter as char, parts.join("\\")))
    }
    fn compact(&mut self, remove: &HashSet<u64>) -> io::Result<()> {
        self.dirs.clear();
        let (mut src, mut dst) = (0, 0);
        while src < self.pool.len() {
            let e = self.at(src).ok_or_else(invalid)?;
            let size = word(&self.pool[src..]);
            if !remove.contains(&e.id) {
                if e.dir {
                    self.dirs.insert(e.id, dst);
                }
                if dst != src {
                    self.pool.copy_within(src..src + size, dst);
                }
                dst += size;
            }
            src += size;
        }
        self.pool.truncate(dst);
        Ok(())
    }
    fn snapshot(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.nfi", self.letter as char))
    }
    fn save(&self, dir: &Path) -> io::Result<()> {
        let dest = self.snapshot(dir);
        let tmp = dest.with_extension("tmp");
        let mut out = File::create(&tmp)?;
        out.write_all(MAGIC)?;
        out.write_all(&self.serial.to_le_bytes())?;
        out.write_all(&self.journal.to_le_bytes())?;
        out.write_all(&self.cursor.to_le_bytes())?;
        out.write_all(&self.pool)?;
        out.sync_all()?;
        drop(out);
        fs::rename(tmp, dest)
    }
    fn load(&mut self, dir: &Path, j: &USN_JOURNAL_DATA_V0) -> io::Result<()> {
        let mut b = fs::read(self.snapshot(dir))?;
        if b.len() < 28
            || &b[..8] != MAGIC
            || dword(&b[8..]) != self.serial
            || quad(&b[12..]) != j.UsnJournalID
        {
            return Err(invalid());
        }
        let from = quad(&b[20..]) as i64;
        if from < j.FirstUsn.max(j.LowestValidUsn) || from > j.NextUsn {
            return Err(invalid());
        }
        b.drain(..28);
        self.pool = b;
        self.cursor = from;
        self.journal = j.UsnJournalID;
        self.compact(&HashSet::new())
    }
    fn ingest(&mut self, mut b: &[u8], mut changes: Option<&mut Changes>) -> io::Result<()> {
        while !b.is_empty() {
            if b.len() < 60 || word(&b[4..]) != 2 {
                return Err(invalid());
            }
            let n = dword(b) as usize;
            if n < 60 || n > b.len() {
                return Err(invalid());
            }
            let r = &b[..n];
            b = &b[n..];
            let id = quad(&r[8..]);
            let parent = quad(&r[16..]);
            let reason = dword(&r[40..]);
            let dir = dword(&r[52..]) & FILE_ATTRIBUTE_DIRECTORY != 0;
            let len = word(&r[56..]);
            let start = word(&r[58..]);
            if start < 60 || start + len > n || !len.is_multiple_of(2) {
                return Err(invalid());
            }
            if id == parent || id & 0xffff_ffff_ffff < 16 {
                continue;
            }
            if let Some(table) = changes.as_deref_mut()
                && reason & (USN_REASON_FILE_DELETE | USN_REASON_RENAME_OLD_NAME) != 0
                && reason & USN_REASON_RENAME_NEW_NAME == 0
            {
                table.insert(id, None);
                continue;
            }
            let Ok(name) = char::decode_utf16(
                r[start..start + len]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| u16::from_le_bytes(*p)),
            )
            .collect::<Result<String, _>>() else {
                continue;
            };
            if let Some(table) = changes.as_deref_mut() {
                table.insert(id, Some((parent, dir, name)));
                if table.len() > 150_000 {
                    return Err(invalid());
                }
            } else {
                self.add(id, parent, dir, &name);
            }
        }
        Ok(())
    }
    fn catchup(&mut self, file: &File, until: i64, alive: &impl Fn() -> bool) -> io::Result<bool> {
        if self.cursor >= until {
            return Ok(false);
        }
        let mut changed = HashMap::new();
        let mut buf = vec![0; 512 * 1024];
        let mut start = self.cursor;
        while start < until {
            if !alive() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let input = READ_USN_JOURNAL_DATA_V0 {
                StartUsn: start,
                UsnJournalID: self.journal,
                ReasonMask: USN_REASON_FILE_CREATE
                    | USN_REASON_FILE_DELETE
                    | USN_REASON_RENAME_NEW_NAME
                    | USN_REASON_RENAME_OLD_NAME,
                ..Default::default()
            };
            let n = control(file, FSCTL_READ_USN_JOURNAL, &input, &mut buf)?;
            if n < 8 || quad(&buf) as i64 <= start {
                return Err(invalid());
            }
            self.ingest(&buf[8..n], Some(&mut changed))?;
            start = quad(&buf) as i64;
        }
        let dirty = !changed.is_empty();
        if dirty {
            self.compact(&changed.keys().copied().collect())?;
            for (id, value) in changed {
                if let Some((parent, dir, name)) = value {
                    self.add(id, parent, dir, &name)
                }
            }
        }
        self.cursor = start;
        Ok(dirty)
    }
    pub fn ntfs(letter: u8, cache: &Path, alive: &impl Fn() -> bool) -> io::Result<Self> {
        let file = device(letter)?;
        let mut v = Self {
            letter,
            serial: serial(letter)?,
            ..Default::default()
        };
        let j = journal(&file).ok();
        if let Some(ref j) = j
            && v.load(cache, j).is_ok()
            && let checkpoint = v.cursor
            && let Ok(dirty) = v.catchup(&file, j.NextUsn, alive)
        {
            // Do not rewrite a large snapshot every time a temporary file changes.
            if dirty && v.cursor.saturating_sub(checkpoint) >= 4 * 1024 * 1024 {
                let _ = v.save(cache);
            }
            return Ok(v);
        }
        v.pool.clear();
        v.dirs.clear();
        let mut buf = vec![0; 1024 * 1024];
        let mut input = MFT_ENUM_DATA_V0 {
            HighUsn: i64::MAX,
            ..Default::default()
        };
        loop {
            if !alive() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let n = match control(&file, FSCTL_ENUM_USN_DATA, &input, &mut buf) {
                Err(e) if e.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) => break,
                other => other?,
            };
            if n < 8 || quad(&buf) <= input.StartFileReferenceNumber {
                return Err(invalid());
            }
            input.StartFileReferenceNumber = quad(&buf);
            v.ingest(&buf[8..n], None)?;
        }
        if let Some(j) = j {
            v.journal = j.UsnJournalID;
            v.cursor = j.NextUsn;
            let _ = v.save(cache);
        }
        Ok(v)
    }
    pub fn update(&mut self, alive: &impl Fn() -> bool) -> io::Result<()> {
        if self.journal == 0 {
            return Ok(());
        }
        let file = device(self.letter)?;
        let j = journal(&file)?;
        if j.UsnJournalID != self.journal
            || self.cursor < j.FirstUsn
            || serial(self.letter)? != self.serial
        {
            return Err(invalid());
        }
        self.catchup(&file, j.NextUsn, alive)?;
        Ok(())
    }
    // Non-NTFS or unavailable journal interface. Run only in the desktop process.
    pub fn walk(letter: u8, alive: &impl Fn() -> bool) -> io::Result<Self> {
        let mut v = Self {
            letter,
            ..Default::default()
        };
        let mut stack = vec![(5, PathBuf::from(format!("{}:\\", letter as char)))];
        let mut id: u64 = 16;
        while let Some((parent, path)) = stack.pop() {
            if !alive() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let Ok(list) = fs::read_dir(&path) else {
                continue;
            };
            for file in list.flatten() {
                let Ok(m) = file.metadata() else { continue };
                if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
                id += 1;
                if id.is_multiple_of(1024) && !alive() {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                let Ok(name) = file.file_name().into_string() else {
                    continue;
                };
                v.add(id, parent, m.is_dir(), &name);
                if m.is_dir() {
                    stack.push((id, file.path()));
                }
            }
        }
        Ok(v)
    }
}
fn device(letter: u8) -> io::Result<File> {
    let path = wide(format!(r"\\.\{}:", letter as char));
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(File::from_raw_handle(h))
    }
}
fn control<T>(file: &File, op: u32, input: &T, out: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    unsafe {
        if DeviceIoControl(
            file.as_raw_handle(),
            op,
            std::ptr::from_ref(input).cast(),
            size_of::<T>() as u32,
            out.as_mut_ptr().cast(),
            out.len() as u32,
            &mut n,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(n as usize)
}
fn journal(f: &File) -> io::Result<USN_JOURNAL_DATA_V0> {
    let mut raw = [0u8; 128];
    let n = control(f, FSCTL_QUERY_USN_JOURNAL, &(), &mut raw)?;
    if n < size_of::<USN_JOURNAL_DATA_V0>() {
        return Err(invalid());
    }
    Ok(unsafe { raw.as_ptr().cast::<USN_JOURNAL_DATA_V0>().read_unaligned() })
}
fn serial(letter: u8) -> io::Result<u32> {
    let mut serial = 0;
    unsafe {
        if GetVolumeInformationW(
            wide(format!("{}:\\", letter as char)).as_ptr(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(serial)
}
pub(super) fn drives() -> Vec<u8> {
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter(|&l| {
            mask & (1 << (l - b'A')) != 0
                && matches!(
                    unsafe { GetDriveTypeW(wide(format!("{}:\\", l as char)).as_ptr()) },
                    2 | 3 | 6
                )
        })
        .collect()
}

pub(super) type Hit = (u8, String, bool);
pub(super) fn search(volumes: &[Volume], query: &str, alive: &impl Fn() -> bool) -> Vec<Hit> {
    let query = query.trim().to_lowercase();
    let terms: Vec<_> = query.split_whitespace().filter(|v| *v != "*").collect();
    if terms.is_empty() {
        return vec![];
    }
    let mut buckets: [Vec<Hit>; 4] = Default::default();
    for volume in volumes {
        let mut pos = 0;
        while pos < volume.pool.len() {
            if pos & 0x3fff == 0 && !alive() {
                return vec![];
            }
            let Some(e) = volume.at(pos) else { break };
            pos += word(&volume.pool[pos..]);
            if !terms.iter().all(|term| {
                if let Some(ext) = term
                    .strip_prefix("*.")
                    .or_else(|| term.strip_prefix("ext:"))
                {
                    let end = e.folded.split('\0').next().unwrap_or_default();
                    end.rsplit_once('.').is_some_and(|(_, v)| v == ext)
                } else {
                    e.folded.contains(term.trim_matches('*'))
                }
            }) {
                continue;
            }
            let tier = if e.name.eq_ignore_ascii_case(&query) {
                0
            } else if e.folded.starts_with(&query) {
                1
            } else if e
                .folded
                .split('\0')
                .next()
                .unwrap_or_default()
                .contains(&query)
            {
                2
            } else {
                3
            };
            if buckets[tier].len() < 384
                && let Some(path) = volume.full_path(&e)
            {
                buckets[tier].push((tier as u8, path, e.dir))
            }
        }
    }
    buckets.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_is_volume_and_journal_specific() {
        let dir = std::env::temp_dir().join(format!("nofish-index-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut v = Volume {
            letter: b'X',
            serial: 9,
            journal: 45,
            cursor: 37,
            ..Default::default()
        };
        v.add(87, 5, true, "src");
        v.add(90, 87, false, "test.rs");
        v.save(&dir).unwrap();
        let mut j = USN_JOURNAL_DATA_V0 {
            UsnJournalID: 45,
            FirstUsn: 1,
            NextUsn: 41,
            ..Default::default()
        };
        let mut read = Volume {
            letter: b'X',
            ..Default::default()
        };
        assert!(read.load(&dir, &j).is_err());
        read.serial = 9;
        read.load(&dir, &j).unwrap();
        assert_eq!(search(&[read], "test", &|| true)[0].1, r"X:\src\test.rs");
        j.FirstUsn = 40;
        assert!(v.load(&dir, &j).is_err());
        j.FirstUsn = 1;
        j.UsnJournalID += 1;
        assert!(v.load(&dir, &j).is_err());
        fs::remove_file(v.snapshot(&dir)).unwrap();
        fs::remove_dir(&dir).unwrap();
    }
    #[test]
    #[ignore = "manual synthetic performance measurement"]
    fn million_names() {
        let mut v = Volume {
            letter: b'X',
            ..Default::default()
        };
        v.add(32, 5, true, "资料");
        for id in 100..1_000_100 {
            v.add(id, 32, false, &format!("sample-{id}.txt"));
        }
        let start = std::time::Instant::now();
        let hits = search(std::slice::from_ref(&v), "897563", &|| true);
        let elapsed = start.elapsed();
        assert_eq!(hits.len(), 1);
        println!("million query={elapsed:?}, pool={} bytes", v.pool.len());
    }
    #[test]
    fn compact_index_paths_and_search() {
        let mut v = Volume {
            letter: b'F',
            ..Default::default()
        };
        v.add(37, 5, true, "项目");
        v.add(52, 37, false, "销售订单.xlsx");
        v.add(53, 37, false, "Config.PY");
        let hits = |v: &Volume, q| search(std::slice::from_ref(v), q, &|| true);
        for q in ["config", "*.py", "ext:py", "conf py"] {
            assert_eq!(hits(&v, q)[0].1, r"F:\项目\Config.PY");
        }
        assert_eq!(hits(&v, "xsdd")[0].1, r"F:\项目\销售订单.xlsx");
        v.compact(&HashSet::from([37, 53])).unwrap();
        v.add(37, 5, true, "新目录");
        assert_eq!(hits(&v, "销售")[0].1, r"F:\新目录\销售订单.xlsx");
        assert!(hits(&v, "config").is_empty());
        assert!(v.ingest(&[0; 60], None).is_err());
        assert!(v.ingest(&[0; 5], None).is_err());
    }
    #[test]
    fn usn_v2_rename_delete_and_corrupt_record() {
        let mut bytes = vec![0; 64];
        bytes[0] = 64;
        bytes[4] = 2;
        bytes[8] = 31;
        bytes[16] = 5;
        bytes[56] = 4;
        bytes[58] = 60;
        bytes[60] = 65;
        bytes[62] = 66;
        let mut v = Volume {
            letter: b'C',
            ..Default::default()
        };
        v.ingest(&bytes, None).unwrap();
        assert_eq!(search(&[v], "ab", &|| true)[0].1, r"C:\AB");
        let mut v = Volume::default();
        let mut delta = Changes::new();
        bytes[40..44].copy_from_slice(&USN_REASON_FILE_DELETE.to_le_bytes());
        v.ingest(&bytes, Some(&mut delta)).unwrap();
        assert_eq!(delta[&31], None);
        bytes[40..44].copy_from_slice(&USN_REASON_RENAME_NEW_NAME.to_le_bytes());
        v.ingest(&bytes, Some(&mut delta)).unwrap();
        assert_eq!(delta[&31], Some((5, false, "AB".into())));
        bytes[58] = 255;
        assert!(v.ingest(&bytes, None).is_err());
    }
}
