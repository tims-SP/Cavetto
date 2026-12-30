//! Spec: docs/specs/scene-and-host.md. A live texture belongs to a single
//! authorized node in one view. The decoder never has access to the view.
use cavetto_scene_mutation::ui_backend::{UiMediaBinding, UiMediaFrame, UiMediaSink};
use parking_lot::Mutex;
use rune::{El, Pixels, SurfaceFit};
use std::sync::Arc;

struct Texture {
    pixels: Pixels,
    // None means permanently retired. A replay racing a newer decoder frame
    // cannot roll the texture backwards or repopulate it after detachment.
    serial: Mutex<Option<u64>>,
}

impl UiMediaSink for Texture {
    fn present(&self, frame: UiMediaFrame) {
        let mut serial = self.serial.lock();
        if serial.is_some_and(|last| frame.serial > last) {
            *serial = Some(frame.serial);
            self.pixels
                .set_shared(frame.width, frame.height, frame.rgba);
        }
    }

    fn retire(&self) {
        // Wait for an in-flight delivery and stop further ones. A concurrent
        // revoker may already have marked this texture but not yet erased it.
        // Clear outside the serial lock: Pixels::set notifies subscribers.
        *self.serial.lock() = None;
        if self.pixels.size() != (0, 0) {
            self.pixels.set(0, 0, Vec::new());
        }
    }
}

struct Plane {
    binding: UiMediaBinding,
    texture: Arc<Texture>,
}

impl Drop for Plane {
    fn drop(&mut self) {
        // An animation can keep the old element (and its Pixels clone)
        // around after replacement. Explicitly erase the shared contents.
        self.texture.retire();
    }
}

#[derive(Default)]
pub(super) struct Media(Option<Plane>);

impl Media {
    pub(super) fn attached(&self) -> bool {
        self.0.is_some()
    }

    /// Returns true when the element tree must attach or detach a texture.
    /// Frame updates alone use Rune's direct wake path without a Scene edit.
    pub(super) fn sync(&mut self, binding: Option<UiMediaBinding>) -> bool {
        match (&self.0, &binding) {
            (None, None) => return false,
            (Some(current), Some(next)) if current.binding.same_display(next) => return false,
            _ => {}
        }
        // Subscribing can immediately replay the latest frame. Retire all
        // retained copies of the outgoing plane before entering that callback.
        drop(self.0.take());
        self.0 = binding.map(|binding| {
            let texture = Arc::new(Texture {
                pixels: Pixels::new(),
                serial: Mutex::new(Some(0)),
            });
            binding.subscribe(&(texture.clone() as Arc<dyn UiMediaSink>));
            Plane { binding, texture }
        });
        true
    }

    pub(super) fn attach(&self, target: u64, element: El) -> El {
        match &self.0 {
            Some(plane) if plane.binding.node() == target => {
                element.pixels_fit(&plane.texture.pixels, SurfaceFit::Fit)
            }
            _ => element,
        }
    }
}

#[cfg(test)]
mod tests;
