//! Spec: docs/specs/capability-and-platform.md (FTR-CAP-005).
//! Only a mounted Images action can supply a live subject, storage lease and
//! Home destination. The Activity knows only the number of the current request.
//! Camera2 owns one exclusive foreground session. No JS paths, bytes or grants.
use cavetto_capability_gateway::{
    native_hosts::android_camera::{self, Host, State},
    DynamicPermissionEngine, GrantScope, PermissionState,
};
use cavetto_core::{
    storage::{write_home_file, AppStorageLease},
    Core, Subject,
};
use jni::{
    objects::{GlobalRef, JByteArray, JClass, JValue},
    sys::{jboolean, jlong},
    JNIEnv, JavaVM,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
};

const CAMERA: &str = "media.camera";
const MAX_JPEG: usize = 8 * 1024 * 1024;
static NEXT: AtomicI64 = AtomicI64::new(1);
static PENDING: Mutex<Option<Arc<Request>>> = Mutex::new(None);
// The process owns the VM and the class. Java holds the Activity weakly.
static JAVA: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

struct Request {
    id: i64,
    subject: Subject,
    session: String,
    permissions: Arc<DynamicPermissionEngine>,
    storage: AppStorageLease,
    home: PathBuf,
    camera: OnceLock<String>,
    saving: AtomicBool,
    events: mpsc::SyncSender<Event>,
}

impl Request {
    fn live(&self) -> bool {
        self.storage.permits(&self.subject)
            && self
                .camera
                .get()
                .is_some_and(|handle| self.permissions.is_handle_active(handle))
    }

    fn save(&self, bytes: &[u8]) -> bool {
        if bytes.len() > MAX_JPEG
            || !bytes.starts_with(&[0xff, 0xd8])
            || !bytes.ends_with(&[0xff, 0xd9])
            || self.saving.swap(true, Ordering::AcqRel)
            || !self.live()
        {
            return false;
        }
        // Use the same no-replace, verified atomic publication as Images export.
        let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
            return false;
        };
        let path = photo_path(now.as_millis(), self.id);
        write_home_file(&self.home, &path, bytes).is_ok()
    }
}

// Files lists JPEGs in Imports. Keep the photo visible without exposing other Home folders.
fn photo_path(millis: u128, request: i64) -> String {
    format!("Imports/Photo-{millis}-{request}.jpg")
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Some(handle) = self.camera.get() {
            self.permissions
                .release_generation_handle(handle, self.subject.generation());
        }
    }
}

fn current(id: i64) -> Option<Arc<Request>> {
    PENDING
        .lock()
        .ok()?
        .as_ref()
        .filter(|request| request.id == id)
        .cloned()
}

enum Event {
    Open,
    Cancelled,
    Denied,
    Saved,
    Failed,
}

/// Owned by the mounted Images workspace. Only this owner may resolve a
/// foreground confirmation or deliver progress to the requesting installation.
pub(super) struct Session {
    request: Arc<Request>,
    receiver: mpsc::Receiver<Event>,
    prompt: bool,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(mut slot) = PENDING.lock() {
            slot.take_if(|r| r.id == self.request.id);
        }
        cancel(self.request.id);
    }
}

impl Session {
    fn open(&self, core: &Core) -> Result<(), String> {
        let request = &self.request;
        let gateway = core.gateway(&request.subject)?;
        if self.prompt {
            // Only the native confirmation button produces Event::Open.
            // Resolve the engine's exact prompt. A concurrent revocation
            // withdraws the prompt, so it cannot restore access afterwards.
            let ctx = gateway.execution_context();
            let decision = request.permissions.evaluate(ctx, CAMERA, None, None, true);
            if let Some(prompt) = decision.prompt_id {
                request
                    .permissions
                    .resolve_prompt(ctx, &prompt, true, GrantScope::Session)
                    .map_err(|error| error.to_string())?;
            } else if !decision.allowed {
                return Err(decision.reason);
            }
        }
        gateway.invoke(
            request.subject.generation(),
            CAMERA,
            "capture",
            &serde_json::json!({}),
        )?;
        Ok(())
    }

