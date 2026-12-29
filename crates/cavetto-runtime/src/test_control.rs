//! D4: Scoped Fixture Lifecycle, Dependency Providers (Mock/Stub/Fake/Spy),
//! Fault Profiles, Typed Hooks, Route Provider (`test_entry` vs `user_navigation`),
//! and critical write-before-apply audit guarantees.

use chrono::Utc;
use cavetto_evidence_store::{
    EvidenceRecordEnvelope, EvidenceStoreBackend, ExecutionContext, InterventionKind,
    InterventionRef, OccurredAt, OriginActor, OriginChannel, OriginInfo, PersistenceClass,
    ProducerInfo, ProducerKind, RecordKind, CaptureInfo, CaptureLevel,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Real,
    Mock,
    Stub,
    Fake,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaultRule {
    pub profile_id: String,
    pub delay_ms: u64,
    pub remaining_failures: u32,
    pub error_code: String,
    pub error_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyOverride {
    pub port_id: String,
    #[serde(default)]
    pub provider_id: String,
    pub provider_kind: ProviderKind,
    pub override_id: String,
    #[serde(default)]
    pub spied: bool,
    #[serde(default = "default_override_scope")]
    pub scope: String, // "session" | "scenario"
    pub stub_response: Option<Value>,
    pub fault: Option<FaultRule>,
    #[serde(default)]
    pub call_count: u64,
    #[serde(default)]
    pub handler_js: Option<String>,
    #[serde(default)]
    pub fake_state: Value,
    #[serde(default)]
    pub scripted_responses: Vec<Value>,
}

fn default_override_scope() -> String {
    "session".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyCallRecord {
    pub call_index: u64,
    pub dependency_port_id: String,
    pub provider_id: String,
    pub provider_kind: ProviderKind,
    pub outcome: String,
    pub args_summary: Value,
    pub result_summary: Value,
    pub fault_trigger_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixtureEntry {
    pub fixture_id: String,
    pub scope: String,
    pub data: Value,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookFamily {
    Lifecycle,
    Observability,
    Intervention,
}

pub(crate) fn hook_wrapper_source(
    hook_id: &str,
    target_fn: &str,
    condition: &str,
    on_hit: &str,
) -> String {
    format!(
        r#"(function() {{
            var id = {id}, target = {target};
            var db = globalThis.__cavettoDevHooks || (globalThis.__cavettoDevHooks = Object.create(null));
            var current = globalThis[target];
            if (typeof current !== 'function') return JSON.stringify({{ ok: false, error: 'TARGET_FN_NOT_FOUND' }});
            var previous = Object.hasOwn(db, id) ? db[id] : null;
            var orig = previous && previous.wrapper === current ? previous.orig : current;
            var entry = {{ orig: orig, hits: 0, targetFn: target }};
            entry.wrapper = function() {{
                var args = Array.prototype.slice.call(arguments);
                var matched = false;
                if (globalThis.__cavettoDevHooks === db && db[id] === entry) {{
                    try {{ matched = Boolean({condition}); }} catch (_) {{ matched = false; }}
                }}
                if (matched && globalThis.__cavettoDevHooks === db && db[id] === entry) {{
                    entry.hits++;
                    {on_hit}
                }}
                return orig.apply(this, args);
            }};
            if (previous && previous.targetFn !== target && globalThis[previous.targetFn] === previous.wrapper) {{
                globalThis[previous.targetFn] = previous.orig;
            }}
            Object.defineProperty(db, id, {{ value: entry, configurable: true, writable: true, enumerable: true }});
            globalThis[target] = entry.wrapper;
            return JSON.stringify({{ ok: true, wrapped: true }});
        }})()"#,
        id = json!(hook_id),
        target = json!(target_fn),
    )
}

pub(crate) fn hook_restore_source(hook_id: &str) -> String {
    format!(
        r#"(function() {{
            var db = globalThis.__cavettoDevHooks, id = {id};
            if (!db || !Object.hasOwn(db, id)) return JSON.stringify({{ restored: false, hits: 0 }});
            var entry = db[id];
            delete db[id];
            var restored = typeof entry.orig === 'function'
                && (!entry.wrapper || globalThis[entry.targetFn] === entry.wrapper);
            if (restored) globalThis[entry.targetFn] = entry.orig;
            return JSON.stringify({{ restored: restored, hits: entry.hits || 0 }});
        }})()"#,
        id = json!(hook_id),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookEntry {
    pub hook_id: String,
    pub family: HookFamily,
    pub enabled: bool,
    pub invocations: u64,
    pub params: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteEntryMode {
    UserNavigation,
    DeepLink,
    TestEntry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteState {
    pub current_route_id: String,
    pub params: Value,
    pub entry_mode: RouteEntryMode,
    pub history: Vec<String>,
}

struct TestControlInner {
    dependency_identities: BTreeMap<String, String>,
    fixtures: BTreeMap<String, FixtureEntry>,
    overrides: BTreeMap<String, DependencyOverride>,
    hooks: BTreeMap<String, HookEntry>,
    call_history: Vec<DependencyCallRecord>,
    route: RouteState,
    virtual_clock_active: bool,
    seq: u64,
}

pub struct TestControlEngine {
    fixture_lifecycle: Mutex<()>,
    fixture_identities: Mutex<BTreeMap<String, String>>,
    inner: Mutex<TestControlInner>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

impl TestControlEngine {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            fixture_lifecycle: Mutex::new(()),
            fixture_identities: Mutex::new(BTreeMap::new()),
            inner: Mutex::new(TestControlInner {
                dependency_identities: BTreeMap::new(),
                fixtures: BTreeMap::new(),
                overrides: BTreeMap::new(),
                hooks: BTreeMap::new(),
                call_history: Vec::new(),
                route: RouteState {
                    current_route_id: "/".to_string(),
                    params: json!({}),
                    entry_mode: RouteEntryMode::UserNavigation,
                    history: vec!["/".to_string()],
                },
                virtual_clock_active: false,
                seq: 0,
            }),
            evidence,
        }
    }

    #[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
    fn emit_intervention_event(
        &self,
        ctx: &ExecutionContext,
        event_name: &str,
        kind: InterventionKind,
        intervention_id: &str,
        profile_id: Option<&str>,
        scope: &str,
        config: &Value,
        result: &str,
        seq: u64,
    ) -> Result<(), String> {
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_string(config).unwrap_or_default().as_bytes());
        let hash = format!("{:x}", hasher.finalize());

        let env = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-tc-{}", Uuid::new_v4()),
            record_kind: RecordKind::Event,
            event_name: event_name.to_string(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: Some(Utc::now().to_rfc3339()),
            producer: ProducerInfo {
                producer_id: "runtime.test_control".into(),
                instance_id: ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::TestControl,
                scope: Some(scope.to_string()),
                sequence: seq,
            },
            origin: OriginInfo {
                actor: OriginActor::Agent,
                channel: OriginChannel::Cli,
            },
            context: ctx.to_record_context(),
            intervention: Some(InterventionRef {
                kind,
                id: intervention_id.to_string(),
            }),
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Critical,
            payload: json!({
                "intervention_kind": serde_json::to_value(kind).unwrap(),
                "intervention_id": intervention_id,
                "profile_id": profile_id,
                "scope": scope,
                "config_hash": hash,
                "result": result
            }),
        };
        // Critical write-before-apply: reject intervention if critical persistence fails!
        self.evidence.submit(env)?;
        Ok(())
    }

    pub(crate) fn lock_fixture_lifecycle(&self) -> parking_lot::MutexGuard<'_, ()> { self.fixture_lifecycle.lock() }
    pub(crate) fn fixture_identity(&self, id: &str) -> Option<String> { self.fixture_identities.lock().get(id).cloned() }
    pub(crate) fn bind_fixture_identity(&self, id: &str, intervention: &str) { self.fixture_identities.lock().insert(id.into(), intervention.into()); }

    pub fn load_fixture(
        &self,
        ctx: &ExecutionContext,
        fixture_id: &str,
        scope: &str,
        data: Value,
    ) -> Result<(), String> {
        let seq = {
            let mut g = self.inner.lock();
            g.seq += 1;
            g.seq
        };
        // Write activation_requested BEFORE mutating active fixture state
        self.emit_intervention_event(
            ctx,
            "test_control.intervention.activation_requested",
            InterventionKind::Fixture,
            fixture_id,
            None,
            scope,
            &data,
            "requested",
            seq,
        )?;
        let previous = self.inner.lock().fixtures.insert(
            fixture_id.to_string(),
            FixtureEntry {
                fixture_id: fixture_id.to_string(),
                scope: scope.to_string(),
                data: data.clone(),
                active: true,
            },
        );
        if let Err(error) = self.emit_intervention_event(
            ctx,
            "test_control.intervention.activated",
            InterventionKind::Fixture,
            fixture_id,
            None,
            scope,
            &data,
            "activated",
            seq + 1,
        ) {
            let mut state = self.inner.lock();
            if let Some(previous) = previous { state.fixtures.insert(fixture_id.into(), previous); }
            else { state.fixtures.remove(fixture_id); }
            return Err(error);
        }
        Ok(())
    }

    pub fn install_override(
        &self,
        ctx: &ExecutionContext,
        override_spec: DependencyOverride,
    ) -> Result<(), String> {
        self.install_override_bound(ctx, override_spec, None)
    }
    pub(crate) fn controlled_override(&self, port: &str) -> Option<(DependencyOverride, String)> {
        let state = self.inner.lock();
        Some((state.overrides.get(port)?.clone(), state.dependency_identities.get(port)?.clone()))
    }
    pub(crate) fn install_override_bound(&self, ctx: &ExecutionContext, override_spec: DependencyOverride, identity: Option<&str>) -> Result<(), String> {
        let seq = {
            let mut g = self.inner.lock();
            g.seq += 1;
            g.seq
        };
        let cfg = serde_json::to_value(&override_spec).unwrap();
        let kind = if override_spec.fault.is_some() {
            InterventionKind::FaultProfile
        } else {
            InterventionKind::DependencyOverride
        };
        self.emit_intervention_event(
            ctx,
            "test_control.intervention.activation_requested",
            kind,
            &override_spec.override_id,
            override_spec.fault.as_ref().map(|f| f.profile_id.as_str()),
            &override_spec.scope,
            &cfg,
            "requested",
            seq,
        )?;
        {
            let mut state = self.inner.lock();
            state.dependency_identities.remove(&override_spec.port_id);
            if let Some(identity) = identity { state.dependency_identities.insert(override_spec.port_id.clone(), identity.into()); }
            state.overrides.insert(override_spec.port_id.clone(), override_spec.clone());
        }
        self.emit_intervention_event(
            ctx,
            "test_control.intervention.activated",
            kind,
            &override_spec.override_id,
            override_spec.fault.as_ref().map(|f| f.profile_id.as_str()),
            &override_spec.scope,
            &cfg,
            "activated",
            seq + 1,
        )?;
        Ok(())
    }

    pub fn reset_scope(&self, scope: &str) {
        let mut g = self.inner.lock();
        g.fixtures.retain(|_, f| f.scope != scope);
        self.fixture_identities.lock().retain(|id, _| g.fixtures.contains_key(id));
        g.overrides.retain(|_, o| o.scope != scope);
        let remaining: std::collections::BTreeSet<_> = g.overrides.keys().cloned().collect();
        g.dependency_identities.retain(|id, _| remaining.contains(id));
    }

    pub fn remove_fixture(&self, ctx: &ExecutionContext, fixture_id: &str) -> Result<bool, String> {
        let (removed, seq) = {
            let mut g = self.inner.lock();
            g.seq += 1;
            (g.fixtures.remove(fixture_id), g.seq)
        };
        if let Some(f) = removed {
            self.fixture_identities.lock().remove(fixture_id);
            self.emit_intervention_event(
                ctx,
                "test_control.intervention.deactivated",
                InterventionKind::Fixture,
                fixture_id,
                None,
                &f.scope,
                &json!({ "fixture_id": fixture_id }),
                "deactivated",
                seq,
            )?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn remove_override(&self, ctx: &ExecutionContext, port_or_id: &str) -> Result<bool, String> {
        let (removed, seq) = {
            let mut g = self.inner.lock();
            g.seq += 1;
            let direct = g.overrides.remove(port_or_id);
            let matched = direct.or_else(|| {
                let key = g
                    .overrides
                    .iter()
                    .find(|(_, v)| v.override_id == port_or_id)
                    .map(|(k, _)| k.clone());
                key.and_then(|k| g.overrides.remove(&k))
            });
            (matched, g.seq)
        };
        if let Some(ov) = removed {
            self.emit_intervention_event(
                ctx,
                "test_control.intervention.deactivated",
                InterventionKind::DependencyOverride,
                &ov.override_id,
                ov.fault.as_ref().map(|f| f.profile_id.as_str()),
                &ov.scope,
                &json!({ "port_id": ov.port_id, "override_id": ov.override_id }),
                "deactivated",
                seq,
            )?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn register_hook(
        &self,
        ctx: &ExecutionContext,
        hook_id: &str,
        family: HookFamily,
        enabled: bool,
        params: Value,
    ) -> Result<(), String> {
        let seq = {
            let mut g = self.inner.lock();
            g.seq += 1;
            g.seq
        };
        self.inner.lock().hooks.insert(
            hook_id.to_string(),
            HookEntry {
                hook_id: hook_id.to_string(),
                family,
                enabled,
                invocations: 0,
                params: params.clone(),
            },
        );
        self.emit_intervention_event(
            ctx,
            "test_control.hook.registered",
            InterventionKind::Hook,
            hook_id,
            None,
            "session",
            &params,
            "registered",
            seq,
        )
    }

    pub fn invoke_hook(&self, ctx: &ExecutionContext, hook_id: &str, payload: &Value) -> Option<Value> {
        let mut g = self.inner.lock();
        let hook = g.hooks.get_mut(hook_id)?;
        if !hook.enabled {
            return None;
        }
        hook.invocations += 1;
        let inv = hook.invocations;
        let fam = hook.family;
        drop(g);

        let _ = self.emit_intervention_event(
            ctx,
            "test_control.hook.enabled",
            InterventionKind::Hook,
            hook_id,
            None,
            "invocation",
            &json!({"invocations": inv, "family": fam, "payload": payload}),
            "invoked",
            inv,
        );
        Some(json!({"hook_id": hook_id, "invocations": inv}))
    }

    pub fn remove_hook(&self, ctx: &ExecutionContext, hook_id: &str) -> Result<bool, String> {
        let (removed, seq) = {
            let mut g = self.inner.lock();
            g.seq += 1;
            let seq = g.seq;
            (g.hooks.remove(hook_id).is_some(), seq)
        };
        if removed {
            self.emit_intervention_event(
                ctx,
                "test_control.hook.unregistered",
                InterventionKind::Hook,
                hook_id,
                None,
                "session",
                &json!({"hook_id": hook_id}),
                "removed",
                seq,
            )?;
        }
        Ok(removed)
    }

    pub(crate) fn hook_has_host_target(&self, hook_id: &str) -> bool {
        self.inner.lock().hooks.get(hook_id).is_some_and(|entry| {
            entry.params.get("targetFn").and_then(Value::as_str).is_some()
        })
    }

    pub fn list_hooks(&self) -> Vec<HookEntry> {
        self.inner.lock().hooks.values().cloned().collect()
    }

    pub fn clear_hooks(&self, ctx: &ExecutionContext) -> Vec<String> {
        let (ids, seq) = {
            let mut g = self.inner.lock();
            g.seq += 1;
            let ids: Vec<String> = g.hooks.keys().cloned().collect();
            g.hooks.clear();
            (ids, g.seq)
        };
        for (i, id) in ids.iter().enumerate() {
            let _ = self.emit_intervention_event(
                ctx,
                "test_control.hook.unregistered",
                InterventionKind::Hook,
                id,
                None,
                "generation_reload",
                &json!({"reason": "app_reload"}),
                "cleared_on_reload",
                seq + i as u64,
            );
        }
        ids
    }

    /// Executes a registered dependency port (emitting exactly ONE `dependency_call` Span,
    /// firing `test_control.fault.triggered` only when a fault rule actually matches!).
    pub fn execute_dependency_port<F>(
        &self,
        ctx: &ExecutionContext,
        port_id: &str,
        args_summary: Value,
        real_fn: F,
    ) -> Result<Value, String>
    where
        F: FnOnce(&Value) -> Result<Value, String>,
    {
        self.execute_dependency_port_admitted(ctx, port_id, args_summary, None, real_fn)
    }

    pub(crate) fn execute_controlled_dependency_port<F>(&self, ctx: &ExecutionContext, port_id: &str, args_summary: Value, identity: &str, expires: Option<&str>, real_fn: F) -> Result<Value, String>
    where F: FnOnce(&Value) -> Result<Value, String> {
        self.execute_dependency_port_admitted(ctx, port_id, args_summary, Some((identity, expires)), real_fn)
    }

    fn execute_dependency_port_admitted<F>(&self, ctx: &ExecutionContext, port_id: &str, args_summary: Value, admission: Option<(&str, Option<&str>)>, real_fn: F) -> Result<Value, String>
    where F: FnOnce(&Value) -> Result<Value, String> {
        let span_id = format!("sp-dep-{}", Uuid::new_v4());
        let (call_idx, override_opt, seq, triggered_fault) = {
            let mut g = self.inner.lock();
            if let Some((identity, expires)) = admission {
                if g.dependency_identities.get(port_id).map(String::as_str) != Some(identity) || !g.overrides.contains_key(port_id) {
                    return Err("STALE_DEPENDENCY_INTERVENTION".into());
                }
                if expires.is_some_and(|expires| chrono::DateTime::parse_from_rfc3339(expires).map_or(true, |expires| expires <= Utc::now())) {
                    return Err("EXPIRED_DEPENDENCY_INTERVENTION".into());
                }
            }
            g.seq += 1;
            let seq = g.seq;
            if let Some(ov) = g.overrides.get_mut(port_id) {
                ov.call_count += 1;
                let snapshot = ov.clone();
                let fault = ov.fault.as_mut().and_then(|fault| {
                    if fault.remaining_failures == 0 { return None; }
                    fault.remaining_failures -= 1;
                    Some((fault.profile_id.clone(), fault.error_code.clone(), fault.error_message.clone()))
                });
                (ov.call_count, Some(snapshot), seq, fault)
            } else {
                let c = g
                    .call_history
                    .iter()
                    .filter(|r| r.dependency_port_id == port_id)
                    .count() as u64
                    + 1;
                (c, None, seq, None)
            }
        };

        let (provider_id, provider_kind, override_id, spy_ids, mut fault_trigger_id, outcome_res) =
            if let Some(ref ov) = override_opt {
                let spy_ids = if ov.spied {
                    vec![format!("spy-{}", ov.port_id)]
                } else {
                    vec![]
                };
                // Identity admission, snapshot, count and fault consumption all
                // happened together. Host/provider execution stays outside the lock.
                if let Some((prof_id, code, msg)) = triggered_fault {
                    (
                        ov.provider_id.clone(),
                        ov.provider_kind,
                        Some(ov.override_id.clone()),
                        spy_ids,
                        Some(prof_id.clone()),
                        Err(format!("{code}: {msg}")),
                    )
                } else if !ov.scripted_responses.is_empty() {
                    let idx = (call_idx.saturating_sub(1) as usize).min(ov.scripted_responses.len() - 1);
                    (
                        ov.provider_id.clone(),
                        ov.provider_kind,
                        Some(ov.override_id.clone()),
                        spy_ids,
                        None,
                        Ok(ov.scripted_responses[idx].clone()),
                    )
                } else if let Some(ref stub) = ov.stub_response {
                    (
                        ov.provider_id.clone(),
                        ov.provider_kind,
                        Some(ov.override_id.clone()),
                        spy_ids,
                        None,
                        Ok(stub.clone()),
                    )
                } else if !ov.fake_state.is_null() {
                    (
                        ov.provider_id.clone(),
                        ov.provider_kind,
                        Some(ov.override_id.clone()),
                        spy_ids,
                        None,
                        Ok(ov.fake_state.clone()),
                    )
                } else {
                    (
                        ov.provider_id.clone(),
                        ov.provider_kind,
                        Some(ov.override_id.clone()),
                        spy_ids,
                        None,
                        real_fn(&args_summary),
                    )
                }
            } else {
                (
                    "real-provider".to_string(),
                    ProviderKind::Real,
                    None,
                    vec![],
                    None,
                    real_fn(&args_summary),
                )
            };

        let dep_ctx = ctx.with_span(&span_id);
        // Emit single dependency_call Span start
        let start_env = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-ds-{}", Uuid::new_v4()),
            record_kind: RecordKind::Span,
            event_name: "span.started".into(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.test_control".into(),
                instance_id: ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::TestControl,
                scope: Some(port_id.to_string()),
                sequence: seq,
            },
            origin: OriginInfo {
                actor: OriginActor::Application,
                channel: OriginChannel::RuntimeInternal,
            },
            context: dep_ctx.to_record_context(),
            intervention: override_id.as_ref().map(|oid| InterventionRef {
                kind: if fault_trigger_id.is_some() {
                    InterventionKind::FaultProfile
                } else {
                    InterventionKind::DependencyOverride
                },
                id: oid.clone(),
            }),
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Selected,
            },
            persistence_class: PersistenceClass::Critical,
            payload: json!({
                "span_kind": "dependency_call",
                "name": port_id,
                "parent_span_id": ctx.current_span_id,
                "attributes": {
                    "dependency_port_id": port_id,
                    "provider_id": provider_id,
                    "provider_kind": provider_kind,
                    "override_id": override_id,
                    "spy_ids": spy_ids,
                    "call_index": call_idx,
                    "fault_trigger_id": fault_trigger_id
                },
                "links": []
            }),
        };
        self.evidence.submit(start_env)?;

        if let Some(ref fid) = fault_trigger_id {
            let fault_ev = EvidenceRecordEnvelope {
                envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
                record_id: format!("rec-flt-{}", Uuid::new_v4()),
                record_kind: RecordKind::Event,
                event_name: "test_control.fault.triggered".into(),
                payload_version: 1,
                occurred_at: OccurredAt::runtime_now(),
                observed_at_utc: None,
                producer: ProducerInfo {
                    producer_id: "runtime.test_control".into(),
                    instance_id: ctx.runtime_process_instance_id.clone(),
                    kind: ProducerKind::TestControl,
                    scope: Some(port_id.into()),
                    sequence: seq + 1,
                },
                origin: OriginInfo {
                    actor: OriginActor::TestRunner,
                    channel: OriginChannel::RuntimeInternal,
                },
                context: dep_ctx.to_record_context(),
                intervention: Some(InterventionRef {
                    kind: InterventionKind::FaultProfile,
                    id: fid.clone(),
                }),
                capture: CaptureInfo {
                    policy_id: "default".into(),
                    level: CaptureLevel::Lifecycle,
                },
                persistence_class: PersistenceClass::Critical,
                payload: json!({
                    "profile_id": fid,
                    "dependency_call_span_id": span_id,
                    "port_id": port_id,
                    "effect": "error"
                }),
            };
            self.evidence.submit(fault_ev)?;
        }

        let (status, summary) = match &outcome_res {
            Ok(v) => ("ok", json!({"outcome": "returned", "value_type": v_type(v)})),
            Err(e) => ("error", json!({"outcome": "threw", "error": e})),
        };
        let end_env = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-de-{}", Uuid::new_v4()),
            record_kind: RecordKind::Span,
            event_name: "span.ended".into(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.test_control".into(),
                instance_id: ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::TestControl,
                scope: Some(port_id.into()),
                sequence: seq + 2,
            },
            origin: OriginInfo {
                actor: OriginActor::Application,
                channel: OriginChannel::RuntimeInternal,
            },
            context: dep_ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Selected,
            },
            persistence_class: PersistenceClass::Critical,
            payload: json!({
                "status": status,
                "result_summary": summary
            }),
        };
        self.evidence.submit(end_env)?;

        self.inner.lock().call_history.push(DependencyCallRecord {
            call_index: call_idx,
            dependency_port_id: port_id.to_string(),
            provider_id,
            provider_kind,
            outcome: status.to_string(),
            args_summary,
            result_summary: summary,
            fault_trigger_id: fault_trigger_id.take(),
        });

        outcome_res
    }

    /// Use the application's selectable tabs as routes. No arbitrary button
    /// fallback: a click receipt alone cannot confirm navigation.
    pub fn navigate(
        &self,
        host: &dyn crate::protocol::HostDriver,
        ctx: &ExecutionContext,
        route_id: &str,
        params: Value,
        mode: RouteEntryMode,
    ) -> Result<RouteState, String> {
        if mode == RouteEntryMode::DeepLink || route_id.trim().is_empty() {
            return Err("UNSUPPORTED_CAPABILITY: expected a tab route, not a deep link or empty id".into());
        }
        let target_matches = || {
            let target = host.target_descriptor();
            target.session_id == ctx.session_id
                && target.process_instance_id == ctx.runtime_process_instance_id
                && target.generation_id == ctx.generation_id
        };
        if !target_matches() {
            return Err("Navigation host does not match the application session and generation".into());
        }
        let selected = |scene: &cavetto_scene_mutation::Scene| {
            let node = scene.node(scene.find_by_public_id(route_id)?)?;
            if node.attrs.get("role")?.as_str()? != "tab" || node.attrs.get("disabled") == Some(&Value::Bool(true)) {
                return None;
            }
            node.attrs.get("selected")?.as_bool()
        };
        let before = host.snapshot_scene();
        if selected(&before) != Some(false) {
            return Err("UNSUPPORTED_CAPABILITY: route must be an enabled, inactive application tab".into());
        }
        let request = crate::protocol::HostInputRequest {
            target_id: Some(route_id.to_owned()),
            action: "click".into(),
            point: None, anchor: Default::default(), offset: None, value: None,
            click_count: None, modifiers: None, scroll_delta: None, allow_ambiguous: false,
        };
        let audit = |phase: &str| -> Result<(), String> {
            if mode != RouteEntryMode::TestEntry {
                return Ok(());
            }
            let seq = {
                let mut state = self.inner.lock();
                state.seq += 1;
                state.seq
            };
            let mut event = cavetto_evidence_store::make_event(
                &format!("test_control.intervention.{phase}"),
                json!({
                    "intervention_kind": InterventionKind::RouteTestEntry,
                    "intervention_id": route_id,
                    "scope": {"route": route_id},
                    "configuration_hash": format!("{:x}", Sha256::digest(route_id.as_bytes())),
                    "phase": phase,
                }),
                "runtime.test_control", ProducerKind::TestControl, OriginActor::Agent,
                OriginChannel::Cli, ctx, PersistenceClass::Critical, seq,
            );
            event.intervention = Some(InterventionRef {
                kind: InterventionKind::RouteTestEntry,
                id: route_id.to_owned(),
            });
            match self.evidence.submit(event)? {
                cavetto_evidence_store::CommitAck::Committed { .. } => Ok(()),
                _ => Err("Route intervention evidence was not committed".into()),
            }
        };
        audit("activation_requested")?;
        let confirmed: Result<(), String> = (|| {
            if !target_matches() || !before.same_producer(&host.snapshot_scene()) {
                return Err("Navigation application changed before input dispatch".into());
            }
            let outcome = host.dispatch_host_input(&request)?;
            let after = host.snapshot_scene();
            // Scene revision numbers are local to one producer.
            if !target_matches() || !before.same_producer(&after)
                || outcome.route != "host_input" || !outcome.event_dispatched || !outcome.listener_invoked
                || outcome.routed_public_id.as_deref() != Some(route_id) || !outcome.scene_committed
                || outcome.scene_revision <= before.revision() || after.revision() < outcome.scene_revision
                || selected(&after) != Some(true)
            {
                return Err("Navigation was not confirmed by the application scene".into());
            }
            Ok(())
        })();
        audit(if confirmed.is_ok() { "activated" } else { "activation_failed" })?;
        confirmed?;

        let mut g = self.inner.lock();
        g.route.current_route_id = route_id.to_string();
        g.route.params = params;
        g.route.entry_mode = mode;
        g.route.history.push(route_id.to_string());
        Ok(g.route.clone())
    }

    pub fn call_history(&self, port_id: Option<&str>) -> Vec<DependencyCallRecord> {
        self.inner
            .lock()
            .call_history
            .iter()
            .filter(|r| port_id.is_none_or(|p| r.dependency_port_id == p))
            .cloned()
            .collect()
    }

    pub fn fixtures(&self) -> Vec<FixtureEntry> {
        self.inner.lock().fixtures.values().cloned().collect()
    }

    pub fn overrides(&self) -> Vec<DependencyOverride> {
        self.inner.lock().overrides.values().cloned().collect()
    }

    pub fn route(&self) -> RouteState {
        self.inner.lock().route.clone()
    }

    pub fn is_virtual_clock_active(&self) -> bool {
        self.inner.lock().virtual_clock_active
    }

    pub fn record_clock_intervention(
        &self,
        ctx: &ExecutionContext,
        op_name: &str,
        mode: Option<&str>,
        payload: &Value,
    ) -> Result<(), String> {
        let mut g = self.inner.lock();
        if let Some(m) = mode {
            let norm = m.trim().to_ascii_lowercase();
            if matches!(norm.as_str(), "profile" | "performance_profiling" | "perf") && g.virtual_clock_active {
                return Err(
                    "VIRTUAL_CLOCK_PROFILING_FORBIDDEN: reset clock to live_debug before PerformanceProfiling"
                        .into(),
                );
            }
            if matches!(norm.as_str(), "deterministic" | "deterministic_test" | "virtual") {
                g.virtual_clock_active = true;
            } else if matches!(norm.as_str(), "live" | "live_debug") {
                g.virtual_clock_active = false;
            }
        }
        g.seq += 1;
        let seq = g.seq;
        drop(g);
        self.emit_intervention_event(
            ctx,
            "test_control.intervention.activated",
            InterventionKind::ClockControl,
            op_name,
            mode,
            "clock",
            payload,
            "applied",
            seq,
        )
    }

    pub fn record_trajectory_intervention(
        &self,
        ctx: &ExecutionContext,
        op_name: &str,
        payload: &Value,
    ) -> Result<(), String> {
        let mut g = self.inner.lock();
        g.seq += 1;
        let seq = g.seq;
        drop(g);
        self.emit_intervention_event(
            ctx,
            "test_control.intervention.activated",
            InterventionKind::TrajectoryReplay,
            op_name,
            None,
            "trajectory",
            payload,
            "applied",
            seq,
        )
    }
}

fn v_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
