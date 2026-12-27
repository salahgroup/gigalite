use rusqlite::ffi::*;
use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;

pub const NAME: &str = "gigalite";
const WINDOW: usize = 256 << 10;
const NEAR: i64 = 64 << 10;
const BATCH: usize = 1 << 20;
const PART: usize = if cfg!(windows) { BATCH } else { 64 << 10 };

#[repr(C)]
struct File {
    base: sqlite3_file,
    main: bool,
    streak: u32,
    next: i64,
    at: i64,
    buf: Vec<u8>,
    batch: bool,
    journal: bool,
    peer: *mut sqlite3_file,
    from: i64,
    out: Vec<u8>,
}
impl File {
    fn crosses(&self, at: i64, n: i64) -> bool {
        !self.out.is_empty() && at < self.from + self.out.len() as i64 && at + n > self.from
    }
}
const HEAD: usize = size_of::<File>().next_multiple_of(16);

struct Table(sqlite3_vfs);
unsafe impl Send for Table {}
unsafe impl Sync for Table {}
static VFS: OnceLock<Option<Table>> = OnceLock::new();

unsafe fn under(f: *mut sqlite3_file) -> *mut sqlite3_file {
    unsafe { f.cast::<u8>().add(HEAD).cast() }
}
unsafe fn real(v: *mut sqlite3_vfs) -> *mut sqlite3_vfs {
    unsafe { (*v).pAppData.cast() }
}
unsafe fn forget(f: *mut sqlite3_file) {
    let f = unsafe { &mut *f.cast::<File>() };
    f.buf.clear();
    f.streak = 0;
}
unsafe fn flush(f: *mut sqlite3_file) -> c_int {
    unsafe {
        if f.is_null() || (*f.cast::<File>()).out.is_empty() {
            return SQLITE_OK;
        }
        let s = &mut *f.cast::<File>();
        let r = under(f);
        let mut done = SQLITE_OK;
        for (i, p) in s.out.chunks(PART).enumerate() {
            done = (*(*r).pMethods).xWrite.map_or(SQLITE_IOERR, |w| w(r, p.as_ptr().cast(), p.len() as c_int, s.from + (i * PART) as i64));
            if done != SQLITE_OK {
                break;
            }
        }
        s.out.clear();
        done
    }
}
unsafe fn peer(f: *mut sqlite3_file) -> c_int {
    unsafe { flush((*f.cast::<File>()).peer) }
}
macro_rules! ok {
    ($x:expr) => {
        match $x {
            SQLITE_OK => {}
            e => return e,
        }
    };
}

macro_rules! io {
    ($f:expr, $m:ident, $none:expr $(, $a:expr)*) => {{
        let r = under($f);
        match (*(*r).pMethods).$m {
            Some(m) => m(r $(, $a)*),
            None => $none,
        }
    }};
}
macro_rules! sys {
    ($v:expr, $m:ident, $none:expr $(, $a:expr)*) => {{
        let r = real($v);
        match (*r).$m {
            Some(m) => m(r $(, $a)*),
            None => $none,
        }
    }};
}

