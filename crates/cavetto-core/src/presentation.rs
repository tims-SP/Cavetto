//! Trusted Host side of Surface composition. The Host supplies consent, resolves
//! the eligible shell and hit-tests with its actual layout. Never expose this
//! object, another root's Scene, or a synthetic input route to an application.
use crate::Subject;
use cavetto_scene_mutation::{Mutation, Scene};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use uuid::Uuid;

/// A fresh, short-lived identity even if a provider remounts the same Scene.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MountId(Uuid);

struct Root {
    owner: Subject,
    scene: Scene,
    home: bool,
}

impl Root {
    fn input_target(&self, mut node: u64) -> bool {
        if self
            .scene
            .node(node)
            .and_then(|n| n.attrs.get("disabled"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            return false;
        }
        while let Some(n) = self.scene.node(node) {
            if n.attrs.get("hidden").and_then(Value::as_bool) == Some(true)
                || n.attrs.get("display").and_then(Value::as_str) == Some("none")
            {
                return false;
            }
            if Some(node) == self.scene.root_id() {
                return true;
            }
            let Some(parent) = n.parent else {
                break;
            };
            node = parent;
        }
        false
    }
}

/// The two bundled layouts arrange provider roots side by side or vertically.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Skin {
    #[default]
    Columns,
    Rows,
}

/// A restart suggestion only. Never persist a Subject or a mount grant.
#[derive(Serialize, Deserialize)]
struct Selection {
    app: String,
    installation: String,
    skin: Skin,
}

#[derive(Default)]
pub struct Presentation {
    roots: BTreeMap<MountId, Root>,
    // Most recent focus per root. Pop back to the previous live focus on detach.
    focus: Vec<(MountId, u64)>,
    capture: Option<(MountId, u64)>,
    shell: Option<Subject>,
    selection: Option<Selection>,
    settings: Option<PathBuf>,
}

