//! Motion keys follow the node that registered them across atomic batches.
//! A deferred subtree removal must never evict a newer owner of the same name.

use super::{contract, surface, MotionOp, Mutation, SceneData};
use std::collections::{BTreeMap, BTreeSet};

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
                self.remove_tracks(name, Some(old));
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

    fn remove_clip_requests(&mut self, name: &str, retired: Option<u64>) -> bool {
        let mut removed = false;
        self.clip_requests.retain(|(node, _), elements| {
            if retired.is_none_or(|owner| owner == *node) {
                removed |= elements.remove(name);
            }
            !elements.is_empty()
        });
        removed
    }

    fn remove_tracks(&mut self, name: &str, retired: Option<u64>) {
        self.remove_clip_requests(name, retired);
        self.motion_tracks.retain(|_, (node, track)| {
            track.identity.element_id != name
                || retired.zip(*node).is_some_and(|(owner, id)| owner != id)
        });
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
            MotionOp::RetireGroup { .. }
            | MotionOp::ControlAcceptedClip { .. }
            | MotionOp::EvictAcceptedClip { .. } => {
                return Err("internal motion command".into());
            }
            MotionOp::RegisterIdentity { identity, .. } => {
                self.bind_motion(id, &identity.element_id);
            }
            MotionOp::SubmitTrack { track }
                if track.channel == cavetto_motion::MotionPropertyChannel::ClipRect =>
            {
                // Admission depends on the final tree and renderer. A request
                // must not unbind another node or overwrite its control key.
                if let Some(node) = id {
                    // Reusing this key for another element can fail. Retain
                    // every possible cleanup target until its own eviction.
                    self.clip_requests
                        .entry((node, track.track_id.clone()))
                        .or_default()
                        .insert(track.identity.element_id.clone());
                }
                self.motion_tracks
                    .entry(track.track_id.clone())
                    .or_insert_with(|| (id, track.clone()));
            }
            MotionOp::SubmitTrack { track } => {
                self.bind_motion(id, &track.identity.element_id);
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
            MotionOp::EvictElement { element_id, reason } => {
                if let Some(node) = id {
                    let owner = self.motion_elements.get(element_id).copied().flatten();
                    if owner != id {
                        if self.remove_clip_requests(element_id, Some(node)) {
                            self.motion_tracks.retain(|_, (owner, track)| {
                                *owner != id || track.identity.element_id != *element_id
                            });
                            self.push_motion_log(
                                id,
                                MotionOp::EvictAcceptedClip {
                                    element_id: element_id.clone(),
                                    reason: reason.clone(),
                                },
                            );
                            return Ok(());
                        }
                        // Cleanup from a retired owner can arrive after its replacement.
                        if owner.is_some() {
                            return Ok(());
                        }
                    }
                }
                self.motion_elements.remove(element_id);
                self.remove_tracks(element_id, id);
            }
            MotionOp::ControlTrack { track_id, action } => {
                let cancel = *action == cavetto_motion::TrackControlOp::Cancel;
                if let Some(node) = id {
                    let declaration = self.motion_tracks.get(track_id);
                    let owner = declaration.and_then(|t| t.0);
                    let registered = declaration
                        .filter(|(_, track)| {
                            track.channel == cavetto_motion::MotionPropertyChannel::ClipRect
                        })
                        .and_then(|(_, track)| self.motion_elements.get(&track.identity.element_id))
                        .copied()
                        .flatten();
                    if registered == id && owner != id {
                        // The projected replacement may have failed admission.
                        // Only the renderer can control the surviving ordinary
                        // track. A late cancel must not erase the projection.
                        self.push_motion_log(id, command.clone());
                        return Ok(());
                    }
                    let candidate = self.clip_requests.contains_key(&(node, track_id.clone()));
                    if candidate && (owner != id || registered.is_some_and(|old| old != node)) {
                        if cancel && owner == id {
                            self.motion_tracks.remove(track_id);
                        }
                        // A conditional cancel cannot erase another declaration.
                        // Retain the request for owner-checked teardown: a
                        // completed fill survives even a successful cancel.
                        self.push_motion_log(
                            id,
                            MotionOp::ControlAcceptedClip {
                                track_id: track_id.clone(),
                                action: *action,
                            },
                        );
                        return Ok(());
                    }
                    if owner.is_some() && owner != id {
                        return Ok(());
                    }
                }
                if cancel {
                    self.motion_tracks.remove(track_id);
                }
            }
            _ => {}
        }
        self.push_motion_log(id, command.clone());
        Ok(())
    }

    // A clip submitted before an ID change or an old node's cleanup must
    // still have a declaration in the final Scene. This view never grants
    // admission. The old registration still routes conditional controls.
    pub(super) fn project_clip_declarations(&mut self, batch: &[super::Mutation], previous: &Self) {
        use cavetto_motion::{MotionPropertyChannel::ClipRect, TrackControlOp::Cancel};
        let mut cancelled = BTreeSet::new();
        let mut selected = BTreeSet::new();
        let matches = |id: u64, element: &str| {
            self.nodes.get(&id).is_some_and(|node| {
                super::contract::extract_public_id(&node.attrs)
                    .unwrap_or_else(|| format!("node-{id}"))
                    == element
            })
        };
        for op in batch.iter().rev() {
            let super::Mutation::Motion { id, command } = op else {
                continue;
            };
            match command {
                MotionOp::ControlTrack {
                    track_id,
                    action: Cancel,
                } => {
                    cancelled.insert((*id, track_id));
                }
                MotionOp::SubmitTrack { track } if track.channel == ClipRect => {
                    let Some(node) = *id else { continue };
                    let name = &track.identity.element_id;
                    let key = &track.track_id;
                    let request = (node, key.clone());
                    if !matches(node, name) {
                        // A new, mismatched name cannot have been admitted.
                        // Repeated misses must not accumulate cleanup targets.
                        if !previous
                            .clip_requests
                            .get(&request)
                            .is_some_and(|names| names.contains(name))
                        {
                            if let Some(names) = self.clip_requests.get_mut(&request) {
                                names.remove(name);
                            }
                        }
                        continue;
                    }
                    if selected.contains(key)
                        || cancelled.contains(&(*id, key))
                        || cancelled.contains(&(None, key))
                        || !self
                            .clip_requests
                            .get(&request)
                            .is_some_and(|names| names.contains(name))
                    {
                        continue;
                    }
                    if self.motion_tracks.get(key).is_some_and(|(prior, old)| {
                        if old.channel != ClipRect {
                            return prior.is_none()
                                || *prior == *id
                                || old.identity.element_id != *name
                                || self
                                    .nodes
                                    .keys()
                                    .any(|&other| other != node && matches(other, name));
                        }
                        prior.is_some_and(|previous| {
                            previous != node
                                && old.identity.element_id == *name
                                && matches(previous, name)
                        })
                    }) {
                        continue;
                    }
                    self.motion_tracks.insert(key.clone(), (*id, track.clone()));
                    selected.insert(key);
                }
                _ => {}
            }
        }
    }

    // Read the published snapshot, never the partially edited tree. A node
    // can pass through the name of an explicit alias or have no prior owner.
    pub(super) fn note_motion_rename(
        &self,
        mutation: &Mutation,
        renamed: &mut BTreeMap<String, u64>,
    ) {
        let Mutation::Attribute { id, key, .. } = mutation else {
            return;
        };
        if self.motion_elements.is_empty() || !contract::PUBLIC_ID_KEYS.contains(&key.as_str()) {
            return;
        }
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let name = contract::extract_public_id(&node.attrs).unwrap_or_else(|| format!("node-{id}"));
        if self.motion_elements.get(&name) == Some(&Some(*id)) {
            renamed.insert(name, *id);
        }
    }

    pub(super) fn prune_motion(
        &mut self,
        detached: &BTreeMap<String, u64>,
        mut renamed: BTreeMap<String, u64>,
        batch: &[Mutation],
    ) {
        // A fresh explicit binding in this commit remains valid regardless
        // of attribute order. Clip requests do not bind until admission.
        if !renamed.is_empty() {
            for mutation in batch {
                let Mutation::Motion {
                    id: Some(id),
                    command,
                } = mutation
                else {
                    continue;
                };
                let identity = match command {
                    MotionOp::RegisterIdentity { identity, .. } => identity,
                    MotionOp::SubmitTrack { track }
                        if track.channel != cavetto_motion::MotionPropertyChannel::ClipRect =>
                    {
                        &track.identity
                    }
                    _ => continue,
                };
                if renamed.get(&identity.element_id) == Some(id) {
                    renamed.remove(&identity.element_id);
                }
            }
        }
        // One scan after pruning all removed roots, including identities
        // whose label was changed or which never had a public selector.
        let mut evicted = Vec::new();
        self.motion_elements.retain(|name, owner| {
            let Some(node) = owner.or_else(|| detached.get(name).copied()) else {
                return true;
            };
            let reason = if let Some(current) = self.nodes.get(&node) {
                if renamed.get(name) != Some(&node)
                    || contract::extract_public_id(&current.attrs)
                        .unwrap_or_else(|| format!("node-{node}"))
                        == *name
                {
                    // A same-batch rename back to the original name is inert.
                    return true;
                }
                "motion owner renamed"
            } else {
                "node detached from scene"
            };
            evicted.push((node, name.clone(), reason));
            false
        });
        let mut candidates = BTreeSet::new();
        self.clip_requests.retain(|(node, _), elements| {
            let keep = self.nodes.contains_key(node);
            if !keep {
                candidates.extend(elements.iter().map(|name| (*node, name.clone())));
            }
            keep
        });
        self.motion_tracks.retain(|_, (owner, track)| {
            owner.is_none_or(|id| self.nodes.contains_key(&id))
                && (track.channel == cavetto_motion::MotionPropertyChannel::ClipRect
                    || self
                        .motion_elements
                        .contains_key(&track.identity.element_id))
        });
        for (node, element_id, reason) in evicted {
            candidates.remove(&(node, element_id.clone()));
            self.push_motion_log(
                Some(node),
                MotionOp::EvictElement {
                    element_id,
                    reason: reason.into(),
                },
            );
        }
        for (node, element_id) in candidates {
            self.push_motion_log(
                Some(node),
                MotionOp::EvictAcceptedClip {
                    element_id,
                    reason: "node detached from scene".into(),
                },
            );
        }
    }
}
