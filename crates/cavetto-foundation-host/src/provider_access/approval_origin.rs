//! Provenance recorded by the existing approval owner after durable commit.
use super::{storage, Core, Policy, Rule, POLICY_VERSION, VERSION};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn path(core: &Core) -> PathBuf {
    core.spaces()
        .system_root
        .join("presentation/provider-approval-origin-v1.bin")
}

fn generation(policy: &Policy) -> Option<[u8; 32]> {
    if policy.version != POLICY_VERSION || !matches!(policy.save, Rule::Allowed(_)) {
        return None;
    }
    let approval = policy.save_approval.as_ref()?;
    let binding = (
        "explicit-provider-approval-v1",
        VERSION,
        &policy.save,
        approval,
    );
    Some(Sha256::digest(serde_json::to_vec(&binding).ok()?).into())
}

pub(super) fn record(core: &Core, policy: &Policy) {
    if let Some(generation) = generation(policy) {
        // Without matching durable evidence the independent path denies read.
        let _ = storage::write_private(&path(core), &generation);
    }
}

pub(super) fn read(core: &Core, policy: &Policy) -> Option<[u8; 32]> {
    let current = generation(policy)?;
    let recorded = storage::read_index(&path(core), current.len() as u64).ok()??;
    (recorded.as_slice() == current).then_some(current)
}