impl Presentation {
    /// Start in the bundled recovery layout, even when a preference exists.
    /// The Host must resolve and probe the installed application before switching.
    pub fn open(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let path = root.join("shell.json");
        let selection = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            settings: Some(path),
            selection,
            ..Self::default()
        })
    }

    /// Discovery hint only. Use `desired_skin` after resolving the installation.
    pub fn preferred(&self) -> Option<(&str, Skin)> {
        self.selection.as_ref().map(|s| (s.app.as_str(), s.skin))
    }

    pub fn desired_skin(&self, shell: &Subject) -> Option<Skin> {
        self.selection
            .as_ref()
            .filter(|s| {
                shell.is_live() && s.app == shell.app() && s.installation == shell.installation()
            })
            .map(|s| s.skin)
    }

    pub fn shell(&self) -> Option<&Subject> {
        self.shell.as_ref().filter(|s| s.is_live())
    }

    pub fn skin(&self) -> Skin {
        self.shell()
            .and_then(|s| self.desired_skin(s))
            .unwrap_or_default()
    }

    /// The trusted Host calls this for a selected eligible App. Keep the existing
    /// shell and all input state until activation and publication both succeed.
    pub fn switch_skin(
        &mut self,
        shell: &Subject,
        skin: Skin,
        probe: impl FnOnce(Skin) -> Result<(), String>,
    ) -> Result<(), String> {
        if !shell.is_live() {
            return Err("retired shell".into());
        }
        probe(skin)?;
        if !shell.is_live() {
            return Err("shell retired during activation".into());
        }
        let selection = Selection {
            app: shell.app().to_owned(),
            installation: shell.installation().to_owned(),
            skin,
        };
        if let Some(path) = &self.settings {
            let temp = NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
            serde_json::to_writer(temp.as_file(), &selection).map_err(|e| e.to_string())?;
            temp.as_file().sync_all().map_err(|e| e.to_string())?;
            temp.persist(path).map_err(|e| e.to_string())?;
        }
        self.detach_shell();
        self.shell = Some(shell.clone());
        self.selection = Some(selection);
        Ok(())
    }

    /// Trusted reset also works without executing the failing shell. If disk
    /// cleanup fails, the in-memory fallback is still immediately available.
    pub fn recover(&mut self) -> Result<(), String> {
        self.detach_shell();
        self.selection = None;
        if let Some(path) = &self.settings {
            match fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        Ok(())
    }

    fn detach_shell(&mut self) {
        self.shell = None;
        self.roots.retain(|_, root| !root.home);
        self.capture = None;
        self.restore_focus();
    }

    /// Mount provider content after the Host accepts the user's placement.
    /// This does not grant the shell an operation or access to provider data.
    pub fn mount(
        &mut self,
        provider: &Subject,
        scene: Scene,
        consent: bool,
    ) -> Result<MountId, String> {
        if !consent {
            return Err("mount denied".into());
        }
        self.insert(provider, scene, false)
    }

    /// Home chrome has a shorter lifetime than independent provider content.
    pub fn mount_home(&mut self, shell: &Subject, scene: Scene) -> Result<MountId, String> {
        if self.shell() != Some(shell) {
            return Err("not the active shell".into());
        }
        self.insert(shell, scene, true)
    }

    fn insert(&mut self, owner: &Subject, scene: Scene, home: bool) -> Result<MountId, String> {
        if !owner.is_live() {
            return Err("retired provider".into());
        }
        let root = scene.root_id().and_then(|id| scene.node(id));
        if !root.is_some_and(|node| node.parent.is_none()) {
            return Err("expected a top-level Scene fragment".into());
        }
        let id = MountId(Uuid::new_v4());
        self.roots.insert(
            id,
            Root {
                owner: owner.clone(),
                scene,
                home,
            },
        );
        Ok(id)
    }

    fn root(&self, id: MountId) -> Result<&Root, String> {
        self.roots
            .get(&id)
            .filter(|r| r.owner.is_live())
            .ok_or_else(|| "expired mount".into())
    }

    pub fn scene(&self, id: MountId) -> Result<&Scene, String> {
        Ok(&self.root(id)?.scene)
    }

    pub fn commit(
        &mut self,
        provider: &Subject,
        id: MountId,
        batch: &[Value],
    ) -> Result<(), String> {
        let root = self.roots.get_mut(&id).ok_or("expired mount")?;
        if &root.owner != provider || !provider.is_live() {
            return Err("wrong or retired provider".into());
        }
        if batch.is_empty() {
            return Ok(());
        }
        let mutations = batch
            .iter()
            .map(Mutation::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        if mutations
            .iter()
            .any(|m| matches!(m, Mutation::Insert { id, .. } if Some(*id) == root.scene.root_id()))
        {
            return Err("cannot reparent mounted root".into());
        }
        root.scene.apply_mutations(&mutations)?;
        // A text or motion update must not interrupt a drag. A removed target
        // or a replaced listener must not inherit the rest of the gesture.
        if let Some((mount, node)) = self.capture {
            if mount == id && (!root.input_target(node) || mutations.iter().any(|m| {
                matches!(m, Mutation::Event { id, .. } | Mutation::EventV2 { id, .. } if *id == node)
            })) {
                self.capture = None;
            }
        }
        self.restore_focus();
        Ok(())
    }

    /// Resolve a Host event from the specific revision used to build the
    /// listener. A replacement listener cannot inherit an old pending event.
    pub fn route(
        &self,
        id: MountId,
        revision: u64,
        node: u64,
        event: &str,
    ) -> Result<&Subject, String> {
        let root = self.root(id)?;
        if root.scene.revision() != revision
            || !root.input_target(node)
            || !root.scene.has_listener(node, event)
        {
            return Err("stale or absent listener".into());
        }
        Ok(&root.owner)
    }

    pub fn focus(&mut self, id: MountId, node: u64) -> Result<(), String> {
        if !self.root(id)?.input_target(node) {
            return Err("unavailable focus target".into());
        }
        self.focus.retain(|(m, _)| *m != id);
        self.focus.push((id, node));
        Ok(())
    }

    pub fn focused(&self) -> Option<(MountId, u64)> {
        self.focus
            .iter()
            .rev()
            .copied()
            .find(|(id, _)| self.root(*id).is_ok())
    }

    fn restore_focus(&mut self) {
        self.focus.retain(|(id, node)| {
            self.roots
                .get(id)
                .is_some_and(|r| r.owner.is_live() && r.input_target(*node))
        });
    }

    /// One mouse pointer per Host window. A crossing into a second root
    /// cannot steal an active gesture.
    pub fn capture(&mut self, id: MountId, revision: u64, node: u64) -> Result<(), String> {
        let root = self.root(id)?;
        if root.scene.revision() != revision || !root.input_target(node) {
            return Err("stale pointer target".into());
        }
        if self.captured().is_some_and(|target| target != (id, node)) {
            return Err("pointer already captured".into());
        }
        self.capture = Some((id, node));
        Ok(())
    }

    pub fn captured(&self) -> Option<(MountId, u64)> {
        self.capture.filter(|(id, _)| self.root(*id).is_ok())
    }

    pub fn release_capture(&mut self) -> Option<(MountId, u64)> {
        let captured = self.captured();
        self.capture = None;
        captured
    }

    pub fn unmount(&mut self, id: MountId) -> bool {
        if self.capture.is_some_and(|(m, _)| m == id) {
            self.capture = None;
        }
        self.focus.retain(|(m, _)| *m != id);
        self.roots.remove(&id).is_some()
    }

    pub fn retire(&mut self, provider: &Subject) {
        self.roots.retain(|_, root| &root.owner != provider);
        if self.shell.as_ref() == Some(provider) {
            self.detach_shell();
        } else {
            self.capture = self.captured();
            self.restore_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn button() -> Scene {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["insert", 1, 2, null]),
                json!(["event", 2, "click", true, {"listenerId":"save","generation":1}]),
            ])
            .unwrap();
        scene
    }

    #[test]
    fn overlapping_nodes_and_duplicate_placements_keep_independent_listeners() {
        let a = Subject::test("a");
        let b = Subject::test("b");
        let mut host = Presentation::default();
        assert!(host.mount(&a, button(), false).is_err());
        assert!(host.mount(&a, Scene::default(), true).is_err());
        let left = host.mount(&a, button(), true).unwrap();
        let right = host.mount(&b, button(), true).unwrap();
        let other = host.mount(&a, button(), true).unwrap();
        let replace = [json!(["event",2,"click",true,{"listenerId":"save","generation":2}])];
        assert!(host.commit(&b, left, &replace).is_err());
        assert_eq!(host.route(left, 1, 2, "click").unwrap(), &a);
        host.commit(&a, left, &replace).unwrap();
        assert!(host.route(left, 1, 2, "click").is_err());
        assert!(host.route(left, 2, 2, "keydown").is_err());
        assert_eq!(host.route(left, 2, 2, "click").unwrap(), &a);
        assert_eq!(host.route(other, 1, 2, "click").unwrap(), &a);
        assert_eq!(host.route(right, 1, 2, "click").unwrap(), &b);
        host.retire(&a);
        assert!(host.scene(other).is_err());
        assert!(host.route(left, 2, 2, "click").is_err());
        assert_eq!(host.route(right, 1, 2, "click").unwrap(), &b);
    }

    #[test]
    fn capture_cannot_move_to_other_roots_or_survive_remount() {
        let provider = Subject::test("a");
        let mut host = Presentation::default();
        let a = host.mount(&provider, button(), true).unwrap();
        let b = host.mount(&provider, button(), true).unwrap();
        host.focus(a, 2).unwrap();
        host.focus(b, 2).unwrap();
        host.capture(b, 1, 2).unwrap();
        assert!(host.capture(a, 1, 2).is_err());
        assert_eq!(host.captured(), Some((b, 2)));
        assert!(host.unmount(b));
        assert_eq!(host.focused(), Some((a, 2)));
        assert_eq!(host.release_capture(), None);
        let fresh = host.mount(&provider, button(), true).unwrap();
        assert_ne!(fresh, b);
        assert!(host.route(b, 1, 2, "click").is_err());
        assert!(host.commit(&provider, b, &[]).is_err());
        host.capture(fresh, 1, 2).unwrap();
        host.retire(&provider);
        assert_eq!(host.captured(), None);
        assert_eq!(host.focused(), None);
    }

    #[test]
    fn capture_tracks_the_control_across_cosmetic_updates() {
        let app = Subject::test("provider");
        let mut host = Presentation::default();
        let id = host.mount(&app, button(), true).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();
        host.commit(&app, id, &[json!(["attr", 2, "label", "Saving"])])
            .unwrap();
        assert_eq!(host.captured(), Some((id, 2)));
        host.commit(
            &app,
            id,
            &[json!(["event", 2, "click", true, {"generation":2}])],
        )
        .unwrap();
        assert_eq!(host.captured(), None);
        host.capture(id, 3, 2).unwrap();
        host.commit(&app, id, &[json!(["attr", 2, "disabled", true])])
            .unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert!(host.route(id, 4, 2, "click").is_err());
    }

    #[test]
    fn hidden_ancestor_releases_input_ownership() {
        let app = Subject::test("provider");
        let mut host = Presentation::default();
        let id = host.mount(&app, button(), true).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();
        host.commit(&app, id, &[json!(["attr", 1, "display", "none"])])
            .unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert!(host.route(id, 2, 2, "click").is_err());
    }

    #[test]
    fn only_a_successful_commit_changes_input_state() {
        let app = Subject::test("provider");
        let mut host = Presentation::default();
        let id = host.mount(&app, button(), true).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();
        assert!(host
            .commit(
                &app,
                id,
                &[json!(["remove", 1, 2]), json!(["insert", 3, 1, null])]
            )
            .is_err());
        assert_eq!(host.focused(), Some((id, 2)));
        assert_eq!(host.captured(), Some((id, 2)));
        host.commit(
            &app,
            id,
            &[
                json!(["create", 3, "element", "column", ""]),
                json!(["insert", 3, 2, null]),
            ],
        )
        .unwrap();
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert!(host.route(id, 2, 2, "click").is_err());
        assert!(host.capture(id, 2, 2).is_err());
        assert!(host.focus(id, 2).is_err());
    }

    #[test]
    fn shell_activation_persists_only_after_probe_and_releases_old_chrome() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Presentation::open(dir.path()).unwrap();
        let a = Subject::test("home");
        let b = Subject::test("alt");
        host.switch_skin(&a, Skin::Columns, |_| Ok(())).unwrap();
        let app_root = host.mount(&a, button(), true).unwrap();
        let chrome = host.mount_home(&a, button()).unwrap();
        assert!(host.mount_home(&b, button()).is_err());
        host.focus(app_root, 2).unwrap();
        host.focus(chrome, 2).unwrap();
        host.capture(chrome, 1, 2).unwrap();
        assert!(host
            .switch_skin(&b, Skin::Rows, |_| Err("probe rejected".into()))
            .is_err());
        assert_eq!(host.captured(), Some((chrome, 2)));
        assert_eq!(host.shell(), Some(&a));
        assert_eq!(
            Presentation::open(dir.path()).unwrap().desired_skin(&a),
            Some(Skin::Columns)
        );

        host.switch_skin(&b, Skin::Rows, |_| Ok(())).unwrap();
        assert!(host.scene(chrome).is_err());
        assert_eq!(host.focused(), Some((app_root, 2)));
        assert_eq!(host.captured(), None);
        assert_eq!(host.skin(), Skin::Rows);
        let mut restart = Presentation::open(dir.path()).unwrap();
        assert_eq!(restart.desired_skin(&b), Some(Skin::Rows));
        assert_eq!(restart.desired_skin(&a), None);
        assert_eq!(restart.shell(), None);
        assert!(restart.scene(app_root).is_err());
        host.retire(&b);
        assert_eq!(host.skin(), Skin::Columns);
        assert_eq!(host.route(app_root, 1, 2, "click").unwrap(), &a);
        restart.recover().unwrap();
        assert_eq!(Presentation::open(dir.path()).unwrap().preferred(), None);
        fs::write(dir.path().join("shell.json"), b"{").unwrap();
        assert_eq!(Presentation::open(dir.path()).unwrap().preferred(), None);
    }

    #[test]
    fn reload_retires_input_and_reinstall_requires_new_shell_selection() {
        use crate::{install::DataPolicy, Core};
        use sha2::{Digest, Sha256};

        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path()).unwrap();
        let install = |core: &mut Core| {
            let bytes = b"rows";
            let digest = format!("{:x}", Sha256::digest(bytes));
            core.install("shell", "publisher", 1, 1, bytes, &digest)
                .unwrap();
            core.activate("shell", |_| Ok(())).unwrap()
        };
        let old = install(&mut core);
        let host = core.presentation();
        host.switch_skin(&old, Skin::Rows, |_| Ok(())).unwrap();
        let id = host.mount_home(&old, button()).unwrap();
        host.focus(id, 2).unwrap();
        host.capture(id, 1, 2).unwrap();

        let current = core.reload(&old, |_| Ok(())).unwrap();
        let host = core.presentation();
        assert!(host.route(id, 1, 2, "click").is_err());
        assert!(host.mount(&old, button(), true).is_err());
        assert!(host.switch_skin(&old, Skin::Rows, |_| Ok(())).is_err());
        assert_eq!(host.shell(), None);
        assert_eq!(host.focused(), None);
        assert_eq!(host.captured(), None);
        assert_eq!(host.desired_skin(&current), Some(Skin::Rows));
        host.switch_skin(&current, Skin::Rows, |_| Ok(())).unwrap();
        let new_id = host.mount_home(&current, button()).unwrap();
        assert!(host
            .commit(&old, new_id, &[json!(["remove", 1, 2])])
            .is_err());
        assert_eq!(host.route(new_id, 1, 2, "click").unwrap(), &current);

        core.uninstall("shell", DataPolicy::Retain).unwrap();
        drop(core);
        let mut core = Core::open(dir.path()).unwrap();
        let reinstalled = install(&mut core);
        assert_eq!(core.presentation().desired_skin(&reinstalled), None);
        assert_eq!(core.presentation().skin(), Skin::Columns);
    }
}
