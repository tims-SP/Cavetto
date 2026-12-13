//! Execute both workspace settings apps with semantic input and no GUI.
use cavetto_spidermonkey::Bundle;
#[cfg(not(target_os = "wasi"))]
use cavetto_spidermonkey::{Core, HostAccess, Target};
use cavetto_scene_mutation::contract::HostEvent;
#[cfg(not(target_os = "wasi"))]
use std::{fs, path::Path, time::Duration};

#[cfg(not(target_os = "wasi"))]
fn load(name: &str) -> Result<Bundle, String> {
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist");
    let read = |file| {
        fs::read_to_string(dist.join(file))
            .map_err(|e| format!("{e}. Run npm run build -- --all first"))
    };
    Bundle::from_trusted_manifest(
        &read(format!("{name}.js.manifest.json"))?,
        read(format!("{name}.js"))?,
    )
}

#[cfg(not(target_os = "wasi"))]
fn toggle(core: &mut Core, target: Target) -> Result<(), String> {
    let scene = core.scene(target)?;
    let id = scene
        .find_by_public_id("theme-toggle-btn")
        .ok_or("missing theme button")?;
    let before = scene.text_content(id);
    let revision = scene.revision();
    let event = click(id, revision);
    core.dispatch(target, std::slice::from_ref(&event))?;
    let updated = core.scene(target)?;
    let after = updated.text_content(id);
    assert_eq!(before, "Light Mode");
    assert_eq!(after, "Dark Mode");
    assert!(updated.revision() > revision);
    println!(
        "{target:?}  {} nodes  revision {revision} -> {}  {before} -> {after}",
        updated.node_count(),
        updated.revision()
    );
    assert!(core.dispatch(target, &[event]).is_err());
    Ok(())
}

#[cfg(not(target_os = "wasi"))]
fn main() -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut core = Core::new(dir.path().into(), Duration::from_secs(5))?;
    println!("{} (headless)", core.engine_version());
    let solid = core.activate(load("settings-solid")?, HostAccess::default())?;
    let redux = core.activate(load("settings-redux")?, HostAccess::default())?;
    let original = core.scene(redux)?.snapshot()?;
    toggle(&mut core, solid)?;
    assert_eq!(core.scene(redux)?.snapshot()?, original);
    core.close(solid)?;
    toggle(&mut core, redux)?;
    Ok(())
}

fn click(id: u64, revision: u64) -> HostEvent {
    HostEvent {
        event_id: 1,
        event_type: "click".into(),
        target_node_id: id,
        public_id: Some("theme-toggle-btn".into()),
        window_id: "headless".into(),
        scene_revision: revision,
        frame_id: None,
        phase: Default::default(),
        point: None,
        key: None,
        modifiers: None,
        text: None,
        value: None,
        checked: None,
        input_epoch: None,
        scroll_delta: None,
        scroll_offset: None,
        pointer_capture: false,
        sequence: 1,
        timestamp_monotonic_ns: 0,
    }
}

#[cfg(target_os = "wasi")]
fn main() -> Result<(), String> {
    #[derive(serde::Deserialize)]
    struct Input {
        manifest: String,
        source: String,
    }
    let input: Input =
        serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?;
    let bundle = Bundle::from_trusted_manifest(&input.manifest, input.source)?;
    let mut clicked = false;
    cavetto_spidermonkey::run_worker(bundle, |version, scene, _, _| {
        let id = scene
            .find_by_public_id("theme-toggle-btn")
            .ok_or("missing theme button")?;
        println!(
            "{}",
            serde_json::json!({
                "engine": version, "nodes": scene.node_count(),
                "revision": scene.revision(), "label": scene.text_content(id)
            })
        );
        if clicked {
            Ok(None)
        } else {
            clicked = true;
            Ok(Some(cavetto_spidermonkey::WebInput::Events(vec![click(
                id,
                scene.revision(),
            )])))
        }
    })
}
