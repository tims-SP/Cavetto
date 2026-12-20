//! One host-owned display stream per playback session. Neither the stream nor
//! its frames can be constructed through a Mutation, selector or wire message.

use super::UiHostState;
use crate::{Scene, SceneData, SceneProducer};
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

/// RGBA8, top row first, straight alpha, sRGB, no padding. Serial numbers
/// are local to the stream. They order accepted frames, not presentation.
#[derive(Clone)]
pub struct UiMediaFrame {
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

/// An adapter's live texture. Delivery can race with the initial replay and
/// with other publishers. Ignore older serials and ignore all frames after
/// retirement. The host never holds the stream lock during these calls.
pub trait UiMediaSink: Send + Sync {
    fn present(&self, frame: UiMediaFrame);
    fn retire(&self);
}

struct Owner {
    producer: SceneProducer,
    generation: u64,
    namespace: u16,
    name: String,
}

#[derive(Default)]
struct Slot {
    retired: bool,
    owner: Option<Owner>,
    latest: Option<UiMediaFrame>,
    sinks: Arc<[Weak<dyn UiMediaSink>]>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        for sink in self.sinks.iter().filter_map(Weak::upgrade) {
            sink.retire();
        }
    }
}

/// The producer of one playback session. Start each replacement session with
/// a fresh stream. Clones share only the latest complete frame. The final
/// producer's drop clears all remaining displays, including a paused frame.
#[derive(Clone, Default)]
pub struct UiMediaStream(Arc<Mutex<Slot>>);

impl UiMediaStream {
    pub fn new() -> Self {
        Self::default()
    }

    /// Give a capability owner a one-way stop that does not keep playback
    /// alive. Dropping it also clears subscribed, paused displays before the
    /// next scene is published. A producer cannot revive a revoked stream.
    #[must_use = "dropping the guard immediately revokes the stream"]
    pub fn revoke_on_drop(&self) -> impl Send + Sync + 'static {
        struct Revoker(Weak<Mutex<Slot>>);
        impl Drop for Revoker {
            fn drop(&mut self) {
                let Some(stream) = self.0.upgrade() else {
                    return;
                };
                let (sinks, latest) = {
                    let mut slot = stream.lock();
                    slot.retired = true;
                    (std::mem::take(&mut slot.sinks), slot.latest.take())
                };
                drop(latest);
                for sink in sinks.iter().filter_map(Weak::upgrade) {
                    sink.retire();
                }
            }
        }
        Revoker(Arc::downgrade(&self.0))
    }

    /// Accept only tightly packed RGBA8 up to UHD pixel count, including
    /// portrait or panoramic content. A rejected frame never displaces the
    /// previous frame. Success says nothing about visibility or presentation.
    pub fn publish(&self, width: u32, height: u32, rgba: Arc<[u8]>) -> bool {
        const EDGE: u32 = 8192;
        const PIXELS: u32 = 3840 * 2160;
        if !(1..=EDGE).contains(&width)
            || !(1..=EDGE).contains(&height)
            || width * height > PIXELS
            || rgba.len() != (width * height * 4) as usize
        {
            return false;
        }
        let (sinks, frame, previous) = {
            let mut slot = self.0.lock();
            if slot.retired {
                return false;
            }
            let current = slot.latest.as_ref().map_or(0, |frame| frame.serial);
            let Some(serial) = current.checked_add(1) else {
                return false;
            };
            let frame = UiMediaFrame {
                serial,
                width,
                height,
                rgba,
            };
            let previous = slot.latest.replace(frame.clone());
            (slot.sinks.clone(), frame, previous)
        };
        drop(previous);
        for sink in sinks.iter().filter_map(Weak::upgrade) {
            sink.present(frame.clone());
        }
        true
    }
}

/// Opaque, host-authorized attachment to one node of one immutable snapshot.
/// This token does not keep a decoder, an old snapshot or its frames alive.
#[derive(Clone)]
pub struct UiMediaBinding {
    stream: Weak<Mutex<Slot>>,
    snapshot: Weak<SceneData>,
    generation: u64,
    node: u64,
}

