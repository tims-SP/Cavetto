//! Instance-owned, memory-only SQLite. No filenames reach the SQLite VFS.
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{
    backup::{Backup, StepResult},
    config::DbConfig,
    fallible_streaming_iterator::FallibleStreamingIterator,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    session::{ChangesetIter, ConflictAction, Session},
    types::{Value as SqlValue, ValueRef},
    Connection,
    Error::InvalidQuery,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Write},
    sync::mpsc::{sync_channel, SyncSender},
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_CONNECTIONS: usize = 8;
const MAX_RESULT: usize = 1024 * 1024;
const MAX_ROWS: usize = 4096;
const MAX_SQL: usize = 65536;

struct Owner {
    db: Connection,
    deadline: Arc<Mutex<Instant>>,
    applying: Arc<AtomicBool>,
}

// Sessions borrow SQLite's pre-update hook from creation until close. Drop
// them before their connection, including on application teardown.
type Sessions<'a> = HashMap<u32, Session<'a>>;
self_cell::self_cell! {
    struct Database {
        owner: Owner,
        #[not_covariant]
        dependent: Sessions,
    }
}

#[derive(Default)]
pub(super) struct Databases {
    worker: Option<(SyncSender<Request>, thread::JoinHandle<()>)>,
}
struct Request {
    op: String,
    args: Value,
    input: Vec<u8>,
    reply: SyncSender<super::TaskResult>,
}

// The host may move between threads, but rusqlite sessions may not. Keep
// all of this generation's databases on one lazily started owner thread.
impl Databases {
    pub(super) fn call(&mut self, op: String, args: Value, input: Vec<u8>) -> super::TaskResult {
        const CLOSED: &str = "ERR_INVALID_STATE: SQLite service unavailable";
        if self.worker.is_none() {
            let (send, recv) = sync_channel::<Request>(0);
            let worker = thread::Builder::new()
                .name("cavetto-sqlite".into())
                .spawn(move || {
                    let mut state = State::default();
                    while let Ok(req) = recv.recv() {
                        let result = state.call(&req.op, &req.args, &req.input);
                        if req.reply.send(result).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|_| CLOSED)?;
            self.worker = Some((send, worker));
        }
        let (reply, result) = sync_channel(0);
        let (worker, _) = self.worker.as_ref().ok_or(CLOSED)?;
        worker
            .send(Request {
                op,
                args,
                input,
                reply,
            })
            .map_err(|_| CLOSED)?;
        result.recv().map_err(|_| CLOSED)?
    }
}
impl Drop for Databases {
    fn drop(&mut self) {
        if let Some((sender, worker)) = self.worker.take() {
            drop(sender);
            if worker.join().is_err() {
                eprintln!("SQLite service terminated unexpectedly");
            }
        }
    }
}

#[derive(Default)]
struct State {
    next: u32,
    open: HashMap<u32, Database>,
}

fn authorize(ctx: AuthContext<'_>) -> Authorization {
    use AuthAction::*;
    match ctx.action {
        Function { function_name } if !function_name.eq_ignore_ascii_case("load_extension") => {
            Authorization::Allow
        }
        Pragma {
            pragma_name: "table_xinfo" | "table_info",
            ..
        } => Authorization::Allow,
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

fn open(image: Option<&[u8]>, options: &Value) -> rusqlite::Result<Database> {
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
        db.execute_batch("PRAGMA user_version=0")?;
    }
    if options["readOnly"] == true {
        db.execute_batch("PRAGMA query_only=ON")?;
    }
    let page_size: usize = db.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    let pages = super::MAX_BINARY
        .checked_div(page_size)
        .ok_or(InvalidQuery)?;
    db.execute_batch(&format!("PRAGMA max_page_count={pages}"))?;
    for (limit, n) in [
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_LENGTH, MAX_RESULT as i32),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, MAX_SQL as i32),
        (Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 256),
        (Limit::SQLITE_LIMIT_COLUMN, 128),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 32),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, 64),
        (Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 16),
        (Limit::SQLITE_LIMIT_VDBE_OP, 100_000),
    ] {
        db.set_limit(limit, n)?;
    }
    let deadline = Arc::new(Mutex::new(Instant::now()));
    let clock = deadline.clone();
    db.progress_handler(
        1000,
        Some(move || clock.lock().map_or(true, |end| Instant::now() >= *end)),
    )?;
    let applying = Arc::new(AtomicBool::new(false));
    let internal = applying.clone();
    db.authorizer(Some(move |ctx: AuthContext<'_>| {
        if internal.load(Ordering::Relaxed)
            && matches!(
                ctx.action,
                AuthAction::Pragma {
                    pragma_name: "defer_foreign_keys",
                    ..
                }
            )
        {
            return Authorization::Allow;
        }
        authorize(ctx)
    }))?;
    Ok(Database::new(
        Owner {
            db,
            deadline,
            applying,
        },
        |_| HashMap::new(),
    ))
}

