//! Instance-owned, memory-only SQLite. No filenames reach the SQLite VFS.
mod callbacks;
mod cursor;
use base64::{engine::general_purpose::STANDARD, Engine};
use callbacks::{Callbacks, Frame, Reply, CURRENT};
use cursor::Cursor;
use rusqlite::{
    backup::{Backup, StepResult},
    config::DbConfig,
    fallible_streaming_iterator::FallibleStreamingIterator,
    hooks::{AuthAction, AuthContext, Authorization, TransactionOperation},
    limits::Limit,
    session::{ChangesetIter, ConflictAction, Session},
    types::{Value as SqlValue, ValueRef},
    Connection,
    Error::InvalidQuery,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self, Write},
    sync::mpsc::{sync_channel, Receiver, SyncSender},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_CONNECTIONS: usize = 64;
const MAX_DATABASE_BYTES: usize = 8 * super::MAX_BINARY;
const MAX_RESULT: usize = 1024 * 1024;
const MAX_ROWS: usize = 4096;
const MAX_SQL: usize = 65536;

const LIMITS: [(&str, Limit, i32); 11] = [
    ("length", Limit::SQLITE_LIMIT_LENGTH, MAX_RESULT as i32),
    ("sqlLength", Limit::SQLITE_LIMIT_SQL_LENGTH, MAX_SQL as i32),
    ("column", Limit::SQLITE_LIMIT_COLUMN, 128),
    ("exprDepth", Limit::SQLITE_LIMIT_EXPR_DEPTH, 64),
    ("compoundSelect", Limit::SQLITE_LIMIT_COMPOUND_SELECT, 32),
    ("vdbeOp", Limit::SQLITE_LIMIT_VDBE_OP, 100_000),
    ("functionArg", Limit::SQLITE_LIMIT_FUNCTION_ARG, 1000),
    ("attach", Limit::SQLITE_LIMIT_ATTACHED, 10),
    (
        "likePatternLength",
        Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH,
        50_000,
    ),
    ("variableNumber", Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 256),
    ("triggerDepth", Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 16),
];

struct Owner {
    db: Connection,
    deadline: Arc<Mutex<Instant>>,
    apply_owner: Arc<()>,
    authorizing: Arc<AtomicBool>,
    budgeting: Arc<AtomicBool>,
    attempted_attach: Arc<AtomicBool>,
    page_size: usize,
    bytes: std::cell::Cell<usize>,
}

// Sessions borrow SQLite's pre-update hook from creation until close. Drop
// them before their connection, including on application teardown.
#[derive(Default)]
struct BorrowedState<'db> {
    cursors: HashMap<u32, Cursor<'db>>,
    sessions: HashMap<u32, Session<'db>>,
}
self_cell::self_cell! {
    struct Database {
        owner: Owner,
        #[not_covariant]
        dependent: BorrowedState,
    }
}

#[derive(Default)]
pub(crate) struct Databases {
    worker: Option<Worker>,
}
struct Worker {
    send: SyncSender<Request>,
    frames: Receiver<Frame>,
    active_id: Option<u32>,
    pending: Vec<(bool, SyncSender<Reply>)>,
    thread: thread::JoinHandle<()>,
}
struct Request {
    op: String,
    args: Value,
    input: Vec<u8>,
}

