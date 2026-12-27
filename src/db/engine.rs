use crate::lang::{tr, trf};
use super::{Error, Res, qstr};
use rusqlite::functions::FunctionFlags;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, InterruptHandle, OpenFlags, TransactionState};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};
use std::time::Instant;

pub static WAKER: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
pub fn wake() {
    if let Some(w) = WAKER.get() {
        w();
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KeySpec {
    pub key: String,
    pub raw: bool,
    pub compat: u8,
    pub page_size: Option<u32>,
    pub kdf_iter: Option<u32>,
}
impl KeySpec {
    pub fn literal(&self) -> String {
        if self.raw {
            let h: String = self.key.trim_start_matches("0x").chars().filter(char::is_ascii_hexdigit).collect();
            format!("\"x'{h}'\"")
        } else {
            qstr(&self.key)
        }
    }
    fn apply(&self, c: &Connection) -> Res<()> {
        let mut s = format!("PRAGMA key = {};", self.literal());
        if self.compat > 0 {
            s += &format!("PRAGMA cipher_compatibility = {};", self.compat);
        }
        if let Some(p) = self.page_size {
            s += &format!("PRAGMA cipher_page_size = {p};");
        }
        if let Some(k) = self.kdf_iter {
            s += &format!("PRAGMA kdf_iter = {k};");
        }
        Ok(c.execute_batch(&s)?)
    }
}

#[derive(Debug, Clone)]
pub struct Attached {
    pub path: String,
    pub name: String,
    pub key: Option<KeySpec>,
}

#[derive(Debug, Clone)]
pub struct OpenSpec {
    pub path: Option<PathBuf>,
    pub readonly: bool,
    pub create: bool,
    pub key: Option<KeySpec>,
    pub cache_mb: u32,
    pub foreign_keys: bool,
    pub attached: Vec<Attached>,
    pub extensions: Vec<PathBuf>,
    pub trusted: bool,
}
impl OpenSpec {
    pub fn file(p: impl Into<PathBuf>) -> Self {
        OpenSpec { path: Some(p.into()), readonly: false, create: false, key: None, cache_mb: 16, foreign_keys: true, attached: vec![], extensions: vec![], trusted: false }
    }
    pub fn memory() -> Self {
        OpenSpec { path: None, ..Self::file("") }
    }
}

pub fn sniff(p: &Path) -> Option<bool> {
    use std::io::Read;
    let mut b = [0u8; 16];
    let mut f = std::fs::File::open(p).ok()?;
    match f.read(&mut b).ok()? {
        0 => Some(true),
        16 => Some(&b == b"SQLite format 3\0"),
        _ => Some(false),
    }
}

static MAGIC: LazyLock<[u8; 16]> = LazyLock::new(|| {
    let mut m = [0u8; 16];
    let _ = getrandom::fill(&mut m);
    m
});
pub fn big_marker(b: &[u8]) -> Option<(bool, u64)> {
    (b.len() == 25 && b[..16] == *MAGIC).then(|| (b[16] == 1, u64::from_le_bytes(b[17..25].try_into().unwrap())))
}

fn functions(c: &Connection) -> rusqlite::Result<()> {
    let det = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    c.create_scalar_function("gl_big", 2, det, |x| {
        let mut v = MAGIC.to_vec();
        v.push(u8::from(x.get_raw(0).as_str().is_ok_and(|s| s == "text")));
        v.extend_from_slice(&x.get::<i64>(1)?.to_le_bytes());
        Ok(v)
    })?;
    c.create_scalar_function("regexp", 2, det | FunctionFlags::SQLITE_INNOCUOUS, |x| {
        let re = x.get_or_create_aux(0, |v| -> Result<regex::Regex, Box<dyn std::error::Error + Send + Sync>> { Ok(regex::Regex::new(v.as_str()?)?) })?;
        Ok(match x.get_raw(1) {
            ValueRef::Null => None,
            v => Some(re.is_match(&super::display(v))),
        })
    })
}

const READER_MB: u32 = 6;
pub fn sorting<T>(c: &Connection, f: impl FnOnce() -> Res<T>) -> Res<T> {
    let get = |p: &str| c.query_row(&format!("PRAGMA {p}"), [], |r| r.get::<_, i64>(0));
    let (cache, threads) = (get("cache_size")?, get("threads")?);
    c.execute_batch("PRAGMA cache_size=-4000; PRAGMA threads=6;")?;
    let r = f();
    let _ = c.execute_batch(&format!("PRAGMA cache_size={cache}; PRAGMA threads={threads};"));
    let _ = c.release_memory();
    r
}
pub fn execute(c: &Connection, sql: &str) -> Res<()> {
    if sorts(c, sql) { sorting(c, || Ok(c.execute_batch(sql)?)) } else { Ok(c.execute_batch(sql)?) }
}
pub fn sorts(c: &Connection, sql: &str) -> bool {
    match super::sql::first_word(sql).as_str() {
        "REINDEX" => true,
        "CREATE" => super::sql::tokenize(sql).into_iter().filter(|t| t.0 == super::sql::Tok::Keyword).take(3).any(|t| sql[t.1].eq_ignore_ascii_case("index")),
        "SELECT" | "WITH" | "VALUES" => {
            let plan = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).and_then(|mut q| {
                let mut rows = q.raw_query();
                let mut v = String::new();
                while let Some(r) = rows.next()? {
                    v += &r.get::<_, String>(3)?;
                    v.push('\n');
                }
                Ok(v)
            });
            plan.is_ok_and(|p| p.contains("TEMP B-TREE") && !p.contains("SEARCH"))
        }
        _ => false,
    }
}

pub fn connect(spec: &OpenSpec, main: bool) -> Res<Connection> {
    let mut f = OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
    f |= if spec.readonly { OpenFlags::SQLITE_OPEN_READ_ONLY } else { OpenFlags::SQLITE_OPEN_READ_WRITE };
    if spec.create && main && !spec.readonly {
        f |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let c = match &spec.path {
        Some(p) if super::vfs::ready() => Connection::open_with_flags_and_vfs(p, f, super::vfs::NAME)?,
        Some(p) => Connection::open_with_flags(p, f)?,
        None => Connection::open_in_memory()?,
    };
    c.busy_timeout(std::time::Duration::from_secs(if main { 5 } else { 10 }))?;
    c.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, spec.trusted)?;
    if let Some(k) = &spec.key {
        super::spool::SECRET.store(true, SeqCst);
        k.apply(&c)?;
    }
    c.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
    let cache = if main { spec.cache_mb.max(if spec.key.is_some() { 64 } else { 0 }) } else { READER_MB };
    let temp = if spec.key.is_some() || spec.attached.iter().any(|a| a.key.is_some()) { "MEMORY" } else { "FILE" };
    c.execute_batch(&format!(
        "PRAGMA cache_size=-{}; PRAGMA temp_store={temp}; PRAGMA threads=4; PRAGMA foreign_keys={};",
        cache * 1024,
        u8::from(spec.foreign_keys)
    ))?;
    functions(&c)?;
    for e in &spec.extensions {
        load_extension(&c, e).map_err(|x| Error(trf!("Extension « {} » : {x}", "Extension “{}”: {x}", e.display())))?;
    }
    for a in &spec.attached {
        attach(&c, a)?;
    }
    if !main {
        c.execute_batch("PRAGMA query_only=1;")?;
    }
    c.set_prepared_statement_cache_capacity(32);
    Ok(c)
}

pub fn attach(c: &Connection, a: &Attached) -> Res<()> {
    if a.key.is_some() {
        secret(c)?;
    }
    let key = match &a.key {
        Some(k) => format!(" KEY {}", k.literal()),
        None if a.path != ":memory:" && sniff(Path::new(&a.path)) == Some(true) => " KEY ''".into(),
        None => String::new(),
    };
    Ok(c.execute_batch(&format!("ATTACH {} AS {}{key};", qstr(&a.path), super::qid(&a.name)))?)
}

pub fn secret(c: &Connection) -> Res<()> {
    super::spool::SECRET.store(true, SeqCst);
    let busy: bool = c.query_row("SELECT (SELECT temp_store FROM pragma_temp_store)=2 OR EXISTS(SELECT 1 FROM sqlite_temp_schema)", [], |r| r.get(0))?;
    if c.is_autocommit() && !busy {
        c.execute_batch("PRAGMA temp_store=MEMORY")?;
    }
    Ok(())
}
pub fn guarded<T>(c: &mut Connection, f: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    let stop = Arc::new(AtomicBool::new(false));
    let seen = stop.clone();
    c.authorizer(Some(move |x: AuthContext<'_>| {
        let bad = match x.action {
            AuthAction::Attach { filename } => !filename.is_empty(),
            AuthAction::Unknown { code, .. } => code == rusqlite::ffi::SQLITE_ATTACH,
            AuthAction::Pragma { pragma_name, .. } => super::sql::KEY_PRAGMAS.iter().any(|k| pragma_name.eq_ignore_ascii_case(k)),
            _ => false,
        };
        if bad {
            seen.store(true, SeqCst);
            return Authorization::Deny;
        }
        Authorization::Allow
    }))?;
    let r = f(c);
    c.authorizer(None::<fn(AuthContext<'_>) -> Authorization>)?;
    match r {
        Err(_) if stop.load(SeqCst) => Err(tr("Import refusé : ce script cherche à ouvrir un autre fichier ou à changer la clé de la base. S'il est de confiance, exécutez-le depuis l'onglet SQL.").into()),
        r => r,
    }
}

pub fn load_extension(c: &Connection, p: &Path) -> Res<()> {
    unsafe {
        let _g = rusqlite::LoadExtensionGuard::new(c)?;
        c.load_extension(p, None::<&str>)?;
    }
    Ok(())
}

pub struct JobShared {
    pub title: String,
    pub started: Instant,
    pub done: AtomicU64,
    pub total: AtomicU64,
    msg: Mutex<String>,
    cancel: Arc<AtomicBool>,
    interrupt: Mutex<Option<InterruptHandle>>,
    finished: AtomicBool,
    pub disposable: bool,
    pub quiet: bool,
}
impl JobShared {
    pub fn cancel(&self) {
        self.cancel.store(true, SeqCst);
        if let Some(h) = &*self.interrupt.lock().unwrap() {
            h.interrupt();
        }
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(SeqCst)
    }
    pub fn finished(&self) -> bool {
        self.finished.load(SeqCst)
    }
    pub fn message(&self) -> String {
        self.msg.lock().unwrap().clone()
    }
    pub fn fraction(&self) -> Option<f32> {
        let t = self.total.load(SeqCst);
        (t > 0).then(|| (self.done.load(SeqCst) as f64 / t as f64).min(1.0) as f32)
    }
}

#[derive(Clone)]
pub struct Ctx {
    pub shared: Arc<JobShared>,
}
impl Ctx {
    pub fn check(&self) -> Res<()> {
        if self.shared.cancelled() { Err(super::CANCELLED.into()) } else { Ok(()) }
    }
    pub fn progress(&self, done: u64, total: u64) {
        self.shared.done.store(done, SeqCst);
        self.shared.total.store(total, SeqCst);
    }
    pub fn msg(&self, m: impl Into<String>) {
        *self.shared.msg.lock().unwrap() = m.into();
    }
    pub fn detached() -> Ctx {
        Ctx { shared: shared("", false, false) }
    }
}
fn shared(title: &str, disposable: bool, quiet: bool) -> Arc<JobShared> {
    Arc::new(JobShared {
        title: title.into(),
        started: Instant::now(),
        done: 0.into(),
        total: 0.into(),
        msg: Default::default(),
        cancel: Default::default(),
        interrupt: Default::default(),
        finished: false.into(),
        disposable,
        quiet,
    })
}

pub struct Job<T> {
    pub shared: Arc<JobShared>,
    rx: Receiver<Res<T>>,
}
impl<T> Job<T> {
    pub fn poll(&self) -> Option<Res<T>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(tr("Le travail s'est arrêté de façon inattendue").into())),
        }
    }
    pub fn wait(self) -> Res<T> {
        self.rx.recv().unwrap_or_else(|_| Err(tr("Le travail s'est arrêté de façon inattendue").into()))
    }
    pub fn cancel(&self) {
        self.shared.cancel();
    }
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        if !self.shared.finished() {
            self.shared.cancel();
        }
    }
}

