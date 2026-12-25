//! Opt-in Native ingress for signed Board and Save v1 receiver releases.
//! The normal bundled workspace keeps its fixed roles. This assembly API
//! is for a trusted Host supplying independently approved inputs.
use crate::{bundled_manifest, Bundle, Core, Feature, Manifest, MountId, Operation,
    Runtime, Subject, Target, APPS, BOARD, FILES};
use cavetto_core::package::Source;
use cavetto_scene_mutation::SceneProducer;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const VERSION: u32 = 1;
/// Bound the receiver set before the host reads any release archives.
pub const MAX_RECEIVERS: usize = 8;
const UNAVAILABLE: &str = "selected Save receiver is unavailable";

/// A complete Core envelope and its independent publisher pin. The caller
/// must obtain the key from its existing trusted policy, not from the package.
pub struct SignedRelease<'a> {
    pub bytes: &'a [u8],
    pub trust: Source<'a>,
}

impl<'a> SignedRelease<'a> {
    fn publisher_source(&self) -> Result<Source<'a>, String> {
        let Source::Ed25519 { publisher, public_key, signature } = &self.trust else {
            return Err("mounted Save releases require a pinned publisher signature".into());
        };
        Ok(Source::Ed25519 { publisher, public_key, signature })
    }
}

struct Release<'a> {
    manifest: Manifest,
    signed: SignedRelease<'a>,
}

