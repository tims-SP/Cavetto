use crate::state::{ObservationFreshness, ObservationProvenance};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostLifecyclePhase {
    Active,
    Inactive,
    Background,
    Suspended,
    Terminating,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowDisplaySnapshot {
    pub coordinate_space: String,
    pub scale_factor: f64,
    pub safe_area_insets_px: [f64; 4],
    pub refresh_rate_hz: Option<f64>,
    pub hdr_capable: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LifecyclePowerSnapshot {
    pub phase: HostLifecyclePhase,
    pub low_power_mode: Option<bool>,
    pub thermal_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocaleConfigSnapshot {
    pub locale_tag: String,
    pub color_scheme: String,
    pub reduced_motion: Option<bool>,
    pub time_zone: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DomainSnapshot {
    pub domain_id: String,
    pub domain_revision: u64,
    pub host_revision: u64,
    pub provenance: ObservationProvenance,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentEvent {
    pub seq: u64,
    pub domain_id: String,
    pub domain_revision: u64,
    pub host_revision: u64,
    pub kind: String,
    pub provenance: ObservationProvenance,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventReadBatch {
    pub events: Vec<EnvironmentEvent>,
    pub next_cursor: u64,
    pub lagged_events: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DomainSample {
    pub seq: u64,
    pub domain_id: String,
    pub provenance: ObservationProvenance,
    pub payload: Value,
}

pub struct BoundedEventStream {
    capacity: usize,
    next_seq: u64,
    dropped_oldest: u64,
    queue: VecDeque<EnvironmentEvent>,
}

impl BoundedEventStream {
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "BoundedEventStream capacity must be > 0");
        Self {
            capacity,
            next_seq: 1,
            dropped_oldest: 0,
            queue: VecDeque::with_capacity(capacity),
        }
    }

    pub fn push(
        &mut self,
        domain_id: impl Into<String>,
        domain_revision: u64,
        host_revision: u64,
        kind: impl Into<String>,
        provenance: ObservationProvenance,
        payload: Value,
    ) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        if self.queue.len() == self.capacity {
            self.queue.pop_front();
            self.dropped_oldest += 1;
        }
        self.queue.push_back(EnvironmentEvent {
            seq,
            domain_id: domain_id.into(),
            domain_revision,
            host_revision,
            kind: kind.into(),
            provenance,
            payload,
        });
        seq
    }

    /// Reads ordered events after `after_seq`, exposing explicit lag when bounded capacity dropped older items.
    pub fn read_since(&self, after_seq: u64, max_items: usize) -> EventReadBatch {
        let earliest_available = self.queue.front().map(|e| e.seq).unwrap_or(self.next_seq);
        let expected_next = after_seq + 1;
        let lagged = if earliest_available > expected_next {
            earliest_available - expected_next
        } else {
            0
        };
        let mut out = Vec::new();
        for ev in &self.queue {
            if ev.seq > after_seq {
                out.push(ev.clone());
                if out.len() >= max_items {
                    break;
                }
            }
        }
        let next_cursor = out.last().map(|e| e.seq).unwrap_or(after_seq.max(earliest_available.saturating_sub(1)));
        EventReadBatch {
            events: out,
            next_cursor,
            lagged_events: lagged,
        }
    }

    pub fn dropped_total(&self) -> u64 {
        self.dropped_oldest
    }
}

struct EnvInner {
    host_revision: u64,
    snapshots: BTreeMap<String, DomainSnapshot>,
    events: BoundedEventStream,
    samples: BTreeMap<String, VecDeque<DomainSample>>,
    sample_capacity: usize,
    sample_seq: u64,
}

/// Read-only Environment Service publishing atomic domain snapshots, ordered events, and bounded sample streams.
pub struct EnvironmentService {
    inner: RwLock<EnvInner>,
}

impl Default for EnvironmentService {
    fn default() -> Self {
        Self::new(256, 64)
    }
}

impl EnvironmentService {
    pub fn new(event_capacity: usize, sample_capacity: usize) -> Self {
        assert!(sample_capacity > 0, "sample_capacity must be > 0");
        Self {
            inner: RwLock::new(EnvInner {
                host_revision: 0,
                snapshots: BTreeMap::new(),
                events: BoundedEventStream::new(event_capacity),
                samples: BTreeMap::new(),
                sample_capacity,
                sample_seq: 0,
            }),
        }
    }

    pub fn host_revision(&self) -> u64 {
        self.inner.read().host_revision
    }

    /// Atomically commits a new snapshot for `domain_id` and records an ordered environment event.
    pub fn commit_snapshot(
        &self,
        domain_id: impl Into<String>,
        mut provenance: ObservationProvenance,
        payload: Value,
    ) -> DomainSnapshot {
        let domain_id = domain_id.into();
        let mut g = self.inner.write();
        g.host_revision += 1;
        let host_rev = g.host_revision;
        let domain_rev = g
            .snapshots
            .get(&domain_id)
            .map(|s| s.domain_revision + 1)
            .unwrap_or(1);
        provenance.revision = domain_rev;

        let snap = DomainSnapshot {
            domain_id: domain_id.clone(),
            domain_revision: domain_rev,
            host_revision: host_rev,
            provenance: provenance.clone(),
            payload: payload.clone(),
        };
        g.snapshots.insert(domain_id.clone(), snap.clone());
        g.events
            .push(domain_id, domain_rev, host_rev, "snapshot_committed", provenance, payload);
        snap
    }

    /// Explicitly marks an existing domain snapshot as Stale without fabricating new values.
    pub fn mark_stale(&self, domain_id: &str, reason: Option<String>) -> Option<DomainSnapshot> {
        let mut g = self.inner.write();
        let host_rev_next = g.host_revision + 1;
        let existing = g.snapshots.get(domain_id)?.clone();
        g.host_revision = host_rev_next;
        let domain_rev = existing.domain_revision + 1;
        let mut prov = existing.provenance;
        prov.freshness = ObservationFreshness::Stale;
        prov.revision = domain_rev;
        if let Some(r) = reason {
            prov.detail = Some(r);
        }
        let updated = DomainSnapshot {
            domain_id: existing.domain_id.clone(),
            domain_revision: domain_rev,
            host_revision: host_rev_next,
            provenance: prov.clone(),
            payload: existing.payload.clone(),
        };
        g.snapshots.insert(existing.domain_id.clone(), updated.clone());
        g.events.push(
            existing.domain_id,
            domain_rev,
            host_rev_next,
            "snapshot_marked_stale",
            prov,
            Value::Null,
        );
        Some(updated)
    }

    pub fn snapshot(&self, domain_id: &str) -> Option<DomainSnapshot> {
        self.inner.read().snapshots.get(domain_id).cloned()
    }

    pub fn snapshot_as<T: serde::de::DeserializeOwned>(&self, domain_id: &str) -> Option<T> {
        self.snapshot(domain_id)
            .and_then(|snap| serde_json::from_value(snap.payload).ok())
    }

    /// Race-free snapshot + event cursor baseline for subscribers.
    pub fn subscribe_from_snapshot(&self, domain_id: &str) -> (Option<DomainSnapshot>, u64) {
        let g = self.inner.read();
        let snap = g.snapshots.get(domain_id).cloned();
        let cursor = g.events.next_seq.saturating_sub(1);
        (snap, cursor)
    }

    pub fn read_events_since(&self, after_seq: u64, max_items: usize) -> EventReadBatch {
        self.inner.read().events.read_since(after_seq, max_items)
    }

    pub fn push_sample(
        &self,
        domain_id: impl Into<String>,
        provenance: ObservationProvenance,
        payload: Value,
    ) -> DomainSample {
        let domain_id = domain_id.into();
        let mut g = self.inner.write();
        g.sample_seq += 1;
        let sample = DomainSample {
            seq: g.sample_seq,
            domain_id: domain_id.clone(),
            provenance,
            payload,
        };
        let cap = g.sample_capacity;
        let ring = g
            .samples
            .entry(domain_id)
            .or_insert_with(|| VecDeque::with_capacity(cap));
        if ring.len() == cap {
            ring.pop_front();
        }
        ring.push_back(sample.clone());
        sample
    }

    pub fn latest_sample(&self, domain_id: &str) -> Option<DomainSample> {
        self.inner
            .read()
            .samples
            .get(domain_id)
            .and_then(|q| q.back().cloned())
    }
}
