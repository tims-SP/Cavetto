//! Opt-in Native ingress for signed Board and Save v1 receiver releases.
//! The normal bundled workspace keeps its fixed roles. This assembly API
//! is for a trusted Host supplying independently approved inputs.
use crate::{bundled_manifest, sha256_hex, Bundle, Core, Feature, Manifest, MountId, Operation,
    Runtime, Subject, Target, APPS, BOARD, FILES};
use cavetto_core::package::Source;
use cavetto_scene_mutation::SceneProducer;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const VERSION: u32 = 1;
const MAX_RECEIVERS: usize = 8;
const UNAVAILABLE: &str = "selected Save receiver is unavailable";

/// A complete Core envelope and its independent publisher pin. The caller
/// must obtain the key from its existing trusted policy, not from the package.
pub struct SignedRelease<'a> {
    pub bytes: &'a [u8],
    pub trust: Source<'a>,
}

struct Release<'a> {
    manifest: Manifest,
    payload: &'a [u8],
    script: &'a str,
}

impl<'a> Release<'a> {
    fn verify(input: SignedRelease<'a>) -> Result<Self, String> {
        if !matches!(&input.trust, Source::Ed25519 { .. }) {
            return Err("mounted Save releases require a pinned publisher signature".into());
        }
        let (manifest, payload) = Manifest::inspect(input.bytes, input.trust)?;
        let script = std::str::from_utf8(payload).map_err(|_| "invalid Foundation JavaScript payload")?;
        Ok(Self { manifest, payload, script })
    }

    fn check_installation(&self, core: &Core) -> Result<(), String> {
        let app = &self.manifest.app;
        if core.manifest(app)? != self.manifest
            || !core.install_status(app).map_err(|e| e.to_string())?
                .is_some_and(|status| status.enabled && !status.needs_confirmation)
            || core.subject(app).is_ok()
        {
            return Err(format!("verified release must be installed, stable, and stopped: {app}"));
        }
        Ok(())
    }

    fn activate(&self, core: &mut Core, runtime: &mut Runtime) -> Result<Endpoint, String> {
        self.check_installation(core)?;
        let manifest = &self.manifest;
        let subject = core.activate(&manifest.app, |release| {
            if release.publisher != manifest.publisher
                || release.version != manifest.version
                || release.schema != manifest.schema
                || release.artifact != self.payload
            {
                return Err("installed release does not match the verified mount input".into());
            }
            Ok(())
        })?;
        let mut target = None;
        let result = (|| {
            if !core.matches_active_package(&subject, manifest, self.payload)? {
                return Err("active release does not match the verified mount input".into());
            }
            let bundle = Bundle::from_trusted_manifest(
                &json!({
                    "artifact_id": format!("{}:release", manifest.app),
                    "artifact_digest": sha256_hex(self.payload),
                    "installation": subject.installation(),
                    "version": manifest.version
                }).to_string(),
                self.script.to_owned(),
            )?;
            let worker = runtime.activate_in_sandbox(bundle, &[], core.app_sandbox_dir(&manifest.app)?)?;
            target = Some(worker);
            let vm = runtime.subject(worker)?.clone();
            let scene = runtime.scene(worker)?.clone();
            if scene.root_id().is_none() {
                return Err("verified Save role has no mounted scene root".into());
            }
            let producer = scene.producer();
            let mount = core.presentation().mount(&subject, scene, true)?;
            Ok(Endpoint { subject: subject.clone(), vm, target: worker, mount, producer })
        })();
        if result.is_err() {
            core.close(subject.app());
            if let Some(target) = target {
                let _ = runtime.close(target);
            }
        }
        result
    }
}

/// Verified, bounded launch inputs for a Board and its named receivers. The
/// Board publisher pin is supplied separately from the receiver pins.
pub struct SaveMountInputs<'a> {
    board: Release<'a>,
    receivers: Vec<Release<'a>>,
}

