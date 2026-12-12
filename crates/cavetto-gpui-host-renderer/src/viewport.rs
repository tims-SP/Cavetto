//! UniformList demand follows the GPUI prepaint range. A measurement of row
//! zero during a distant jump must never trigger a request for the first page.
use crate::{EventDispatcherFn, HostStateTable};
use cavetto_scene_mutation::contract::{ListenerRegistration, NodeCategory};
use cavetto_scene_mutation::{Scene, SceneNode};
use gpui::{
    AnyElement, App, Bounds, Image, IntoElement, Pixels, Point, UniformListDecoration,
    UniformListScrollHandle, Window,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use web_time::Instant;

// Bound encoded image storage independently of GPUI's decoded pixel cache.
const CACHE_BYTES: usize = 4 * 1024 * 1024;
const CACHE_ITEMS: usize = 64;

#[derive(Default)]
pub(crate) struct InlineImages {
    // Weak keys cannot keep retired Scenes alive. Copy-on-write makes node
    // identity a cheap check for changes to a large data URI.
    entries: VecDeque<(u64, Weak<SceneNode>, Arc<Image>)>,
    pub bytes: usize,
    pub hits: u64,
    pub conversions: u64,
    pub conversion_ns: u64,
    pub evictions: u64,
    pub prefetched: u64,
}

impl InlineImages {
    pub fn retain(&mut self, scene: &Scene) {
        self.entries.retain(|(id, key, image)| {
            let keep = scene
                .nodes()
                .get(id)
                .is_some_and(|node| key.as_ptr() == Arc::as_ptr(node));
            if !keep {
                self.bytes -= image.bytes.len();
            }
            keep
        })
    }

    pub fn get(&mut self, scene: &Scene, id: u64, src: &str) -> Option<Arc<Image>> {
        let node = scene.nodes().get(&id)?;
        if let Some(ix) = self
            .entries
            .iter()
            .position(|(_, key, _)| key.as_ptr() == Arc::as_ptr(node))
        {
            self.hits += 1;
            let entry = self.entries.remove(ix)?;
            let image = entry.2.clone();
            self.entries.push_back(entry);
            return Some(image);
        }
        let start = Instant::now();
        let image = Arc::new(crate::renderer::decode_data_uri_image(src)?);
        self.conversion_ns += start.elapsed().as_nanos() as u64;
        self.conversions += 1;
        if image.bytes.len() <= CACHE_BYTES {
            while self.bytes + image.bytes.len() > CACHE_BYTES || self.entries.len() >= CACHE_ITEMS
            {
                self.bytes -= self.entries.pop_front()?.2.bytes.len();
                self.evictions += 1;
            }
            self.bytes += image.bytes.len();
            self.entries
                .push_back((id, Arc::downgrade(node), image.clone()));
        }
        Some(image)
    }
}

#[derive(Default)]
pub(crate) struct ListWindow {
    pub handle: UniformListScrollHandle,
    pub visible: Range<usize>,
    demand: Range<usize>,
    backwards: bool,
    rows_bound: usize,
    warmed: Option<usize>,
    reuses: u64,
    replacements: u64,
    listener: Option<ListenerRegistration>,
    dispatch_pending: bool,
}

impl ListWindow {
    pub fn stats(&self, id: u64) -> Value {
        json!({"node":id, "visible":self.visible, "requested":self.demand, "rows_bound":self.rows_bound,
            "prefetched_row":self.warmed, "prefetch_entered_view":self.reuses,
            "prefetch_replacements":self.replacements})
    }

    fn observe(
        &mut self,
        range: Range<usize>,
        count: usize,
        extra: usize,
        bound: Range<usize>,
    ) -> bool {
        if range.start != self.visible.start {
            self.backwards = range.start < self.visible.start;
        }
        self.rows_bound = range
            .end
            .min(bound.end)
            .saturating_sub(range.start.max(bound.start));
        let reserve = extra / 4;
        let (before, after) = if self.backwards {
            (extra - reserve, reserve)
        } else {
            (reserve, extra - reserve)
        };
        let next = range.start.saturating_sub(before)..range.end.saturating_add(after).min(count);
        let changed = self.demand != next;
        if changed {
            if let Some(warmed) = self.warmed.take() {
                if range.contains(&warmed) {
                    self.reuses += 1;
                } else {
                    self.replacements += 1;
                }
            }
        }
        self.demand = next;
        self.visible = range;
        changed
    }
}

pub(crate) struct Viewport {
    pub scene: Scene,
    pub id: u64,
    pub offset: usize,
    pub extra: usize,
    pub host: Rc<RefCell<HostStateTable>>,
    pub window_id: String,
    pub dispatch: EventDispatcherFn,
}

impl UniformListDecoration for Viewport {
    fn compute(
        &self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: Point<Pixels>,
        _: Pixels,
        count: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let node = self.scene.node(self.id).unwrap();
        let bound = self.offset..self.offset.saturating_add(node.children.len());
        let mut state = self.host.borrow_mut();
        let list = state.windows.entry(self.id).or_default();
        let changed = list.observe(range.clone(), count, self.extra, bound);
        let listener = node.listeners.get("rangechange").filter(|r| r.enabled);
        let notify = changed || list.dispatch_pending || list.listener.as_ref() != listener;
        list.listener = listener.cloned();
        list.dispatch_pending = notify && listener.is_some();
        let demand = list.demand.clone();
        if changed {
            let next = if list.backwards {
                range.start.checked_sub(1)
            } else {
                Some(range.end)
            };
            // Warm at most one neighboring inline thumbnail. GPUI owns async
            // pixel decode. Never speculatively issue a network request.
            if let Some((index, row)) = next
                .filter(|n| demand.contains(n))
                .and_then(|n| {
                    let id = node.children.get(n.checked_sub(self.offset)?)?;
                    Some((n, self.scene.node(*id)?))
                })
                .filter(|(_, row)| {
                    NodeCategory::from_node(&row.kind, &row.name) == NodeCategory::Image
                })
            {
                if let Some(src) = row
                    .attrs
                    .get("src")
                    .or_else(|| row.attrs.get("source"))
                    .or_else(|| row.attrs.get("uri"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.starts_with("data:image/png;") && s.len() <= 64 * 1024)
                {
                    if let Some(image) = state.images.get(&self.scene, row.id, src) {
                        // An encoded byte limit alone cannot bound decoded size.
                        // Only speculate on single-frame PNG thumbnails.
                        if small_png(&image.bytes) {
                            image.use_render_image(window, cx);
                            state.images.prefetched += 1;
                            state.windows.get_mut(&self.id).unwrap().warmed = Some(index);
                        }
                    }
                }
            }
        }
        if notify && listener.is_some() {
            let value = json!({"start":demand.start,"end":demand.end,"visibleStart":range.start,"visibleEnd":range.end});
            let chain = state.build_dispatch_chain(
                &self.scene,
                self.id,
                "rangechange",
                &self.window_id,
                None,
                None,
                None,
                Some(value),
                None,
            );
            let dispatch = self.dispatch.clone();
            let weak = Rc::downgrade(&self.host);
            let id = self.id;
            let revision = self.scene.clone();
            cx.defer(move |_| {
                if weak.upgrade().is_some_and(|hs| {
                    let mut host = hs.borrow_mut();
                    host.is_layout_current(&revision)
                        && host.windows.get_mut(&id).is_some_and(|list| {
                            list.demand == demand && std::mem::take(&mut list.dispatch_pending)
                        })
                }) {
                    dispatch(chain);
                }
            });
        }
        gpui::div().into_any_element()
    }
}

fn small_png(bytes: &[u8]) -> bool {
    if bytes.len() < 24 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return false;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (1..=512).contains(&width)
        && (1..=512).contains(&height)
        && !bytes.windows(4).any(|chunk| chunk == b"acTL")
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::render_scene_tree;
    use base64::Engine;
    use cavetto_scene_mutation::contract::HostEvent;
    use gpui::{Context, Render, ScrollStrategy, TestAppContext, TestDispatcher};
    use std::io::Cursor;
    use std::time::Instant;

    struct TestView {
        scene: Scene,
        state: Rc<RefCell<HostStateTable>>,
        events: Rc<RefCell<Vec<HostEvent>>>,
    }

    impl Render for TestView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let events = self.events.clone();
            render_scene_tree(
                &self.scene,
                self.state.clone(),
                "test".into(),
                Rc::new(move |chain| events.borrow_mut().extend(chain)),
                window,
                cx,
            )
        }
    }

    #[test]
    fn large_jump_and_reversal_follow_prepaint_not_measurement() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "virtual_list", ""]),
                json!(["insert", 1, 2, null]),
                json!(["attr", 2, "itemCount", 100_000]),
                json!(["attr", 2, "itemHeight", 24]),
                json!(["attr", 2, "itemOffset", 90_000]),
                json!(["attr", 2, "overscan", 12]),
                json!(["event", 2, "rangechange", true]),
                json!(["create", 3, "element", "button", ""]),
                json!(["insert", 2, 3, null]),
            ])
            .unwrap();
        let state = Rc::new(RefCell::new(HostStateTable::new()));
        let events = Rc::new(RefCell::new(vec![]));
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let (_, win) = app.add_window_view(|_, _| TestView {
            scene,
            state: state.clone(),
            events: events.clone(),
        });
        win.refresh().unwrap();
        win.run_until_parked();
        let handle = state.borrow().windows[&2].handle.clone();
        let mut visible = Vec::new();
        for index in [90_000, 89_980, 90_000] {
            events.borrow_mut().clear();
            handle.scroll_to_item_strict(index, ScrollStrategy::Top);
            win.update(|w, _| w.refresh());
            win.run_until_parked();
            let hs = state.borrow();
            let list = &hs.windows[&2];
            visible.push((list.visible.clone(), list.demand.clone()));
            assert_eq!(list.visible.start, index);
            assert_eq!(list.rows_bound, usize::from(index == 90_000));
            assert_eq!(list.demand.len(), list.visible.len() + 12);
            assert_eq!(
                list.visible.start - list.demand.start,
                if index < 90_000 { 9 } else { 3 }
            );
            assert_eq!(events.borrow().len(), 1);
            assert_eq!(
                events.borrow()[0].value.as_ref().unwrap()["visibleStart"],
                index
            );
            assert_eq!(hs.entries.len(), 3);
            assert_eq!(hs.reconciliations, 1);
        }
        println!("IR03/17 visible and requested rows {visible:?}");
    }

    #[test]
    fn inline_thumbnails_share_bytes_and_gpui_decodes_actual_pixels() {
        let mut scene = Scene::default();
        let mut batch = vec![json!(["create", 1, "fragment", "", ""])];
        for index in 2..18 {
            let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([index, 0, 0, 255]));
            let mut buffer = Cursor::new(Vec::new());
            img.write_to(&mut buffer, image::ImageFormat::Png).unwrap();
            let url = format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(buffer.into_inner())
            );
            batch.extend([
                json!(["create", index, "element", "image", ""]),
                json!(["attr", index, "src", url]),
                json!(["attr", index, "height", 16]),
                json!(["insert", 1, index, null]),
            ]);
        }
        scene.apply_batch(&batch).unwrap();
        let state = Rc::new(RefCell::new(HostStateTable::new()));
        let mut app = TestAppContext::build(TestDispatcher::new(0), None);
        let start = Instant::now();
        let (_, win) = app.add_window_view(|_, _| TestView {
            scene: scene.clone(),
            state: state.clone(),
            events: Default::default(),
        });
        win.run_until_parked();
        let cold = start.elapsed();
        let start = Instant::now();
        win.update(|w, _| w.refresh());
        win.run_until_parked();
        let hot = start.elapsed();
        let cache = &mut state.borrow_mut().images;
        assert_eq!(cache.conversions, 16);
        assert!(cache.hits >= 16);
        let decoded = win.update(|window, cx| {
            cache
                .entries
                .iter()
                .map(|(id, _, image)| {
                    let decoded = image
                        .clone()
                        .get_render_image(window, cx)
                        .expect("GPUI pixel decode");
                    let pixels = decoded.as_bytes(0).unwrap();
                    assert_eq!(&pixels[..4], &[0, 0, *id as u8, 255]);
                    pixels.len()
                })
                .sum::<usize>()
        });
        assert_eq!(decoded, 16 * 16 * 16 * 4);
        println!(
            "IR04/16 open and decode {cold:?}, refresh {hot:?}, encoded {} decoded {decoded} bytes",
            cache.bytes
        );
        scene
            .apply_batch(&[json!(["attr", 2, "src", "invalidated"])])
            .unwrap();
        cache.retain(&scene);
        assert_eq!(cache.entries.len(), 15);
        assert!(!cache.entries.iter().any(|(id, _, _)| *id == 2));
        cache.retain(&Scene::default());
        assert_eq!(cache.bytes, 0);
    }

    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "offscreen Vulkan decode and rapid reversal measurement"]
    fn rendered_thumbnails_survive_decode_pressure_and_reversal() {
        use gpui::{px, size, AppContext, HeadlessAppContext};
        use gpui_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};

        const DIM: u32 = 128;
        let mut scene = Scene::default();
        let mut batch = vec![
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "virtual_list", ""]),
            json!(["insert", 1, 2, null]),
            json!(["attr", 2, "itemHeight", 26]),
            json!(["attr", 2, "overscan", 8]),
        ];
        let color = |index: usize| [(index + 50) as u8, 151, 41, 255];
        let mut sources = Vec::new();
        for index in 0..96 {
            let id = index + 3;
            let img = image::RgbaImage::from_pixel(DIM, DIM, image::Rgba(color(index)));
            let mut buffer = Cursor::new(Vec::new());
            img.write_to(&mut buffer, image::ImageFormat::Png).unwrap();
            let url = format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(buffer.into_inner())
            );
            let image = crate::renderer::decode_data_uri_image(&url).unwrap();
            assert!(small_png(&image.bytes));
            sources.push(image);
            batch.extend([
                json!(["create", id, "element", "image", ""]),
                json!(["attr", id, "src", url]),
                json!(["attr", id, "height", 26]),
                json!(["attr", id, "width", 48]),
                json!(["insert", 2, id, null]),
            ]);
        }
        let mut oversize = sources[0].bytes.clone();
        oversize[16..20].copy_from_slice(&513u32.to_be_bytes());
        assert!(!small_png(&oversize));
        assert!(!small_png(&[1, 2]));
        scene.apply_batch(&batch).unwrap();
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(CosmicTextSystem::new("fallback")),
            Arc::new(()),
            || Ok(Some(Box::new(WgpuHeadlessRenderer::new()?))),
        );
        let state = Rc::new(RefCell::new(HostStateTable::new()));
        let window = app
            .open_window(size(px(180.), px(270.)), |_, cx| {
                cx.new(|_| TestView {
                    scene,
                    state: state.clone(),
                    events: Default::default(),
                })
            })
            .unwrap();
        app.simulate_window_scale_factor_change(window.into(), 1.0);
        app.run_until_parked();
        let handle = state.borrow().windows[&2].handle.clone();
        let mut refresh = Vec::new();
        let mut readback = Vec::new();
        let mut encode = Vec::new();
        let mut last_frame = None;
        let mut frame_intervals = Vec::new();
        let mut warm_hits = 0;
        let mut overlap = 0;
        let mut pixels = 0;
        let mut first_pass_ready = 0;
        let mut rss_max = 0;
        let mut decoder = Vec::new();
        let svg = app.update(|cx| cx.svg_renderer());
        let rss = || {
            std::fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find_map(|line| {
                    line.strip_prefix("VmRSS:").map(|v| {
                        v.split_whitespace()
                            .next()
                            .unwrap()
                            .parse::<usize>()
                            .unwrap()
                    })
                })
                .unwrap()
        };
        let rss_initial = rss();
        std::thread::scope(|scope| {
            let barrier = Arc::new(std::sync::Barrier::new(5));
            let workers = sources
                .chunks(24)
                .map(|slice| {
                    let svg = svg.clone();
                    let barrier = barrier.clone();
                    scope.spawn(move || {
                        let mut samples = Vec::new();
                        barrier.wait();
                        let begin = Instant::now();
                        for image in slice.iter().cycle().take(96) {
                            let start = Instant::now();
                            let result = image.to_image_data(svg.clone()).unwrap();
                            samples.push(start.elapsed().as_micros());
                            assert_eq!(result.as_bytes(0).unwrap().len(), (DIM * DIM * 4) as usize);
                        }
                        (samples, begin, Instant::now())
                    })
                })
                .collect::<Vec<_>>();
            barrier.wait();
            for index in [
                1, 2, 3, 14, 24, 34, 44, 54, 64, 74, 84, 83, 82, 72, 62, 52, 42, 32, 22, 12, 2, 1,
                2, 3,
            ] {
                let before = state.borrow();
                if let Some(row) = before.windows[&2]
                    .warmed
                    .filter(|r| (index..index + 10).contains(r))
                {
                    let (_, _, image) = before
                        .images
                        .entries
                        .iter()
                        .find(|(id, _, _)| *id == row as u64 + 3)
                        .unwrap();
                    // Check pre-decode before scrolling, independently of any
                    // new demand or resulting image draw.
                    app.update_window(window.into(), |_, w, cx| {
                        assert!(image.is_asset_cached(cx));
                        let decoded = image.clone().get_render_image(w, cx).unwrap();
                        let [r, g, b, a] = color(row);
                        assert_eq!(&decoded.as_bytes(0).unwrap()[..4], &[b, g, r, a]);
                    })
                    .unwrap();
                    warm_hits += 1;
                }
                drop(before);
                let begin = Instant::now();
                let t = Instant::now();
                handle.scroll_to_item_strict(index, ScrollStrategy::Top);
                app.update_window(window.into(), |_, w, _| w.refresh())
                    .unwrap();
                app.run_until_parked();
                refresh.push(t.elapsed().as_micros());
                let t = Instant::now();
                let frame = app.capture_screenshot(window.into()).unwrap();
                assert_eq!(frame.dimensions(), (180, 270));
                readback.push(t.elapsed().as_micros());
                frame_intervals.push((begin, Instant::now()));
                let host = state.borrow();
                let stats = host.compositor_telemetry_snapshot();
                assert_eq!(stats["backend"], "wgpu");
                let frame_id = stats["frame_index"].as_u64().unwrap();
                if let Some(previous) = last_frame.replace(frame_id) {
                    assert_eq!(frame_id, previous + 1);
                }
                encode.push((stats["frame_encode_ms"].as_f64().unwrap() * 1_000.).round() as u128);
                let list = &host.windows[&2];
                assert_eq!(list.visible.start, index);
                assert!(list.visible.contains(&(index + 9)));
                assert_eq!(list.rows_bound, list.visible.len());
                assert!(
                    host.images.entries.len() <= CACHE_ITEMS && host.images.bytes <= CACHE_BYTES
                );
                for y in 0..10 {
                    let rgba = frame.get_pixel(20, y * 26 + 13).0;
                    let want = color(index + y as usize);
                    if rgba == want {
                        first_pass_ready += 1;
                    }
                    assert!(
                        rgba.into_iter().zip(want).all(|(v, w)| v.abs_diff(w) <= 1),
                        "row {index}+{y}: {rgba:?} expected {want:?}"
                    );
                    pixels += 1;
                }
                rss_max = rss_max.max(rss());
            }
            let intervals = workers
                .into_iter()
                .map(|worker| {
                    let (samples, begin, end) = worker.join().unwrap();
                    decoder.extend(samples);
                    (begin, end)
                })
                .collect::<Vec<_>>();
            overlap = frame_intervals
                .iter()
                .filter(|(first, last)| {
                    intervals
                        .iter()
                        .all(|(begin, end)| first < end && last > begin)
                })
                .count();
        });
        let stats = |mut samples: Vec<u128>| {
            samples.sort_unstable();
            [50, 95, 99].map(|p| samples[(samples.len() * p).div_ceil(100) - 1])
        };
        let host = state.borrow();
        let list = &host.windows[&2];
        println!("IR04/16/17 us p50/95/99 GPUI decode x384 {:?} refresh x24 {:?} WGPU readback x24 {:?} sampled exact {first_pass_ready}/{pixels} RSS KiB {rss_initial}..{rss_max}", stats(decoder), stats(refresh), stats(readback));
        println!("{}", host.compositor_telemetry_snapshot());
        println!("WGPU encode through submit us {:?}, {warm_hits} warmed assets confirmed before scroll, {overlap} refresh/readback intervals intersect all four decoders", stats(encode));
        assert!(overlap > 0);
        assert_eq!(warm_hits, list.reuses);
        assert!(host.images.evictions > 0 && host.images.prefetched > 0);
        assert!(list.reuses > 0 && list.replacements > 0);
        assert_eq!(pixels, 240);
    }
}
