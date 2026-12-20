//! Spec: docs/specs/node-compat.md (host selection and reload).
use super::RuntimeBundle;

impl RuntimeBundle {
    /// Pin the actual verified artifacts. Reloads consult this same list,
    /// never a fresh allowlist derived from files in the build directory.
    pub(super) fn selected_node_artifacts(
        &self,
        profile: &str,
        selection: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let artifacts: Vec<_> = match self {
            Self::App(app) if app.script.requires_node() => vec![app.script.artifact_id()],
            Self::App(_) => Vec::new(),
            Self::Foundation(sources) => sources.node_artifacts().collect(),
        };
        let Some(list) = selection else {
            return if artifacts.is_empty() {
                Ok(Vec::new())
            } else {
                Err("Node application requires explicit host selection".into())
            };
        };
        if !matches!(profile, "debug" | "release" | "dev") || artifacts.is_empty() {
            return Err("Node selection does not match the loaded build".into());
        }
        let mut requested = std::collections::BTreeSet::new();
        if list != "*" {
            for name in list.split(',') {
                if !valid_name(name) || !requested.insert(name) {
                    return Err("Invalid Node application selection".into());
                }
            }
        }
        for id in &artifacts {
            let (name, build) = id.split_once(':').ok_or("Invalid Node artifact identity")?;
            if build != profile || !valid_name(name) || (list != "*" && !requested.remove(name)) {
                return Err("Node application is outside the launch selection".into());
            }
        }
        if !requested.is_empty() {
            return Err("Selected Node application missing from the build".into());
        }
        Ok(artifacts.into_iter().map(str::to_owned).collect())
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

#[test]
fn node_selection_checks_the_loaded_build_before_activation() {
    use cavetto_spidermonkey::Bundle;
    use sha2::{Digest, Sha256};

    let load = |id: &str| {
        let source = "void 0";
        let manifest = serde_json::json!({
            "artifact_id": id,
            "node_compat": true,
            "artifact_digest": format!("{:x}", Sha256::digest(source)),
        });
        RuntimeBundle::from(
            Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap(),
        )
    };
    let loaded = load("books:debug");
    for selection in [
        None,
        Some("feed-reader"),
        Some("books,books"),
        Some("books,"),
    ] {
        assert!(loaded.selected_node_artifacts("debug", selection).is_err());
    }
    assert!(loaded
        .selected_node_artifacts("release", Some("books"))
        .is_err());
    assert!(load("books:debug:extra")
        .selected_node_artifacts("debug", Some("*"))
        .is_err());
    for selection in ["books", "*"] {
        assert_eq!(
            loaded
                .selected_node_artifacts("debug", Some(selection))
                .unwrap(),
            ["books:debug"]
        );
    }
}

#[test]
fn node_selection_rejects_a_rebuilt_foundation_role() {
    use cavetto_foundation::Sources;
    use sha2::{Digest, Sha256};

    let load = |second: &str| {
        let source = b"void 0";
        let manifests = [
            "shell",
            "feed-reader",
            "staging-board",
            "file-manager",
            "home",
            "images",
            "books",
            "video",
        ]
        .map(|role| {
            serde_json::json!({
                "artifact_id": format!("{role}:debug"),
                "artifact_digest": format!("{:x}", Sha256::digest(source)),
                "node_compat": role == "feed-reader" || role == second,
                "build_profile": "debug"
            })
            .to_string()
        });
        let bundles = std::array::from_fn(|i| (manifests[i].as_bytes(), source.as_slice()));
        let feed = include_bytes!("../../../apps/foundation/welcome.xml");
        RuntimeBundle::Foundation(Sources::from_embedded(bundles, feed).unwrap())
    };
    let selection = Some("books,feed-reader");
    let pinned = load("books")
        .selected_node_artifacts("debug", selection)
        .unwrap();
    assert_eq!(pinned, ["feed-reader:debug", "books:debug"]);
    assert!(load("images")
        .selected_node_artifacts("debug", selection)
        .is_err());
    assert!(load("books")
        .selected_node_artifacts("debug", Some("feed-reader"))
        .is_err());
}