impl<'a> SaveMountInputs<'a> {
    /// Verify all inputs before starting any workers. The Board must declare
    /// exactly this receiver set via its existing Save v1 dependency.
    pub fn verify(board: SignedRelease<'a>, receivers: Vec<SignedRelease<'a>>) -> Result<Self, String> {
        if receivers.is_empty() || receivers.len() > MAX_RECEIVERS {
            return Err("invalid mounted Save receiver count".into());
        }
        let board = Release::verify(board)?;
        let mut expected = bundled_manifest(APPS[BOARD])?;
        expected.version = board.manifest.version;
        let edge = board.manifest.dependencies.first().ok_or("missing Board Save dependency")?;
        expected.dependencies[0].alternatives.clone_from(&edge.alternatives);
        if board.manifest != expected {
            return Err("unsupported Board Save declaration".into());
        }
        let declared: BTreeSet<_> = std::iter::once(edge.provider.as_str())
            .chain(edge.alternatives.iter().map(String::as_str)).collect();
        let receivers: Vec<_> = receivers.into_iter().map(Release::verify).collect::<Result<_, _>>()?;
        let mut supplied = BTreeSet::new();
        for release in &receivers {
            let manifest = &release.manifest;
            if manifest.schema != 1 || manifest.provides != [Feature::new(Operation::Save, VERSION)]
                || manifest.capabilities != ["file.picker"] || !manifest.dependencies.is_empty()
                || manifest.app == "shell-deck"
                || (manifest.app != APPS[FILES] && APPS.contains(&manifest.app.as_str()))
            {
                return Err("unsupported mounted Save receiver declaration".into());
            }
            if !supplied.insert(manifest.app.as_str()) {
                return Err("duplicate mounted Save receiver".into());
            }
        }
        if declared != supplied {
            return Err("mounted Save inputs do not match the Board declaration".into());
        }
        Ok(Self { board, receivers })
    }

    /// Mount already-installed, matching releases in one Core and Runtime.
    /// Installation and publisher approval remain with the trusted Host.
    /// No invocation or destination grant is issued here.
    pub fn activate(self, core: &mut Core, runtime: &mut Runtime) -> Result<MountedSaveInputs, String> {
        self.board.check_installation(core)?;
        for release in &self.receivers {
            release.check_installation(core)?;
        }
        let board = self.board.activate(core, runtime)?;
        let mut mounts = MountedSaveInputs { board, receivers: Vec::new() };
        for release in &self.receivers {
            let receiver = match release.activate(core, runtime) {
                Ok(receiver) => receiver,
                Err(error) => {
                    mounts.close(core, runtime);
                    return Err(error);
                }
            };
            mounts.receivers.push(receiver);
            let provider = &mounts.receivers.last().expect("just inserted").subject;
            if let Err(error) = core.resolve_selected_dependency(
                &mounts.board.subject, Operation::Save, VERSION, provider,
            ) {
                mounts.close(core, runtime);
                return Err(error);
            }
        }
        Ok(mounts)
    }
}

struct Endpoint {
    subject: Subject,
    vm: Subject,
    target: Target,
    mount: MountId,
    producer: SceneProducer,
}

impl Endpoint {
    fn live(&self, core: &Core, runtime: &Runtime) -> bool {
        self.subject.is_live()
            && core.subject(self.subject.app()).as_ref().is_ok_and(|subject| *subject == self.subject)
            && runtime.subject(self.target).is_ok_and(|vm| vm == &self.vm)
            && runtime.scene(self.target).is_ok_and(|scene| self.producer.owns(scene) && scene.root_id().is_some())
            && core.presentation_state().scene(self.mount).is_ok_and(|scene|
                self.producer.owns(scene) && scene.root_id().is_some())
    }