// The owner suspends an operation at each SQLite callback. Only the next
// resume message may complete it. A dropped host disconnects both channels
// before joining, including when SpiderMonkey interrupts a callback.
impl Databases {
    pub(crate) fn call(&mut self, op: String, args: Value, input: Vec<u8>) -> super::TaskResult {
        const CLOSED: &str = "ERR_INVALID_STATE: SQLite service unavailable";
        if self.worker.is_none() {
            let (send, recv) = sync_channel::<Request>(0);
            let (output, frames) = sync_channel(0);
            let thread = thread::Builder::new()
                .name("cavetto-sqlite".into())
                .spawn(move || {
                    let mut state = State {
                        next: 0,
                        open: HashMap::new(),
                        callbacks: Callbacks(output.clone()),
                    };
                    while let Ok(req) = recv.recv() {
                        let result = state.call(&req.op, &req.args, &req.input);
                        if output.send(Frame::Done(result)).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|_| CLOSED)?;
            self.worker = Some(Worker {
                send,
                frames,
                active_id: None,
                pending: Vec::new(),
                thread,
            });
        }
        let worker = self.worker.as_mut().ok_or(CLOSED)?;
        if op == "sqlite.resume" {
            let (_, reply) = worker.pending.pop().ok_or(CLOSED)?;
            // A timeout also produces a terminal frame, which must be drained.
            let _expired = reply
                .send(Reply::Return((args[0] == true).then(|| args[1].clone())))
                .is_err();
        } else if let Some((authorized, reply)) = worker.pending.last() {
            if !authorized
                || worker.pending.len() >= 8
                || worker.active_id != handle(&args[0]).ok()
                || !matches!(
                    op.as_str(),
                    "sqlite.prepare"
                        | "sqlite.run"
                        | "sqlite.get"
                        | "sqlite.all"
                        | "sqlite.columns"
                        | "sqlite.expanded"
                        | "sqlite.exec"
                )
            {
                return Err("ERR_INVALID_STATE: SQLite operation in progress".into());
            }
            reply.send(Reply::Query(op, args)).map_err(|_| CLOSED)?;
        } else {
            worker.active_id = if matches!(
                op.as_str(),
                "sqlite.run"
                    | "sqlite.get"
                    | "sqlite.all"
                    | "sqlite.exec"
                    | "sqlite.iterate"
                    | "sqlite.next"
                    | "sqlite.return"
            ) {
                handle(&args[0]).ok()
            } else {
                None
            };
            worker
                .send
                .send(Request { op, args, input })
                .map_err(|_| CLOSED)?;
        }
        match worker.frames.recv().map_err(|_| CLOSED)? {
            Frame::Done(result) => result,
            Frame::Callback(value, reply) => {
                worker
                    .pending
                    .push((value[0] != "authorize" && worker.active_id.is_some(), reply));
                super::empty(json!({"callback":value}))
            }
        }
    }
}
impl Drop for Databases {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            drop((worker.pending, worker.send, worker.frames));
            if worker.thread.join().is_err() {
                eprintln!("SQLite service terminated unexpectedly");
            }
        }
    }
}

struct State {
    callbacks: Callbacks,
    next: u32,
    open: HashMap<u32, Database>,
}

fn authorize(ctx: &AuthContext<'_>) -> Authorization {
    use AuthAction::*;
    match ctx.action {
        Function { function_name } if !function_name.eq_ignore_ascii_case("load_extension") => {
            Authorization::Allow
        }
        Pragma {
            pragma_name: "table_xinfo" | "table_info",
            ..
        } => Authorization::Allow,
        Pragma {
            pragma_name,
            pragma_value,
        } if pragma_name.eq_ignore_ascii_case("journal_mode")
            && pragma_value.is_none_or(|v| {
                v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("memory")
            }) =>
        {
            Authorization::Allow
        }
        CreateIndex { .. }
        | CreateTable { .. }
        | CreateTrigger { .. }
        | CreateView { .. }
        | Delete { .. }
        | DropIndex { .. }
        | DropTable { .. }
        | DropTrigger { .. }
        | DropView { .. }
        | Insert { .. }
        | Read { .. }
        | Select
        | Transaction { .. }
        | Update { .. }
        | AlterTable { .. }
        | Reindex { .. }
        | Savepoint { .. }
        | Recursive => Authorization::Allow,
        // No ATTACH, arbitrary PRAGMA, virtual tables, temp schema or unknown actions.
        _ => Authorization::Deny,
    }
}

