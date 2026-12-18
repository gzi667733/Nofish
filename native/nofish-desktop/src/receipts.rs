//! Read local Codex receipts with the Windows SQLite library. Never update Codex.
//! Older clients can lack the table. Their fallback is new replies observed live.
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr::{null, null_mut},
};

// None means read. A nonempty revision identifies one unread state, so
// dismissing it locally does not suppress the next reply in the same thread.
pub(super) type Receipts = HashMap<String, Option<String>>;
type Callback =
    unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int;
#[link(name = "winsqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        file: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_exec(
        db: *mut c_void,
        sql: *const c_char,
        callback: Callback,
        user: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

unsafe extern "C" fn row(
    ctx: *mut c_void,
    count: c_int,
    values: *mut *mut c_char,
    _: *mut *mut c_char,
) -> c_int {
    if count != 2 || values.is_null() || (*values).is_null() {
        return 1;
    }
    let key = CStr::from_ptr(*values).to_string_lossy().into_owned();
    let value = *values.add(1);
    let revision = (!value.is_null()).then(|| CStr::from_ptr(value).to_string_lossy().into_owned());
    (*(ctx as *mut Receipts)).insert(key, revision);
    0
}

pub(super) fn read(root: &Path) -> Option<Receipts> {
    const READ_ONLY: c_int = 1;
    let path = root.join("state_5.sqlite");
    let file = CString::new(path.to_str()?).ok()?;
    let mut db = null_mut();
    let mut receipts = Receipts::new();
    // Only identifiers and receipt versions, no titles or message bodies.
    let query = c"SELECT r.thread_id, CASE WHEN r.first_unread_turn IS NOT NULL
            AND t.archived=0 AND t.source <> 'exec' AND t.attached_thread_parent_id IS NULL
            THEN r.revision END
        FROM thread_read_receipts r JOIN threads t ON t.id=r.thread_id";
    unsafe {
        let rc = sqlite3_open_v2(file.as_ptr(), &mut db, READ_ONLY, null());
        if db.is_null() {
            return None;
        }
        let ok = rc == 0
            && sqlite3_exec(
                db,
                query.as_ptr(),
                row,
                (&mut receipts as *mut Receipts).cast(),
                null_mut(),
            ) == 0;
        sqlite3_close(db);
        ok.then_some(receipts)
    }
}
