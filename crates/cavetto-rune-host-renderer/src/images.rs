//! Raster sources already granted to the app by its capability provider.
//! An image element must never fetch arbitrary URLs or open local paths.
use super::renderer::Type;
use base64::{engine::general_purpose::STANDARD, Engine};
use cavetto_scene_mutation::{contract::NodeCategory, Scene, SceneNode};
use rune::{
    col,
    image::{probe_raster_with_format, RasterFormat},
    El, Image, ImageCache, ImageLimits, SurfaceFit, Waker,
};
use std::{
    cell::{Cell, RefCell},
    collections::{hash_map::DefaultHasher, BTreeMap, BTreeSet},
    hash::{Hash, Hasher},
    sync::Arc,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_PIXELS: u64 = 8 * 1024 * 1024;
const MAX_IMAGES: usize = 128;
const LIMITS: ImageLimits = ImageLimits::new()
    .with_max_encoded_bytes(MAX_BYTES as u64)
    .with_max_side(4096)
    .with_max_pixels(MAX_PIXELS)
    .with_max_alloc(64 * 1024 * 1024)
    .with_first_frame_only(true)
    .with_mips(false);

struct Raster {
    encoded: Vec<u8>,
    size: [u32; 2],
}

impl Raster {
    fn pixels(&self) -> u64 {
        u64::from(self.size[0]) * u64::from(self.size[1])
    }
}

fn decode_uri(uri: &str) -> Option<Raster> {
    decode_with_budget(uri, MAX_BYTES)
}

fn decode_with_budget(uri: &str, bytes: usize) -> Option<Raster> {
    let (meta, body) = uri.trim().strip_prefix("data:image/")?.split_once(',')?;
    let limit = MAX_BYTES.min(bytes);
    if body.len() > limit.div_ceil(3) * 4 {
        return None;
    }
    let expected = match meta {
        "png;base64" => RasterFormat::Png,
        "jpeg;base64" | "jpg;base64" => RasterFormat::Jpeg,
        "webp;base64" => RasterFormat::Webp,
        "gif;base64" => RasterFormat::Gif,
        "bmp;base64" => RasterFormat::Bmp,
        "x-icon;base64" | "vnd.microsoft.icon;base64" => RasterFormat::Ico,
        _ => return None,
    };
    let encoded = STANDARD.decode(body).ok()?;
    if encoded.len() > limit {
        return None;
    }
    let (info, format) = probe_raster_with_format(&encoded, LIMITS).ok()?;
    (format == expected).then_some(Raster {
        encoded,
        size: info.upright_size.unwrap_or(info.encoded_size),
    })
}

fn source(node: &SceneNode) -> &str {
    ["src", "source", "uri"]
        .into_iter()
        .find_map(|k| node.attrs.get(k)?.as_str())
        .unwrap_or_default()
}

fn is_image(scene: &Scene, id: u64) -> bool {
    scene
        .node(id)
        .is_some_and(|node| NodeCategory::from_node(&node.kind, &node.name) == NodeCategory::Image)
}

struct Entry {
    node: Arc<SceneNode>,
    source_hash: Option<u64>,
    bytes: usize,
    pixels: u64,
    raster: Option<(Image, [u32; 2])>,
    pending: bool,
}

// After an asynchronous failure the next raster can displace its negative
// entry. Remember how far this layout got, not an unbounded list of failures.
#[derive(Clone, Copy, Default)]
struct Recovery {
    order: Option<u64>,
    layout: u64,
    next: usize,
}

impl Recovery {
    fn update(
        &mut self,
        scene: &Scene,
        entries: &mut BTreeMap<u64, Entry>,
        rows: impl Iterator<Item = u64> + Clone,
    ) -> bool {
        let mut layout = DefaultHasher::new();
        for id in rows.clone() {
            id.hash(&mut layout);
        }
        // A repaint without a new publication or scroll reuses every source.
        let order = layout.finish();
        if self.order.replace(order) == Some(order) {
            return false;
        }
        // A label change replaces a Scene node just like a source change.
        // Compare the actual sources, reusing hashes sync already validated.
        for id in rows {
            let fingerprint = || {
                let mut hash = DefaultHasher::new();
                source(&scene.nodes()[&id]).hash(&mut hash);
                hash.finish()
            };
            let value = match entries.get_mut(&id) {
                Some(entry) => *entry.source_hash.get_or_insert_with(fingerprint),
                None => fingerprint(),
            };
            value.hash(&mut layout);
        }
        let previous = self.layout;
        self.layout = layout.finish();
        if self.layout == previous {
            return false;
        }
        self.next = 0;
        true
    }
}

/// Only retain sources encountered while rendering, never scan a virtual
/// list for unopened images. Reserve aggregate space before enqueuing work.
pub(super) struct Images {
    cache: ImageCache,
    wake: Waker,
    constrained: Cell<bool>,
    priority: RefCell<BTreeSet<u64>>,
    recovery: Cell<Option<Recovery>>,
    retry: Cell<bool>,
    entries: RefCell<BTreeMap<u64, Entry>>,
}

impl Images {
    pub fn new(wake: Waker) -> Self {
        Self {
            cache: ImageCache::new(wake.clone()),
            wake,
            constrained: Cell::new(false),
            priority: RefCell::default(),
            recovery: Cell::new(None),
            retry: Cell::new(false),
            entries: RefCell::default(),
        }
    }

    pub fn sync(&mut self, scene: &Scene, reset: bool) {
        if reset {
            self.constrained.set(false);
            self.recovery.set(None);
        } else if let Some(scan) = self.recovery.get_mut() {
            scan.order = None;
        }
        // A row can unmount between layout and the requested repaint.
        // Do not block returning rows on a reservation nobody can claim.
        let priority = self.priority.get_mut();
        priority.retain(|&id| !reset && is_image(scene, id));
        if priority.is_empty() {
            self.retry.set(false);
        }
        let entries = self.entries.get_mut();
        let before = entries.len();
        entries.retain(|id, entry| {
            if reset {
                return false;
            }
            let Some(node) = scene.nodes().get(id) else {
                return false;
            };
            if Arc::ptr_eq(node, &entry.node) {
                return true;
            }
            if source(node) != source(&entry.node) || node.name != entry.node.name {
                return false;
            }
            entry.node = node.clone();
            true
        });
        // Two publications can change a source and restore it before the
        // next draw. The layout hash then matches even though a resident
        // behind the scan cursor is gone. Label-only updates keep progress.
        if entries.len() != before && self.recovery.get().is_some() {
            self.recovery.set(Some(Recovery::default()));
            priority.clear();
            self.retry.set(false);
        }
    }

    pub fn completed(&mut self) -> bool {
        let mut changed = self.retry.take();
        for entry in self.entries.get_mut().values_mut().filter(|e| e.pending) {
            if let Some((image, _)) = &entry.raster {
                if image.error().is_some() {
                    entry.raster = None;
                    entry.bytes = 0;
                    entry.pixels = 0;
                    if self.constrained.get() && self.recovery.get().is_none() {
                        self.recovery.set(Some(Recovery::default()));
                        self.priority.get_mut().clear();
                    }
                } else if !image.is_ready() {
                    continue;
                }
                entry.pending = false;
                changed = true;
            }
        }
        changed
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn settle_offscreen(&self) {
        for entry in self.entries.borrow().values() {
            if let Some((image, _)) = &entry.raster {
                // Failed decodes show the same alt label as the live surface.
                let _ = image.wait();
            }
        }
    }

    pub(super) fn constrained(&self) -> bool {
        self.constrained.get()
    }

    /// Reserve slots from the offscreen layout without publishing window
    /// evidence. Only a saturated snapshot needs this additional traversal.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn reserve_snapshot(rt: &rune::Runtime<super::RuneView>) -> bool {
        let images = &rt.state.images;
        if !images.constrained() {
            return false;
        }
        let prefix = format!("cvt-{}-", rt.state.generation);
        let viewport = rt.viewport();
        let elements = rt.elements();
        let ids = elements.iter().filter_map(|el| {
            super::painted_rect(el, viewport)?;
            super::scene_id(el, &prefix)
        });
        images.drawn(&rt.state.scene, ids);
        images.retry.take()
    }

    /// Use the completed layout, so arriving rows never displace a later
    /// sibling that is still in the viewport. Only overloaded views pay for
    /// this scan, and only actual image IDs may reserve a slot.
    pub(super) fn drawn(&self, scene: &Scene, visible: impl Iterator<Item = u64> + Clone) {
        if !self.constrained() {
            return;
        }
        let mut entries = self.entries.borrow_mut();
        let mut keep = BTreeSet::new();
        let mut missing = BTreeSet::new();
        for id in visible.clone() {
            if entries.contains_key(&id) {
                keep.insert(id);
            } else if missing.len() < MAX_IMAGES && is_image(scene, id) {
                missing.insert(id);
            }
        }
        let mut priority = self.priority.borrow_mut();
        let can_release = entries.len() != keep.len();
        if can_release {
            entries.retain(|id, _| keep.contains(id));
        }
        if missing.is_empty() {
            // A pending hit can still fail. If a clipped sibling takes its
            // negative slot, the next layout will request the same decode
            // again. Only a new visible miss may claim that slot.
            let visible_only = entries.values().any(|e| e.pending || e.raster.is_none());
            self.constrained.set(visible_only);
            self.recovery.set(visible_only.then(Recovery::default));
            priority.clear();
            self.retry.set(false);
            return;
        }
        // A decode may have failed before the first overflow. Its slot can
        // serve a visible miss even when every resident is still on screen.
        if entries.len() == MAX_IMAGES
            && self.recovery.get().is_none()
            && entries.values().any(|entry| entry.raster.is_none())
        {
            self.recovery.set(Some(Recovery::default()));
        }
        // A frame at the hard limit must settle, even if its visible images
        // alone exceed that limit. Retry after releasing actual residents or
        // changing the batch of missing rows on a fast scroll reversal.
        let mut recovery = self.recovery.get();
        let mut provisional = false;
        if let Some(scan) = &mut recovery {
            let rows = visible.clone().filter(|&id| is_image(scene, id));
            let changed = scan.update(scene, &mut entries, rows);
            let pending = entries.values().any(|entry| entry.pending);
            self.recovery.set(Some(*scan));
            if changed {
                priority.clear();
                // A scroll or source change can release space while unrelated
                // images decode. Spend only the free budget on this first pass.
                provisional = pending;
            } else if pending || !priority.is_subset(&keep) {
                // Wait for this layout's reservations to settle before advancing.
                return;
            }
        } else if !can_release && priority.is_empty() {
            return;
        }
        // Count all visible residents before probing overflow.
        // Negative entries can yield their slots to valid visible images.
        let slots = MAX_IMAGES - entries.values().filter(|e| e.raster.is_some()).count();
        if slots == 0 {
            self.recovery.set(None);
            priority.clear();
            self.retry.set(false);
            return;
        }
        if missing.len() == MAX_IMAGES || recovery.is_some() {
            // The bounded prefix can consist entirely of oversized sources.
            // Revisit only this layout, stopping as soon as its budget is full.
            let mut bytes = MAX_BYTES * 2 - entries.values().map(|e| e.bytes).sum::<usize>();
            let mut pixels = MAX_PIXELS * 2 - entries.values().map(|e| e.pixels).sum::<u64>();
            missing.clear();
            let mut next = recovery.map_or(0, |scan| scan.next);
            for id in visible.filter(|&id| is_image(scene, id)).skip(next) {
                if missing.len() == slots || bytes == 0 || pixels == 0 {
                    break;
                }
                if keep.contains(&id) || missing.contains(&id) {
                    next += 1;
                    continue;
                }
                if let Some(raster) = scene
                    .node(id)
                    .and_then(|node| decode_with_budget(source(node), bytes))
                    .filter(|r| r.pixels() <= pixels)
                {
                    missing.insert(id);
                    bytes -= raster.encoded.len();
                    pixels -= raster.pixels();
                } else if recovery.is_some() && !missing.is_empty() {
                    // The preceding reservations may still fail. Recheck
                    // this candidate with their final byte and pixel cost.
                    break;
                }
                next += 1;
            }
            // A pending decode may still fail and free space for a row we
            // just skipped. Keep the original cursor until the result is known.
            if let Some(scan) = recovery.filter(|_| !provisional) {
                self.recovery.set(Some(Recovery { next, ..scan }));
            }
            if missing.is_empty() {
                priority.clear();
                self.retry.set(false);
                return;
            }
        }
        if !can_release && *priority == missing {
            return;
        }
        *priority = missing;
        drop(entries);
        drop(priority);
        if !self.retry.replace(true) {
            (self.wake)();
        }
    }

    fn get(&self, scene: &Scene, node: &SceneNode) -> Option<(Image, [u32; 2])> {
        let mut entries = self.entries.borrow_mut();
        if let Some(entry) = entries.get(&node.id) {
            return entry.raster.clone();
        }
        let priority = self.priority.borrow();
        if (self.recovery.get().is_some() || !priority.is_empty()) && !priority.contains(&node.id) {
            return None;
        }
        // Only a reservation from the completed layout may displace a
        // negative entry. Prefetched siblings can still be clipped.
        let replace = if entries.len() >= MAX_IMAGES {
            self.constrained.set(true);
            if priority.is_empty() {
                return None;
            }
            let id = entries
                .iter()
                .find_map(|(id, e)| e.raster.is_none().then_some(*id))?;
            Some(id)
        } else {
            None
        };
        let mut entry = Entry {
            node: scene.nodes().get(&node.id)?.clone(),
            source_hash: None,
            bytes: 0,
            pixels: 0,
            raster: None,
            pending: false,
        };
        if let Some(raster) = decode_uri(source(node)) {
            let bytes = raster.encoded.len();
            let pixels = raster.pixels();
            if entries.values().map(|e| e.bytes).sum::<usize>() + bytes > MAX_BYTES * 2
                || entries.values().map(|e| e.pixels).sum::<u64>() + pixels > MAX_PIXELS * 2
            {
                self.constrained.set(true);
                return None;
            }
            entry.bytes = bytes;
            entry.pixels = pixels;
            entry.raster = Some((
                self.cache.load_with_limits(raster.encoded, LIMITS),
                raster.size,
            ));
            entry.pending = true;
        }
        if let Some(id) = replace {
            entry.raster.as_ref()?;
            entries.remove(&id);
        }
        let result = entry.raster.clone();
        entries.insert(node.id, entry);
        result
    }

    pub fn element(&self, scene: &Scene, node: &SceneNode, font: Type) -> El {
        let alt = node
            .attrs
            .get("alt")
            .and_then(|v| v.as_str())
            .unwrap_or("Image");
        let frame = col().center().clip_rounded(0.).label(alt);
        let Some((image, [w, h])) = self.get(scene, node).filter(|(im, _)| im.error().is_none())
        else {
            return frame.child(font.text(if alt.is_empty() {
                "Image unavailable"
            } else {
                alt
            }));
        };
        let fit = ["objectFit", "object_fit", "fit"]
            .into_iter()
            .find_map(|k| node.attrs.get(k)?.as_str())
            .unwrap_or("cover");
        match fit.trim().to_ascii_lowercase().as_str() {
            "contain" => frame.pixels_fit(image.pixels(), SurfaceFit::Fit),
            "fill" => frame.pixels_fit(image.pixels(), SurfaceFit::Stretch),
            "none" => frame.child(
                col()
                    .w(w as f32)
                    .h(h as f32)
                    .shrink_by(0.)
                    .pixels(image.pixels()),
            ),
            "scale-down" | "scale_down" | "scaledown" => frame.child(
                col()
                    .w_full()
                    .h_full()
                    .max_w(w as f32)
                    .max_h(h as f32)
                    .pixels_fit(image.pixels(), SurfaceFit::Fit),
            ),
            _ => frame.pixels_fit(image.pixels(), SurfaceFit::Fill),
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::capture;
    use rune::FramePixels;
    use serde_json::json;

    fn fixture(rgb: [u8; 4]) -> String {
        let png = FramePixels {
            width: 2,
            height: 1,
            scale: 1.,
            rgba: rgb.repeat(2).into(),
        }
        .to_png()
        .expect("encode test image");
        format!("data:image/png;base64,{}", STANDARD.encode(png))
    }

    fn scene(uri: &str) -> Scene {
        let mut result = Scene::default();
        result
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "image", ""]),
                json!(["attr", 2, "src", uri]),
                json!(["attr", 2, "fit", "fill"]),
                json!(["attr", 2, "width", 24]),
                json!(["attr", 2, "height", 24]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        result
    }

    #[test]
    fn refuses_ambient_access_and_malformed_or_mislabeled_images() {
        let png = fixture([200, 40, 0, 255]);
        assert_eq!(decode_uri(&png).unwrap().size, [2, 1]);
        for uri in [
            "https://example.org/logo.png",
            "file:///tmp/picture.png",
            "/tmp/local.png",
            "data:image/png;base64,AA==",
            "data:image/png;base64,%%%",
            "data:image/svg+xml;base64,PHN2Zy8+",
            &png.replace("image/png", "image/jpeg"),
        ] {
            assert!(decode_uri(uri).is_none());
        }
    }

    #[test]
    fn retained_handles_retire_with_their_source_and_producer() {
        let mut scene = scene(&fixture([0, 255, 0, 255]));
        let mut cache = Images::new(Arc::new(|| {}));
        let (image, _) = cache.get(&scene, scene.node(2).unwrap()).unwrap();
        assert_eq!(image.wait().unwrap(), [2, 1]);
        assert!(cache.completed());
        assert!(!cache.completed());
        scene
            .apply_batch(&[json!(["attr", 2, "width", 25])])
            .unwrap();
        cache.sync(&scene, false);
        assert_eq!(cache.entries.borrow().len(), 1);
        scene
            .apply_batch(&[json!(["attr", 2, "src", "file:///untrusted"])])
            .unwrap();
        cache.sync(&scene, false);
        assert!(cache.entries.borrow().is_empty());
        assert!(cache.get(&scene, scene.node(2).unwrap()).is_none());
        cache.sync(&scene, true);
        assert!(cache.entries.borrow().is_empty());
    }

    #[test]
    fn snapshot_contains_the_requested_image_pixels() {
        let source = fixture([240, 30, 16, 255]);
        let png = capture::render(&scene(&source), 40, 40, 1.).unwrap();
        let (w, h, pixels) =
            futures_lite::future::block_on(rune::image::decode_rgba_scaled(png, 40, LIMITS))
                .unwrap();
        assert_eq!((w, h), (40, 40));
        let start = (10 * 40 + 10) * 4;
        let center = &pixels[start..start + 4];
        let outside = (32 * 40 + 32) * 4;
        assert_eq!(&pixels[outside..outside + 4], &[255, 255, 255, 255]);
        assert!(
            center[0] > 225 && center[1] < 55 && center[2] < 40 && center[3] == 255,
            "{center:?}"
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod viewport_tests;