fn run<T>(c: &mut Connection, ctx: &Ctx, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T>) -> Res<T> {
    ctx.check()?;
    let flag = ctx.shared.cancel.clone();
    c.progress_handler(20_000, Some(move || flag.load(SeqCst)))?;
    *ctx.shared.interrupt.lock().unwrap() = Some(c.get_interrupt_handle());
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(c, ctx)));
    *ctx.shared.interrupt.lock().unwrap() = None;
    if ctx.shared.started.elapsed().as_millis() > 250 {
        let _ = c.release_memory();
    }
    c.progress_handler(0, None::<fn() -> bool>)?;
    r.unwrap_or_else(|p| {
        let m = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        Err(Error(trf!("Erreur interne : {m}", "Internal error: {m}")))
    })
}

const REST: std::time::Duration = std::time::Duration::from_millis(1500);
fn relax(c: &Connection) {
    let _ = c.release_memory();
    let (mut now, mut top) = (0, 0);
    let big = unsafe { rusqlite::ffi::sqlite3_db_status(c.handle(), rusqlite::ffi::SQLITE_DBSTATUS_SCHEMA_USED, &mut now, &mut top, 0) } == rusqlite::ffi::SQLITE_OK && now > 512 << 10;
    if big && c.is_autocommit() {
        c.flush_prepared_statement_cache();
        let _ = c.execute_batch("PRAGMA writable_schema=RESET");
    }
}
#[cfg(windows)]
fn give_back() {
    use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
    let version_flags = [1u32, 0];
    let _ = unsafe { HeapSetInformation(None, HeapOptimizeResources, Some(version_flags.as_ptr().cast()), size_of_val(&version_flags)) };
}
#[cfg(not(windows))]
fn give_back() {}