fn open(image: Option<&[u8]>, options: &Value, callbacks: Callbacks) -> rusqlite::Result<Database> {
    let mut db = Connection::open_in_memory()?;
    if let Some(bytes) = image {
        if bytes.len() > super::MAX_BINARY || !bytes.starts_with(b"SQLite format 3\0") {
            return Err(InvalidQuery);
        }
        db.deserialize_read_exact("main", bytes, bytes.len(), options["readOnly"] == true)?;
    }
    db.set_db_config(
        DbConfig::SQLITE_DBCONFIG_DEFENSIVE,
        options["defensive"] != false,
    )?;
    db.set_db_config(
        DbConfig::SQLITE_DBCONFIG_DQS_DDL,
        options["enableDoubleQuotedStringLiterals"] == true,
    )?;
    db.set_db_config(
        DbConfig::SQLITE_DBCONFIG_DQS_DML,
        options["enableDoubleQuotedStringLiterals"] == true,
    )?;
    db.execute_batch(
        "PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;
         PRAGMA page_size=4096; PRAGMA max_page_count=2048;",
    )?;
    if options["enableForeignKeyConstraints"] == false {
        db.execute_batch("PRAGMA foreign_keys=OFF")?;
    }
    if image.is_none() {
        // Materialize the first page for serialize() of an empty database.
        // A fresh, application-created schema may use deterministic JS functions.
        // Keep imported schemas untrusted.
        db.execute_batch("PRAGMA user_version=0; PRAGMA trusted_schema=ON")?;
    }
    if options["readOnly"] == true {
        db.execute_batch("PRAGMA query_only=ON")?;
    }
    let page_size: usize = db.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    let pages = super::MAX_BINARY
        .checked_div(page_size)
        .ok_or(InvalidQuery)?;
    db.execute_batch(&format!("PRAGMA max_page_count={pages}"))?;
    for (name, limit, max) in LIMITS {
        let requested = options["limits"][name].as_u64().unwrap_or(max as u64);
        db.set_limit(limit, requested.min(max as u64) as i32)?;
    }
    let deadline = Arc::new(Mutex::new(Instant::now()));
    let clock = deadline.clone();
    db.progress_handler(
        1000,
        Some(move || clock.lock().map_or(true, |end| Instant::now() >= *end)),
    )?;
    let apply_owner = Arc::new(());
    let internal = apply_owner.clone();
    let authorizing = Arc::new(AtomicBool::new(false));
    let enabled = authorizing.clone();
    let budgeting = Arc::new(AtomicBool::new(false));
    let pages = budgeting.clone();
    let attempted_attach = Arc::new(AtomicBool::new(false));
    let attached = attempted_attach.clone();
    db.authorizer(Some(move |ctx: AuthContext<'_>| {
        if pages.load(Ordering::Relaxed)
            && matches!(
                ctx.action,
                AuthAction::Pragma {
                    pragma_name: "page_count" | "max_page_count",
                    ..
                }
            )
        {
            return Authorization::Allow;
        }
        if matches!(ctx.action, AuthAction::Attach { .. }) {
            attached.store(true, Ordering::Relaxed);
            return Authorization::Deny;
        }
        let normal = || match authorize(&ctx) {
            Authorization::Allow if enabled.load(Ordering::Relaxed) => callbacks.authorize(ctx),
            other => other,
        };
        if ctx.accessor.is_none() && APPLYING.is_set() {
            return APPLYING.with(|scope| {
                if Arc::ptr_eq(&scope.owner, &internal) {
                    scope.authorize(ctx.action, normal)
                } else {
                    normal()
                }
            });
        }
        normal()
    }))?;
    Ok(Database::new(
        Owner {
            db,
            deadline,
            apply_owner,
            authorizing,
            budgeting,
            attempted_attach,
            page_size,
            bytes: std::cell::Cell::new(image.map_or(page_size, <[u8]>::len)),
        },
        |_| BorrowedState::default(),
    ))
}

fn parameter(v: &Value) -> rusqlite::Result<SqlValue> {
    Ok(match v {
        Value::Null => SqlValue::Null,
        Value::String(s) => SqlValue::Text(s.clone()),
        Value::Number(n) => SqlValue::Real(n.as_f64().ok_or(rusqlite::Error::InvalidQuery)?),
        Value::Object(_) if v["real"] == "Infinity" => SqlValue::Real(f64::INFINITY),
        Value::Object(_) if v["real"] == "-Infinity" => SqlValue::Real(f64::NEG_INFINITY),
        Value::Object(_) if v["int"].is_string() => SqlValue::Integer(
            v["int"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .ok_or(rusqlite::Error::InvalidQuery)?,
        ),
        Value::Object(_) if v["blob"].is_string() => SqlValue::Blob(
            STANDARD
                .decode(v["blob"].as_str().unwrap_or_default())
                .map_err(|_| rusqlite::Error::InvalidQuery)?,
        ),
        _ => return Err(rusqlite::Error::InvalidQuery),
    })
}

fn sql_value(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
        ValueRef::Real(n) if n.is_infinite() => {
            json!({"real": if n.is_sign_negative() {"-Infinity"} else {"Infinity"}})
        }
        ValueRef::Real(n) => json!(n),
        ValueRef::Integer(n) => json!({"int": n.to_string()}),
        ValueRef::Blob(bytes) => json!({"blob": STANDARD.encode(bytes)}),
    }
}