fn parameter(v: &Value) -> rusqlite::Result<SqlValue> {
    Ok(match v {
        Value::Null => SqlValue::Null,
        Value::String(s) => SqlValue::Text(s.clone()),
        Value::Number(n) => SqlValue::Real(n.as_f64().ok_or(rusqlite::Error::InvalidQuery)?),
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

fn execute(db: &Connection, op: &str, args: &Value) -> rusqlite::Result<Value> {
    let sql = args[1]
        .as_str()
        .filter(|s| s.len() <= MAX_SQL && !s.contains('\0'))
        .ok_or(rusqlite::Error::InvalidQuery)?;

    if op == "sqlite.exec" {
        db.execute_batch(sql)?;
        return Ok(Value::Null);
    }
    let mut stmt = db.prepare(sql)?;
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
    let params = args[2].as_array().ok_or(rusqlite::Error::InvalidQuery)?;
    if params.len() != stmt.parameter_count() || args[2].to_string().len() > MAX_RESULT {
        return Err(rusqlite::Error::InvalidQuery);
    }
    for (index, v) in params.iter().enumerate() {
        stmt.raw_bind_parameter(index + 1, parameter(v)?)?;
    }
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
        let mut values = Vec::new();
        for i in 0..names.len() {
            let v = match row.get_ref(i)? {
                ValueRef::Null => Value::Null,
                ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
                ValueRef::Real(n) => json!(n),
                ValueRef::Integer(n) => json!({"int": n.to_string()}),
                ValueRef::Blob(bytes) => json!({"blob": STANDARD.encode(bytes)}),
            };
            budget = budget
                .checked_sub(v.to_string().len() + 1)
                .ok_or(rusqlite::Error::InvalidQuery)?;
            values.push(v);
        }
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

fn tables(mut input: &[u8]) -> rusqlite::Result<Value> {
    let reader: &mut dyn io::Read = &mut input;
    let mut iter = ChangesetIter::start_strm(&reader)?;
    let mut names = Vec::new();
    while let Some(item) = iter.next()? {
        let op = item.op()?;
        if names.last().map(String::as_str) != Some(op.table_name()) {
            if names.len() >= MAX_ROWS {
                return Err(InvalidQuery);
            }
            names.push(op.table_name().to_owned());
        }
    }
    Ok(json!(names))
}

// SQLite rolls back the whole apply on ABORT. Ask JS for one missing
// decision at a time, replaying prior decisions without repeating callbacks.
fn apply(owner: &Owner, args: &Value, mut input: &[u8]) -> rusqlite::Result<Value> {
    use ConflictAction::*;
    let skip: HashSet<String> =
        serde_json::from_value(args[1].clone()).map_err(|_| InvalidQuery)?;
    let decisions: Vec<i32> = serde_json::from_value(args[2].clone()).map_err(|_| InvalidQuery)?;
    if decisions.len() > MAX_ROWS {
        return Err(InvalidQuery);
    }
    let pending = Arc::new(AtomicI32::new(0));
    let signal = pending.clone();
    let cursor = AtomicUsize::new(0);
    owner.applying.store(true, Ordering::Relaxed);
    let result = owner.db.apply_strm(
        &mut input,
        Some(move |name: &str| !skip.contains(name)),
        move |kind, _| match decisions.get(cursor.fetch_add(1, Ordering::Relaxed)) {
            Some(0) => SQLITE_CHANGESET_OMIT,
            Some(1) => SQLITE_CHANGESET_REPLACE,
            _ => {
                signal.store(kind as i32, Ordering::Relaxed);
                SQLITE_CHANGESET_ABORT
            }
        },
    );
    owner.applying.store(false, Ordering::Relaxed);
    let kind = pending.load(Ordering::Relaxed);
    if kind != 0 {
        return Ok(json!(kind));
    }
    result?;
    Ok(json!(0))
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
        let value = self
            .dispatch(op, args, input, &mut output)
            .map_err(message)?;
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
            self.open.insert(self.next, open(None, &args[1])?);
            return Ok(json!(self.next));
        }
        let id = handle(&args[0])?;
        if op == "sqlite.close" {
            self.open.remove(&id).ok_or(InvalidQuery)?;
            return Ok(Value::Null);
        }
        let base = self.open.get_mut(&id).ok_or(InvalidQuery)?;
        let owner = base.borrow_owner();
        *owner.deadline.lock().map_err(|_| InvalidQuery)? =
            Instant::now() + Duration::from_millis(200);
        let db = &owner.db;
        match op {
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
                if !db.is_autocommit() || !base.with_dependent(|_, sessions| sessions.is_empty()) {
                    return Err(InvalidQuery);
                }
                *base = open(Some(input), &args[1])?;
                Ok(Value::Null)
            }
            "sqlite.session" => {
                self.next = self.next.checked_add(1).ok_or(InvalidQuery)?;
                base.with_dependent_mut(|owner, sessions| {
                    if sessions.len() >= 64 {
                        return Err(InvalidQuery);
                    }
                    let mut session =
                        Session::new_with_name(&owner.db, args[1].as_str().unwrap_or("main"))?;
                    session.attach(args[2].as_str())?;
                    sessions.insert(self.next, session);
                    Ok(json!(self.next))
                })
            }
            "sqlite.changeset" | "sqlite.patchset" | "sqlite.endSession" => base
                .with_dependent_mut(|_, sessions| {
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
            "sqlite.tables" => tables(input),
            "sqlite.apply" => apply(owner, args, input),
            _ => execute(db, op, args),
        }
    }
}

// Expose SQLite diagnostics at the Node boundary, never host paths or debug state.
pub(super) fn message(error: rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(_, Some(reason)) => format!("ERR_SQLITE_ERROR: {reason}"),
        rusqlite::Error::InvalidQuery => {
            "ERR_SQLITE_ERROR: invalid query or database budget exceeded".into()
        }
        _ => "ERR_SQLITE_ERROR: statement failed".into(),
    }
}
