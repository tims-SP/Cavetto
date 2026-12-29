//! SAF one-shot transport. Gateway admission stays in file_dialog.rs.
use super::{mpsc, oneshot, DialogOwner, FileDialog, FileDialogResult, FileDialogSupport};
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Mutex, OnceLock, atomic::{AtomicU64, Ordering}}, thread};
#[derive(Clone, Copy)]
pub struct Host { pub available: fn() -> bool, pub present: fn(u64) -> bool, pub cancel: fn(u64) }
static HOST: OnceLock<Host> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
type Reply = Result<Option<PathBuf>, String>;
static REQUESTS: OnceLock<Mutex<HashMap<u64, mpsc::SyncSender<Reply>>>> = OnceLock::new();
fn requests() -> &'static Mutex<HashMap<u64, mpsc::SyncSender<Reply>>> { REQUESTS.get_or_init(Mutex::default) }
pub fn register(host: Host) { let _ = HOST.set(host); }
pub fn complete(id: u64, result: Reply) -> bool {
    requests().lock().ok().and_then(|mut entries| entries.remove(&id)).is_some_and(|reply| reply.send(result).is_ok())
}
pub(super) fn support() -> FileDialogSupport { FileDialogSupport { select_file: HOST.get().is_some_and(|h| (h.available)()), open_folder: false } }
pub(super) fn open_selected(path: &Path) -> Result<std::fs::File, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|_| "selected document unavailable")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() { return Err("invalid selected document".into()); }
    std::fs::File::open(path).map_err(|_| "selected document unavailable".into())
}
pub(super) fn start(owner: DialogOwner, dir: Option<PathBuf>) -> Result<FileDialog, String> {
    if dir.is_some() || !support().select_file { return Err("Android document picker unavailable".into()); }
    let host = *HOST.get().ok_or("Android document picker unavailable")?;
    let id = NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1)).map_err(|_| "document request exhausted")?;
    let (reply, received) = mpsc::sync_channel(1);
    requests().lock().map_err(|_| "document picker unavailable")?.insert(id, reply);
    let (send, response) = mpsc::sync_channel(1);
    let (cancel, mut cancelled) = oneshot::channel();
    let worker = thread::Builder::new().name("cavetto-android-document".into()).spawn(move || {
        let started = std::time::Instant::now();
        let mut cancellation_observed = false;
        let result = loop {
            match cancelled.try_recv() {
                Ok(()) | Err(oneshot::error::TryRecvError::Closed) => { cancellation_observed = true; break Ok(FileDialogResult::Cancelled); }
                Err(oneshot::error::TryRecvError::Empty) => {}
            }
            if started.elapsed() >= std::time::Duration::from_secs(600) { break Err("document picker timed out".into()); }
            match received.recv_timeout(std::time::Duration::from_millis(50)) {
                Ok(Ok(Some(path))) => break Ok(FileDialogResult::Selected(path)),
                Ok(Ok(None)) => break Ok(FileDialogResult::Cancelled),
                Ok(Err(error)) => break Err(error),
                Err(mpsc::RecvTimeoutError::Disconnected) => break Err("document picker disconnected".into()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        };
        let _ = send.send(result);
        if !cancellation_observed { let _ = cancelled.blocking_recv(); }
        if let Ok(mut entries) = requests().lock() { entries.remove(&id); }
        // The Java host owns its cache allocation. Never delete a selected OS path here.
        (host.cancel)(id);
    }).map_err(|_| "document worker unavailable")?;
    if !(host.present)(id) { complete(id, Err("document picker unavailable".into())); }
    Ok(FileDialog { owner, selected: false, response, cancel: Some(cancel), worker: Some(worker) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_host_rejects_a_picker_without_presenting_or_opening_a_directory() {
        register(Host {
            available: || false,
            present: |_| panic!("unavailable picker presented"),
            cancel: |_| panic!("unavailable picker cancelled"),
        });
        assert!(!support().select_file);
        let owner = DialogOwner::Application(std::sync::Arc::new(()));
        assert!(matches!(start(owner, None), Err(message) if message == "Android document picker unavailable"));
        let directory = tempfile::tempdir().unwrap();
        assert!(open_selected(directory.path()).is_err());
    }

    #[test]
    fn unknown_cancelled_and_duplicate_os_results_do_not_retarget() {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        assert!(!complete(id, Ok(None)));
        let (send, receive) = mpsc::sync_channel(1);
        requests().lock().unwrap().insert(id, send);
        assert!(complete(id, Ok(None)));
        assert!(matches!(receive.recv().unwrap(), Ok(None)));
        assert!(!complete(id, Err("late failure".into())));
        let stale = NEXT.fetch_add(1, Ordering::Relaxed);
        let (send, receive) = mpsc::sync_channel(1);
        requests().lock().unwrap().insert(stale, send);
        drop(receive);
        assert!(!complete(stale, Ok(None)));
        assert!(!requests().lock().unwrap().contains_key(&stale));
    }

    #[test]
    fn late_success_for_retired_ticket_leaves_live_ticket_available_once() {
        let old_id = NEXT.fetch_add(1, Ordering::Relaxed);
        let new_id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (old_send, old_receive) = mpsc::sync_channel(1);
        let (new_send, new_receive) = mpsc::sync_channel(1);
        {
            let mut entries = requests().lock().unwrap();
            entries.insert(old_id, old_send);
            entries.insert(new_id, new_send);
        }

        // Model the retiring worker's ticket removal while the new ticket is live.
        assert!(requests().lock().unwrap().remove(&old_id).is_some());
        assert!(matches!(old_receive.try_recv(), Err(mpsc::TryRecvError::Disconnected)));

        let old_path = PathBuf::from("old-selection.txt");
        for _ in 0..2 {
            assert!(!complete(old_id, Ok(Some(old_path.clone()))));
            assert!(matches!(new_receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
        }

        let new_path = PathBuf::from("new-selection.txt");
        assert!(complete(new_id, Ok(Some(new_path.clone()))));
        assert!(matches!(new_receive.try_recv(), Ok(Ok(Some(path))) if path == new_path));
        assert!(!complete(new_id, Ok(Some(new_path))));
        assert!(matches!(new_receive.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
    }
}