fn query_sql(args: &Value) -> rusqlite::Result<&str> {
    args[1]
        .as_str()
        .filter(|s| s.len() <= MAX_SQL && !s.contains('\0'))
        .ok_or(InvalidQuery)
}

fn bind_query(stmt: &mut rusqlite::Statement<'_>, args: &Value) -> rusqlite::Result<()> {
    let params = args[2].as_array().ok_or(InvalidQuery)?;
    if params.len() != stmt.parameter_count() || args[2].to_string().len() > MAX_RESULT {
        return Err(InvalidQuery);
    }
    for (index, v) in params.iter().enumerate() {
        stmt.raw_bind_parameter(index + 1, parameter(v)?)?;
    }
    Ok(())
}

fn encode_row(
    row: &rusqlite::Row<'_>,
    columns: usize,
    budget: &mut usize,
) -> rusqlite::Result<Vec<Value>> {
    let mut values = Vec::with_capacity(columns);
    for i in 0..columns {
        let v = sql_value(row.get_ref(i)?);
        *budget = budget
            .checked_sub(v.to_string().len() + 1)
            .ok_or(InvalidQuery)?;
        values.push(v);
    }
    Ok(values)
}

fn execute(db: &Connection, op: &str, args: &Value) -> rusqlite::Result<Value> {
    let sql = query_sql(args)?;

    if op == "sqlite.exec" {
        db.execute_batch(sql)?;
        return Ok(Value::Null);
    }
    let mut stmt = db.prepare_cached(sql)?;
    if op == "sqlite.columns" {
        let columns: Vec<_> = stmt.columns().zip(stmt.columns_with_metadata()).map(|(col, meta)| {
            json!({"column":meta.origin_name(),"database":meta.database_name(),"name":col.name(),
                   "table":meta.table_name(),"type":col.decl_type()})
        }).collect();
        return Ok(json!(columns));
    }
    if op == "sqlite.prepare" {
        let names: Vec<_> = (1..=stmt.parameter_count())
            .map(|i| stmt.parameter_name(i))
            .collect();
        return Ok(json!(names));
    }
    bind_query(&mut stmt, args)?;
    if op == "sqlite.expanded" {
        return Ok(json!(stmt.expanded_sql()));
    }
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    let mut rows = stmt.raw_query();
    if op == "sqlite.run" {
        while rows.next()?.is_some() {}
        return Ok(
            json!({"changes": db.changes().to_string(), "lastInsertRowid": db.last_insert_rowid().to_string()}),
        );
    }
    let mut results = Vec::new();
    let mut budget = MAX_RESULT;
    while let Some(row) = rows.next()? {
        let values = encode_row(row, names.len(), &mut budget)?;
        if results.len() >= MAX_ROWS {
            return Err(rusqlite::Error::InvalidQuery);
        }
        results.push(values);
        if op == "sqlite.get" {
            break;
        }
    }
    Ok(json!({"names": names, "rows": results}))
}