pub struct Pool {
    spec: Mutex<OpenSpec>,
    idle: Mutex<(u64, Vec<Connection>)>,
}
impl Pool {
    pub fn get(&self) -> Res<Reader<'_>> {
        let (epoch, c) = {
            let mut g = self.idle.lock().unwrap();
            (g.0, g.1.pop())
        };
        let c = match c {
            Some(c) => c,
            None => {
                let s = self.spec.lock().unwrap().clone();
                connect(&s, false)?
            }
        };
        Ok(Reader { pool: self, epoch, conn: Some(c), long: false })
    }
    fn relax(&self) {
        let (epoch, mut v) = {
            let mut g = self.idle.lock().unwrap();
            (g.0, std::mem::take(&mut g.1))
        };
        if self.spec.lock().unwrap().key.is_none() {
            v.truncate(2);
        }
        v.iter().for_each(relax);
        let mut g = self.idle.lock().unwrap();
        if g.0 == epoch {
            g.1.append(&mut v);
        }
    }
    pub fn clear(&self) {
        let mut g = self.idle.lock().unwrap();
        g.0 += 1;
        g.1.clear();
    }
}
pub struct Reader<'a> {
    pool: &'a Pool,
    epoch: u64,
    conn: Option<Connection>,
    long: bool,
}
impl std::ops::Deref for Reader<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn.as_ref().unwrap()
    }
}
impl std::ops::DerefMut for Reader<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn.as_mut().unwrap()
    }
}
impl Reader<'_> {
    pub fn bind(&mut self, ctx: &Ctx) -> Res<()> {
        let flag = ctx.shared.cancel.clone();
        self.long = true;
        self.execute_batch("PRAGMA cache_size=-2000")?;
        Ok(self.progress_handler(20_000, Some(move || flag.load(SeqCst)))?)
    }
}
impl Drop for Reader<'_> {
    fn drop(&mut self) {
        let mut c = self.conn.take().unwrap();
        let _ = c.progress_handler(0, None::<fn() -> bool>);
        if self.long {
            let _ = c.execute_batch(&format!("PRAGMA cache_size=-{}", READER_MB * 1024));
            let _ = c.release_memory();
        }
        let mut g = self.pool.idle.lock().unwrap();
        if g.0 == self.epoch && g.1.len() < 16 {
            g.1.push(c);
        }
    }
}

