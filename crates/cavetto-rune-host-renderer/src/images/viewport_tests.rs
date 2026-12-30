//! Real Rune layout, scrolling and CPU readback. No native-window evidence.
use super::*;
use crate::{capture, frame_drawn, view, RuneView};
use cavetto_scene_mutation::ui_backend::UiHostState;
use parking_lot::{Condvar, Mutex};
use rune::{Env, FramePixels, Runtime};
use serde_json::json;

fn row_source(index: usize, side: u32) -> String {
    let image = FramePixels {
        width: side,
        height: side,
        scale: 1.,
        rgba: [234, 18, index as u8, 255]
            .repeat((side * side) as usize)
            .into(),
    };
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(image.to_png().unwrap())
    )
}

fn gallery(rows: usize, side: u32) -> Scene {
    let mut batch = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "virtual_list", ""]),
        json!(["attr", 2, "itemCount", rows]),
        json!(["attr", 2, "itemHeight", 24]),
        json!(["attr", 2, "width", 120]),
        json!(["attr", 2, "height", 96]),
        json!(["insert", 1, 2, null]),
    ];
    for i in 0..rows {
        let id = i + 3;
        batch.extend([
            json!(["create", id, "element", "image", ""]),
            json!(["attr", id, "src", row_source(i, side)]),
            json!(["attr", id, "fit", "fill"]),
            json!(["attr", id, "width", 24]),
            json!(["attr", id, "height", 24]),
            json!(["insert", 2, id, null]),
        ]);
    }
    let mut scene = Scene::default();
    scene.apply_batch(&batch).unwrap();
    scene
}

fn runtime(scene: Scene) -> Runtime<RuneView> {
    let host = UiHostState {
        scene,
        generation: 1,
        ..UiHostState::default()
    };
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let state = RuneView::new(shared, Arc::new(capture::ReadOnly));
    let mut rt = Runtime::new(state, view, (160., 112.), Env::new(false, 1.));
    rt.set_wheel_glide(false);
    rt
}

fn pixel(bytes: &[u8]) -> &[u8] {
    let start = (12 * 160 + 12) * 4;
    &bytes[start..start + 4]
}

fn settle(rt: &mut Runtime<RuneView>) {
    for _ in 0..4 {
        rt.frame(0.);
        frame_drawn(rt);
        let images = &mut rt.state.images;
        images.settle_offscreen();
        if !images.completed() {
            return;
        }
        rt.update(|state, tx| {
            state.refresh(true);
            tx.instant();
        });
    }
    panic!("the settled viewport kept scheduling redraws");
}

#[test]
fn virtual_rows_are_decoded_before_snapshot_readback() {
    let png = capture::render(&gallery(1, 1024), 160, 112, 1.).unwrap();
    let (_, _, pixels) =
        futures_lite::future::block_on(rune::image::decode_rgba_scaled(png, 160, LIMITS)).unwrap();
    assert_eq!(pixel(&pixels), &[234, 18, 0, 255]);
}

#[test]
fn one_visible_row_replaces_pixels_and_recovers_from_an_invalid_source() {
    let mut rt = runtime(gallery(1, 2));
    settle(&mut rt);
    let first = rt.capture_subtree_pixels("cavetto-surface").unwrap();
    assert_eq!(pixel(&first.rgba()), &[234, 18, 0, 255]);

    // The producer, generation, row id and dimensions remain unchanged.
    for (src, expected) in [
        (row_source(91, 2), Some(91)),
        ("data:image/png;base64,AA==".to_string(), None),
        (row_source(203, 2), Some(203)),
        (row_source(0, 2), Some(0)),
    ] {
        rt.update(|state, tx| {
            state
                .shared
                .0
                .lock()
                .scene
                .apply_batch(&[json!(["attr", 3, "src", src])])
                .unwrap();
            assert!(state.refresh(false));
            tx.instant();
        });
        settle(&mut rt);
        let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        let entries = rt.state.images.entries.borrow();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[&3].raster.is_some(), expected.is_some());
        if let Some(blue) = expected {
            assert_eq!(pixel(&frame.rgba()), &[234, 18, blue, 255]);
        } else {
            assert_ne!(pixel(&frame.rgba()), &[234, 18, 91, 255]);
        }
    }
}

#[test]
fn scrolling_past_the_cache_limit_and_back_still_paints_each_row() {
    let mut rt = runtime(gallery(160, 2));
    settle(&mut rt);
    for row in (0..=156).step_by(4).chain([152, 8, 0]) {
        let top = rt.state.virtual_list_stats()[0]["visible"]["start"]
            .as_u64()
            .unwrap() as i32;
        rt.wheel(12., 12., ((top - row) * 24) as f32);
        settle(&mut rt);
        let first = &rt.state.virtual_list_stats()[0]["visible"]["start"];
        assert_eq!(
            first,
            &json!(row),
            "from row {top}, offset {:?}, max {:?}",
            rt.scroll_offset_f64(&crate::node_key(1, 2)),
            rt.scroll_max_f64(&crate::node_key(1, 2))
        );
        let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        assert_eq!(
            pixel(&frame.rgba()),
            &[234, 18, row as u8, 255],
            "row {row}"
        );
        let entries = rt.state.images.entries.borrow();
        assert!(entries.len() <= MAX_IMAGES);
        assert!(entries.values().map(|entry| entry.bytes).sum::<usize>() <= MAX_BYTES * 2);
        assert!(entries.values().map(|entry| entry.pixels).sum::<u64>() <= MAX_PIXELS * 2);
    }
}

