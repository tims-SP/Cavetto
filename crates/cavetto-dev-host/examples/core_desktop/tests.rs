use super::*;
use cavetto_scene_mutation::ui_backend::build_dispatch_chain;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn launch() -> (Root, Desktop) {
    let root = Root(std::env::temp_dir().join(format!("reading-desk-{}", uuid::Uuid::new_v4())));
    let export = root.0.join("exports");
    std::fs::create_dir_all(&export).unwrap();
    let feed = root.0.join("feed.xml");
    std::fs::write(
        &feed,
        include_bytes!("../../../../apps/foundation/feed.xml"),
    )
    .unwrap();
    let apps = Workspace::open(&root.0.join("state"), &feed, &export).unwrap();
    let desk = Desktop::start(apps, export).unwrap();
    (root, desk)
}

fn action(desk: &Desktop, control: &str, edit: Option<(&str, u64)>) -> Batch {
    let id = desk
        .scene
        .find_by_public_id(control)
        .unwrap_or_else(|| panic!("unknown {control}"));
    let mut seq = 0;
    Batch {
        generation: desk.generation,
        origin: Some(desk.scene.clone()),
        events: build_dispatch_chain(
            &desk.scene,
            id,
            if edit.is_some() { "input" } else { "click" },
            "main",
            None,
            None,
            edit.map(|(text, _)| text.to_string()),
            edit.map(|(text, _)| Value::String(text.to_owned())),
            None,
            1,
            &mut seq,
            edit.map(|(_, epoch)| epoch),
            false,
            0,
        ),
        reply: None,
    }
}

fn click(desk: &mut Desktop, id: &str) {
    let mut event = action(desk, id, None);
    desk.dispatch(&mut event).unwrap();
    desk.compose().unwrap();
}

#[test]
fn provider_routes_survive_layout_changes_but_old_clicks_do_not() {
    let (root, mut desk) = launch();
    let file = root.0.join("state/presentation/shell.json");
    assert!(!file.exists());
    assert!(
        desk.scene.diagnostics().is_empty(),
        "{:?}",
        desk.scene.diagnostics()
    );
    let mut blocked = action(&desk, "cavetto.board-4", None);
    assert!(desk.dispatch(&mut blocked).is_err());
    click(&mut desk, "cavetto.feed-5");
    click(&mut desk, "cavetto.feed-4");
    let mut old = action(&desk, "cavetto.board-4", None);
    click(&mut desk, "layout");
    assert_eq!(desk.apps.presentation().skin(), Skin::rows());
    assert!(file.exists());
    assert!(desk.dispatch(&mut old).is_err());
    assert!(!desk.choosing);
    click(&mut desk, "reset");
    assert!(!file.exists());
    assert_eq!(desk.apps.presentation().skin(), Skin::columns());
    click(&mut desk, "cavetto.board-4");
    assert!(desk.choosing);
}

#[test]
fn missing_collect_route_preserves_the_current_layout_and_preference() {
    let (root, mut desk) = launch();
    let generation = desk.generation;
    let owner = desk.apps.subject(FEED).unwrap();
    desk.apps
        .presentation()
        .commit(
            &owner,
            desk.feed.id,
            &[json!(["event", PRIMARY, "click", false])],
        )
        .unwrap();
    assert!(desk.activate(Some(Skin::rows())).is_err());
    assert_eq!(desk.generation, generation);
    assert_eq!(desk.apps.presentation().skin(), Skin::columns());
    assert!(!root.0.join("state/presentation/shell.json").exists());
}