struct Output(Vec<u8>);
impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > super::MAX_BINARY - self.0.len() {
            return Err(io::Error::other("changeset exceeds binary limit"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// The rusqlite filter trampoline treats an invalid UTF-8 table name as a
// skipped table. Validate the immutable input and its table budget first,
// without calling JS or applying any changes. Keep only the previous name.
fn validate_filter_tables(mut input: &[u8], scope: &ApplyScope) -> rusqlite::Result<()> {
    let reader: &mut dyn io::Read = &mut input;
    let mut iter = ChangesetIter::start_strm(&reader)?;
    let mut previous = String::new();
    let mut count = 0;
    while let Some(item) = iter.next()? {
        scope.remaining()?;
        let op = item.op()?;
        if count == 0 || previous != op.table_name() {
            if count >= MAX_ROWS {
                return Err(InvalidQuery);
            }
            count += 1;
            previous.clear();
            previous.push_str(op.table_name());
        }
    }
    Ok(())
}

// A scoped borrow is restored on every exit, including unwinding. The owner
// identity and the absence of nested SQL during sqlite.apply keep a user's
// identically named savepoint outside this internal cleanup path.
scoped_tls::scoped_thread_local!(static APPLYING: ApplyScope);

struct ApplyScope {
    owner: Arc<()>,
    phase: std::cell::Cell<ApplyPhase>,
    deadline: Instant,
    failed: Arc<AtomicBool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ApplyPhase {
    Starting,
    Authorized,
    Open,
    RollingBack,
    Closed,
}

impl ApplyScope {
    fn remaining(&self) -> rusqlite::Result<Duration> {
        if self.failed.load(Ordering::Relaxed) {
            return Err(InvalidQuery);
        }
        let wait = self.deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            self.failed.store(true, Ordering::Relaxed);
            return Err(InvalidQuery);
        }
        Ok(wait)
    }

    fn authorize(
        &self,
        action: AuthAction<'_>,
        normal: impl Fn() -> Authorization,
    ) -> Authorization {
        use ApplyPhase::*;
        use Authorization::{Allow, Deny};
        use TransactionOperation::{Begin, Release, Rollback};
        match action {
            AuthAction::Pragma {
                pragma_name: "defer_foreign_keys",
                pragma_value,
            } => {
                // SQLite runs this pragma only after opening its savepoint.
                // BEGIN approval alone does not prove the savepoint exists.
                match pragma_value {
                    Some("1") if self.phase.get() == Authorized => {
                        self.phase.set(Open);
                        Allow
                    }
                    Some("0") if self.phase.get() == Open => Allow,
                    _ => Deny,
                }
            }
            AuthAction::Savepoint {
                operation,
                savepoint_name: "changeset_apply",
            } => {
                match (self.phase.get(), operation) {
                    // IGNORE silently skips a savepoint operation. Fail closed
                    // instead of applying changes without rollback protection.
                    (Starting, Begin) if normal() == Allow => {
                        self.phase.set(Authorized);
                        Allow
                    }
                    // The bundled sqlite3changeset_apply_strm checks the
                    // RELEASE result and runs its own rollback on failure.
                    // Never retry by name outside this scope: an outer user
                    // savepoint can have the very same name.
                    (Open, Release) if self.remaining().is_ok() && normal() == Allow => Allow,
                    // Only the engine's failure path can issue this rollback.
                    // The JS callback may have thrown and cannot be re-entered.
                    (Open, Rollback) => {
                        self.phase.set(RollingBack);
                        Allow
                    }
                    (RollingBack, Release) => {
                        self.phase.set(Closed);
                        Allow
                    }
                    _ => Deny,
                }
            }
            _ => normal(),
        }
    }
}

// Suspend this one changeset operation at each conflict. Reapplying a prefix
// would repeat triggers and JavaScript functions even after SQLite rolled back.
fn apply(
    owner: &Owner,
    args: &Value,
    mut input: &[u8],
    callbacks: Callbacks,
) -> rusqlite::Result<Value> {
    use ConflictAction::SQLITE_CHANGESET_ABORT;
    let has_filter = args[1].as_bool().ok_or(InvalidQuery)?;
    let has_handler = args[2].as_bool().ok_or(InvalidQuery)?;
    let failed = Arc::new(AtomicBool::new(false));
    let failure = failed.clone();
    let count = AtomicUsize::new(0);
    let scope = ApplyScope {
        owner: owner.apply_owner.clone(),
        phase: std::cell::Cell::new(ApplyPhase::Starting),
        deadline: *owner.deadline.lock().map_err(|_| InvalidQuery)?,
        failed: failed.clone(),
    };
    let filter = if has_filter {
        validate_filter_tables(input, &scope)?;
        let handler = callbacks.clone();
        let failed = failed.clone();
        Some(move |name: &str| {
            if failed.load(Ordering::Relaxed) {
                return false;
            }
            match handler.filter(name) {
                Ok(include) => include,
                Err(_) => {
                    // xFilter can only skip the table. Make final RELEASE fail
                    // so SQLite also rolls back earlier tables in this apply.
                    failed.store(true, Ordering::Relaxed);
                    false
                }
            }
        })
    } else {
        None
    };
    scope.remaining()?;
    let result = APPLYING.set(&scope, || {
        // With journal_mode=OFF SQLite accepts SAVEPOINT but has no journal
        // to replay if a later table or callback fails. Check the actual
        // mode, even if defensive mode was re-enabled after disabling it.
        // This read shares the apply deadline and normal authorizer.
        let mode: String = owner
            .db
            .query_row("PRAGMA main.journal_mode", [], |row| row.get(0))?;
        scope.remaining()?;
        if mode.eq_ignore_ascii_case("off") {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
                Some("applyChangeset requires rollback journaling".into()),
            ));
        }
        owner.db.apply_strm(&mut input, filter, move |kind, _| {
            if !has_handler {
                return SQLITE_CHANGESET_ABORT;
            }
            if count.fetch_add(1, Ordering::Relaxed) < MAX_ROWS {
                if let Ok(action) = callbacks.conflict(kind) {
                    return action;
                }
            }
            failure.store(true, Ordering::Relaxed);
            SQLITE_CHANGESET_ABORT
        })
    });
    // Callback exceptions, transport failures and the conflict budget are
    // errors. Only a normal SQLite abort maps to the public false result.
    if failed.load(Ordering::Relaxed) {
        return Err(InvalidQuery);
    }
    match result {
        Ok(()) => Ok(json!(true)),
        Err(rusqlite::Error::SqliteFailure(error, _))
            if error.code == rusqlite::ErrorCode::OperationAborted =>
        {
            Ok(json!(false))
        }
        Err(error) => Err(error),
    }
}

fn handle(value: &Value) -> rusqlite::Result<u32> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(InvalidQuery)
}