#[test]
fn a_new_leading_row_never_displaces_a_visible_trailing_row() {
    let scene = gallery(MAX_IMAGES + 2, 2);
    let mut images = Images::new(Arc::new(|| {}));
    let first = 3;
    let next = first + MAX_IMAGES as u64;
    let row = |id| scene.node(id).unwrap();
    for id in first..next {
        assert!(images.get(&scene, row(id)).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    assert!(images.get(&scene, row(next)).is_none());
    // All residents are still visible. Repainting forever cannot help.
    images.drawn(&scene, std::iter::once(next).chain(first..next));
    assert!(!images.completed());

    // Only row first has left. An overscan row must not steal its released slot.
    images.drawn(&scene, std::iter::once(next).chain(first + 1..next));
    assert!(images.completed());
    assert!(!images.completed());
    assert!(!images.entries.borrow().contains_key(&first));
    assert!(images.entries.borrow().contains_key(&(next - 1)));
    assert!(images.get(&scene, row(next + 1)).is_none());
    assert!(images.get(&scene, row(next)).is_some());
    images.drawn(&scene, first + 1..=next);
    assert!(images.priority.borrow().is_empty());

    // A producer change must discard both work and stale slot reservations.
    assert!(images.get(&scene, row(first)).is_none());
    images.drawn(&scene, first..next);
    assert!(images.retry.get());
    images.sync(&scene, true);
    assert!(!images.constrained.get());
    assert!(!images.completed());
    assert!(images.priority.borrow().is_empty());
    assert!(images.entries.borrow().is_empty());
}

#[test]
fn a_saturated_view_reclaims_hidden_images_even_when_nothing_is_missing() {
    let first = 3;
    let next = first + MAX_IMAGES as u64;
    let scene = gallery(MAX_IMAGES + 1, 2);
    for visible in [4, 0] {
        let mut images = Images::new(Arc::new(|| {}));
        images.wake = Arc::new(|| panic!("a cache hit must not request another frame"));
        for id in first..next {
            assert!(images.get(&scene, scene.node(id).unwrap()).is_some());
        }
        images.settle_offscreen();
        assert!(images.completed());
        assert!(images.get(&scene, scene.node(next).unwrap()).is_none());

        // The missed row was outside the final clip. Only hits, or no
        // images at all, remain in the completed layout.
        images.drawn(&scene, first..first + visible);
        let ids: Vec<_> = images.entries.borrow().keys().copied().collect();
        assert_eq!(ids, (first..first + visible).collect::<Vec<_>>());
        assert!(images.priority.borrow().is_empty());
        assert!(!images.completed());

        // Once the pressure clears, a new overscan row can be reused.
        assert!(images.get(&scene, scene.node(next).unwrap()).is_some());
        images.drawn(&scene, first..first + visible);
        assert!(images.entries.borrow().contains_key(&next));
    }
}

#[test]
fn invalid_sources_cannot_exhaust_the_raster_slots() {
    let mut scene = gallery(MAX_IMAGES + 1, 2);
    let next = 3 + MAX_IMAGES as u64;
    let changes = (3..next)
        .map(|id| json!(["attr", id, "src", "data:image/png;base64,AA=="]))
        .collect::<Vec<_>>();
    scene.apply_batch(&changes).unwrap();
    let images = Images::new(Arc::new(|| {}));
    for id in 3..next {
        assert!(images.get(&scene, scene.node(id).unwrap()).is_none());
    }
    // A saturated layout must establish visibility before borrowing a slot.
    assert!(images.get(&scene, scene.node(next).unwrap()).is_none());
    images.drawn(&scene, 3..=next);
    assert!(images.priority.borrow().contains(&next));
    assert!(images.get(&scene, scene.node(next).unwrap()).is_some());
    assert!(images.entries.borrow().len() <= MAX_IMAGES);
}

fn header_only_png(side: u32) -> String {
    // The PNG signature and complete IHDR satisfy Rune's bounds probe.
    // There is no IDAT, so the actual decoder must report an error.
    let png = decode_uri(&row_source(0, side)).unwrap().encoded;
    let src = format!("data:image/png;base64,{}", STANDARD.encode(&png[..33]));
    assert_eq!(decode_uri(&src).unwrap().size, [side, side]);
    src
}

fn failed_gallery(count: usize) -> (Scene, Images, u64) {
    let first_bad = 3 + MAX_IMAGES as u64 - 1;
    let target = first_bad + count as u64;
    let mut scene = gallery(MAX_IMAGES + count + 1, 2);
    let invalid = header_only_png(2);
    let changes = (first_bad..target)
        .map(|id| json!(["attr", id, "src", invalid]))
        .collect::<Vec<_>>();
    scene.apply_batch(&changes).unwrap();
    let mut images = Images::new(Arc::new(|| {}));
    for id in 3..first_bad {
        assert!(images.get(&scene, scene.node(id).unwrap()).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    let (bad, _) = images.get(&scene, scene.node(first_bad).unwrap()).unwrap();
    for id in first_bad + 1..=target {
        assert!(images.get(&scene, scene.node(id).unwrap()).is_none());
    }
    images.drawn(&scene, 3..=target);
    assert!(bad.wait().is_err());
    assert!(images.completed());
    (scene, images, target)
}

fn settle_visible(images: &mut Images, scene: &Scene, ids: impl Iterator<Item = u64> + Clone) {
    for _ in 0..=2 * ids.clone().count() + 2 {
        for id in ids.clone() {
            drop(images.get(scene, scene.node(id).unwrap()));
        }
        images.drawn(scene, ids.clone());
        images.settle_offscreen();
        let entries = images.entries.borrow();
        assert!(entries.len() <= MAX_IMAGES);
        assert!(entries.values().map(|e| e.bytes).sum::<usize>() <= MAX_BYTES * 2);
        assert!(entries.values().map(|e| e.pixels).sum::<u64>() <= MAX_PIXELS * 2);
        assert!(images.priority.borrow().len() <= MAX_IMAGES);
        drop(entries);
        if !images.completed() {
            return;
        }
    }
    panic!("visible decoder failures kept the cache awake");
}

#[test]
fn a_visible_miss_can_use_free_space_during_an_unrelated_decode() {
    for replace in [false, true] {
        let mut scene = gallery(MAX_IMAGES + 1, 2);
        let mut images = Images::new(Arc::new(|| {}));
        for id in 3..3 + MAX_IMAGES as u64 {
            assert!(images.get(&scene, scene.node(id).unwrap()).is_some());
        }
        let extra = scene.node(3 + MAX_IMAGES as u64).unwrap();
        assert!(images.get(&scene, extra).is_none());
        images.drawn(&scene, [3, 4].into_iter());
        assert!(images.entries.borrow()[&3].pending);
        // Scroll a row into view or replace a source between completed frames.
        let next = if replace {
            scene
                .apply_batch(&[json!(["attr", 4, "src", row_source(88, 4)])])
                .unwrap();
            images.sync(&scene, false);
            4
        } else {
            5
        };
        let row = scene.node(next).unwrap();
        assert!(images.get(&scene, row).is_none());
        images.drawn(&scene, [3, next].into_iter());
        assert!(images.get(&scene, row).is_some(), "replace={replace}");
        assert!(images.entries.borrow()[&3].pending);
        settle_visible(&mut images, &scene, [3, next].into_iter());
        assert_eq!(images.entries.borrow().len(), 2);
    }
}

#[test]
fn delayed_decode_failures_cannot_starve_a_visible_raster() {
    for count in [2, MAX_IMAGES + 1] {
        let (scene, mut images, target) = failed_gallery(count);
        settle_visible(&mut images, &scene, 3..=target);
        let entries = images.entries.borrow();
        assert_eq!(entries.len(), MAX_IMAGES);
        assert!(entries[&target].raster.as_ref().unwrap().0.is_ready());
        assert!((3..3 + MAX_IMAGES as u64 - 1).all(|id| entries.contains_key(&id)));
        drop(entries);
        images.drawn(&scene, 3..=target);
        assert!(!images.completed(), "a full successful layout must settle");
    }
}

#[test]
fn a_provisional_reservation_does_not_skip_a_larger_row_after_failure() {
    let resident = row_source(7, 512);
    let bad = 3 + MAX_PIXELS * 2 / (512 * 512) - 1;
    let (large, small) = (bad + 1, bad + 2);
    let mut scene = gallery((small - 2) as usize, 2);
    let mut changes = (3..bad)
        .map(|id| json!(["attr", id, "src", resident]))
        .collect::<Vec<_>>();
    changes.extend([
        json!(["attr", bad, "src", header_only_png(511)]),
        json!(["attr", large, "src", row_source(8, 32)]),
    ]);
    scene.apply_batch(&changes).unwrap();
    let mut images = Images::new(Arc::new(|| {}));
    for id in 3..bad {
        assert!(images.get(&scene, scene.node(id).unwrap()).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    let (failed, _) = images.get(&scene, scene.node(bad).unwrap()).unwrap();
    // Only 1023 pixels remain until the invalid header is retired.
    assert!(images.get(&scene, scene.node(large).unwrap()).is_none());
    images.drawn(&scene, 3..=bad);
    images.drawn(&scene, 3..=small);
    assert_eq!(*images.priority.borrow(), BTreeSet::from([small]));
    assert!(images.get(&scene, scene.node(small).unwrap()).is_some());
    assert!(failed.wait().is_err());
    settle_visible(&mut images, &scene, 3..=small);
    let entries = images.entries.borrow();
    for id in [large, small] {
        assert!(entries[&id].raster.as_ref().unwrap().0.is_ready());
    }
    drop(entries);
    images.drawn(&scene, 3..=small);
    assert!(!images.completed());
}

#[test]
fn a_rejected_decode_releases_its_pixel_budget_for_the_following_row() {
    let resident = row_source(7, 512);
    let first_bad = 3 + MAX_PIXELS * 2 / (512 * 512) - 1;
    let target = first_bad + 2;
    let mut scene = gallery((target - 2) as usize, 2);
    let mut changes = (3..first_bad)
        .map(|id| json!(["attr", id, "src", resident]))
        .collect::<Vec<_>>();
    changes.extend([
        json!(["attr", first_bad, "src", header_only_png(512)]),
        json!(["attr", first_bad + 1, "src", header_only_png(511)]),
        // The second header leaves only 1023 pixels until its decode fails.
        json!(["attr", target, "src", row_source(9, 32)]),
    ]);
    scene.apply_batch(&changes).unwrap();
    let mut images = Images::new(Arc::new(|| {}));
    settle_visible(&mut images, &scene, 3..=target);
    assert_eq!(
        images.entries.borrow()[&target].raster.as_ref().unwrap().1,
        [32, 32]
    );
}

#[test]
fn an_intervening_publication_cannot_skip_a_restored_resident() {
    let (mut scene, mut images, target) = failed_gallery(2);
    images.drawn(&scene, 3..=target);
    let original = source(scene.node(3).unwrap()).to_owned();
    for src in [row_source(200, 3), original] {
        scene
            .apply_batch(&[json!(["attr", 3, "src", src])])
            .unwrap();
        images.sync(&scene, false);
    }
    settle_visible(&mut images, &scene, 3..=target);
    let entries = images.entries.borrow();
    for id in [3, target] {
        assert!(entries[&id].raster.as_ref().unwrap().0.is_ready());
    }
}

#[test]
fn decode_failures_release_budget_even_when_every_refresh_is_dirty() {
    for force in [false, true] {
        let mut scene = gallery(1, 2);
        scene
            .apply_batch(&[json!(["attr", 3, "src", header_only_png(2)])])
            .unwrap();
        let mut rt = runtime(scene.clone());
        let state = &mut rt.state;
        let (image, _) = state.images.get(&scene, scene.node(3).unwrap()).unwrap();
        assert!(image.wait().is_err());
        if !force {
            state
                .shared
                .0
                .lock()
                .scene
                .apply_batch(&[json!(["attr", 3, "alt", "Updated"])])
                .unwrap();
        }
        assert!(state.refresh(force));
        let entries = state.images.entries.borrow();
        let failed = &entries[&3];
        assert!(!failed.pending && failed.raster.is_none());
        assert_eq!((failed.bytes, failed.pixels), (0, 0));
    }
}

#[test]
fn a_generation_change_drops_the_in_progress_recovery() {
    let (scene, mut images, target) = failed_gallery(2);
    images.drawn(&scene, 3..=target);
    images.sync(&scene, true);
    assert!(images.priority.borrow().is_empty());
    assert!(!images.completed());
    assert!(images.get(&scene, scene.node(target).unwrap()).is_some());
}

#[test]
fn clipped_prefetch_cannot_recycle_a_failed_visible_decode() {
    for (healthy, clipped) in [
        (MAX_IMAGES - 1, 0),
        (MAX_IMAGES - 1, 1),
        (MAX_IMAGES - 2, 2),
    ] {
        let bad = 3 + healthy as u64;
        let last = bad + clipped;
        let mut scene = gallery((last - 2) as usize, 2);
        scene
            .apply_batch(&[json!(["attr", bad, "src", header_only_png(2)])])
            .unwrap();
        let mut images = Images::new(Arc::new(|| {}));
        for initial in [true, false] {
            // Layout requests every sibling before the viewport clip is known.
            for id in 3..=last {
                drop(images.get(&scene, scene.node(id).unwrap()));
            }
            images.drawn(&scene, 3..=bad);
            images.settle_offscreen();
            assert_eq!(images.completed(), initial);
            assert!(images.entries.borrow()[&bad].raster.is_none());
        }

        // The newly visible tail can still use a negative slot. No successful
        // resident has left the viewport to make room for it.
        if clipped != 0 {
            settle_visible(&mut images, &scene, 3..=last);
            let entries = images.entries.borrow();
            assert_eq!(entries.len(), MAX_IMAGES);
            assert!(!entries.contains_key(&bad));
            assert!(entries
                .values()
                .all(|e| e.raster.as_ref().unwrap().0.is_ready()));
            drop(entries);
            settle_visible(&mut images, &scene, 3..=bad);
            assert!(images.entries.borrow()[&bad].raster.is_none());
        }
        scene
            .apply_batch(&[json!(["attr", bad, "src", row_source(17, 3)])])
            .unwrap();
        images.sync(&scene, false);
        settle_visible(&mut images, &scene, 3..=bad);
        assert_eq!(
            images.entries.borrow()[&bad].raster.as_ref().unwrap().1,
            [3, 3]
        );
    }
}

#[test]
fn changing_alt_text_cannot_starve_recovery_after_two_bad_decodes() {
    for change in [3, 3 + MAX_IMAGES as u64 - 1] {
        let (mut scene, mut images, target) = failed_gallery(2);
        // Both a resident and a displaced failure can have live labels.
        // Neither changes the visible sources or their order.
        for frame in 0..12 {
            if frame % 2 == 0 {
                scene
                    .apply_batch(&[json!(["attr", change, "alt", format!("row {frame}")])])
                    .unwrap();
                images.sync(&scene, false);
            }
            for id in 3..=target {
                drop(images.get(&scene, scene.node(id).unwrap()));
            }
            images.drawn(&scene, 3..=target);
            images.settle_offscreen();
            if !images.completed() {
                break;
            }
        }
        let entries = images.entries.borrow();
        assert_eq!(entries.len(), MAX_IMAGES);
        assert!(
            entries
                .get(&target)
                .and_then(|entry| entry.raster.as_ref())
                .is_some_and(|(image, _)| image.is_ready()),
            "changing the label of row {change} starved the last raster"
        );
        assert!(!images.retry.get());
    }
}

#[test]
fn exhausted_failures_settle_and_release_the_slot_when_the_view_changes() {
    let (mut scene, mut images, target) = failed_gallery(MAX_IMAGES + 1);
    settle_visible(&mut images, &scene, 3..target);
    // An unrelated repaint of the same failures must not restart the pass.
    for id in 3..target {
        drop(images.get(&scene, scene.node(id).unwrap()));
    }
    images.drawn(&scene, 3..target);
    images.settle_offscreen();
    assert!(!images.completed());
    // No successful resident leaves. A new leading row can still claim the slot.
    settle_visible(
        &mut images,
        &scene,
        std::iter::once(target).chain(3..target),
    );
    assert!(images.entries.borrow()[&target].raster.is_some());
    settle_visible(&mut images, &scene, 3..target);
    assert!(!images.entries.borrow().contains_key(&target));
    let fixed = 3 + MAX_IMAGES as u64 - 1;
    scene
        .apply_batch(&[json!(["attr", fixed, "src", row_source(11, 3)])])
        .unwrap();
    images.sync(&scene, false);
    settle_visible(&mut images, &scene, 3..target);
    assert_eq!(
        images.entries.borrow()[&fixed].raster.as_ref().unwrap().1,
        [3, 3]
    );
    images.sync(&scene, true);
    assert!(images.entries.borrow().is_empty());
    assert!(images.priority.borrow().is_empty());
    assert!(images.get(&scene, scene.node(target).unwrap()).is_some());
}

#[test]
fn a_full_batch_of_bad_visible_sources_cannot_block_a_later_raster() {
    let first = 3;
    let broken = first + MAX_IMAGES as u64;
    let target = broken + MAX_IMAGES as u64 + 1;
    let mut scene = gallery(MAX_IMAGES * 2 + 2, 2);
    let changes = (broken..target)
        .map(|id| json!(["attr", id, "src", "data:image/png;base64,AA=="]))
        .collect::<Vec<_>>();
    scene.apply_batch(&changes).unwrap();
    let row = |id| scene.node(id).unwrap();
    let mut images = Images::new(Arc::new(|| {}));
    for id in first..broken {
        assert!(images.get(&scene, row(id)).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());

    // A single resident leaves. The next visible rows are all invalid
    // until the final image, which must fit on the reserved repaint.
    for id in broken..=target {
        assert!(images.get(&scene, row(id)).is_none());
    }
    images.drawn(&scene, first + 1..=target);
    assert!(images.completed());
    assert!(images.priority.borrow().len() <= MAX_IMAGES);
    for id in broken..target {
        assert!(images.get(&scene, row(id)).is_none());
    }
    let (image, _) = images.get(&scene, row(target)).expect("visible raster");
    assert_eq!(image.wait().unwrap(), [2, 2]);
    assert!(images.completed());
    images.drawn(&scene, first + 1..=target);
    assert!(
        !images.completed(),
        "invalid rows must not keep waking the view"
    );
    let entries = images.entries.borrow();
    assert_eq!(entries.len(), MAX_IMAGES);
    assert!((first + 1..broken).all(|id| entries.contains_key(&id)));
    assert!(entries.contains_key(&target));
}

#[test]
fn overflow_skips_images_that_cannot_fit_the_released_pixel_budget() {
    let side = 512;
    let first = 3;
    let large = first + (MAX_PIXELS * 2) / (side * side);
    let target = large + MAX_IMAGES as u64;
    let mut scene = gallery((target - first + 1) as usize, 2);
    let resident = row_source(0, side as u32);
    let oversized = row_source(1, side as u32 + 1);
    let changes = (first..target)
        .map(|id| {
            let uri = if id < large { &resident } else { &oversized };
            json!(["attr", id, "src", uri])
        })
        .collect::<Vec<_>>();
    scene.apply_batch(&changes).unwrap();
    let row = |id| scene.node(id).unwrap();
    let mut images = Images::new(Arc::new(|| {}));
    for id in first..large {
        assert!(images.get(&scene, row(id)).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    assert!(images.get(&scene, row(target)).is_none());
    images.drawn(&scene, first + 1..=target);
    assert!(images.completed());
    assert!(images.get(&scene, row(large)).is_none());
    let (image, _) = images
        .get(&scene, row(target))
        .expect("small visible image fits");
    assert_eq!(image.wait().unwrap(), [2, 2]);
    assert!(images.completed());
    images.drawn(&scene, first + 1..=target);
    assert!(!images.completed());
    assert_eq!(
        images
            .entries
            .borrow()
            .values()
            .map(|e| e.pixels)
            .sum::<u64>(),
        MAX_PIXELS * 2 - side * side + 4
    );
}

#[test]
fn a_full_visible_cache_does_not_reserve_another_overflow_batch() {
    let first = 3;
    let next = first + MAX_IMAGES as u64;
    let scene = gallery(2 * MAX_IMAGES + 2, 2);
    let row = |id| scene.node(id).unwrap();
    let mut images = Images::new(Arc::new(|| {}));
    for id in first..next {
        assert!(images.get(&scene, row(id)).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    assert!(images.get(&scene, row(next)).is_none());
    images.drawn(&scene, first + 1..=next);
    assert!(images.completed());
    assert!(images.get(&scene, row(next)).is_some());
    images.settle_offscreen();
    assert!(images.completed());
    assert!(!images.priority.borrow().is_empty());

    // All the misses precede the residents in the layout iteration.
    let visible = (next + 1..=next + MAX_IMAGES as u64 + 1).chain(first + 1..=next);
    for _ in 0..2 {
        images.drawn(&scene, visible.clone());
        assert!(!images.completed(), "all resident slots are still visible");
        assert!(images.priority.borrow().is_empty());
    }
}

#[test]
fn pixel_pressure_reclaims_only_the_hidden_reservation() {
    let side = 512;
    let count = (MAX_PIXELS * 2) / (u64::from(side) * u64::from(side));
    assert!(count < MAX_IMAGES as u64);
    let next = 3 + count;
    let uri = row_source(0, side);
    let mut scene = gallery(count as usize + 1, 2);
    let changes = (3..=next)
        .map(|id| json!(["attr", id, "src", uri]))
        .collect::<Vec<_>>();
    scene.apply_batch(&changes).unwrap();
    let mut images = Images::new(Arc::new(|| {}));
    for id in 3..next {
        assert!(images.get(&scene, scene.node(id).unwrap()).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    assert!(images.get(&scene, scene.node(next).unwrap()).is_none());
    images.drawn(&scene, 4..=next);
    assert!(images.completed());
    assert!(images.get(&scene, scene.node(next).unwrap()).is_some());
    assert_eq!(
        images
            .entries
            .borrow()
            .values()
            .map(|e| e.pixels)
            .sum::<u64>(),
        MAX_PIXELS * 2
    );
}

#[test]
fn clipped_siblings_do_not_starve_a_visible_snapshot() {
    let mut batch = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "panel", ""]),
        json!(["attr", 2, "width", 160]),
        json!(["attr", 2, "height", 112]),
        json!(["insert", 1, 2, null]),
    ];
    let uri = row_source(0, 2);
    for i in 0..=MAX_IMAGES {
        let id = i + 3;
        let left = if i == MAX_IMAGES { 0 } else { 170 };
        batch.extend([
            json!(["create", id, "element", "image", ""]),
            json!(["attr", id, "src", uri]),
            json!(["attr", id, "position", "absolute"]),
            json!(["attr", id, "top", 0]),
            json!(["attr", id, "left", left]),
            json!(["attr", id, "height", 24]),
            json!(["attr", id, "width", 24]),
            json!(["insert", 2, id, null]),
        ]);
    }
    let mut scene = Scene::default();
    scene.apply_batch(&batch).unwrap();
    let mut rt = runtime(scene.clone());
    settle(&mut rt);
    let state = rt.state.shared.0.lock();
    assert!(!state.painted_bounds.contains_key(&3));
    assert_eq!(state.local_bounds_by_node[&3].x, 170.);
    assert!(state.painted_bounds.contains_key(&(3 + MAX_IMAGES as u64)));
    drop(state);
    let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
    assert_eq!(pixel(&frame.rgba()), &[234, 18, 0, 255]);
    let png = capture::render(&scene, 160, 112, 1.).unwrap();
    let (_, _, pixels) =
        futures_lite::future::block_on(rune::image::decode_rgba_scaled(png, 160, LIMITS)).unwrap();
    assert_eq!(pixel(&pixels), &[234, 18, 0, 255]);
}

fn failed_snapshot_scene() -> Scene {
    let mut batch = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "panel", ""]),
        json!(["attr", 2, "width", 160]),
        json!(["attr", 2, "height", 112]),
        json!(["insert", 1, 2, null]),
    ];
    let good = row_source(12, 2);
    let bad = header_only_png(2);
    for i in 0..=MAX_IMAGES + 1 {
        let id = i + 3;
        let last = i == MAX_IMAGES + 1;
        let src = if i < MAX_IMAGES - 1 || last {
            &good
        } else {
            &bad
        };
        batch.extend([
            json!(["create", id, "element", "image", ""]),
            json!(["attr", id, "src", src]),
            json!(["attr", id, "position", "absolute"]),
            json!(["attr", id, "top", if last { 0 } else { i / 32 * 4 }]),
            json!(["attr", id, "left", if last { 0 } else { 32 + i % 32 * 4 }]),
            json!(["attr", id, "height", if last { 24 } else { 4 }]),
            json!(["attr", id, "width", if last { 24 } else { 4 }]),
            json!(["insert", 2, id, null]),
        ]);
    }
    let mut scene = Scene::default();
    scene.apply_batch(&batch).unwrap();
    scene
}

#[test]
fn overflow_after_a_settled_failure_only_retries_visible_rasters() {
    let bad = 3 + MAX_IMAGES as u64 - 1;
    let extra = bad + 1;
    for (left, src, resident) in [
        (32, header_only_png(3), extra),
        (170, header_only_png(3), bad),
        (32, "data:image/png;base64,AA==".to_owned(), bad),
    ] {
        // Exactly 128 rows finish before the first overflow. No earlier
        // allocation miss has activated the viewport recovery pass.
        let mut scene = failed_snapshot_scene();
        scene
            .apply_batch(&[
                json!(["remove", 2, extra + 1]),
                json!(["attr", extra, "hidden", true]),
                json!(["attr", extra, "src", src]),
                json!(["attr", extra, "left", left]),
            ])
            .unwrap();
        let mut rt = runtime(scene);
        settle(&mut rt);
        assert!(!rt.state.images.constrained());
        assert!(rt.state.images.entries.borrow()[&bad].raster.is_none());

        rt.update(|state, tx| {
            state
                .shared
                .0
                .lock()
                .scene
                .apply_batch(&[json!(["attr", extra, "hidden", false])])
                .unwrap();
            assert!(state.refresh(false));
            tx.instant();
        });
        settle(&mut rt);
        let entries = rt.state.images.entries.borrow();
        assert_eq!(entries.len(), MAX_IMAGES);
        assert!(entries[&resident].raster.is_none());
        assert!((3..bad).all(|id| entries[&id].raster.as_ref().unwrap().0.is_ready()));
    }
}

#[test]
fn snapshot_waits_for_a_visible_replacement_after_a_decode_error() {
    let scene = failed_snapshot_scene();
    let png = capture::render(&scene, 160, 112, 1.).unwrap();
    let (_, _, pixels) =
        futures_lite::future::block_on(rune::image::decode_rgba_scaled(png, 160, LIMITS)).unwrap();
    assert_eq!(pixel(&pixels), &[234, 18, 12, 255]);
}

#[test]
fn clipped_tail_after_a_visible_decode_failure_allows_capture() {
    let mut scene = failed_snapshot_scene();
    let bad = 3 + MAX_IMAGES as u64 - 1;
    let clipped = bad + 2;
    scene
        .apply_batch(&[
            json!(["remove", 2, bad + 1]),
            json!(["attr", clipped, "left", 170]),
            json!(["attr", 3, "left", 0]),
            json!(["attr", 3, "width", 24]),
            json!(["attr", 3, "height", 24]),
        ])
        .unwrap();
    let png = capture::render(&scene, 160, 112, 1.).unwrap();
    let (_, _, pixels) =
        futures_lite::future::block_on(rune::image::decode_rgba_scaled(png, 160, LIMITS)).unwrap();
    assert_eq!(pixel(&pixels), &[234, 18, 12, 255]);
}

#[test]
fn viewport_clips_only_drawn_geometry_and_preserves_reveal_targets() {
    let mut scene = Scene::default();
    let mut batch = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "panel", ""]),
        json!(["attr", 2, "width", 160]),
        json!(["attr", 2, "height", 112]),
        json!(["insert", 1, 2, null]),
    ];
    for (id, x, y) in [(3, -10, -5), (4, 150, 104), (5, 160, 12), (6, 64, -24)] {
        batch.extend([
            json!(["create", id, "element", "button", ""]),
            json!(["attr", id, "position", "absolute"]),
            json!(["attr", id, "top", y]),
            json!(["attr", id, "left", x]),
            json!(["attr", id, "height", 24]),
            json!(["attr", id, "width", 24]),
            json!(["insert", 2, id, null]),
        ]);
    }
    scene.apply_batch(&batch).unwrap();
    let mut rt = runtime(scene);
    settle(&mut rt);
    {
        let state = rt.state.shared.0.lock();
        let first = &state.painted_bounds[&3];
        assert_eq!(
            [first.x, first.y, first.width, first.height],
            [0., 0., 14., 19.]
        );
        let last = &state.painted_bounds[&4];
        assert_eq!(
            [last.x, last.y, last.width, last.height],
            [150., 104., 10., 8.]
        );
        assert!(!state.painted_bounds.contains_key(&5));
        assert!(!state.painted_bounds.contains_key(&6));
        assert_eq!(state.local_bounds_by_node[&3].x, -10.);
        assert_eq!(state.local_bounds_by_node[&5].x, 160.);
    }
    rt.set_viewport((200., 120.), 2.);
    settle(&mut rt);
    let state = rt.state.shared.0.lock();
    assert_eq!(state.painted_bounds[&5].width, 24.);
    assert_eq!(state.painted_bounds[&5].scale_factor, Some(2.));
}

#[test]
fn rapidly_reversed_pressure_skips_the_abandoned_reservation() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut scene = gallery(MAX_IMAGES + 2, 2);
    let wakeups = Arc::new(AtomicUsize::new(0));
    let counter = wakeups.clone();
    // Count only the retry requested by layout. Decoder wakes are asynchronous.
    let mut images = Images::new(Arc::new(|| {}));
    images.wake = Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    // Saturate before a frame reverses direction twice. Only the latest
    // requested image may borrow the single slot from the row that left.
    let first = 3;
    let next = first + MAX_IMAGES as u64;
    for id in first..next {
        assert!(images.get(&scene, scene.node(id).unwrap()).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    assert!(images.get(&scene, scene.node(next).unwrap()).is_none());
    images.drawn(&scene, first + 1..=next);
    images.drawn(&scene, (first + 1..next).chain([next + 1]));
    images.drawn(&scene, (first + 1..next).chain([next + 1]));
    assert_eq!(wakeups.load(Ordering::Relaxed), 1);
    assert!(images.completed());
    assert!(!images.completed());
    assert!(images.get(&scene, scene.node(next).unwrap()).is_none());
    assert!(images.get(&scene, scene.node(next + 1).unwrap()).is_some());
    assert_eq!(images.entries.borrow().len(), MAX_IMAGES);

    // Unmount a row before a decoder can publish it. The independent view
    // and its same-numbered row must remain usable.
    let mut other = Images::new(Arc::new(|| {}));
    assert!(other.get(&scene, scene.node(next + 1).unwrap()).is_some());
    scene
        .apply_batch(&[json!(["remove", 2, next + 1])])
        .unwrap();
    images.sync(&scene, false);
    assert!(!images.entries.borrow().contains_key(&(next + 1)));
    assert_eq!(other.entries.borrow().len(), 1);
    other.settle_offscreen();
    assert!(other.completed());
    assert!(other.entries.borrow()[&(next + 1)]
        .raster
        .as_ref()
        .unwrap()
        .0
        .is_ready());
}

#[test]
fn unmount_before_retry_releases_the_reservation_to_the_returning_row() {
    const ROWS: usize = MAX_IMAGES + 32;
    let scene = gallery(ROWS, 2);
    let mut moving = runtime(scene.clone());
    let mut pinned = runtime(scene.clone());
    settle(&mut pinned);
    settle(&mut moving);
    // Fill the cache before jumping. Paging a few rows at a time can
    // reclaim a clipped miss without ever needing a visible retry.
    let images = &mut moving.state.images;
    for id in 3..3 + MAX_IMAGES as u64 {
        assert!(images.get(&scene, scene.node(id).unwrap()).is_some());
    }
    images.settle_offscreen();
    assert!(images.completed());
    assert_eq!(images.entries.borrow().len(), MAX_IMAGES);
    moving.wheel(12., 12., -(ROWS as f32) * 24.);
    moving.frame(0.);
    frame_drawn(&moving);
    let images = &moving.state.images;
    assert!(images.retry.get());
    assert!(!images.entries.borrow().contains_key(&3));
    let mut changes: Vec<_> = images
        .priority
        .borrow()
        .iter()
        .map(|id| json!(["remove", 2, id]))
        .collect();
    assert!(!changes.is_empty());
    changes.push(json!(["attr", 2, "itemCount", ROWS - changes.len()]));
    changes.push(json!(["attr", 3, "src", row_source(203, 2)]));
    moving.update(|state, tx| {
        state.shared.0.lock().scene.apply_batch(&changes).unwrap();
        assert!(state.refresh(false));
        tx.instant();
    });
    moving.wheel(12., 12., ROWS as f32 * 24.);
    moving.frame(0.);
    // Check the first returning layout before a later redraw can hide a miss.
    let images = &moving.state.images;
    assert!(images
        .entries
        .borrow()
        .get(&3)
        .is_some_and(|e| e.raster.is_some()));
    assert!(!images.retry.get());
    for (rt, blue) in [(&mut moving, 203), (&mut pinned, 0)] {
        settle(rt);
        assert_eq!(
            rt.state.virtual_list_stats()[0]["visible"]["start"],
            json!(0)
        );
        let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        assert_eq!(pixel(&frame.rgba()), &[234, 18, blue, 255]);
        let entries = rt.state.images.entries.borrow();
        assert!(entries.len() <= MAX_IMAGES);
        assert!(entries.values().map(|e| e.bytes).sum::<usize>() <= MAX_BYTES * 2);
        assert!(entries.values().map(|e| e.pixels).sum::<u64>() <= MAX_PIXELS * 2);
    }
}