unsafe extern "C" fn close(f: *mut sqlite3_file) -> c_int {
    unsafe {
        let s = &mut *f.cast::<File>();
        let mut kept = SQLITE_OK;
        if !s.peer.is_null() {
            if s.journal {
                kept = peer(f);
            }
            (*s.peer.cast::<File>()).peer = std::ptr::null_mut();
        }
        let left = flush(f);
        let r = io!(f, xClose, SQLITE_OK);
        std::ptr::drop_in_place(&raw mut s.buf);
        std::ptr::drop_in_place(&raw mut s.out);
        (*f).pMethods = std::ptr::null();
        [kept, left, r].into_iter().find(|x| *x != SQLITE_OK).unwrap_or(SQLITE_OK)
    }
}
unsafe extern "C" fn read(f: *mut sqlite3_file, out: *mut c_void, n: c_int, at: sqlite3_int64) -> c_int {
    unsafe {
        let s = &mut *f.cast::<File>();
        if s.crosses(at, n as i64) {
            ok!(flush(f));
        }
        if !s.main {
            return io!(f, xRead, SQLITE_IOERR, out, n, at);
        }
        let len = n as usize;
        let hit = |s: &File| at >= s.at && at + n as i64 <= s.at + s.buf.len() as i64;
        if hit(s) {
            std::ptr::copy_nonoverlapping(s.buf.as_ptr().add((at - s.at) as usize), out.cast(), len);
            s.next = at + n as i64;
            return SQLITE_OK;
        }
        s.streak = if at >= s.next && at - s.next <= NEAR { s.streak + 1 } else { 0 };
        s.next = at + n as i64;
        if s.streak >= 3 && len < WINDOW {
            let mut size = 0;
            if io!(f, xFileSize, SQLITE_IOERR, &mut size) == SQLITE_OK {
                let want = (size - at).clamp(0, WINDOW as i64) as usize;
                if want >= len {
                    if s.crosses(at, want as i64) {
                        ok!(flush(f));
                    }
                    s.buf.clear();
                    s.buf.reserve_exact(want);
                    if io!(f, xRead, SQLITE_IOERR, s.buf.as_mut_ptr().cast(), want as c_int, at) == SQLITE_OK {
                        s.buf.set_len(want);
                        s.at = at;
                        std::ptr::copy_nonoverlapping(s.buf.as_ptr(), out.cast(), len);
                        return SQLITE_OK;
                    }
                }
            }
            forget(f);
        }
        io!(f, xRead, SQLITE_IOERR, out, n, at)
    }
}
unsafe extern "C" fn write(f: *mut sqlite3_file, b: *const c_void, n: c_int, at: sqlite3_int64) -> c_int {
    unsafe {
        let s = &mut *f.cast::<File>();
        let len = n as i64;
        if at < s.at + s.buf.len() as i64 && at + len > s.at {
            s.buf.clear();
        }
        if !s.peer.is_null() && (!s.journal || at == 0) {
            ok!(peer(f));
        }
        if !s.batch || n as usize >= BATCH || s.journal && at == 0 {
            ok!(flush(f));
            return io!(f, xWrite, SQLITE_IOERR, b, n, at);
        }
        let new = std::slice::from_raw_parts(b.cast::<u8>(), n as usize);
        let end = s.from + s.out.len() as i64;
        if !s.out.is_empty() && at >= s.from && at + len <= end {
            s.out[(at - s.from) as usize..][..new.len()].copy_from_slice(new);
            return SQLITE_OK;
        }
        if at != end || s.out.len() + new.len() > BATCH {
            ok!(flush(f));
        }
        if s.out.is_empty() {
            s.from = at;
            if s.out.capacity() == 0 && s.out.try_reserve(64 << 10).is_err() {
                return io!(f, xWrite, SQLITE_IOERR, b, n, at);
            }
        }
        s.out.extend_from_slice(new);
        SQLITE_OK
    }
}
unsafe extern "C" fn truncate(f: *mut sqlite3_file, n: sqlite3_int64) -> c_int {
    unsafe {
        forget(f);
        if (*f.cast::<File>()).journal {
            ok!(peer(f));
        }
        ok!(flush(f));
        io!(f, xTruncate, SQLITE_IOERR, n)
    }
}
unsafe extern "C" fn sync(f: *mut sqlite3_file, flags: c_int) -> c_int {
    unsafe {
        ok!(flush(f));
        io!(f, xSync, SQLITE_IOERR, flags)
    }
}
unsafe extern "C" fn file_size(f: *mut sqlite3_file, n: *mut sqlite3_int64) -> c_int {
    unsafe {
        let r = io!(f, xFileSize, SQLITE_IOERR, n);
        let s = &*f.cast::<File>();
        if r == SQLITE_OK && !s.out.is_empty() {
            *n = (*n).max(s.from + s.out.len() as i64);
        }
        r
    }
}
unsafe extern "C" fn lock(f: *mut sqlite3_file, l: c_int) -> c_int {
    unsafe {
        forget(f);
        io!(f, xLock, SQLITE_IOERR, l)
    }
}
unsafe extern "C" fn unlock(f: *mut sqlite3_file, l: c_int) -> c_int {
    unsafe {
        let left = flush(f);
        let s = &mut *f.cast::<File>();
        (s.buf, s.out) = (Vec::new(), Vec::new());
        forget(f);
        match io!(f, xUnlock, SQLITE_IOERR, l) {
            SQLITE_OK => left,
            e => e,
        }
    }
}
unsafe extern "C" fn reserved(f: *mut sqlite3_file, out: *mut c_int) -> c_int {
    unsafe { io!(f, xCheckReservedLock, SQLITE_IOERR, out) }
}
unsafe extern "C" fn control(f: *mut sqlite3_file, op: c_int, arg: *mut c_void) -> c_int {
    unsafe {
        ok!(peer(f));
        ok!(flush(f));
        io!(f, xFileControl, SQLITE_NOTFOUND, op, arg)
    }
}
unsafe extern "C" fn sector(f: *mut sqlite3_file) -> c_int {
    unsafe { io!(f, xSectorSize, 4096) }
}
unsafe extern "C" fn device(f: *mut sqlite3_file) -> c_int {
    unsafe { io!(f, xDeviceCharacteristics, 0) }
}
unsafe extern "C" fn shm_map(f: *mut sqlite3_file, page: c_int, size: c_int, extend: c_int, out: *mut *mut c_void) -> c_int {
    unsafe {
        (*f.cast::<File>()).batch = false;
        ok!(flush(f));
        io!(f, xShmMap, SQLITE_IOERR, page, size, extend, out)
    }
}
unsafe extern "C" fn shm_lock(f: *mut sqlite3_file, at: c_int, n: c_int, flags: c_int) -> c_int {
    unsafe {
        forget(f);
        io!(f, xShmLock, SQLITE_IOERR, at, n, flags)
    }
}
unsafe extern "C" fn shm_barrier(f: *mut sqlite3_file) {
    unsafe { io!(f, xShmBarrier, ()) }
}
unsafe extern "C" fn shm_unmap(f: *mut sqlite3_file, delete: c_int) -> c_int {
    unsafe { io!(f, xShmUnmap, SQLITE_OK, delete) }
}

