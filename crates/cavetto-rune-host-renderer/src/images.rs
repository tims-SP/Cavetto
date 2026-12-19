//! Raster sources already granted to the app by its capability provider.
//! An image element must never fetch arbitrary URLs or open local paths.
use super::renderer::Type;
use base64::{engine::general_purpose::STANDARD, Engine};
use cavetto_scene_mutation::{Scene, SceneNode};
use rune::{
    col,
    image::{probe_raster_with_format, RasterFormat},
    El, Image, ImageCache, ImageLimits, SurfaceFit, Waker,
};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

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

fn decode_uri(uri: &str) -> Option<Raster> {
    let (meta, body) = uri.trim().strip_prefix("data:image/")?.split_once(',')?;
    if body.len() > MAX_BYTES.div_ceil(3) * 4 {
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

struct Entry {
    node: Arc<SceneNode>,
    bytes: usize,
    pixels: u64,
    raster: Option<(Image, [u32; 2])>,
    pending: bool,
}

/// Only retain sources encountered while rendering, never scan a virtual
/// list for unopened images. Reserve aggregate space before enqueuing work.
pub(super) struct Images {
    cache: ImageCache,
    entries: RefCell<BTreeMap<u64, Entry>>,
}

impl Images {
    pub fn new(wake: Waker) -> Self {
        Self {
            cache: ImageCache::new(wake),
            entries: RefCell::default(),
        }
    }

    pub fn sync(&mut self, scene: &Scene, reset: bool) {
        self.entries.get_mut().retain(|id, entry| {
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
    }

    pub fn completed(&mut self) -> bool {
        let mut changed = false;
        for entry in self.entries.get_mut().values_mut().filter(|e| e.pending) {
            if let Some((image, _)) = &entry.raster {
                if image.is_ready() || image.error().is_some() {
                    entry.pending = false;
                    changed = true;
                }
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

    fn get(&self, scene: &Scene, node: &SceneNode) -> Option<(Image, [u32; 2])> {
        let mut entries = self.entries.borrow_mut();
        if let Some(entry) = entries.get(&node.id) {
            return entry.raster.clone();
        }
        if entries.len() >= MAX_IMAGES {
            return None;
        }
        let mut entry = Entry {
            node: scene.nodes().get(&node.id)?.clone(),
            bytes: 0,
            pixels: 0,
            raster: None,
            pending: false,
        };
        if let Some(Raster { encoded, size }) = decode_uri(source(node)) {
            let bytes = encoded.len();
            let pixels = u64::from(size[0]) * u64::from(size[1]);
            if entries.values().map(|e| e.bytes).sum::<usize>() + bytes > MAX_BYTES * 2
                || entries.values().map(|e| e.pixels).sum::<u64>() + pixels > MAX_PIXELS * 2
            {
                return None;
            }
            entry.bytes = bytes;
            entry.pixels = pixels;
            entry.raster = Some((self.cache.load_with_limits(encoded, LIMITS), size));
            entry.pending = true;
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