impl UiMediaBinding {
    pub fn node(&self) -> u64 {
        self.node
    }

    /// Keep the same texture across ordinary, unrelated UI publications.
    pub fn same_display(&self, next: &Self) -> bool {
        self.node == next.node
            && self.generation == next.generation
            && self.stream.ptr_eq(&next.stream)
    }

    /// Register once per view. The view owns its sink and disconnects by
    /// dropping it. An already decoded frame is available on first paint.
    pub fn subscribe(&self, sink: &Arc<dyn UiMediaSink>) {
        let Some(stream) = self.stream.upgrade() else {
            sink.retire();
            return;
        };
        let latest = {
            let mut slot = stream.lock();
            if slot.retired {
                drop(slot);
                sink.retire();
                return;
            }
            let mut live: Vec<_> = slot
                .sinks
                .iter()
                .filter(|s| s.strong_count() > 0)
                .cloned()
                .collect();
            let weak = Arc::downgrade(sink);
            if !live.iter().any(|s| s.ptr_eq(&weak)) {
                live.push(weak);
            }
            slot.sinks = live.into();
            slot.latest.clone()
        };
        if let Some(frame) = latest {
            sink.present(frame);
        }
    }
}

fn resolve<'a>(scene: &'a Scene, namespace: u16, name: &str) -> Option<(&'a Scene, u64)> {
    if name.trim().is_empty() || name.len() > 256 {
        return None;
    }
    let provider = if namespace == 0 && scene.mounted_motion().is_empty() {
        scene
    } else {
        scene.mounted_motion().get(&namespace)?
    };
    let local = provider.find_by_public_id(name)?;
    let target = (u64::from(namespace) << 32) | local;
    let node = scene.node(target)?;
    if node.kind != "element"
        || !(node.name.eq_ignore_ascii_case("media_surface")
            || node.name.eq_ignore_ascii_case("media-surface"))
        || node.attrs.get("id")?.as_str()? != name
        || node.attrs.get("surfaceId")?.as_str()? != name
        || !scene.matches_surface_control(target, name, scene.revision())
    {
        return None;
    }
    Some((provider, target))
}

impl UiHostState {
    /// Call from the trusted publication closure after checking media access
    /// and the active provider. Namespace zero means an uncomposed root.
    /// Every failed bind and `None` clear the prior display.
    pub fn bind_media(
        &mut self,
        namespace: u16,
        name: &str,
        stream: Option<&UiMediaStream>,
    ) -> bool {
        self.media = None;
        let Some(stream) = stream else {
            return false;
        };
        let Some((provider, node)) = resolve(&self.scene, namespace, name) else {
            return false;
        };
        let mut slot = stream.0.lock();
        if slot.retired {
            return false;
        }
        let owner = slot.owner.get_or_insert_with(|| Owner {
            producer: provider.producer(),
            generation: self.generation,
            namespace,
            name: name.to_owned(),
        });
        if owner.generation != self.generation
            || owner.namespace != namespace
            || owner.name != name
            || !owner.producer.owns(provider)
        {
            return false;
        }
        self.media = Some(UiMediaBinding {
            stream: Arc::downgrade(&stream.0),
            snapshot: Arc::downgrade(&self.scene.data),
            generation: self.generation,
            node,
        });
        true
    }

    /// A state copied to a different generation or snapshot cannot reuse a
    /// stale attachment, even if its numeric node and revision are identical.
    pub fn media_binding(&self) -> Option<&UiMediaBinding> {
        self.media.as_ref().filter(|binding| {
            binding.generation == self.generation
                && std::ptr::eq(binding.snapshot.as_ptr(), Arc::as_ptr(&self.scene.data))
                && binding
                    .stream
                    .upgrade()
                    .is_some_and(|stream| !stream.lock().retired)
        })
    }
}

#[cfg(test)]
mod tests;