impl State {
    fn call(&mut self, op: &str, args: &Value, input: &[u8]) -> super::TaskResult {
        let mut output = Output(Vec::new());
        let id = args[0].as_u64().and_then(|n| u32::try_from(n).ok());
        let available = self
            .open
            .iter()
            .filter(|(key, _)| Some(**key) != id)
            .fold(MAX_DATABASE_BYTES, |n, (_, base)| {
                n.saturating_sub(base.borrow_owner().bytes.get())
            });
        if (op == "sqlite.open" && available < 4096)
            || (op == "sqlite.deserialize" && input.len() > available)
        {
            return Err(message(InvalidQuery));
        }
        let writes = matches!(
            op,
            "sqlite.exec"
                | "sqlite.run"
                | "sqlite.all"
                | "sqlite.get"
                | "sqlite.apply"
                | "sqlite.iterate"
                | "sqlite.next"
                | "sqlite.return"
        );
        if writes {
            if let Some(base) = id.and_then(|key| self.open.get(&key)) {
                let owner = base.borrow_owner();
                *owner.deadline.lock().map_err(|_| message(InvalidQuery))? =
                    Instant::now() + Duration::from_millis(200);
                let pages = available.min(super::MAX_BINARY) / owner.page_size;
                owner.budgeting.store(true, Ordering::Relaxed);
                let result = owner
                    .db
                    .execute_batch(&format!("PRAGMA max_page_count={pages}"));
                owner.budgeting.store(false, Ordering::Relaxed);
                result.map_err(message)?;
            }
        }
        let result = self.dispatch(op, args, input, &mut output);
        if writes {
            if let Some(base) = id.and_then(|key| self.open.get(&key)) {
                let owner = base.borrow_owner();
                owner.budgeting.store(true, Ordering::Relaxed);
                let count = owner
                    .db
                    .query_row("PRAGMA page_count", [], |row| row.get::<_, usize>(0));
                owner.budgeting.store(false, Ordering::Relaxed);
                owner
                    .bytes
                    .set(count.map_or(super::MAX_BINARY, |n| n.saturating_mul(owner.page_size)));
            }
        }
        // The host rejects ATTACH before SQLite checks the connection's limit.
        // Retain SQLite's limit diagnostic when the limit itself is zero.
        if let Some(base) = id.and_then(|key| self.open.get(&key)) {
            let owner = base.borrow_owner();
            if owner.attempted_attach.swap(false, Ordering::Relaxed)
                && result.is_err()
                && owner
                    .db
                    .limit(Limit::SQLITE_LIMIT_ATTACHED)
                    .map_err(message)?
                    == 0
            {
                return Err("ERR_SQLITE_ERROR: too many attached databases - max 0".into());
            }
        }
        let value = result.map_err(message)?;
        if matches!(
            op,
            "sqlite.serialize" | "sqlite.changeset" | "sqlite.patchset"
        ) {
            return super::body(output.0);
        }
        super::empty(value)
    }
    fn dispatch(
        &mut self,
        op: &str,
        args: &Value,
        input: &[u8],
        output: &mut Output,
    ) -> rusqlite::Result<Value> {
        if input.len() > super::MAX_BINARY {
            return Err(InvalidQuery);
        }
        if op == "sqlite.open" {
            if self.open.len() >= MAX_CONNECTIONS || args[0] != ":memory:" {
                return Err(InvalidQuery);
            }
            self.next = self.next.checked_add(1).ok_or(InvalidQuery)?;
            self.open
                .insert(self.next, open(None, &args[1], self.callbacks.clone())?);
            return Ok(json!(self.next));
        }
        let id = handle(&args[0])?;
        if op == "sqlite.close" {
            let mut base = self.open.remove(&id).ok_or(InvalidQuery)?;
            base.with_dependent_mut(|owner, state| {
                CURRENT.set(&owner.db, || state.cursors.clear());
            });
            return Ok(Value::Null);
        }
        if op == "sqlite.iterate" {
            // Bound all retained statements across this instance, including queries
            // that applications abandon without explicitly returning the iterator.
            let active: usize = self
                .open
                .values()
                .map(|db| db.with_dependent(|_, state| state.cursors.len()))
                .sum();
            if active >= MAX_CONNECTIONS {
                return Err(InvalidQuery);
            }
        }
        let base = self.open.get_mut(&id).ok_or(InvalidQuery)?;
        let owner = base.borrow_owner();
        *owner.deadline.lock().map_err(|_| InvalidQuery)? =
            Instant::now() + Duration::from_millis(200);
        let db = &owner.db;
        match op {
            "sqlite.limit" => {
                let (_, limit, max) = LIMITS
                    .iter()
                    .find(|(name, _, _)| args[1] == *name)
                    .ok_or(InvalidQuery)?;
                if let Some(n) = args[2].as_u64() {
                    db.set_limit(*limit, n.min(*max as u64) as i32)?;
                    db.flush_prepared_statement_cache();
                }
                Ok(json!(db.limit(*limit)?))
            }
            "sqlite.authorizer" => base.with_dependent_mut(|owner, state| {
                CURRENT.set(&owner.db, || state.cursors.clear());
                owner.db.flush_prepared_statement_cache();
                owner.authorizing.store(args[1] == true, Ordering::Relaxed);
                Ok(Value::Null)
            }),
            "sqlite.iterate" => {
                self.next = self.next.checked_add(1).ok_or(InvalidQuery)?;
                let key = self.next;
                base.with_dependent_mut(|owner, state| {
                    CURRENT.set(&owner.db, || {
                        if owner.authorizing.load(Ordering::Relaxed) {
                            owner.db.flush_prepared_statement_cache();
                        }
                        let (mut cursor, names) = Cursor::new(owner, args)?;
                        let row = cursor.next()?;
                        if row.is_some() {
                            state.cursors.insert(key, cursor);
                        }
                        Ok(json!({"cursor": key, "names": names, "row": row}))
                    })
                })
            }
            "sqlite.next" | "sqlite.return" => {
                let key = handle(&args[1])?;
                base.with_dependent_mut(|owner, state| {
                    CURRENT.set(&owner.db, || {
                        if op == "sqlite.return" {
                            // Closing or replacing the authorizer may already have released it.
                            state.cursors.remove(&key);
                            return Ok(Value::Null);
                        }
                        let mut cursor = state.cursors.remove(&key).ok_or(InvalidQuery)?;
                        match cursor.next()? {
                            Some(row) => {
                                state.cursors.insert(key, cursor);
                                Ok(row)
                            }
                            None => Ok(Value::Null),
                        }
                    })
                })
            }
            "sqlite.register" => {
                self.callbacks.register(db, args)?;
                Ok(Value::Null)
            }
            "sqlite.prepare" if owner.authorizing.load(Ordering::Relaxed) => {
                db.flush_prepared_statement_cache();
                execute(db, op, args)
            }
            "sqlite.transaction" => Ok(json!(!db.is_autocommit())),
            "sqlite.defensive" => {
                db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, args[1] == true)?;
                Ok(Value::Null)
            }
            "sqlite.serialize" => {
                let mut snapshot = Connection::open_in_memory()?;
                if !matches!(Backup::new(db, &mut snapshot)?.step(-1)?, StepResult::Done) {
                    return Err(InvalidQuery);
                }
                output
                    .write_all(&snapshot.serialize("main")?)
                    .map_err(|_| InvalidQuery)?;
                Ok(Value::Null)
            }
            "sqlite.deserialize" => {
                if !db.is_autocommit()
                    || !base.with_dependent(|_, state| {
                        state.sessions.is_empty() && state.cursors.is_empty()
                    })
                {
                    return Err(InvalidQuery);
                }
                let restored = open(Some(input), &args[1], self.callbacks.clone())?;
                let target = restored.borrow_owner();
                target
                    .authorizing
                    .store(owner.authorizing.load(Ordering::Relaxed), Ordering::Relaxed);
                for registration in args[2].as_array().ok_or(InvalidQuery)? {
                    self.callbacks.register(&target.db, registration)?;
                }
                *base = restored;
                Ok(Value::Null)
            }
            "sqlite.session" => {
                self.next = self.next.checked_add(1).ok_or(InvalidQuery)?;
                base.with_dependent_mut(|owner, state| {
                    let sessions = &mut state.sessions;
                    if sessions.len() >= 64 {
                        return Err(InvalidQuery);
                    }
                    let mut session =
                        Session::new_with_name(&owner.db, args[1].as_str().unwrap_or("main"))?;
                    session.attach(args[2].as_str().filter(|table| !table.is_empty()))?;
                    sessions.insert(self.next, session);
                    Ok(json!(self.next))
                })
            }
            "sqlite.changeset" | "sqlite.patchset" | "sqlite.endSession" => base
                .with_dependent_mut(|_, state| {
                    let sessions = &mut state.sessions;
                    let key = handle(&args[1])?;
                    if op == "sqlite.endSession" {
                        sessions.remove(&key).ok_or(InvalidQuery)?;
                    } else {
                        let session = sessions.get_mut(&key).ok_or(InvalidQuery)?;
                        if op == "sqlite.changeset" {
                            session.changeset_strm(output)?;
                        } else {
                            session.patchset_strm(output)?;
                        }
                    }
                    Ok(Value::Null)
                }),
            "sqlite.apply" => apply(owner, args, input, self.callbacks.clone()),
            _ => CURRENT.set(db, || self.callbacks.execute(db, op, args)),
        }
    }
}

