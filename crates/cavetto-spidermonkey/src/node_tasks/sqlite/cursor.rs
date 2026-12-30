//! Borrow one prepared statement for the lifetime of an application iterator.
//! A pinned frame holds rusqlite's Rows borrow across calls. Returning early
//! drops Rows before its statement. No connection, task or thread is spawned.
use super::{bind_query, encode_row, query_sql, InvalidQuery, Owner, MAX_RESULT, MAX_ROWS};
use serde_json::Value;
use std::{
    cell::Cell,
    future::{poll_fn, Future},
    pin::Pin,
    rc::Rc,
    sync::Mutex,
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};

pub(super) struct Cursor<'db> {
    future: Pin<Box<dyn Future<Output = rusqlite::Result<()>> + 'db>>,
    row: Rc<Cell<Option<Value>>>,
    deadline: &'db Mutex<Instant>,
    remaining: Duration,
}

impl<'db> Cursor<'db> {
    pub(super) fn new(owner: &'db Owner, args: &Value) -> rusqlite::Result<(Self, Vec<String>)> {
        let deadline = owner.deadline.as_ref();
        let end = *deadline.lock().map_err(|_| InvalidQuery)?;
        let mut stmt = owner.db.prepare(query_sql(args)?)?;
        bind_query(&mut stmt, args)?;
        let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
        let columns = names.len();
        let row = Rc::new(Cell::new(None));
        let output = Rc::clone(&row);
        let future = Box::pin(async move {
            let mut rows = stmt.raw_query();
            let mut budget = MAX_RESULT;
            let mut count = 0usize;
            while let Some(current) = rows.next()? {
                if count >= MAX_ROWS {
                    return Err(InvalidQuery);
                }
                let values = encode_row(current, columns, &mut budget)?;
                count += 1;
                output.set(Some(Value::Array(values)));
                let mut yielded = false;
                poll_fn(|_| {
                    if std::mem::replace(&mut yielded, true) {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                })
                .await;
            }
            Ok(())
        });
        let remaining = end
            .checked_duration_since(Instant::now())
            .ok_or(InvalidQuery)?;
        Ok((
            Self {
                future,
                row,
                deadline,
                remaining,
            },
            names,
        ))
    }

    // Poll exactly once per synchronous JS request. The only suspension point
    // above is delivery of a row. SQLite itself never awaits a wakeup.
    pub(super) fn next(&mut self) -> rusqlite::Result<Option<Value>> {
        let start = Instant::now();
        let end = {
            let mut deadline = self.deadline.lock().map_err(|_| InvalidQuery)?;
            *deadline = (*deadline).min(start + self.remaining);
            *deadline
        };
        if start >= end {
            return Err(InvalidQuery);
        }
        let mut cx = Context::from_waker(Waker::noop());
        let outcome = self.future.as_mut().poll(&mut cx);
        let now = Instant::now();
        self.remaining = self.remaining.saturating_sub(now.duration_since(start));
        match outcome {
            Poll::Ready(Err(error)) => Err(error),
            _ if now >= end => Err(InvalidQuery),
            Poll::Ready(Ok(())) => Ok(None),
            Poll::Pending => self.row.take().map(Some).ok_or(InvalidQuery),
        }
    }
}