static IO: sqlite3_io_methods = sqlite3_io_methods {
    iVersion: 2,
    xClose: Some(close),
    xRead: Some(read),
    xWrite: Some(write),
    xTruncate: Some(truncate),
    xSync: Some(sync),
    xFileSize: Some(file_size),
    xLock: Some(lock),
    xUnlock: Some(unlock),
    xCheckReservedLock: Some(reserved),
    xFileControl: Some(control),
    xSectorSize: Some(sector),
    xDeviceCharacteristics: Some(device),
    xShmMap: Some(shm_map),
    xShmLock: Some(shm_lock),
    xShmBarrier: Some(shm_barrier),
    xShmUnmap: Some(shm_unmap),
    xFetch: None,
    xUnfetch: None,
};

unsafe extern "C" fn open(v: *mut sqlite3_vfs, name: sqlite3_filename, f: *mut sqlite3_file, flags: c_int, out: *mut c_int) -> c_int {
    unsafe {
        let journal = flags & SQLITE_OPEN_MAIN_JOURNAL != 0;
        let batch = flags & (SQLITE_OPEN_MAIN_DB | SQLITE_OPEN_MAIN_JOURNAL | SQLITE_OPEN_TEMP_DB | SQLITE_OPEN_TRANSIENT_DB | SQLITE_OPEN_SUBJOURNAL) != 0;
        f.cast::<File>().write(File { base: sqlite3_file { pMethods: std::ptr::null() }, main: flags & SQLITE_OPEN_MAIN_DB != 0, streak: 0, next: -1, at: 0, buf: Vec::new(), batch, journal, peer: std::ptr::null_mut(), from: 0, out: Vec::new() });
        let u = under(f);
        (*u).pMethods = std::ptr::null();
        let r = sys!(v, xOpen, SQLITE_CANTOPEN, name, u, flags, out);
        if !(*u).pMethods.is_null() {
            (*f.cast::<File>()).base.pMethods = &IO;
            if journal && !name.is_null() {
                let db = sqlite3_database_file_object(name);
                if !db.is_null() && std::ptr::eq((*db).pMethods, &IO) {
                    (*f.cast::<File>()).peer = db;
                    (*db.cast::<File>()).peer = f;
                }
            }
        }
        r
    }
}
unsafe extern "C" fn delete(v: *mut sqlite3_vfs, name: *const c_char, dir: c_int) -> c_int {
    unsafe { sys!(v, xDelete, SQLITE_IOERR, name, dir) }
}
unsafe extern "C" fn access(v: *mut sqlite3_vfs, name: *const c_char, flags: c_int, out: *mut c_int) -> c_int {
    unsafe { sys!(v, xAccess, SQLITE_IOERR, name, flags, out) }
}
unsafe extern "C" fn full_path(v: *mut sqlite3_vfs, name: *const c_char, n: c_int, out: *mut c_char) -> c_int {
    unsafe { sys!(v, xFullPathname, SQLITE_CANTOPEN, name, n, out) }
}
unsafe extern "C" fn dl_open(v: *mut sqlite3_vfs, name: *const c_char) -> *mut c_void {
    unsafe { sys!(v, xDlOpen, std::ptr::null_mut(), name) }
}
unsafe extern "C" fn dl_error(v: *mut sqlite3_vfs, n: c_int, out: *mut c_char) {
    unsafe { sys!(v, xDlError, (), n, out) }
}
type Symbol = Option<unsafe extern "C" fn(*mut sqlite3_vfs, *mut c_void, *const c_char)>;
unsafe extern "C" fn dl_sym(v: *mut sqlite3_vfs, h: *mut c_void, name: *const c_char) -> Symbol {
    unsafe { sys!(v, xDlSym, None, h, name) }
}
unsafe extern "C" fn dl_close(v: *mut sqlite3_vfs, h: *mut c_void) {
    unsafe { sys!(v, xDlClose, (), h) }
}
unsafe extern "C" fn randomness(v: *mut sqlite3_vfs, n: c_int, out: *mut c_char) -> c_int {
    unsafe { sys!(v, xRandomness, 0, n, out) }
}
unsafe extern "C" fn sleep(v: *mut sqlite3_vfs, us: c_int) -> c_int {
    unsafe { sys!(v, xSleep, 0, us) }
}
unsafe extern "C" fn time(v: *mut sqlite3_vfs, out: *mut f64) -> c_int {
    unsafe { sys!(v, xCurrentTime, SQLITE_ERROR, out) }
}
unsafe extern "C" fn last_error(v: *mut sqlite3_vfs, n: c_int, out: *mut c_char) -> c_int {
    unsafe { sys!(v, xGetLastError, 0, n, out) }
}
unsafe extern "C" fn time64(v: *mut sqlite3_vfs, out: *mut sqlite3_int64) -> c_int {
    unsafe { sys!(v, xCurrentTimeInt64, SQLITE_ERROR, out) }
}

