//! Instance-owned, memory-only SQLite. No filenames reach the SQLite VFS.
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{
    config::DbConfig,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::{Value as SqlValue, ValueRef},
    Connection,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const MAX_CONNECTIONS: usize = 4;
const MAX_RESULT: usize = 1024 * 1024;
const MAX_ROWS: usize = 4096;
const MAX_SQL: usize = 65536;

#[derive(Default)]
pub(super) struct Databases {
    next: u32,
    open: HashMap<u32, Connection>,
}

fn authorize(ctx: AuthContext<'_>) -> Authorization {
    use AuthAction::*;
    match ctx.action {
        Function { function_name } if !function_name.eq_ignore_ascii_case("load_extension") => {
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
        // No ATTACH, PRAGMA, virtual tables, temp schema or unknown actions.
        _ => Authorization::Deny,
    }
}

fn open() -> rusqlite::Result<Connection> {
    let db = Connection::open_in_memory()?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DDL, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DML, false)?;
    db.execute_batch(
        "PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON;
         PRAGMA page_size=4096; PRAGMA max_page_count=2048;",
    )?;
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
        db.set_limit(limit, n);
    }
    db.authorizer(Some(authorize));
    Ok(db)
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
    let deadline = Instant::now() + Duration::from_millis(200);
    db.progress_handler(1000, Some(move || Instant::now() >= deadline));
    if op == "sqlite.exec" {
        db.execute_batch(sql)?;
        return Ok(Value::Null);
    }
    let mut stmt = db.prepare(sql)?;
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
    let names: Vec<String> = stmt.column_names().into_iter().map(str::to_owned).collect();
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

impl Databases {
    pub(super) fn call(&mut self, op: &str, args: &Value) -> rusqlite::Result<Value> {
        if op == "sqlite.open" {
            if self.open.len() >= MAX_CONNECTIONS || args[0] != ":memory:" {
                return Err(rusqlite::Error::InvalidQuery);
            }
            self.next = self
                .next
                .checked_add(1)
                .ok_or(rusqlite::Error::InvalidQuery)?;
            self.open.insert(self.next, open()?);
            return Ok(json!(self.next));
        }
        let id = args[0]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(rusqlite::Error::InvalidQuery)?;
        if op == "sqlite.close" {
            self.open.remove(&id).ok_or(rusqlite::Error::InvalidQuery)?;
            return Ok(Value::Null);
        }
        let db = self.open.get(&id).ok_or(rusqlite::Error::InvalidQuery)?;
        if op == "sqlite.transaction" {
            return Ok(json!(!db.is_autocommit()));
        }
        execute(db, op, args)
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