    fn close(self, core: &mut Core, runtime: &mut Runtime) {
        // A numeric Runtime target or an app ID alone is not an ownership
        // proof. A caller may present the wrong Runtime or Core at teardown.
        if core.subject(self.subject.app()).as_ref().is_ok_and(|subject| *subject == self.subject) {
            core.close(self.subject.app());
        }
        if runtime.subject(self.target).is_ok_and(|vm| vm == &self.vm)
            || runtime.scene(self.target).is_ok_and(|scene| self.producer.owns(scene))
        {
            let _ = runtime.close(self.target);
        }
    }
}

/// Native presentation endpoints. These are not exposed to app scripts.
#[must_use = "close the mounts when the owning workspace ends"]
pub struct MountedSaveInputs {
    board: Endpoint,
    receivers: Vec<Endpoint>,
}

/// Native-only handle for composing a verified surface and routing input.
pub struct SaveSurface<'a> {
    pub subject: &'a Subject,
    pub target: Target,
    pub mount: MountId,
}

impl Endpoint {
    fn surface(&self) -> SaveSurface<'_> {
        SaveSurface { subject: &self.subject, target: self.target, mount: self.mount }
    }
}

/// One Save row for the existing Apps `workspace.access.links` projection.
/// It contains no executable handle, private identifier or authorization.
#[derive(Serialize)]
pub struct SaveLink<'a> {
    capability: &'static str,
    version: u32,
    caller: &'a str,
    provider: &'a str,
    choice: [u8; 32],
    allowed: bool,
    confirming: bool,
}

/// Opaque Native review binding. Beginning or completing review does not
/// grant anything; only a trusted Host can apply the invocation approval.
pub struct SaveReview {
    receiver: Subject,
    choice: [u8; 32],
}

impl MountedSaveInputs {
    fn choice(&self, core: &mut Core, receiver: &Endpoint) -> [u8; 32] {
        let approval = core.exchange().save_epoch(&self.board.subject, &receiver.subject);
        Sha256::new()
            .chain_update(b"foundation-save-mount-choice-v1")
            .chain_update(self.board.subject.generation())
            .chain_update(self.board.vm.generation())
            .chain_update(receiver.subject.generation())
            .chain_update(receiver.vm.generation())
            .chain_update(approval.unwrap_or_default())
            .finalize()
            .into()
    }