type Task = Box<dyn FnOnce(&mut Connection) + Send>;

pub struct Engine {
    pub pool: Arc<Pool>,
    tx: Arc<Mutex<Option<Sender<Task>>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    dirty: Arc<AtomicBool>,
    main_only: Arc<AtomicBool>,
    memory: bool,
    jobs: Mutex<Vec<Weak<JobShared>>>,
}

impl Engine {
    pub fn open(spec: OpenSpec) -> Res<Arc<Engine>> {
        let mut conn = connect(&spec, true)?;
        let memory = spec.path.is_none();
        let (tx, rx) = channel::<Task>();
        let dirty = Arc::new(AtomicBool::new(false));
        let main_only = Arc::new(AtomicBool::new(memory));
        let (d, m) = (dirty.clone(), main_only.clone());
        let mut spec = spec;
        spec.create = false;
        let pool = Arc::new(Pool { spec: Mutex::new(spec), idle: Default::default() });
        let p = pool.clone();
        let thread = std::thread::Builder::new().name("gigalite-ecriture".into()).spawn(move || {
            let mut warm = true;
            loop {
                match if warm { rx.recv_timeout(REST) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } {
                    Ok(t) => {
                        t(&mut conn);
                        warm = true;
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        relax(&conn);
                        p.relax();
                        give_back();
                        warm = false;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            drop((conn, d, m));
        })?;
        Ok(Arc::new(Engine {
            pool,
            tx: Arc::new(Mutex::new(Some(tx))),
            thread: Mutex::new(Some(thread)),
            dirty,
            main_only,
            memory,
            jobs: Default::default(),
        }))
    }
    pub fn spec(&self) -> OpenSpec {
        self.pool.spec.lock().unwrap().clone()
    }
    pub fn update_spec(&self, f: impl FnOnce(&mut OpenSpec)) {
        f(&mut self.pool.spec.lock().unwrap());
        self.pool.clear();
    }
    pub fn dirty(&self) -> bool {
        self.dirty.load(SeqCst)
    }
    pub fn main_only(&self) -> bool {
        self.dirty() || self.main_only.load(SeqCst)
    }
    pub fn parallel(&self) -> Option<Arc<Pool>> {
        (!self.main_only()).then(|| self.pool.clone())
    }
    pub fn active_jobs(&self) -> Vec<Arc<JobShared>> {
        let mut g = self.jobs.lock().unwrap();
        g.retain(|w| w.upgrade().is_some_and(|j| !j.finished()));
        g.iter().filter_map(Weak::upgrade).collect()
    }
    fn register(&self, s: &Arc<JobShared>) {
        let mut g = self.jobs.lock().unwrap();
        g.retain(|w| w.upgrade().is_some_and(|j| !j.finished()));
        g.push(Arc::downgrade(s));
    }

    pub fn main<T: Send + 'static>(&self, title: &str, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static) -> Job<T> {
        self.on_main(shared(title, false, false), f)
    }
    fn on_main<T: Send + 'static>(&self, s: Arc<JobShared>, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static) -> Job<T> {
        self.register(&s);
        let (tx, rx) = channel();
        let ctx = Ctx { shared: s.clone() };
        let (dirty, main_only, memory) = (self.dirty.clone(), self.main_only.clone(), self.memory);
        let task: Task = Box::new(move |c| {
            let mut r = run(c, &ctx, f);
            if !c.is_autocommit() && c.transaction_state(None::<&str>).is_ok_and(|t| t != TransactionState::Write) {
                if let (Err(e), true) = (c.execute_batch("COMMIT"), r.is_ok()) {
                    r = Err(e.into());
                }
            }
            dirty.store(!c.is_autocommit(), SeqCst);
            let temp = c.query_row("SELECT count(*) FROM sqlite_temp_schema", [], |x| x.get::<_, i64>(0)).unwrap_or(0);
            main_only.store(memory || temp > 0, SeqCst);
            ctx.shared.finished.store(true, SeqCst);
            let _ = tx.send(r);
            wake();
        });
        if let Some(t) = &*self.tx.lock().unwrap() {
            let _ = t.send(task);
        }
        Job { shared: s, rx }
    }

    pub fn read<T: Send + 'static>(&self, title: &str, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static) -> Job<T> {
        self.read_with(shared(title, false, false), f)
    }
    pub fn read_disposable<T: Send + 'static>(&self, title: &str, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static) -> Job<T> {
        self.read_with(shared(title, true, false), f)
    }
    pub fn read_quiet<T: Send + 'static>(&self, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static) -> Job<T> {
        self.read_with(shared("", false, true), f)
    }
    fn read_with<T: Send + 'static>(&self, s: Arc<JobShared>, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static) -> Job<T> {
        if self.main_only() {
            return self.on_main(s, f);
        }
        self.register(&s);
        let (tx, rx) = channel();
        let ctx = Ctx { shared: s.clone() };
        let (pool, main) = (self.pool.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let r = pool.get().and_then(|mut c| run(&mut c, &ctx, f));
            ctx.shared.finished.store(true, SeqCst);
            let _ = tx.send(r);
            wake();
            if let Some(t) = &*main.lock().unwrap() {
                let _ = t.send(Box::new(|_| {}));
            }
        });
        Job { shared: s, rx }
    }

    pub fn quiesce(&self) {
        for j in self.active_jobs() {
            if j.disposable {
                j.cancel();
            }
        }
        self.pool.clear();
    }

    pub fn commit(&self) -> Job<()> {
        self.quiesce();
        let fk = self.spec().foreign_keys;
        self.main(tr("Enregistrement des modifications"), move |c, _| {
            if !c.is_autocommit() {
                c.execute_batch("COMMIT")?;
            }
            restore_fk(c, fk)
        })
    }
    pub fn rollback(&self) -> Job<()> {
        let fk = self.spec().foreign_keys;
        self.main(tr("Annulation des modifications"), move |c, _| {
            if !c.is_autocommit() {
                c.execute_batch("ROLLBACK")?;
            }
            restore_fk(c, fk)
        })
    }
    pub fn write<T: Send + 'static>(&self, title: &str, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T> + Send + 'static) -> Job<T> {
        self.main(title, move |c, ctx| atomic(c, ctx, f))
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        crate::crypto::forget();
        for j in self.active_jobs() {
            j.cancel();
        }
        self.tx.lock().unwrap().take();
        if let Some(t) = self.thread.lock().unwrap().take() {
            let _ = t.join();
        }
    }
}

