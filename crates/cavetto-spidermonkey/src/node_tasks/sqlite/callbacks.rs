//! The SQLite owner thread only transports values. Functions, thrown objects
//! and accumulator state stay in the application's original JavaScript realm.
use super::{handle, parameter, sql_value, InvalidQuery, MAX_RESULT};
use rusqlite::{
    functions::{Aggregate, Context, FunctionFlags, WindowAggregate},
    hooks::{AuthAction, AuthContext, Authorization, TransactionOperation},
    session::{ConflictAction, ConflictType},
    types::Value as SqlValue,
    Connection, Result,
};
use serde_json::{json, Value};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::time::Duration;

// Only expose the connection during its own statement, on its owner thread.
// The scoped borrow is restored on every return, including nested callbacks.
scoped_tls::scoped_thread_local!(pub(super) static CURRENT: Connection);

pub(super) enum Reply {
    Return(Option<Value>),
    Query(String, Value),
}
pub(super) enum Frame {
    Callback(Value, SyncSender<Reply>),
    Done(super::super::TaskResult),
}

#[derive(Clone)]
pub(super) struct Callbacks(pub SyncSender<Frame>);

impl Callbacks {
    fn invoke(&self, args: Value) -> Result<Value> {
        if super::APPLYING.is_set() {
            return super::APPLYING.with(|scope| {
                let result = self.exchange(args, || scope.remaining());
                if result.is_err() {
                    scope
                        .failed
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                result
            });
        }
        self.exchange(args, || Ok(Duration::from_secs(5)))
    }

    fn exchange(&self, args: Value, remaining: impl Fn() -> Result<Duration>) -> Result<Value> {
        // A changeset shares one statement deadline across every callback.
        // Check before sending and after receiving, including a late resume.
        remaining()?;
        let (send, recv) = sync_channel(1);
        self.0
            .send(Frame::Callback(args, send))
            .map_err(|_| InvalidQuery)?;
        loop {
            let reply = recv.recv_timeout(remaining()?).map_err(|_| InvalidQuery)?;
            remaining()?;
            match reply {
                Reply::Return(value) => return value.ok_or(InvalidQuery),
                Reply::Query(op, params) => {
                    if !CURRENT.is_set() {
                        return Err(InvalidQuery);
                    }
                    let result = CURRENT
                        .with(|db| self.execute(db, &op, &params))
                        .map_err(super::message)
                        .and_then(super::super::empty);
                    self.0.send(Frame::Done(result)).map_err(|_| InvalidQuery)?;
                }
            }
        }
    }

    pub(super) fn execute(&self, db: &Connection, op: &str, args: &Value) -> Result<Value> {
        if op != "sqlite.exec" || args.get(2).and_then(Value::as_bool) != Some(true) {
            return super::execute(db, op, args);
        }
        use rusqlite::fallible_iterator::FallibleIterator;
        let sql = super::query_sql(args)?;
        // Use SQLite's own tail offsets (including bodies with embedded
        // semicolons). Match execute_batch's single step per statement.
        let mut batch = rusqlite::Batch::new(db, sql);
        while let Some(mut stmt) = batch.next()? {
            let expanded = stmt.expanded_sql();
            let start = std::time::Instant::now();
            stmt.raw_query().next()?;
            drop(stmt);
            let duration = start.elapsed().as_secs_f64() * 1000.0;
            // Never substitute the entire batch for missing statement text.
            if let Some(text) = expanded {
                self.invoke(json!(["profile", 0, 0, [text, duration]]))?;
            }
        }
        Ok(Value::Null)
    }

    pub(super) fn filter(&self, table: &str) -> Result<bool> {
        self.invoke(json!(["filter", 0, 0, [table]]))?
            .as_bool()
            .ok_or(InvalidQuery)
    }

    pub(super) fn conflict(&self, kind: ConflictType) -> Result<ConflictAction> {
        use ConflictAction::*;
        let code = self.invoke(json!(["conflict", kind as i32, 0, []]))?;
        match code.as_i64() {
            Some(0) => Ok(SQLITE_CHANGESET_OMIT),
            Some(1) => Ok(SQLITE_CHANGESET_REPLACE),
            Some(2) => Ok(SQLITE_CHANGESET_ABORT),
            _ => Err(InvalidQuery),
        }
    }

    pub(super) fn register(&self, db: &Connection, args: &Value) -> Result<()> {
        let name = args[1]
            .as_str()
            .filter(|s| !s.contains('\0'))
            .ok_or(InvalidQuery)?;
        let arity = args[2]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .filter(|n| (-1..=1000).contains(n))
            .ok_or(InvalidQuery)?;
        let mut flags = FunctionFlags::SQLITE_UTF8;
        if args[3]["deterministic"] == true {
            flags |= FunctionFlags::SQLITE_DETERMINISTIC;
        }
        if args[3]["directOnly"] == true {
            flags |= FunctionFlags::SQLITE_DIRECTONLY;
        }
        let f = Function {
            id: handle(&args[4])?,
            callbacks: self.clone(),
        };
        db.flush_prepared_statement_cache();
        match args[5].as_str() {
            Some("scalar") => db.create_scalar_function(name, arity, flags, move |ctx| {
                parameter(&f.call("scalar", 0, Some(ctx))?)
            }),
            Some("aggregate") => db.create_aggregate_function(name, arity, flags, f),
            Some("window") => db.create_window_function(name, arity, flags, f),
            _ => Err(InvalidQuery),
        }
    }

    pub(super) fn authorize(&self, ctx: AuthContext<'_>) -> Authorization {
        use AuthAction::*;
        // AuthAction loses the operation text for COMMIT (Unknown).
        let operation = |op| match op {
            TransactionOperation::Begin => "BEGIN",
            TransactionOperation::Release => "RELEASE",
            TransactionOperation::Rollback => "ROLLBACK",
            _ => "COMMIT",
        };
        let (code, a, b) = match ctx.action {
            CreateIndex {
                index_name,
                table_name,
            } => (1, Some(index_name), Some(table_name)),
            CreateTable { table_name } => (2, Some(table_name), None),
            CreateTrigger {
                trigger_name,
                table_name,
            } => (7, Some(trigger_name), Some(table_name)),
            CreateView { view_name } => (8, Some(view_name), None),
            Delete { table_name } => (9, Some(table_name), None),
            DropIndex {
                index_name,
                table_name,
            } => (10, Some(index_name), Some(table_name)),
            DropTable { table_name } => (11, Some(table_name), None),
            DropTrigger {
                trigger_name,
                table_name,
            } => (16, Some(trigger_name), Some(table_name)),
            DropView { view_name } => (17, Some(view_name), None),
            Insert { table_name } => (18, Some(table_name), None),
            Pragma {
                pragma_name,
                pragma_value,
            } => (19, Some(pragma_name), pragma_value),
            Read {
                table_name,
                column_name,
            } => (20, Some(table_name), Some(column_name)),
            Select => (21, None, None),
            Transaction { operation: op } => (22, Some(operation(op)), None),
            Update {
                table_name,
                column_name,
            } => (23, Some(table_name), Some(column_name)),
            AlterTable {
                database_name,
                table_name,
            } => (26, Some(database_name), Some(table_name)),
            Reindex { index_name } => (27, Some(index_name), None),
            Function { function_name } => (31, None, Some(function_name)),
            Savepoint {
                operation: op,
                savepoint_name,
            } => (32, Some(operation(op)), Some(savepoint_name)),
            Recursive => (33, None, None),
            _ => return Authorization::Deny,
        };
        let request = json!([
            "authorize",
            0,
            0,
            [code, a, b, ctx.database_name, ctx.accessor]
        ]);
        match self.invoke(request).ok().and_then(|n| n.as_i64()) {
            Some(0) => Authorization::Allow,
            Some(2) => Authorization::Ignore,
            _ => Authorization::Deny,
        }
    }
}

struct Function {
    id: u32,
    callbacks: Callbacks,
}
impl Function {
    fn call(&self, phase: &str, key: u32, ctx: Option<&Context<'_>>) -> Result<Value> {
        let mut values = Vec::new();
        let mut budget = MAX_RESULT;
        if let Some(ctx) = ctx {
            for i in 0..ctx.len() {
                let value = sql_value(ctx.get_raw(i));
                budget = budget
                    .checked_sub(value.to_string().len() + 1)
                    .ok_or(InvalidQuery)?;
                values.push(value);
            }
        }
        self.callbacks.invoke(json!([phase, self.id, key, values]))
    }
    fn start(&self) -> Result<u32> {
        handle(&self.call("start", 0, None)?)
    }
}

// A numeric slot refers to a JS accumulator for one group. SQLite may
// interleave several aggregates, even several uses of the same function.
struct Group {
    key: u32,
    window: bool,
}
impl Aggregate<Group, SqlValue> for Function {
    fn init(&self, _: &mut Context<'_>) -> Result<Group> {
        Ok(Group {
            key: self.start()?,
            window: false,
        })
    }
    fn step(&self, ctx: &mut Context<'_>, group: &mut Group) -> Result<()> {
        self.call("step", group.key, Some(ctx))?;
        Ok(())
    }
    fn finalize(&self, _: &mut Context<'_>, group: Option<Group>) -> Result<SqlValue> {
        let key = match group {
            Some(group) if group.window => {
                self.call("release", group.key, None)?;
                return Ok(SqlValue::Null);
            }
            Some(group) => group.key,
            None => self.start()?,
        };
        parameter(&self.call("final", key, None)?)
    }
}
impl WindowAggregate<Group, SqlValue> for Function {
    fn value(&self, group: Option<&mut Group>) -> Result<SqlValue> {
        if let Some(group) = group {
            group.window = true;
            parameter(&self.call("value", group.key, None)?)
        } else {
            parameter(&self.call("final", self.start()?, None)?)
        }
    }
    fn inverse(&self, ctx: &mut Context<'_>, group: &mut Group) -> Result<()> {
        self.call("inverse", group.key, Some(ctx))?;
        Ok(())
    }
}