    /// Project actual verified mounts to the existing Apps wire shape.
    /// Review state disappears when its exact choice is no longer live.
    pub fn access_links(
        &self, core: &mut Core, runtime: &Runtime, review: Option<&SaveReview>,
    ) -> Vec<SaveLink<'_>> {
        self.receivers.iter().filter_map(|receiver| {
            self.resolve(core, runtime, &receiver.subject).ok()?;
            let choice = self.choice(core, receiver);
            let allowed = core.exchange().has_grant(
                &self.board.subject, &receiver.subject, Operation::Save, VERSION,
            );
            Some(SaveLink {
                capability: "save",
                version: VERSION,
                caller: self.board.subject.app(),
                provider: receiver.subject.app(),
                choice,
                allowed,
                confirming: !allowed && review.is_some_and(|review| {
                    review.receiver == receiver.subject && review.choice == choice
                }),
            })
        }).collect()
    }

    /// Bind a Native review to one currently shown, unapproved choice.
    pub fn begin_review(
        &self, core: &mut Core, runtime: &Runtime, choice: [u8; 32],
    ) -> Result<SaveReview, String> {
        let mut matches = self.receivers.iter().filter(|receiver| {
            self.resolve(core, runtime, &receiver.subject).is_ok()
                && self.choice(core, receiver) == choice
                && !core.exchange().has_grant(
                    &self.board.subject, &receiver.subject, Operation::Save, VERSION,
                )
        });
        let receiver = matches.next().ok_or(UNAVAILABLE)?;
        if matches.next().is_some() { return Err(UNAVAILABLE.into()); }
        Ok(SaveReview { receiver: receiver.subject.clone(), choice })
    }

    /// Resolve the reviewed subject after separately authenticating the
    /// confirmation gesture. The returned surface still carries no grant.
    pub fn finish_review(
        &self, core: &mut Core, runtime: &Runtime, review: SaveReview,
    ) -> Result<SaveSurface<'_>, String> {
        let current = self.begin_review(core, runtime, review.choice)?;
        if current.receiver != review.receiver { return Err(UNAVAILABLE.into()); }
        self.resolve(core, runtime, &current.receiver)
    }

    /// Get the Board surface for native composition.
    pub fn board(&self, core: &Core, runtime: &Runtime) -> Result<SaveSurface<'_>, String> {
        if self.board.live(core, runtime) { Ok(self.board.surface()) } else { Err(UNAVAILABLE.into()) }
    }

    /// Return exact live candidates that still match the Board declaration.
    /// The Host must review a selection before issuing any grants.
    pub fn candidates(&self, core: &Core, runtime: &Runtime) -> Vec<SaveSurface<'_>> {
        self.receivers.iter().filter_map(|receiver| {
            self.resolve(core, runtime, &receiver.subject).ok()
        }).collect()
    }

    /// Resolve only the selected live receiver. A missing or retired subject
    /// cannot fall back to the preferred provider or a new generation.
    pub fn resolve(&self, core: &Core, runtime: &Runtime, selected: &Subject) -> Result<SaveSurface<'_>, String> {
        let receiver = self.receivers.iter()
            .find(|receiver| &receiver.subject == selected)
            .filter(|receiver| self.board.live(core, runtime) && receiver.live(core, runtime))
            .ok_or(UNAVAILABLE)?;
        core.resolve_selected_dependency(&self.board.subject, Operation::Save, VERSION, &receiver.subject)
            .map_err(|_| UNAVAILABLE)?;
        Ok(receiver.surface())
    }

    /// End all workers and Core subjects created by this assembly.
    pub fn close(self, core: &mut Core, runtime: &mut Runtime) {
        for receiver in self.receivers {
            receiver.close(core, runtime);
        }
        self.board.close(core, runtime);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{activate_core_app, install_bundled, save::queue_save, Folder, READER};
    use cavetto_core::tasks::Status;
    use ring::{rand::SystemRandom, signature::{Ed25519KeyPair, KeyPair}};
    use std::{fs, path::PathBuf, time::Duration};

    struct SignedPackage {
        publisher: String,
        key: Vec<u8>,
        bytes: Vec<u8>,
        signature: Vec<u8>,
    }

    impl SignedPackage {
        fn pack(manifest: &Manifest, artifact: &[u8]) -> Result<Self, String> {
            let random = SystemRandom::new();
            let document = Ed25519KeyPair::generate_pkcs8(&random).map_err(|_| "test signing key")?;
            let signer = Ed25519KeyPair::from_pkcs8(document.as_ref()).map_err(|_| "test signer")?;
            let bytes = manifest.pack(artifact)?;
            let signature = signer.sign(&bytes).as_ref().to_vec();
            Ok(Self {
                publisher: manifest.publisher.clone(),
                key: signer.public_key().as_ref().to_vec(),
                bytes,
                signature,
            })
        }

        fn release(&self) -> SignedRelease<'_> {
            SignedRelease {
                bytes: &self.bytes,
                trust: Source::Ed25519 {
                    publisher: &self.publisher,
                    public_key: &self.key,
                    signature: &self.signature,
                },
            }
        }

        fn install(&self, core: &mut Core) -> Result<(), String> {
            let release = self.release();
            core.import_from(release.bytes, release.trust)?;
            Ok(())
        }
    }

    fn declarations() -> Result<(Manifest, Manifest, Manifest), String> {
        let mut board = bundled_manifest(APPS[BOARD])?;
        let first = bundled_manifest(APPS[FILES])?;
        let mut second = first.clone();
        second.app = "org.example.archive".into();
        second.publisher = "archive publisher test pin".into();
        board.dependencies[0].alternatives.push(second.app.clone());
        Ok((board, first, second))
    }

    #[test]
    fn signed_save_inputs_refuse_missing_duplicate_and_undeclared_receivers() -> Result<(), String> {
        let (board, first, second) = declarations()?;
        let board = SignedPackage::pack(&board, b"void 0;")?;
        let a = SignedPackage::pack(&first, b"void 0;")?;
        let b = SignedPackage::pack(&second, b"void 0;")?;
        assert!(SaveMountInputs::verify(board.release(), vec![a.release(), b.release()]).is_ok());
        assert!(SaveMountInputs::verify(board.release(), vec![a.release()]).is_err());
        assert!(SaveMountInputs::verify(board.release(), vec![a.release(), a.release()]).is_err());
        let mut other = second.clone();
        other.app = "org.example.other".into();
        let other = SignedPackage::pack(&other, b"void 0;")?;
        assert!(SaveMountInputs::verify(board.release(), vec![a.release(), other.release()]).is_err());
        let pin = sha256_hex(&b.bytes);
        let unsigned = SignedRelease { bytes: &b.bytes, trust: Source::Sha256(&pin) };
        assert!(SaveMountInputs::verify(board.release(), vec![a.release(), unsigned]).is_err());
        let wrong_key = SignedRelease {
            bytes: &b.bytes,
            trust: Source::Ed25519 { publisher: &b.publisher, public_key: &a.key, signature: &b.signature },
        };
        assert!(SaveMountInputs::verify(board.release(), vec![a.release(), wrong_key]).is_err());
        let mut no_picker = second;
        no_picker.capabilities.clear();
        let invalid = SignedPackage::pack(&no_picker, b"void 0;")?;
        assert!(SaveMountInputs::verify(board.release(), vec![a.release(), invalid.release()]).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires same-version Board and Files release JavaScript"]
    fn two_signed_files_mounts_keep_the_selected_subject_through_save_and_revoke() -> Result<(), String> {
        let dist = PathBuf::from(std::env::var("CAVETTO_TEST_SAVE_MOUNTS_DIST").map_err(|e| e.to_string())?);
        let board_js = fs::read(dist.join("staging-board.js")).map_err(|e| e.to_string())?;
        let files_js = fs::read(dist.join("file-manager.js")).map_err(|e| e.to_string())?;
        let (board, first, second) = declarations()?;
        let board = SignedPackage::pack(&board, &board_js)?;
        let first = SignedPackage::pack(&first, &files_js)?;
        let second = SignedPackage::pack(&second, &files_js)?;
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open(dir.path())?;
        let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(10))?;
        let verified = || SaveMountInputs::verify(board.release(), vec![first.release(), second.release()]);
        // A verified input is not an install, and doesn't autostart a role.
        assert!(verified()?.activate(&mut core, &mut runtime).is_err());
        board.install(&mut core)?;
        first.install(&mut core)?;
        second.install(&mut core)?;

        let mounts = verified()?.activate(&mut core, &mut runtime)?;
        let caller = mounts.board(&core, &runtime)?.subject.clone();
        let candidates = mounts.candidates(&core, &runtime);
        assert_eq!(candidates.len(), 2);
        assert_ne!(candidates[0].mount, candidates[1].mount);
        assert_ne!(candidates[0].target, candidates[1].target);
        let a = candidates[0].subject.clone();
        let b = candidates[1].subject.clone();
        assert_ne!(a.installation(), b.installation());
        assert_ne!(a.generation(), b.generation());
        assert_ne!(core.data_dir(&a)?, core.data_dir(&b)?);
        assert_eq!(core.resolve_dependency(&caller, Operation::Save, VERSION)?, a);
        assert!(!core.exchange().has_grant(&caller, &a, Operation::Save, VERSION));
        assert!(!core.exchange().has_grant(&caller, &b, Operation::Save, VERSION));

        let frame = |mounts: &MountedSaveInputs, core: &mut Core, runtime: &Runtime, review: Option<&SaveReview>| {
            json!({"workspace":{"access":{"available":true,"links":mounts.access_links(core, runtime, review)}}})
        };
        let choice_at = |frame: &serde_json::Value, index: usize| -> [u8; 32] {
            serde_json::from_value(frame["workspace"]["access"]["links"][index]["choice"].clone()).unwrap()
        };
        let ready = frame(&mounts, &mut core, &runtime, None);
        let rows = ready["workspace"]["access"]["links"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["provider"], a.app());
        assert_eq!(rows[1]["provider"], b.app());
        let a_choice = choice_at(&ready, 0);
        let b_choice = choice_at(&ready, 1);
        assert_ne!(a_choice, b_choice);
        let review = mounts.begin_review(&mut core, &runtime, b_choice)?;
        let reviewing = frame(&mounts, &mut core, &runtime, Some(&review));
        assert_eq!(reviewing["workspace"]["access"]["links"][0]["confirming"], false);
        assert_eq!(reviewing["workspace"]["access"]["links"][1]["confirming"], true);

        install_bundled(&mut core, APPS[READER])?;
        let reader = activate_core_app(&mut core, APPS[READER])?;
        core.exchange().grant(&reader, &caller, Operation::Collect, VERSION)?;
        let bytes = b"Only the explicitly confirmed recipient receives this content";
        let resource = core.exchange().publish(&reader, "article", bytes.to_vec())?;
        let lease = core.exchange().collect(&reader, &caller, &resource, Duration::from_secs(10))?;
        let selected = mounts.finish_review(&mut core, &runtime, review)?.subject.clone();
        assert_eq!(selected, b);
        // Trusted Host approval is supplied explicitly, as in the Core
        // package integration tests. Mounting or discovery grants nothing.
        assert!(core.exchange().delegate_save(&reader, &lease, &selected).is_err());
        core.exchange().grant(&caller, &selected, Operation::Save, VERSION)?;
        let approved = frame(&mounts, &mut core, &runtime, None);
        let approved_choice = choice_at(&approved, 1);
        assert_eq!(approved["workspace"]["access"]["links"][1]["allowed"], true);
        assert_ne!(approved_choice, b_choice);
        core.exchange().delegate_save(&reader, &lease, &selected)?;
        assert!(core.exchange().request_save(&caller, &a, &lease).is_err());
        let accepted = core.exchange().request_save(&caller, &selected, &lease)?;
        let stale = core.exchange().request_save(&caller, &selected, &lease)?;
        let stale_peer = core.exchange().request_save(&caller, &selected, &lease)?;
        let data = core.exchange().accept_save(&selected, accepted)?;
        let storage = core.hold_app_storage(&caller, ())?;
        let home = core.home_root().to_owned();
        fs::create_dir_all(&home).map_err(|error| error.to_string())?;
        let (id, file) = queue_save(&mut core, &caller, &selected, storage, &home, Folder::Documents, data)?;
        let saved = core.tasks().watch(&b, &id)?.wait(Duration::from_secs(10))?;
        assert!(matches!(saved.status, Status::Succeeded(_)));
        assert_eq!(fs::read(home.join(file)).unwrap(), bytes);
        assert_eq!(core.tasks().history(&b)?.len(), 1);
        assert!(core.tasks().history(&a)?.is_empty());
        assert!(core.data_dir(&b)?.join("last-save.json").is_file());
        assert!(!core.data_dir(&a)?.join("last-save.json").exists());

        core.exchange().revoke(&caller, &selected, Operation::Save, VERSION);
        assert!(core.exchange().accept_save(&b, stale).is_err());
        assert!(core.exchange().accept_save(&a, stale_peer).is_err());
        let revoked = frame(&mounts, &mut core, &runtime, None);
        assert_eq!(revoked["workspace"]["access"]["links"][1]["provider"], b.app());
        assert_eq!(revoked["workspace"]["access"]["links"][1]["allowed"], false);
        assert_eq!(revoked["workspace"]["access"]["links"][1]["confirming"], false);
        assert_eq!(choice_at(&revoked, 0), a_choice);
        let revoked_choice = choice_at(&revoked, 1);
        assert_ne!(revoked_choice, approved_choice);
        assert_ne!(revoked_choice, b_choice);
        assert!(mounts.begin_review(&mut core, &runtime, approved_choice).is_err());
        let old_review = mounts.begin_review(&mut core, &runtime, revoked_choice)?;
        // Granting again on the same mount must not restore any old token.
        core.exchange().grant(&caller, &b, Operation::Save, VERSION)?;
        let regranted = frame(&mounts, &mut core, &runtime, None);
        assert_eq!(regranted["workspace"]["access"]["links"][1]["allowed"], true);
        assert_ne!(choice_at(&regranted, 1), revoked_choice);
        core.exchange().revoke(&caller, &b, Operation::Save, VERSION);
        assert!(mounts.finish_review(&mut core, &runtime, old_review).is_err());
        let after_cycle = frame(&mounts, &mut core, &runtime, None);
        assert_ne!(choice_at(&after_cycle, 1), revoked_choice);
        let unseen_review = mounts.begin_review(&mut core, &runtime, choice_at(&after_cycle, 1))?;
        core.exchange().grant(&caller, &b, Operation::Save, VERSION)?;
        core.exchange().revoke(&caller, &b, Operation::Save, VERSION);
        assert!(mounts.finish_review(&mut core, &runtime, unseen_review).is_err());
        println!("Board/Files Apps frames: ready={ready}, reviewed={reviewing}, granted={approved}, revoked={revoked}, regranted={regranted}");
        assert!(core.close(b.app()));
        assert!(mounts.resolve(&core, &runtime, &b).is_err());
        assert_eq!(mounts.candidates(&core, &runtime).len(), 1);
        assert_eq!(mounts.candidates(&core, &runtime)[0].subject, &a);

        // The other receiver works only after its own approval and delegation.
        let selected = mounts.resolve(&core, &runtime, &a)?.subject.clone();
        core.exchange().grant(&caller, &selected, Operation::Save, VERSION)?;
        core.exchange().delegate_save(&reader, &lease, &selected)?;
        let request = core.exchange().request_save(&caller, &selected, &lease)?;
        let data = core.exchange().accept_save(&selected, request)?;
        let storage = core.hold_app_storage(&caller, ())?;
        let (id, file) = queue_save(&mut core, &caller, &selected, storage, &home, Folder::Archive, data)?;
        assert!(matches!(core.tasks().watch(&a, &id)?.wait(Duration::from_secs(10))?.status, Status::Succeeded(_)));
        assert_eq!(fs::read(home.join(file)).unwrap(), bytes);
        assert_eq!(core.tasks().history(&a)?.len(), 1);

        mounts.close(&mut core, &mut runtime);
        assert!(!a.is_live());
        assert!(!caller.is_live());
        let replacement = verified()?.activate(&mut core, &mut runtime)?;
        let new_frame = frame(&replacement, &mut core, &runtime, None);
        let new_candidates = replacement.candidates(&core, &runtime);
        assert_eq!(new_candidates[1].subject.app(), b.app());
        assert_eq!(new_candidates[1].subject.installation(), b.installation());
        assert_ne!(new_candidates[1].subject.generation(), b.generation());
        assert_ne!(choice_at(&new_frame, 1), choice_at(&after_cycle, 1));
        assert!(replacement.begin_review(&mut core, &runtime, revoked_choice).is_err());
        assert!(replacement.resolve(&core, &runtime, &b).is_err());
        replacement.close(&mut core, &mut runtime);
        Ok(())
    }
}
