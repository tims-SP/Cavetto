//! Internal Dev Host dependency admission. Never invokes a Host or the VM.
use crate::CavettoRuntime;
use serde_json::{json, Value};

impl CavettoRuntime {
    /// The bound Host supplies subject and generation; neither comes from app JSON.
    /// Only an existing controller-installed session override grants this debug path.
    pub fn consume_controlled_dependency(&self, subject: &str, generation: u64, port: &str) -> Result<Option<Value>, String> {
        let session = self.session_snapshot();
        if subject != session.app_id || session.generation_id != format!("gen-{generation}") || port != "settings.storage" {
            return Err("DEPENDENCY_CONTEXT_DENIED".into());
        }
        let Some((spec, identity)) = self.test_control.controlled_override(port) else { return Ok(None); };
        if spec.scope != "session" { return Ok(None); }
        let records = self.evidence.list_interventions(Some(&session.session_id), None, 256)?;
        let active = records.iter().any(|record| {
            record.intervention_id == identity && record.target_id == spec.override_id && record.field_or_port.as_deref() == Some(port)
                && record.session_id.as_deref() == Some(session.session_id.as_str())
                && record.generation_id.as_deref() == Some(session.generation_id.as_str())
                && record.scope == "session" && matches!(record.status.as_str(), "active" | "observed")
                && record.expires_utc.as_deref().is_none_or(|expires| chrono::DateTime::parse_from_rfc3339(expires).is_ok_and(|expires| expires > chrono::Utc::now()))
        });
        if !active { return Ok(None); }
        let context = session.execution_context(Some(format!("dependency-{}", uuid::Uuid::new_v4())));
        self.test_control.execute_dependency_port(&context, port, json!({}), |_| Ok(json!({"passthrough":true}))).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    #[test]
    fn controlled_storage_consumes_one_fault_without_removing_override() {
        let (_dir, runtime) = crate::tests::make_runtime(true);
        let call = |method: &str, params| runtime.handle_request(crate::RuntimeRequest {request_id:String::new(),principal_id:"controller".into(),lease_epoch:None,method:method.into(),params});
        assert_eq!(call("session.lease.acquire",json!({}))["ok"],true);
        let subject = runtime.session_snapshot().app_id;
        assert!(runtime.consume_controlled_dependency(&subject,1,"settings.storage").unwrap().is_none());
        let install = call("mock.install",json!({"override_id":"one-fault","port_id":"settings.storage","provider_id":"storage.test","provider_kind":"stub","scope":"session","fault":{"profile_id":"once","delay_ms":0,"remaining_failures":1,"error_code":"EIO","error_message":"L87 marker"}}));
        assert_eq!(install["ok"],true,"{install}");
        assert!(runtime.consume_controlled_dependency("other-subject",1,"settings.storage").is_err());
        assert!(runtime.consume_controlled_dependency(&subject,2,"settings.storage").is_err());
        assert!(runtime.consume_controlled_dependency(&subject,1,"other.port").is_err());
        assert_eq!(runtime.test_control.overrides()[0].call_count,0);
        assert!(runtime.consume_controlled_dependency(&subject,1,"settings.storage").unwrap_err().contains("L87 marker"));
        assert!(runtime.consume_controlled_dependency(&subject,1,"settings.storage").unwrap().is_some());
        let spec=&runtime.test_control.overrides()[0];assert_eq!(spec.call_count,2);assert_eq!(spec.fault.as_ref().unwrap().remaining_failures,0);
        let expired=call("mock.install",json!({"override_id":"one-fault","port_id":"settings.storage","provider_id":"storage.test","provider_kind":"stub","scope":"session","ttlSeconds":0}));assert_eq!(expired["ok"],true);
        assert!(runtime.consume_controlled_dependency(&subject,1,"settings.storage").unwrap().is_none());
        assert_eq!(runtime.test_control.overrides()[0].call_count,0);
    }
    #[test]
    #[ignore = "private Node sample IPC fixture; not a shipping service"]
    fn controlled_storage_ipc_fixture() {
        use std::io::{BufRead, Write};
        let (_dir, runtime) = crate::tests::make_runtime(true);
        let call=|method:&str,params| runtime.handle_request(crate::RuntimeRequest{request_id:String::new(),principal_id:"controller".into(),lease_epoch:None,method:method.into(),params});
        assert_eq!(call("session.lease.acquire",json!({}))["ok"],true);
        assert_eq!(call("mock.install",json!({"override_id":"one-fault","port_id":"settings.storage","provider_id":"storage.test","provider_kind":"stub","scope":"session","fault":{"profile_id":"once","delay_ms":0,"remaining_failures":1,"error_code":"EIO","error_message":"L87 marker"}}))["ok"],true);
        let subject=runtime.session_snapshot().app_id;
        println!("L87IPC {}",json!({"ready":true}));std::io::stdout().flush().unwrap();
        for line in std::io::stdin().lock().lines() {
            let command=line.unwrap();if command=="quit" {break;}
            let response=if command=="consume" {
                match runtime.consume_controlled_dependency(&subject,1,"settings.storage") { Ok(value)=>json!({"value":value}),Err(error)=>json!({"error":error}) }
            } else {
                let spec=&runtime.test_control.overrides()[0];json!({"calls":spec.call_count,"remaining":spec.fault.as_ref().unwrap().remaining_failures})
            };
            println!("L87IPC {response}");std::io::stdout().flush().unwrap();
        }
    }

}