impl<'a> Release<'a> {
    fn verify(input: SignedRelease<'a>) -> Result<Self, String> {
        let (manifest, payload) = Manifest::inspect(input.bytes, input.publisher_source()?)?;
        std::str::from_utf8(payload).map_err(|_| "invalid Foundation JavaScript payload")?;
        Ok(Self { manifest, signed: input })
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
        let launch = core.begin_verified_mount(self.signed.bytes, self.signed.publisher_source()?)?;
        let bundle = Bundle::from_trusted_manifest(&launch.manifest_json(), launch.source.clone())?;
        let target = runtime.activate_signed_app(bundle, launch.clone())?;
        let subject = match runtime
            .generation(target)
            .and_then(|generation| core.register_verified_mount(&launch, generation))
        {
            Ok(subject) => subject,
            Err(error) => {
                let _ = runtime.close(target);
                return Err(error);
            }
        };

        let result = (|| {
            let scene = runtime.scene(target)?.clone();
            if scene.root_id().is_none() {
                return Err("verified Save role has no mounted scene root".into());
            }
            let producer = scene.producer();
            let mount = core.presentation().mount(&subject, scene, true)?;
            Ok(Endpoint { subject: subject.clone(), vm: subject.clone(), target, mount, producer })
        })();
        if result.is_err() {
            core.close(subject.app());
            let _ = runtime.close(target);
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
    fn held(&self, core: &Core) -> bool {
        self.subject.is_live()
            && self.vm.is_live()
            && core.subject(self.subject.app()).as_ref().is_ok_and(|subject| *subject == self.subject)
            && core.presentation_state().scene(self.mount).is_ok_and(|scene|
                self.producer.owns(scene) && scene.root_id().is_some())
    }

    fn live(&self, core: &Core, runtime: &Runtime) -> bool {
        self.held(core)
            && runtime.subject(self.target).is_ok_and(|vm| vm == &self.vm)
            && runtime.scene(self.target).is_ok_and(|scene| self.producer.owns(scene) && scene.root_id().is_some())
    }

    fn close(self, core: &mut Core, runtime: &mut Runtime) {
        // A numeric Runtime target or an app ID alone is not an ownership
        // proof. A caller may present the wrong Runtime or Core at teardown.
        let owns_live_subject = core.subject(self.subject.app()).as_ref()
            .is_ok_and(|subject| *subject == self.subject);
        // A retired Runtime generation is hidden by Core::subject. Its exact
        // presentation mount still identifies the Core that registered it.
        if owns_live_subject || (!self.subject.is_live() && core.presentation().unmount(self.mount)) {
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
    pub(super) provider: &'a str,
    // Release identity for this candidate, independent of the active Files slot.
    #[serde(rename = "releaseVersion")]
    release_version: u64,
    generation: String,
    choice: [u8; 32],
    allowed: bool,
    pub(super) confirming: bool,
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
        self.project_links(core, Some(runtime), review)
    }

    pub(super) fn held_access_links(
        &self, core: &mut Core, review: Option<&SaveReview>,
    ) -> Vec<SaveLink<'_>> {
        self.project_links(core, None, review)
    }

    fn project_links(
        &self, core: &mut Core, runtime: Option<&Runtime>, review: Option<&SaveReview>,
    ) -> Vec<SaveLink<'_>> {
        self.receivers.iter().filter_map(|receiver| {
            self.resolve_held(core, &receiver.subject).ok()?;
            if let Some(runtime) = runtime {
                self.resolve(core, runtime, &receiver.subject).ok()?;
            }
            let choice = self.choice(core, receiver);
            let allowed = core.exchange().has_grant(
                &self.board.subject, &receiver.subject, Operation::Save, VERSION,
            );
            Some(SaveLink {
                capability: "save",
                version: VERSION,
                caller: self.board.subject.app(),
                provider: receiver.subject.app(),
                release_version: receiver.vm.version(),
                generation: receiver.vm.generation().chars().take(8).collect(),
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
        let review = self.begin_held_review(core, choice)?;
        self.resolve(core, runtime, &review.receiver)?;
        Ok(review)
    }

    pub(super) fn begin_held_review(
        &self, core: &mut Core, choice: [u8; 32],
    ) -> Result<SaveReview, String> {
        let mut matches = self.receivers.iter().filter(|receiver| {
            self.resolve_held(core, &receiver.subject).is_ok()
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
        let selected = self.held_review_subject(core, &review)?;
        self.resolve(core, runtime, &selected)
    }

    pub(super) fn held_review_subject(
        &self, core: &mut Core, review: &SaveReview,
    ) -> Result<Subject, String> {
        let current = self.begin_held_review(core, review.choice)?;
        if current.receiver != review.receiver { return Err(UNAVAILABLE.into()); }
        Ok(current.receiver)
    }

    pub(super) fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        std::iter::once(self.board.target).chain(self.receivers.iter().map(|entry| entry.target))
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
        self.resolve_held(core, &receiver.subject)
    }

    fn resolve_held(&self, core: &Core, selected: &Subject) -> Result<SaveSurface<'_>, String> {
        let receiver = self.receivers.iter()
            .find(|receiver| &receiver.subject == selected)
            .filter(|receiver| self.board.held(core) && receiver.held(core))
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
    mod registered;

    use super::*;
    use crate::{activate_core_app, install_bundled, save::queue_save, sha256_hex, Folder, READER};
    use serde_json::json;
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
    fn mounted_execution_uses_its_runtime_generation_and_releases_on_empty_scene() -> Result<(), String> {
        let (_, mut files, other) = declarations()?;
        files.app = "org.example.save-mounted".into();
        let script = br#"
            cavettoEmit(JSON.stringify([["create", 1, "fragment", "", ""]]));
        "#;
        let live = SignedPackage::pack(&files, script)?;
        let empty = SignedPackage::pack(&other, b"void 0;")?;
        let profile = tempfile::tempdir().map_err(|error| error.to_string())?;
        let mut core = Core::open(profile.path())?;
        let mut runtime = Runtime::new(profile.path().join("vm"), Duration::from_secs(10))?;
        live.install(&mut core)?;
        empty.install(&mut core)?;

        let endpoint = Release::verify(live.release())?.activate(&mut core, &mut runtime)?;
        assert_eq!(core.subject(&files.app)?, endpoint.subject);
        assert_eq!(runtime.subject(endpoint.target)?, &endpoint.subject);
        assert!(endpoint.live(&core, &runtime));

        let error = Release::verify(empty.release())?.activate(&mut core, &mut runtime)
            .err().ok_or("a mount without a Scene unexpectedly succeeded")?;
        assert_eq!(error, "verified Save role has no mounted scene root");
        assert!(core.subject(&other.app).is_err());
        let retry = core.begin_verified_mount(&empty.bytes, empty.release().trust)?;
        assert!(!retry.needs_confirmation);
        assert!(endpoint.live(&core, &runtime));

        let target = endpoint.target;
        runtime.close(target)?;
        endpoint.close(&mut core, &mut runtime);
        assert!(core.subject(&files.app).is_err());
        assert!(runtime.subject(target).is_err());
        assert!(core.begin_verified_mount(&live.bytes, live.release().trust).is_ok());
        Ok(())
    }

    #[test]
    fn staged_release_rejects_a_different_envelope_before_launch() -> Result<(), String> {
        let (manifest, _, _) = declarations()?;
        let original = SignedPackage::pack(&manifest, b"void 0;")?;
        let replacement = SignedPackage::pack(&manifest, b"void 1;")?;
        let mut release = Release::verify(original.release())?;
        let profile = tempfile::tempdir().map_err(|error| error.to_string())?;
        let mut core = Core::open(profile.path())?;
        original.install(&mut core)?;
        release.signed.bytes = &replacement.bytes;
        let mut runtime = Runtime::new(profile.path().join("vm"), Duration::from_secs(10))?;
        assert!(release.activate(&mut core, &mut runtime).is_err());
        assert!(core.subject(&manifest.app).is_err());
        let launch = core.begin_verified_mount(&original.bytes, original.release().trust)?;
        assert!(!launch.needs_confirmation);
        Ok(())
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
    #[test]
    #[ignore = "requires same-version Board and Files release JavaScript"]
    fn workspace_apps_binds_the_signed_receiver_through_save_and_revoke() -> Result<(), String> {
        use crate::{
            permissions::{dashboard_sources, gesture}, provider_access::Link,
            Action, DesktopContext, DesktopRequest, Receipt, StorageSpaces, Workspace,
        };
        let dist = PathBuf::from(std::env::var("CAVETTO_TEST_SAVE_MOUNTS_DIST").map_err(|e| e.to_string())?);
        let read = |name: &str| fs::read(dist.join(name)).map_err(|e| e.to_string());
        let (board, a, b) = declarations()?;
        let b_id = b.app.clone();
        let board = SignedPackage::pack(&board, &read("staging-board.js")?)?;
        let files = read("file-manager.js")?;
        let a = SignedPackage::pack(&a, &files)?;
        let b = SignedPackage::pack(&b, &files)?;
        let dir = tempfile::tempdir().unwrap();
        let spaces = StorageSpaces::unified(dir.path());
        {
            let mut core = Core::open_spaces(spaces.clone())?;
            board.install(&mut core)?;
            a.install(&mut core)?;
            b.install(&mut core)?;
        }
        let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(10))?;
        let start = |runtime: &mut Runtime| {
            let verified = SaveMountInputs::verify(board.release(), vec![a.release(), b.release()])?;
            let mut app = Workspace::start_with_save_mount_inputs(runtime, dashboard_sources(), spaces.clone(), verified)?;
            app.set_desktop_context(runtime, DesktopContext {
                platform: "linux".into(), provider_access_available: true, ..DesktopContext::default()
            })?;
            Ok::<_, String>(app)
        };
        let send = |app: &mut Workspace, runtime: &mut Runtime, button: &str, action| {
            app.dispatch(runtime, &[gesture(app, button, action)])
        };
        let access = |app: &mut Workspace, runtime: &mut Runtime, capability: &str, verb: &str, change| {
            send(app, runtime, &format!("provider-{capability}-{verb}"), json!({
                "action":"provider_access", "capability":capability, "change":change,
            }))?;
            match app.take_desktop_request() {
                Some(DesktopRequest::ProviderAccess(request)) => Ok(request),
                _ => Err("missing native Apps access request".to_owned()),
            }
        };
        let navigate = |app: &mut Workspace, runtime: &mut Runtime, section: &str| {
            send(app, runtime, &format!("nav-{section}"), json!({"action":"workspace","section":section}))
        };
        let frame = |app: &mut Workspace, runtime: &Runtime| app.workspace_state(runtime)["access"].clone();
        let row = |frame: &serde_json::Value, id: &str| {
            frame["links"].as_array().unwrap().iter().find(|row|
                row["capability"] == "save" && row["provider"] == id
            ).unwrap().clone()
        };
        let mut app = start(&mut runtime)?;
        let a = app.apps[&FILES].subject.clone();
        let b = app.core.subject(&b_id)?;
        let caller = app.apps[&BOARD].subject.clone();
        navigate(&mut app, &mut runtime, "apps")?;
        let ready = frame(&mut app, &runtime);
        let choice = row(&ready, b.app())["choice"].clone();
        assert_eq!(row(&ready, a.app())["allowed"], false);
        assert_eq!(row(&ready, b.app())["allowed"], false);
        assert_ne!(row(&ready, a.app())["choice"], choice);
        let select = access(&mut app, &mut runtime, "save", "allow", json!({"select":choice}))?;
        assert_eq!(select.provider(), b.app());
        app.apply_provider_access(&mut runtime, select)?;
        let review = frame(&mut app, &runtime);
        assert_eq!(row(&review, b.app())["confirming"], true);
        assert_eq!(row(&review, a.app())["confirming"], false);
        let confirm = access(&mut app, &mut runtime, "save", "confirm", json!("confirm"))?;
        assert_eq!(confirm.provider(), b.app());
        app.apply_provider_access(&mut runtime, confirm.clone())?;
        assert!(app.apply_provider_access(&mut runtime, confirm.clone()).is_err());
        assert_eq!(app.save_provider()?, b);
        assert!(app.register_pending_save(&runtime, &caller, &a).is_err());
        assert!(app.register_pending_save(&runtime, &caller, &b)?.is_none());
        assert!(!app.core.exchange().has_grant(&caller, &a, Operation::Save, VERSION));
        let approved = frame(&mut app, &runtime);
        for verb in ["allow", "confirm"] {
            let request = access(&mut app, &mut runtime, "collect", verb, json!(verb))?;
            app.apply_provider_access(&mut runtime, request)?;
        }
        navigate(&mut app, &mut runtime, "home")?;
        let id = app.articles[0].id.clone();
        app.apply(&mut runtime, READER, Action::Collect { id: id.clone() })?;
        app.publish(&mut runtime)?;
        for button in ["save-as", "save-documents"] {
            let mut event = gesture(&app, button, serde_json::Value::Null);
            event.public_id = Some(button.into());
            event.value = None;
            app.dispatch(&mut runtime, &[event])?;
        }
        if let Some((task, _)) = &app.active_task {
            app.core.tasks().watch(&b, task)?.wait(Duration::from_secs(10))?;
            app.poll(&mut runtime)?;
        }
        let Some(Receipt::Saved { file, sha256, bytes }) = app.receipt.clone() else {
            return Err("missing selected Files receipt".into());
        };
        let saved = app.root.join(file);
        let content = fs::read(&saved).map_err(|e| e.to_string())?;
        assert_eq!((sha256_hex(&content), content.len()), (id.clone(), bytes));
        assert_eq!(sha256, id);
        assert_eq!(app.core.tasks().history(&b)?.len(), 1);
        assert!(app.core.tasks().history(&a)?.is_empty());
        assert!(app.core.data_dir(&b)?.join("last-save.json").is_file());
        assert!(!app.core.data_dir(&a)?.join("last-save.json").exists());
        app.close(&mut runtime);

        let mut app = start(&mut runtime)?;
        let a = app.core.subject(APPS[FILES])?;
        let b = app.core.subject(&b_id)?;
        assert_eq!(app.save_provider()?, b);
        assert!(app.provider_allowed(Link::Save));
        assert!(matches!(&app.receipt,
            Some(Receipt::Saved { file, sha256, bytes })
                if app.root.join(file) == saved && *sha256 == id && *bytes == content.len()
        ), "reopened receiver receipt: {:?}", app.receipt);
        navigate(&mut app, &mut runtime, "apps")?;
        let before_revoke = frame(&mut app, &runtime);
        let reader = app.apps[&READER].subject.clone();
        let caller = app.apps[&BOARD].subject.clone();
        let lease = app.core.exchange().collect(
            &reader, &caller, &app.resources[0], Duration::from_secs(10),
        )?;
        app.core.exchange().delegate_save(&reader, &lease, &b)?;
        let stale_b = app.core.exchange().request_save(&caller, &b, &lease)?;
        let stale_a = app.core.exchange().request_save(&caller, &b, &lease)?;
        let revoke = access(&mut app, &mut runtime, "save", "revoke", json!("revoke"))?;
        assert_eq!(revoke.provider(), b.app());
        app.apply_provider_access(&mut runtime, revoke)?;
        assert!(app.register_pending_save(&runtime, &caller, &b).is_err());
        let revoked = frame(&mut app, &runtime);
        assert_eq!(row(&revoked, b.app())["allowed"], false);
        assert_ne!(row(&revoked, b.app())["choice"], row(&before_revoke, b.app())["choice"]);
        assert_eq!(row(&revoked, a.app())["choice"], row(&before_revoke, a.app())["choice"]);
        assert!(app.core.exchange().accept_save(&b, stale_b).is_err());
        assert!(app.core.exchange().accept_save(&a, stale_a).is_err());
        assert!(app.apply_provider_access(&mut runtime, confirm).is_err());
        assert!(access(&mut app, &mut runtime, "save", "allow", json!({"select":choice})).is_err());
        navigate(&mut app, &mut runtime, "home")?;
        assert!(app.apply(&mut runtime, BOARD, Action::SaveAs { id }).is_err());
        assert!(app.picker.is_none());
        assert_eq!(app.core.tasks().history(&b)?.len(), 1);
        assert!(app.core.tasks().history(&a)?.is_empty());
        assert_eq!(fs::read(&saved).map_err(|e| e.to_string())?, content);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            navigate(&mut app, &mut runtime, "apps")?;
            let current = row(&revoked, b.app())["choice"].clone();
            let select = access(&mut app, &mut runtime, "save", "allow", json!({"select":current}))?;
            app.apply_provider_access(&mut runtime, select)?;
            let confirm = access(&mut app, &mut runtime, "save", "confirm", json!("confirm"))?;
            app.apply_provider_access(&mut runtime, confirm)?;
            let regranted = frame(&mut app, &runtime);
            let revoke = access(&mut app, &mut runtime, "save", "revoke", json!("revoke"))?;
            let folder = spaces.system_root.join("presentation");
            let permissions = fs::metadata(&folder).map_err(|e| e.to_string())?.permissions();
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).map_err(|e| e.to_string())?;
            let denied = app.apply_provider_access(&mut runtime, revoke);
            fs::set_permissions(&folder, permissions).map_err(|e| e.to_string())?;
            assert!(denied.is_err());
            let retry_frame = frame(&mut app, &runtime);
            assert_eq!(retry_frame["retryRevoke"], "save");
            assert_eq!(retry_frame["available"], false);
            let offers: Vec<_> = retry_frame["links"].as_array().unwrap().iter()
                .filter(|row| row["capability"] == "save").collect();
            assert_eq!(offers.len(), 1);
            assert_eq!(offers[0]["provider"], b.app());
            let retry = access(&mut app, &mut runtime, "save", "revoke", json!("revoke"))?;
            assert_eq!(retry.provider(), b.app());
            app.apply_provider_access(&mut runtime, retry)?;
            assert!(frame(&mut app, &runtime)["retryRevoke"].is_null());
            assert!(!app.provider_allowed(Link::Save));
            assert_eq!(app.core.tasks().history(&b)?.len(), 1);
            assert!(app.core.tasks().history(&a)?.is_empty());
            println!("Workspace Apps retry frames: {}", json!({
                "regranted":regranted, "retry":retry_frame, "retried":frame(&mut app, &runtime),
            }));
        }
        println!("Workspace Apps access frames: {}", json!({
            "ready":ready, "review":review, "approved":approved, "revoked":revoked,
        }));
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    #[ignore = "requires same-version Board and Files release JavaScript"]
    fn workspace_apps_identifies_each_receiver_and_rejects_reinstalled_approval() -> Result<(), String> {
        use crate::{
            permissions::{dashboard_sources, gesture}, provider_access::Link,
            Action, DesktopContext, DesktopRequest, StorageSpaces, UninstallLevel, Workspace,
        };

        let dist = PathBuf::from(std::env::var("CAVETTO_TEST_SAVE_MOUNTS_DIST").map_err(|e| e.to_string())?);
        let read = |name: &str| fs::read(dist.join(name)).map_err(|e| e.to_string());
        let (board, a, mut b) = declarations()?;
        b.version = a.version + 1;
        let b_id = b.app.clone();
        let board = SignedPackage::pack(&board, &read("staging-board.js")?)?;
        let files = read("file-manager.js")?;
        let a = SignedPackage::pack(&a, &files)?;
        let b = SignedPackage::pack(&b, &files)?;
        let dir = tempfile::tempdir().unwrap();
        let spaces = StorageSpaces::unified(dir.path());
        {
            let mut core = Core::open_spaces(spaces.clone())?;
            for package in [&board, &a, &b] {
                package.install(&mut core)?;
            }
        }
        let mut runtime = Runtime::new(dir.path().join("vm"), Duration::from_secs(10))?;
        let start = |runtime: &mut Runtime| {
            let verified = SaveMountInputs::verify(board.release(), vec![a.release(), b.release()])?;
            let mut app = Workspace::start_with_save_mount_inputs(
                runtime, dashboard_sources(), spaces.clone(), verified,
            )?;
            app.set_desktop_context(runtime, DesktopContext {
                platform: "linux".into(), provider_access_available: true, ..DesktopContext::default()
            })?;
            let event = gesture(&app, "nav-apps", json!({"action":"workspace","section":"apps"}));
            app.dispatch(runtime, &[event])?;
            Ok::<_, String>(app)
        };
        let frame = |app: &mut Workspace, runtime: &Runtime| app.workspace_state(runtime);
        let offer = |frame: &serde_json::Value, id: &str| {
            frame["access"]["links"].as_array().unwrap().iter().find(|row|
                row["capability"] == "save" && row["provider"] == id
            ).unwrap().clone()
        };
        let press = |app: &mut Workspace, runtime: &mut Runtime, capability: &str, verb: &str, change| {
            let event = gesture(app, &format!("provider-{capability}-{verb}"), json!({
                "action":"provider_access", "capability":capability, "change":change,
            }));
            app.dispatch(runtime, &[event])?;
            match app.take_desktop_request() {
                Some(DesktopRequest::ProviderAccess(request)) => Ok(request),
                _ => Err("missing native Apps access request".to_owned()),
            }
        };
        let select = |app: &mut Workspace, runtime: &mut Runtime, row: &serde_json::Value| {
            let request = press(app, runtime, "save", "allow", json!({"select":row["choice"]}))?;
            assert_eq!(row["provider"], request.provider());
            app.apply_provider_access(runtime, request)
        };
        let approve = |app: &mut Workspace, runtime: &mut Runtime, id: &str| {
            let request = press(app, runtime, "save", "confirm", json!("confirm"))?;
            assert_eq!(request.provider(), id);
            app.apply_provider_access(runtime, request.clone())?;
            Ok::<_, String>(request)
        };
        let identity = |app: &Workspace, runtime: &Runtime| -> Result<_, String> {
            let vm = runtime.subject(app.apps[&FILES].target)?;
            Ok((vm.version(), vm.generation().chars().take(8).collect::<String>()))
        };
        let mut app = start(&mut runtime)?;
        let a_identity = identity(&app, &runtime)?;
        let ready = frame(&mut app, &runtime);
        select(&mut app, &mut runtime, &offer(&ready, &b_id))?;
        approve(&mut app, &mut runtime, &b_id)?;
        let b_identity = identity(&app, &runtime)?;
        assert_ne!(a_identity.0, b_identity.0);
        assert_ne!(a_identity.1, b_identity.1);

        let bound_b = frame(&mut app, &runtime);
        select(&mut app, &mut runtime, &offer(&bound_b, APPS[FILES]))?;
        let reviewing_a = frame(&mut app, &runtime);
        assert_eq!(app.save_provider()?.app(), b_id);
        let a_review = offer(&reviewing_a, APPS[FILES]);
        let b_review = offer(&reviewing_a, &b_id);
        assert_eq!(a_review["confirming"], true);
        assert_eq!(b_review["confirming"], false);
        let active_files = reviewing_a["apps"].as_array().unwrap().iter()
            .find(|row| row["name"] == "files").unwrap();
        assert_eq!(active_files["version"], b_identity.0);
        assert_eq!(active_files["generation"], b_identity.1);
        approve(&mut app, &mut runtime, APPS[FILES])?;
        assert_eq!(app.save_provider()?.app(), APPS[FILES]);
        assert_eq!(identity(&app, &runtime)?, a_identity);

        let bound_a = frame(&mut app, &runtime);
        assert_eq!(offer(&bound_a, &b_id)["allowed"], false);
        select(&mut app, &mut runtime, &offer(&bound_a, &b_id))?;
        let old_confirm = approve(&mut app, &mut runtime, &b_id)?;
        for verb in ["allow", "confirm"] {
            let request = press(&mut app, &mut runtime, "collect", verb, json!(verb))?;
            app.apply_provider_access(&mut runtime, request)?;
        }
        let old_offer = offer(&frame(&mut app, &runtime), &b_id);
        let old_b = app.save_provider()?;
        let original_mount = app.apps[&FILES].clone();
        assert!(original_mount.shares_verified_generation(FILES, runtime.subject(original_mount.target)?));
        assert_eq!(old_offer["allowed"], true);
        let article = app.articles[0].id.clone();
        app.apply(&mut runtime, READER, Action::Collect { id: article.clone() })?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;
        assert!(app.picker.is_some());
        let sandbox_file = app.core.data_dir(&old_b)?.join("retained-fixture");
        let marker = b"same data after reinstall";
        fs::write(&sandbox_file, marker).map_err(|e| e.to_string())?;
        let home_before = app.core.storage_usage()?.cavetto_home.file_count;
        app.close(&mut runtime);
        let policy = spaces.system_root.join("presentation/provider-access.json");
        let old_policy = fs::read(&policy).map_err(|e| e.to_string())?;
        {
            let mut core = Core::open_spaces(spaces.clone())?;
            let receipt = core.uninstall_tiered(&b_id, UninstallLevel::RetainAppData)?;
            assert!(receipt.grants_revoked && receipt.sandbox_retained && receipt.cavetto_home_preserved);
            let status = core.install_status(&b_id).map_err(|e| e.to_string())?;
            assert!(status.is_some_and(|status| !status.installed && status.sandbox_retained));
            b.install(&mut core)?;
            assert_eq!(fs::read(&sandbox_file).map_err(|e| e.to_string())?, marker);
            assert_eq!(fs::read(&policy).map_err(|e| e.to_string())?, old_policy);
        }

        let mut app = start(&mut runtime)?;
        let installed_b = app.core.subject(&b_id)?;
        assert_eq!(old_b.app(), installed_b.app());
        assert_eq!(old_b.version(), installed_b.version());
        assert_ne!(old_b.installation(), installed_b.installation());
        assert_ne!(old_b.generation(), installed_b.generation());
        let retained = app.core.data_dir(&installed_b)?.join("retained-fixture");
        assert_eq!(fs::read(retained).map_err(|e| e.to_string())?, marker);
        let reopened = frame(&mut app, &runtime);
        let new_offer = offer(&reopened, &b_id);
        assert_ne!(old_offer["choice"], new_offer["choice"]);
        assert_eq!(new_offer["allowed"], false);
        assert_eq!(new_offer["confirming"], false);
        assert_eq!(offer(&reopened, APPS[FILES])["allowed"], false);
        assert!(!app.provider_allowed(Link::Save) && app.provider_allowed(Link::Collect));
        assert!(select(&mut app, &mut runtime, &old_offer).is_err());
        assert!(app.apply_provider_access(&mut runtime, old_confirm).is_err());
        assert!(app.apply(&mut runtime, BOARD, Action::SaveAs { id: article }).is_err());
        assert!(app.picker.is_none() && app.receipt.is_none());
        assert!(app.core.tasks().history(&installed_b)?.is_empty());
        assert_eq!(app.core.storage_usage()?.cavetto_home.file_count, home_before);
        select(&mut app, &mut runtime, &new_offer)?;
        approve(&mut app, &mut runtime, &b_id)?;
        assert_eq!(app.save_provider()?, installed_b);
        assert!(app.provider_allowed(Link::Save));
        let replacement = &app.apps[&FILES];
        let live = runtime.subject(replacement.target)?;
        assert!(replacement.shares_verified_generation(FILES, live));
        assert!(!original_mount.shares_verified_generation(FILES, live));
        assert!(!original_mount.shares_verified_generation(FILES, &old_b));
        let reinstalled_identity = identity(&app, &runtime)?;
        assert_eq!(new_offer["releaseVersion"], b_identity.0);
        assert_eq!(new_offer["generation"], reinstalled_identity.1);
        assert_ne!(new_offer["generation"], b_identity.1);

        println!("Workspace verified receiver frames: {}", json!({
            "reviewA":reviewing_a, "activeA":bound_a, "reinstalledB":reopened,
        }));
        println!("Workspace switched receiver identity: {}", json!({
            "active_files":active_files, "expected_a":a_identity, "expected_b":b_identity,
            "review_a_release":a_review["releaseVersion"], "review_a_generation":a_review["generation"],
            "review_b_release":b_review["releaseVersion"], "review_b_generation":b_review["generation"],
            "reinstall":"same package and release, new installation, stale selection refused",
        }));
        app.close(&mut runtime);
        assert_eq!(a_review["releaseVersion"], a_identity.0);
        assert_eq!(a_review["generation"], a_identity.1);
        assert_eq!(b_review["releaseVersion"], b_identity.0);
        assert_eq!(b_review["generation"], b_identity.1);
        Ok(())
    }

}
