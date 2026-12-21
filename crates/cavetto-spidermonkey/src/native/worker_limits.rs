//! Admission is serialized by Runtime's exclusive borrow. Count the actual
//! workers so close, failure and exit never need a separate accounting update.
use super::{BTreeMap, Bundle, Runtime, Target};
mod policy;

#[derive(Default)]
pub(super) struct WorkerLimits {
    total: Option<usize>,
    groups: BTreeMap<String, Group>,
}

struct Group {
    limit: usize,
    members: Vec<(String, String)>,
}

impl Group {
    fn contains(&self, app: &str, installation: &str) -> bool {
        self.members
            .iter()
            .any(|(id, key)| id == app && key == installation)
    }
}

impl Runtime {
    /// Replace all main application worker limits atomically. Each group is
    /// (name, limit, installations). An installation counts in every matching
    /// group. None and an empty slice restore unrestricted admission.
    ///
    /// Reload needs a slot while the outgoing generation is still live.
    /// This excludes isolated evaluations, compiler threads and Node children.
    ///
    /// # Errors
    /// Rejects zero limits, empty or duplicate group names, empty groups and
    /// limits below current occupancy. No running worker is evicted.
    pub fn set_app_worker_limits(
        &mut self,
        total: Option<usize>,
        groups: &[(&str, usize, &[&Bundle])],
    ) -> Result<(), String> {
        if total.is_some_and(|limit| limit == 0 || self.owners(None).count() > limit) {
            return Err("invalid or already exceeded runtime worker limit".into());
        }
        let mut configured = BTreeMap::new();
        for &(name, limit, bundles) in groups {
            if name.trim().is_empty()
                || bundles.is_empty()
                || limit == 0
                || configured.contains_key(name)
            {
                return Err("invalid or duplicate application worker group".into());
            }
            let group = Group {
                limit,
                members: bundles
                    .iter()
                    .map(|b| (b.artifact_id.clone(), b.installation.clone()))
                    .collect(),
            };
            if self.owners(Some(&group)).count() > limit {
                return Err(format!("worker limit already exceeded for group {name:?}"));
            }
            configured.insert(name.to_owned(), group);
        }
        self.worker_limits = WorkerLimits {
            total,
            groups: configured,
        };
        Ok(())
    }

    /// Return live target identities for the whole runtime or a named group.
    /// Resolve each via `subject` for its installation, instance and generation.
    ///
    /// # Errors
    /// Rejects an unknown group.
    pub fn app_worker_owners(&self, group: Option<&str>) -> Result<Vec<Target>, String> {
        let group = group
            .map(|name| {
                self.worker_limits
                    .groups
                    .get(name)
                    .ok_or("unknown worker group")
            })
            .transpose()?;
        Ok(self.owners(group).collect())
    }

    fn owners<'a>(&'a self, group: Option<&'a Group>) -> impl Iterator<Item = Target> + 'a {
        self.instances.values().filter_map(move |app| {
            app.worker.as_ref()?;
            let subject = app.generation.subject();
            group
                .is_none_or(|g| g.contains(subject.app(), subject.installation()))
                .then_some(app.target)
        })
    }
}

impl WorkerLimits {
    pub(super) fn admit(&self, runtime: &Runtime, bundle: &Bundle) -> Result<(), String> {
        if self
            .total
            .is_some_and(|limit| runtime.owners(None).count() >= limit)
        {
            return Err("runtime application worker budget exhausted".into());
        }
        for (name, group) in &self.groups {
            if group.contains(&bundle.artifact_id, &bundle.installation)
                && runtime.owners(Some(group)).count() >= group.limit
            {
                return Err(format!(
                    "application worker budget exhausted for group {name:?}"
                ));
            }
        }
        Ok(())
    }
}
