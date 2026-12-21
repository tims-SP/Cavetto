use super::*;
use crate::ui_backend::publish_ui_host_state;
use parking_lot::Condvar;
use serde_json::json;

const NAME: &str = "output";

fn provider(kind: &str) -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", kind, ""]),
            json!(["attr", 2, "id", NAME]),
            json!(["attr", 2, "surfaceId", NAME]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    scene
}

fn composed(app: &Scene) -> Scene {
    let mut shell = provider("media_surface");
    shell
        .apply_batch(&[
            json!(["create", 3, "element", "column", ""]),
            json!(["attr", 3, "id", "slot"]),
            json!(["insert", 1, 3, null]),
            json!(["create", 4, "element", "column", ""]),
            json!(["attr", 4, "id", "other"]),
            json!(["insert", 1, 4, null]),
        ])
        .unwrap();
    shell
        .mount_surfaces(
            &[("slot", app, 7), ("other", &provider("media_surface"), 9)],
            77,
        )
        .unwrap()
}

#[test]
fn bind_only_the_active_namespace_and_owner_across_revisions() {
    let mut app = provider("media_surface");
    let shared = (Mutex::new(UiHostState::default()), Condvar::new());
    let stream = UiMediaStream::new();
    let scene = composed(&app);
    publish_ui_host_state(&shared, &scene, 1, |host| {
        assert!(!host.bind_media(0, NAME, Some(&stream)));
        assert!(!host.bind_media(13, NAME, Some(&stream)));
        assert!(host.bind_media(7, NAME, Some(&stream)));
        assert_eq!(host.media_binding().unwrap().node(), (7 << 32) | 2);
    });
    let initial = shared.0.lock().media_binding().unwrap().clone();
    app.apply_batch(&[json!(["attr", 2, "height", 200])])
        .unwrap();
    let revised = composed(&app);
    publish_ui_host_state(&shared, &revised, 1, |host| {
        assert!(!host.bind_media(9, NAME, Some(&stream)));
        assert!(host.bind_media(7, NAME, Some(&stream)));
        assert!(initial.same_display(host.media_binding().unwrap()));
        host.media = Some(initial.clone());
        assert!(host.media_binding().is_none(), "old snapshot");
    });
    // A shell or owner change with identical IDs and revision cannot steal
    // an existing session. A fresh session may bind under the new owner.
    let other = composed(&provider("media_surface"));
    publish_ui_host_state(&shared, &other, 1, |host| {
        assert!(host.media_binding().is_none());
        assert!(!host.bind_media(7, NAME, Some(&stream)));
        assert!(host.bind_media(7, NAME, Some(&UiMediaStream::new())));
    });
    publish_ui_host_state(&shared, &revised, 2, |host| {
        assert!(host.media_binding().is_none());
        assert!(!host.bind_media(7, NAME, Some(&stream)));
    });
}

