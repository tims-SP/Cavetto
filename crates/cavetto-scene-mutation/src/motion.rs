//! Motion keys follow the node that registered them across atomic batches.
//! A deferred subtree removal must never evict a newer owner of the same name.

use super::{surface, MotionOp, SceneData};
use std::collections::BTreeMap;

// A panel owns one current declaration. Keep both directions so renaming
// a panel and replacing a panel in a large list need no full-group scans.
#[derive(Clone, Debug, Default)]
pub(super) struct GroupOwners {
    by_node: BTreeMap<u64, String>,
    by_name: BTreeMap<String, u64>,
}

impl GroupOwners {
    pub(super) fn unbind(&mut self, owner: u64) -> Option<String> {
        let name = self.by_node.remove(&owner)?;
        self.by_name.remove(&name);
        Some(name)
    }

    fn bind(&mut self, node: Option<u64>, name: &str) -> Option<String> {
        if let Some(previous) = self.by_name.remove(name) {
            self.by_node.remove(&previous);
        }
        // Registering without a node deliberately creates a global group.
        let owner = node?;
        let renamed = self.unbind(owner);
        self.by_node.insert(owner, name.to_owned());
        self.by_name.insert(name.to_owned(), owner);
        renamed
    }
}

impl SceneData {
    fn reference_motion(&mut self, name: &str) {
        // A transition names both endpoints but does not reassign either
        // to the node that requested it.
        self.motion_elements.entry(name.to_owned()).or_insert(None);
    }

    fn bind_motion(&mut self, id: Option<u64>, name: &str) {
        let Some(id) = id else {
            self.reference_motion(name);
            return;
        };
        if let Some(Some(old)) = self.motion_elements.insert(name.to_owned(), Some(id)) {
            if old != id {
                // Retire old geometry and fills before the new registration,
                // including when a replacement happens within one batch.
                self.remove_tracks(name);
                self.push_motion_log(
                    Some(old),
                    MotionOp::EvictElement {
                        element_id: name.to_owned(),
                        reason: "motion owner replaced".into(),
                    },
                );
            }
        }
    }

    fn remove_tracks(&mut self, name: &str) {
        self.clip_requests
            .retain(|_, element| element.as_str() != name);
        self.motion_tracks
            .retain(|_, (_, track)| track.identity.element_id != name);
    }

    pub(super) fn apply_motion(
        &mut self,
        id: Option<u64>,
        command: &MotionOp,
    ) -> Result<(), String> {
        if surface::addresses_surface(command) {
            return Err("the @surface/ prefix is reserved for host motion".into());
        }
        if let Some(nid) = id {
            if matches!(
                command,
                MotionOp::RegisterIdentity { .. }
                    | MotionOp::RegisterGroup { .. }
                    | MotionOp::SubmitTrack { .. }
            ) && !self.nodes.contains_key(&nid)
            {
                return Err(format!("motion target missing {nid}"));
            }
            if matches!(
                command,
                MotionOp::EvictElement { .. } | MotionOp::ControlTrack { .. }
            ) && !self.nodes.contains_key(&nid)
            {
                return Ok(());
            }
        }
        match command {
            MotionOp::UpdateEnvironment { reduce_motion } => self.motion_policy = *reduce_motion,
            MotionOp::RegisterGroup { group } => {
                if let Some(group_id) = self.motion_groups.bind(id, &group.group_id) {
                    self.push_motion_log(id, MotionOp::RetireGroup { group_id });
                }
            }
            MotionOp::RetireGroup { .. } | MotionOp::ControlAcceptedClip { .. } => {
                return Err("internal motion command".into());
            }
            MotionOp::RegisterIdentity { identity, .. } => {
                self.bind_motion(id, &identity.element_id);
            }
            MotionOp::SubmitTrack { track } => {
                self.bind_motion(id, &track.identity.element_id);
                if let Some(node) =
                    id.filter(|_| track.channel == cavetto_motion::MotionPropertyChannel::ClipRect)
                {
                    self.clip_requests.insert(
                        (node, track.track_id.clone()),
                        track.identity.element_id.clone(),
                    );
                }
                self.motion_tracks
                    .insert(track.track_id.clone(), (id, track.clone()));
            }
            MotionOp::SharedTransition {
                source_element_id,
                target_element_id,
                ..
            } => {
                self.reference_motion(source_element_id);
                self.reference_motion(target_element_id);
            }
            MotionOp::EvictElement { element_id, .. } => {
                if let (Some(node), Some(Some(owner))) = (id, self.motion_elements.get(element_id))
                {
                    if node != *owner {
                        // Cleanup from a retired owner can arrive after its replacement.
                        return Ok(());
                    }
                }
                self.motion_elements.remove(element_id);
                self.remove_tracks(element_id);
            }
            MotionOp::ControlTrack { track_id, action } => {
                let cancel = *action == cavetto_motion::TrackControlOp::Cancel;
                if let Some(node) = id {
                    let conditional = self
                        .motion_tracks
                        .get(track_id)
                        .and_then(|t| t.0)
                        .is_some_and(|owner| owner != node);
                    // The last request may have failed. Keep normal stale controls
                    // out of the journal and never let a conditional cancel erase
                    // the newer declaration.
                    if conditional || cancel {
                        let key = (node, track_id.clone());
                        if conditional && !self.clip_requests.contains_key(&key) {
                            return Ok(());
                        }
                        if cancel {
                            self.clip_requests.remove(&key);
                        }
                    }
                    if conditional {
                        self.push_motion_log(
                            id,
                            MotionOp::ControlAcceptedClip {
                                track_id: track_id.clone(),
                                action: *action,
                            },
                        );
                        return Ok(());
                    }
                }
                if cancel {
                    self.motion_tracks.remove(track_id);
                    if id.is_none() {
                        self.clip_requests.retain(|(_, key), _| key != track_id);
                    }
                }
            }
            _ => {}
        }
        self.push_motion_log(id, command.clone());
        Ok(())
    }

    pub(super) fn prune_motion(&mut self, detached: &BTreeMap<String, u64>) {
        // One scan after pruning all removed roots, including identities
        // whose label was changed or which never had a public selector.
        let mut evicted = Vec::new();
        self.motion_elements.retain(|name, owner| {
            let Some(node) = owner.or_else(|| detached.get(name).copied()) else {
                return true;
            };
            if self.nodes.contains_key(&node) {
                return true;
            }
            evicted.push((node, name.clone()));
            false
        });
        self.clip_requests
            .retain(|(node, _), _| self.nodes.contains_key(node));
        self.motion_tracks.retain(|_, (owner, track)| {
            owner.is_none_or(|id| self.nodes.contains_key(&id))
                && self
                    .motion_elements
                    .contains_key(&track.identity.element_id)
        });
        for (node, element_id) in evicted {
            self.push_motion_log(
                Some(node),
                MotionOp::EvictElement {
                    element_id,
                    reason: "node detached from scene".into(),
                },
            );
        }
    }
}