pub fn ready() -> bool {
    VFS.get_or_init(|| unsafe {
        if sqlite3_initialize() != SQLITE_OK {
            return None;
        }
        let r = sqlite3_vfs_find(std::ptr::null());
        if r.is_null() || (*r).iVersion < 2 {
            return None;
        }
        let mut v: sqlite3_vfs = std::mem::zeroed();
        v.iVersion = 2;
        v.szOsFile = HEAD as c_int + (*r).szOsFile;
        v.mxPathname = (*r).mxPathname;
        v.zName = c"gigalite".as_ptr();
        v.pAppData = r.cast();
        v.xOpen = Some(open);
        v.xDelete = Some(delete);
        v.xAccess = Some(access);
        v.xFullPathname = Some(full_path);
        v.xDlOpen = Some(dl_open);
        v.xDlError = Some(dl_error);
        v.xDlSym = Some(dl_sym);
        v.xDlClose = Some(dl_close);
        v.xRandomness = Some(randomness);
        v.xSleep = Some(sleep);
        v.xCurrentTime = Some(time);
        v.xGetLastError = Some(last_error);
        v.xCurrentTimeInt64 = Some(time64);
        Some(Table(v))
    })
    .as_ref()
    .is_some_and(|t| {
        static DONE: OnceLock<bool> = OnceLock::new();
        *DONE.get_or_init(|| unsafe { sqlite3_vfs_register((&raw const t.0).cast_mut(), 0) == SQLITE_OK })
    })
}