fn restore_fk(c: &Connection, on: bool) -> Res<()> {
    Ok(c.execute_batch(&format!("PRAGMA foreign_keys={}; PRAGMA legacy_alter_table=0;", u8::from(on)))?)
}

pub fn begin(c: &Connection) -> Res<()> {
    if c.is_autocommit() {
        c.execute_batch("BEGIN")?;
    }
    Ok(())
}

pub fn atomic<T>(c: &mut Connection, ctx: &Ctx, f: impl FnOnce(&mut Connection, &Ctx) -> Res<T>) -> Res<T> {
    let fresh = c.is_autocommit();
    begin(c)?;
    c.execute_batch("SAVEPOINT gl_op")?;
    match f(c, ctx) {
        Ok(v) => {
            c.execute_batch("RELEASE gl_op")?;
            Ok(v)
        }
        Err(e) => {
            let _ = c.progress_handler(0, None::<fn() -> bool>);
            if !c.is_autocommit() {
                let _ = c.execute_batch("ROLLBACK TO gl_op; RELEASE gl_op;");
                if fresh {
                    let _ = c.execute_batch("ROLLBACK");
                }
            }
            Err(e)
        }
    }
}

pub fn background<T: Send + 'static>(title: &str, f: impl FnOnce(&Ctx) -> Res<T> + Send + 'static) -> Job<T> {
    let s = shared(title, false, false);
    let (tx, rx) = channel();
    let ctx = Ctx { shared: s.clone() };
    std::thread::spawn(move || {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&ctx))).unwrap_or_else(|_| Err(tr("Erreur interne").into()));
        ctx.shared.finished.store(true, SeqCst);
        let _ = tx.send(r);
        wake();
    });
    Job { shared: s, rx }
}