#[test]
fn successive_local_edits_require_the_same_live_picker() {
    let (_root, mut desk) = launch();
    click(&mut desk, "cavetto.feed-4");
    click(&mut desk, "cavetto.board-4");
    let mut first = action(&desk, "filename", Some(("a", 1)));
    let mut second = action(&desk, "filename", Some(("ab", 2)));
    let mut stale = action(&desk, "filename", Some(("abc", 3)));
    let mut inconsistent = action(&desk, "filename", Some(("ab", 2)));
    inconsistent.events[0].value = Some(json!("different.txt"));
    desk.dispatch(&mut first).unwrap();
    desk.compose().unwrap();
    assert!(desk.dispatch(&mut inconsistent).is_err());
    assert_eq!(desk.filename, "a");
    desk.dispatch(&mut second).unwrap();
    desk.compose().unwrap();
    assert_eq!(desk.filename, "ab");
    click(&mut desk, "cavetto.files-5");
    assert!(!desk.choosing);
    click(&mut desk, "cavetto.board-4");
    assert!(desk.dispatch(&mut stale).is_err());
    assert_eq!(desk.filename, "ab");
    assert!(desk.task.is_none());
}

#[test]
fn generic_example_publishes_a_new_scene_and_rejects_stale_input() {
    let example = SceneExample::new().unwrap();
    let (scene, generation) = example.snapshot();
    assert!(scene.diagnostics().is_empty(), "{:?}", scene.diagnostics());
    let mut sequence = 0;
    let mut click = |scene: &Scene| {
        build_dispatch_chain(
            scene,
            scene.find_by_public_id("sample-button").unwrap(),
            "click",
            "main",
            None,
            None,
            None,
            None,
            None,
            1,
            &mut sequence,
            None,
            false,
            0,
        )
    };
    let original = scene.clone();
    let foreign = SceneExample::new().unwrap().snapshot().0.clone();
    assert_eq!(foreign.revision(), original.revision());
    assert!(!foreign.same_snapshot(&original));
    let shared = Arc::new((Mutex::new(UiHostState::default()), Condvar::new()));
    publish_ui_host_state(&shared, scene, generation, |_| {});
    let (wake, draw) = async_channel::bounded(1);
    std::thread::scope(|scope| {
        let (inputs, receive) = mpsc::sync_channel(1);
        let owner = scope.spawn({
            let shared = shared.clone();
            move || serve(example, shared, receive, wake, None)
        });
        let send = |generation, origin, events| {
            let (reply, result) = mpsc::channel();
            inputs
                .send(Batch {
                    origin,
                    generation,
                    events,
                    reply: Some(reply),
                })
                .unwrap();
            result.recv_timeout(Duration::from_secs(2)).unwrap()
        };

        let old_events = click(&original);
        assert!(send(generation - 1, Some(original.clone()), old_events.clone()).is_err());
        assert!(send(generation, Some(foreign), old_events.clone()).is_err());
        assert!(shared.0.lock().scene.same_snapshot(&original));
        assert!(matches!(
            draw.try_recv(),
            Err(async_channel::TryRecvError::Empty)
        ));

        send(generation, Some(original.clone()), old_events.clone()).unwrap();
        draw.try_recv().unwrap();
        let current = shared.0.lock().scene.clone();
        assert_eq!(current.revision(), original.revision() + 1);
        assert!(!current.same_snapshot(&original));
        let status = current.find_by_public_id("sample-status").unwrap();
        assert_eq!(
            current.node(status).unwrap().attrs["label"],
            "Inputs received: 1"
        );

        assert!(send(generation, Some(original), old_events.clone()).is_err());
        assert!(send(generation, None, old_events).is_err());
        assert!(shared.0.lock().scene.same_snapshot(&current));
        assert!(matches!(
            draw.try_recv(),
            Err(async_channel::TryRecvError::Empty)
        ));

        send(generation, Some(current.clone()), click(&current)).unwrap();
        draw.try_recv().unwrap();
        {
            let host = shared.0.lock();
            assert_eq!(host.generation, generation);
            assert_eq!(host.scene.revision(), current.revision() + 1);
            assert_eq!(
                host.scene.node(status).unwrap().attrs["label"],
                "Inputs received: 2"
            );
        }
        drop(inputs);
        owner.join().unwrap().unwrap();
    });
}
