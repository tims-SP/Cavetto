//! Cursor-based read-only motion observation over existing snapshot/trace providers.
use cavetto_motion::inspector::{MotionTraceEvent, TraceOverflowStats};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

type Error = (&'static str, String, bool);

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Cursor {
    generation_id: String,
    // A decimal string avoids rounding the u64 watermark in JavaScript clients.
    sequence: String,
    track_id: Option<String>,
    state_digest: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    track_id: Option<String>,
    after: Option<Cursor>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct Trace {
    events: Vec<MotionTraceEvent>,
    stats: TraceOverflowStats,
}

pub(super) fn read(
    params: &Value,
    generation: &str,
    observe: impl FnOnce(usize) -> Result<(Value, Value), String>,
) -> Result<Value, Error> {
    let invalid = |message: String| ("INVALID_ARGUMENT", message, false);
    let unavailable = |message: String| ("MOTION_ERROR", message, false);
    let request: Request =
        serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))?;
    if request.track_id.as_ref().is_some_and(|id| id.is_empty()) {
        return Err(invalid("motion watch requires a nonempty track ID".into()));
    }
    let limit = request.limit.unwrap_or(200);
    if !(1..=4096).contains(&limit) {
        return Err(invalid(
            "motion watch limit must be between 1 and 4096".into(),
        ));
    }
    let after = if let Some(cursor) = &request.after {
        if cursor.generation_id != generation || cursor.track_id != request.track_id {
            return Err((
                "STALE_MOTION_CURSOR",
                "motion cursor belongs to another generation or track".into(),
                false,
            ));
        }
        if cursor.state_digest.len() != 64
            || !cursor.state_digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid("invalid motion cursor state digest".into()));
        }
        if cursor.sequence.is_empty() || !cursor.sequence.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid(
                "motion cursor sequence must be a decimal u64 string".into(),
            ));
        }
        Some(
            cursor
                .sequence
                .parse::<u64>()
                .map_err(|e| invalid(e.to_string()))?,
        )
    } else {
        None
    };
    let (trace, snapshot) = observe(limit).map_err(unavailable)?;
    let trace: Trace = serde_json::from_value(trace)
        .map_err(|_| unavailable("invalid motion trace response".into()))?;
    let tracks = super::motion_compare::tracks(&snapshot).map_err(unavailable)?;
    let selected: Vec<_> = tracks
        .into_iter()
        .filter(|(id, _)| {
            request
                .track_id
                .as_deref()
                .is_none_or(|target| *id == target)
        })
        .map(|(_, track)| track)
        .collect();
    let state_digest = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&selected).map_err(|e| unavailable(e.to_string()))?)
    );
    if after.is_some_and(|sequence| sequence > trace.stats.total_emitted) {
        return Err((
            "STALE_MOTION_CURSOR",
            "motion trace sequence was reset".into(),
            false,
        ));
    }
    let mut previous = 0;
    for event in &trace.events {
        if event.seq <= previous || event.seq > trace.stats.total_emitted {
            return Err(unavailable("motion trace sequence is invalid".into()));
        }
        previous = event.seq;
    }
    let first = trace
        .events
        .first()
        .map(|event| event.seq)
        .unwrap_or_else(|| trace.stats.total_emitted.saturating_add(1));
    let missed = after
        .map(|sequence| first.saturating_sub(sequence.saturating_add(1)))
        .unwrap_or(0);
    let events: Vec<_> = trace
        .events
        .iter()
        .filter(|event| after.is_none_or(|sequence| event.seq > sequence))
        .filter(|event| {
            request
                .track_id
                .as_deref()
                .is_none_or(|id| event.track_id.as_deref() == Some(id))
        })
        .collect();
    let state_changed = request
        .after
        .as_ref()
        .is_some_and(|cursor| cursor.state_digest != state_digest);
    Ok(json!({
        "initial": request.after.is_none(), "changed": state_changed || !events.is_empty() || missed > 0,
        "tracks": selected, "events": events, "missedEvents": missed, "stats": trace.stats,
        "cursor": Cursor { generation_id: generation.into(), sequence: trace.stats.total_emitted.to_string(),
            track_id: request.track_id, state_digest },
    }))
}