#[test]
fn reject_an_ambiguous_detached_or_disguised_target() {
    let stream = UiMediaStream::new();
    let mut host = UiHostState::default();
    for kind in ["surface", "column", "image"] {
        host.scene = provider(kind);
        assert!(!host.bind_media(0, NAME, Some(&stream)));
    }
    host.scene = provider("media_surface");
    host.scene
        .apply_batch(&[json!(["attr", 2, "surfaceId", "other"])])
        .unwrap();
    assert!(!host.bind_media(0, NAME, Some(&stream)));
    host.scene
        .apply_batch(&[json!(["attr", 2, "surfaceId", NAME])])
        .unwrap();
    assert!(host.bind_media(0, NAME, Some(&stream)));
    assert!(!host.bind_media(0, NAME, None));
    assert!(host.media_binding().is_none());
    host.scene
        .apply_batch(&[
            json!(["create", 3, "element", "label", ""]),
            json!(["attr", 3, "id", NAME]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    assert!(!host.bind_media(0, NAME, Some(&stream)));
    host.scene.apply_batch(&[json!(["remove", 1, 2])]).unwrap();
    assert!(!host.bind_media(0, NAME, Some(&stream)));
}

#[test]
fn bad_dimensions_or_stride_never_displace_a_complete_frame() {
    let stream = UiMediaStream::new();
    let red: Arc<[u8]> = Arc::from([255, 0, 0, 255]);
    assert!(stream.publish(1, 1, red.clone()));
    for (width, height, n) in [
        (0, 1, 0),
        (1, 0, 0),
        (1, 1, 8),
        (1, 1, 3),
        (u32::MAX, u32::MAX, 4),
        (8193, 1, 8193 * 4),
        (1, 8193, 8193 * 4),
        (3840, 2161, 4),
    ] {
        assert!(!stream.publish(width, height, vec![0; n].into()));
    }
    let slot = stream.0.lock();
    let latest = slot.latest.as_ref().unwrap();
    assert!(Arc::ptr_eq(&latest.rgba, &red));
    assert_eq!(latest.serial, 1);
    drop(slot);
    assert!(stream.publish(1, 8192, vec![0; 8192 * 4].into()));
    assert_eq!(Arc::strong_count(&red), 1);
}

#[test]
fn subscriber_callbacks_are_reentrant_and_lifetime_is_view_owned() {
    struct Observer {
        stream: Weak<Mutex<Slot>>,
        deliveries: Mutex<Vec<u64>>,
    }
    impl UiMediaSink for Observer {
        fn present(&self, frame: UiMediaFrame) {
            let stream = self.stream.upgrade().unwrap();
            assert!(stream.try_lock().is_some());
            self.deliveries.lock().push(frame.serial);
        }

        fn retire(&self) {
            self.deliveries.lock().push(0);
        }
    }
    let stream = UiMediaStream::new();
    assert!(stream.publish(1, 1, vec![0; 4].into()));
    assert!(stream.publish(1, 1, vec![1; 4].into()));
    let mut host = UiHostState {
        scene: provider("media_surface"),
        ..Default::default()
    };
    assert!(host.bind_media(0, NAME, Some(&stream)));
    let sink = Arc::new(Observer {
        stream: Arc::downgrade(&stream.0),
        deliveries: Mutex::default(),
    });
    host.media_binding()
        .unwrap()
        .subscribe(&(sink.clone() as Arc<dyn UiMediaSink>));
    assert_eq!(Arc::strong_count(&sink), 1);
    assert!(stream.publish(1, 1, vec![2; 4].into()));
    drop(stream);
    assert_eq!(*sink.deliveries.lock(), [2, 3, 0]);
}

#[test]
fn revocation_clears_even_a_paused_texture_and_rejects_all_delayed_producers() {
    struct Display(Weak<Mutex<Slot>>, Mutex<Vec<u64>>);
    impl UiMediaSink for Display {
        fn present(&self, frame: UiMediaFrame) {
            self.1.lock().push(frame.serial);
        }
        fn retire(&self) {
            if let Some(stream) = self.0.upgrade() {
                assert!(stream.try_lock().is_some(), "reentrant retire");
            }
            self.1.lock().push(0);
        }
    }
    let stream = UiMediaStream::new();
    let delayed = stream.clone();
    let guard = stream.revoke_on_drop();
    let pixels: Arc<[u8]> = Arc::from([44, 55, 66, 255]);
    assert!(stream.publish(1, 1, pixels.clone()));
    let mut host = UiHostState {
        scene: provider("media_surface"),
        ..Default::default()
    };
    assert!(host.bind_media(0, NAME, Some(&stream)));
    let old = host.media_binding().unwrap().clone();
    let display = Arc::new(Display(Arc::downgrade(&stream.0), Mutex::default()));
    old.subscribe(&(display.clone() as Arc<dyn UiMediaSink>));
    assert_eq!(*display.1.lock(), [1]);
    drop(guard);
    assert_eq!(*display.1.lock(), [1, 0]);
    assert_eq!(Arc::strong_count(&pixels), 1);
    assert!(host.media_binding().is_none());
    assert!(!delayed.publish(1, 1, pixels));
    assert!(!host.bind_media(0, NAME, Some(&delayed)));
    let late = Arc::new(Display(Arc::downgrade(&stream.0), Mutex::default()));
    old.subscribe(&(late.clone() as Arc<dyn UiMediaSink>));
    assert_eq!(*late.1.lock(), [0]);
    drop(stream);
    drop(delayed);
    assert_eq!(*display.1.lock(), [1, 0], "retirement is one-way");
    assert_eq!(*late.1.lock(), [0]);
    let replacement = UiMediaStream::new();
    let weak = replacement.revoke_on_drop();
    assert!(host.bind_media(0, NAME, Some(&replacement)));
    drop(replacement);
    assert!(host.media_binding().is_none(), "a guard is not a producer");
    drop(weak);
}