    pub(super) fn poll(&self, core: &Core) -> Option<&'static str> {
        let request = &self.request;
        if !request.storage.permits(&request.subject) {
            return Some("Photo cancelled");
        }
        match self.receiver.try_recv() {
            Ok(Event::Open) => self.open(core).err().map(|_| "Camera access unavailable"),
            Ok(Event::Denied) => {
                // OS consent and application consent are separate. Ending this Session
                // releases its camera handle. Do not turn an OS denial into a durable
                // app revocation that no Android UI can review. A new attempt still
                // passes the native confirmation and Android permission prompt.
                Some("Android camera permission denied. Take photo to confirm and try again.")
            }
            Ok(Event::Saved) => Some("Photo saved in Imports. Open Files to see it."),
            Ok(Event::Failed) => Some("Photo was not saved"),
            Ok(Event::Cancelled) | Err(mpsc::TryRecvError::Disconnected) => Some("Photo cancelled"),
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}

pub(super) fn available(core: &Core) -> bool {
    matches!(observe(), State::Prompt | State::Granted)
        && core
            .manifest("images")
            .is_ok_and(|manifest| manifest.capabilities.iter().any(|id| id == CAMERA))
}

fn camera_confirmation(state: PermissionState, os_prompt: bool) -> Option<bool> {
    match state {
        PermissionState::NotRequested | PermissionState::PromptRequired => Some(true),
        PermissionState::Granted => Some(os_prompt),
        // An OS retry cannot undo an explicit application denial or revocation.
        _ => None,
    }
}

pub(super) fn capture(core: &Core, subject: &Subject) -> Result<Session, String> {
    if subject.app() != "images"
        || !core
            .manifest(subject.app())?
            .capabilities
            .iter()
            .any(|cap| cap == CAMERA)
    {
        return Err("Camera not declared by Images".into());
    }
    let gateway = core.gateway(subject)?;
    let storage = core.hold_app_storage(subject, ())?;
    let permissions = gateway.permissions().clone();
    android_camera::refresh(&permissions);
    let os_prompt = matches!(observe(), State::Prompt);
    let prompt = permissions
        .list_capabilities()
        .into_iter()
        .find(|(d, _, _)| d.id == CAMERA)
        .and_then(|(_, _, state)| camera_confirmation(state, os_prompt))
        .ok_or("Camera unavailable")?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (events, receiver) = mpsc::sync_channel(2);
    let request = Arc::new(Request {
        id,
        subject: subject.clone(),
        session: gateway.execution_context().session_id.clone(),
        permissions,
        storage,
        home: core.home_root().to_owned(),
        camera: OnceLock::new(),
        saving: AtomicBool::new(false),
        events,
    });
    {
        let mut slot = PENDING.lock().map_err(|_| "Camera unavailable")?;
        if slot.is_some() {
            return Err("Camera busy".into());
        }
        *slot = Some(request.clone());
    }
    let session = Session {
        request,
        receiver,
        prompt,
    };
    if java(|env, class| {
        env.call_static_method(
            class,
            "present",
            "(JZ)Z",
            &[JValue::Long(id), JValue::Bool(prompt.into())],
        )?
        .z()
    }) != Some(true)
    {
        return Err("Camera Activity unavailable".into());
    }
    Ok(session)
}

fn cancel(id: i64) {
    if java(|env, class| {
        env.call_static_method(class, "cancel", "(J)V", &[JValue::Long(id)])?
            .v()
    })
    .is_none()
    {
        log::warn!("Camera cancellation could not reach the Activity");
    }
}

fn java<T>(call: impl FnOnce(&mut JNIEnv, &GlobalRef) -> jni::errors::Result<T>) -> Option<T> {
    let (vm, class) = JAVA.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    match call(&mut env, class) {
        Ok(value) => Some(value),
        Err(_) => {
            env.exception_clear().ok()?;
            None
        }
    }
}

fn observe() -> State {
    match java(|env, class| env.call_static_method(class, "observe", "()I", &[])?.i()) {
        Some(1) => State::Undeclared,
        Some(2) => State::NoCamera,
        Some(3) => State::Prompt,
        Some(4) => State::Granted,
        _ => State::Detached,
    }
}

// The provider runs inside AppGateway::invoke's admission guard. Do not reenter
// the gateway here. Activity callbacks recheck the lease after the guard drops.
fn present(session: &str) -> Result<(), String> {
    let request = PENDING
        .lock()
        .map_err(|_| "Camera unavailable")?
        .as_ref()
        .filter(|r| r.session == session && r.subject.is_live())
        .cloned()
        .ok_or("Camera requires a foreground Images request")?;
    let id = request.id;
    let cancel = Arc::new(move || cancel(id));
    let handle = request
        .permissions
        .register_session_handle(
            CAMERA,
            request.subject.generation(),
            "Camera2 still photo",
            cancel,
        )
        .map_err(|error| error.to_string())?;
    if let Err(duplicate) = request.camera.set(handle) {
        request
            .permissions
            .release_generation_handle(&duplicate, request.subject.generation());
        return Err("Camera busy".into());
    }
    java(|env, class| {
        env.call_static_method(class, "activate", "(J)Z", &[JValue::Long(id)])?
            .z()
    })
    .filter(|posted| *posted)
    .map(|_| ())
    .ok_or_else(|| "Camera Activity unavailable".into())
}

#[no_mangle]
extern "system" fn Java_app_cavetto_devhost_Camera2Session_registerHost(
    env: JNIEnv,
    class: JClass,
) {
    if let (Ok(vm), Ok(class)) = (env.get_java_vm(), env.new_global_ref(class)) {
        JAVA.get_or_init(|| (vm, class));
        android_camera::register(Host { observe, present });
    }
}

#[no_mangle]
extern "system" fn Java_app_cavetto_devhost_Camera2Session_active(
    _: JNIEnv,
    _: JClass,
    id: jlong,
) -> jboolean {
    current(id).is_some_and(|request| request.live()).into()
}

#[no_mangle]
extern "system" fn Java_app_cavetto_devhost_Camera2Session_finish(
    _: JNIEnv,
    _: JClass,
    id: jlong,
    outcome: jni::sys::jint,
) {
    if let Some(request) = current(id) {
        if request
            .events
            .try_send(match outcome {
                0 => Event::Cancelled,
                1 => Event::Denied,
                2 => Event::Saved,
                _ => Event::Failed,
            })
            .is_err()
        {
            log::warn!("Camera completion owner unavailable");
        }
    }
}

#[no_mangle]
extern "system" fn Java_app_cavetto_devhost_Camera2Session_confirm(
    _: JNIEnv,
    _: JClass,
    id: jlong,
) -> jboolean {
    current(id)
        .is_some_and(|request| {
            request.storage.permits(&request.subject)
                && request.events.try_send(Event::Open).is_ok()
        })
        .into()
}

#[no_mangle]
extern "system" fn Java_app_cavetto_devhost_Camera2Session_save(
    env: JNIEnv,
    _: JClass,
    id: jlong,
    jpeg: JByteArray,
) -> jboolean {
    if !env
        .get_array_length(&jpeg)
        .is_ok_and(|n| (4..=MAX_JPEG as i32).contains(&n))
    {
        return 0;
    }
    let Ok(bytes) = env.convert_byte_array(jpeg) else {
        return 0;
    };
    current(id)
        .is_some_and(|request| request.save(&bytes))
        .into()
}

#[test]
fn saved_photo_is_listed_in_files() {
    let home = tempfile::tempdir().unwrap();
    let path = photo_path(123, 4);
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(48, 64)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let bytes = jpeg.into_inner();
    write_home_file(home.path(), &path, &bytes).unwrap();
    assert_eq!(crate::storage::files(home.path()).unwrap(), [path.as_str()]);
    assert!(write_home_file(home.path(), &path, b"replacement").is_err());
    let saved = cavetto_core::storage::read_home_file(home.path(), &path).unwrap();
    assert_eq!(saved, bytes);
    assert_eq!(image::load_from_memory(&saved).unwrap().width(), 48);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_retry_requires_confirmation_without_restoring_app_revocation() {
        assert_eq!(camera_confirmation(PermissionState::Granted, true), Some(true));
        assert_eq!(camera_confirmation(PermissionState::Granted, false), Some(false));
        assert_eq!(camera_confirmation(PermissionState::NotRequested, false), Some(true));
        assert_eq!(camera_confirmation(PermissionState::PromptRequired, true), Some(true));
        for state in [PermissionState::Denied, PermissionState::Revoked, PermissionState::Unsupported] {
            assert_eq!(camera_confirmation(state, true), None);
            assert_eq!(camera_confirmation(state, false), None);
        }
    }
}