// Expose SQLite diagnostics at the Node boundary, never host paths or debug state.
pub(super) fn message(error: rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqlInputError { msg: reason, .. }
        | rusqlite::Error::SqliteFailure(_, Some(reason)) => format!("ERR_SQLITE_ERROR: {reason}"),
        rusqlite::Error::InvalidQuery => {
            "ERR_SQLITE_ERROR: invalid query or database budget exceeded".into()
        }
        _ => "ERR_SQLITE_ERROR: statement failed".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_host_interrupts_nested_sql_callbacks() -> Result<(), String> {
        let mut host = Databases::default();
        let id = host
            .call("sqlite.open".into(), json!([":memory:", {}]), vec![])?
            .value;
        host.call(
            "sqlite.register".into(),
            json!([id, "f", 0, {}, 1, "scalar"]),
            vec![],
        )?;
        for _ in 0..2 {
            let result = host.call("sqlite.get".into(), json!([id, "SELECT f()", []]), vec![])?;
            assert_eq!(result.value["callback"], json!(["scalar", 1, 0, []]));
        }
        // Simulate the application being torn down between callback and resume.
        let start = Instant::now();
        drop(host);
        assert!(start.elapsed() < Duration::from_secs(2));
        Ok(())
    }

    #[test]
    fn authorizer_cannot_grant_host_file_access() -> Result<(), String> {
        let mut host = Databases::default();
        let id = host
            .call("sqlite.open".into(), json!([":memory:", {}]), vec![])?
            .value;
        host.call("sqlite.authorizer".into(), json!([id, true]), vec![])?;
        for sql in ["ATTACH ':memory:' AS aux", "PRAGMA temp_store=FILE"] {
            let result = host.call("sqlite.exec".into(), json!([id, sql]), vec![]);
            assert!(matches!(result,Err(reason) if reason.contains("not authorized")));
        }
        let result = host.call("sqlite.exec".into(), json!([id, "SELECT 1"]), vec![])?;
        assert_eq!(result.value["callback"][0], "authorize");
        assert!(host
            .call("sqlite.exec".into(), json!([id, "SELECT 2"]), vec![])
            .is_err());
        host.call("sqlite.resume".into(), json!([true, 0]), vec![])?;
        Ok(())
    }
}
