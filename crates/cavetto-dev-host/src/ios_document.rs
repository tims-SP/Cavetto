//! iOS-only consumer of the existing picker FFI and Core coordinated read API.
//! No UI capability is enabled here. A real current-window presenter is required.
use cavetto_core::{Core, Subject, file_import::{CoordinatedDocumentRequest, CoordinatedDocumentRead, DocumentCheck, ImportLimit, LibraryError, LibraryResult}};
use std::{collections::HashMap, ffi::{c_char,c_void,CStr,CString}, path::Path, os::unix::ffi::OsStrExt,
    sync::{Arc,Mutex,OnceLock,mpsc::{self,Receiver,SyncSender}}};
unsafe extern "C" {
    fn CVPickerStartChecked(presenter:*mut c_void, app:*const c_char, read:extern "C" fn(u64,*const c_char)->i32, done:extern "C" fn(u64,i32), live:extern "C" fn(u64)->i32)->u64;
    fn CVPickerCancelFromAnyThread(token:u64);
}
struct Pending { live:Arc<dyn Fn()->bool+Send+Sync>, reader:CoordinatedDocumentRead, done:SyncSender<i32>, wake:Arc<dyn Fn()+Send+Sync> }
static PENDING:OnceLock<Mutex<HashMap<u64,Pending>>>=OnceLock::new();
fn pending()->&'static Mutex<HashMap<u64,Pending>>{PENDING.get_or_init(Mutex::default)}
extern "C" fn is_live(token:u64)->i32 {
    let live=pending().lock().ok().and_then(|entries|entries.get(&token).map(|entry|(entry.live.clone(),entry.reader.clone())));
    live.is_some_and(|(live,reader)| std::panic::catch_unwind(std::panic::AssertUnwindSafe(||live() && reader.is_active())).unwrap_or(false)) as i32
}
extern "C" fn read(token:u64,path:*const c_char)->i32 {
    if is_live(token)==0{return 1;}
    if path.is_null(){return 3;}
    let reader=pending().lock().ok().and_then(|entries|entries.get(&token).map(|entry|entry.reader.clone()));
    let Some(reader)=reader else{return 1};
    // FFI guarantees this borrowed coordinated path lives for the synchronous call.
    let bytes=unsafe{CStr::from_ptr(path)}.to_bytes();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.read(Path::new(std::ffi::OsStr::from_bytes(bytes)))));
    let result = match result { Ok(result) => result, Err(_) => { reader.cancel(); return 4; } };
    read_code(result)
}

// CVPickerResult in platforms/mobile/ios/picker.h. Keep transport failures
// separate from Core's rejection of a document extension.
const UNSUPPORTED: i32 = 8;

fn read_code(result: Result<(), LibraryError>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(LibraryError::Denied) => 2,
        Err(LibraryError::InvalidFile) => 3,
        Err(LibraryError::SizeLimit) => 5,
        Err(LibraryError::InvalidEncoding) => 6,
        Err(LibraryError::InvalidContent) => 7,
        Err(LibraryError::Unsupported) => UNSUPPORTED,
        Err(_) => 4,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Completion {
    Selected,
    Cancelled,
}

fn completion(code: i32, admission: Result<(), LibraryError>) -> Result<Completion, LibraryError> {
    // UIKit also dismisses on withdrawal. Only an admitted request can
    // report user cancellation, including when Done raced the owner poll.
    admission?;
    match code {
        0 => Ok(Completion::Selected),
        1 => Ok(Completion::Cancelled),
        2 => Err(LibraryError::Denied),
        3 => Err(LibraryError::InvalidFile),
        5 => Err(LibraryError::SizeLimit),
        6 => Err(LibraryError::InvalidEncoding),
        7 => Err(LibraryError::InvalidContent),
        UNSUPPORTED => Err(LibraryError::Unsupported),
        _ => Err(LibraryError::Unavailable),
    }
}

extern "C" fn done(token:u64,result:i32){
    let entry=pending().lock().ok().and_then(|mut entries|entries.remove(&token));
    if let Some(entry)=entry {
        let admitted=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||(entry.live)() && entry.reader.is_active())).unwrap_or(false);
        let result=if result==0 && !admitted {1}else{result};
        if result!=0 {entry.reader.cancel();}
        let _=entry.done.send(result);
        let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (entry.wake)()));
    }
}
/// Owned by the same Host/Workspace request that supplied the trusted gesture.
pub struct IosDocumentRequest {
    live: Arc<dyn Fn() -> bool + Send + Sync>,
    token: u64,
    request: Option<CoordinatedDocumentRequest>,
    done: Receiver<i32>,
    cancelling: bool,
}
impl IosDocumentRequest {
    // Called only inside the backend's borrowed current-window presenter callback.
    unsafe fn start_admitted(request:CoordinatedDocumentRequest,presenter:*mut c_void,
        title:CString,live:Arc<dyn Fn()->bool+Send+Sync>,wake:Arc<dyn Fn()+Send+Sync>)->Result<Self,LibraryError>{
        if presenter.is_null() || !request.reader().is_active(){return Err(LibraryError::Denied);}
        let (send,receive)=mpsc::sync_channel(1);
        let token=unsafe{CVPickerStartChecked(presenter,title.as_ptr(),read,done,is_live)};
        if token==0{return Err(LibraryError::Unavailable);}
        // CVPickerStart defers all callbacks until the next main queue turn.
        if let Ok(mut entries)=pending().lock() { entries.insert(token,Pending{live:live.clone(),reader:request.reader(),done:send,wake}); }
        else { unsafe{CVPickerCancelFromAnyThread(token)}; return Err(LibraryError::Unavailable); }
        Ok(Self { live, token, request: Some(request), done: receive, cancelling: false })
    }
    pub fn poll(&mut self, core: &Core) -> Result<Option<LibraryResult>, LibraryError> {
        let result = match self.done.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                let waiting = pending().lock().map_err(|_| LibraryError::Unavailable)?
                    .get(&self.token).map(|entry| entry.reader.clone());
                // Done removes the entry before sending. A concurrent poll must
                // wait for its actual result and UIKit dismissal before retry.
                if !self.cancelling && waiting.is_some_and(|reader| !reader.is_active() || !(self.live)()) {
                    self.cancelling = true;
                    unsafe { CVPickerCancelFromAnyThread(self.token) };
                }
                return Ok(None);
            }
            Err(_) => return Err(LibraryError::Unavailable),
        };
        let request = self.request.take().ok_or(LibraryError::Denied)?;
        match completion(result, request.check_admission())? {
            Completion::Cancelled => Ok(Some(LibraryResult::Cancelled)),
            Completion::Selected if (self.live)() => {
                core.finish_coordinated_document(request).map(Some)
            }
            Completion::Selected => Err(LibraryError::Denied),
        }
    }
}
impl Drop for IosDocumentRequest {
    fn drop(&mut self){self.request.take();if let Ok(mut entries)=pending().lock(){if let Some(entry)=entries.remove(&self.token){entry.reader.cancel();}}unsafe{CVPickerCancelFromAnyThread(self.token)};}
}

/// Asynchronous acquisition of the real current-window anchor; no raw presenter escapes.
pub struct BoundIosDocumentRequest {
    started: std::time::Instant,
    pending:Receiver<Result<IosDocumentRequest,LibraryError>>,
    session:Option<IosDocumentRequest>,
    cancel:Arc<dyn Fn()+Send+Sync>,
}
impl BoundIosDocumentRequest {
    pub fn begin(core:&Core,subject:&Subject,backend:&dyn cavetto_scene_mutation::ui_backend::UiBackendHost,
        generation:u64,revision:u64,live:Arc<dyn Fn()->bool+Send+Sync>,limit:ImportLimit,
        validate:Option<DocumentCheck>,wake:Arc<dyn Fn()+Send+Sync>)->Result<Self,LibraryError>{
        let request=core.begin_coordinated_document(subject,limit,validate)?;
        let title=CString::new(subject.app()).map_err(|_|LibraryError::Denied)?;
        let reader=request.reader();
        let window_reader=reader.clone();let window_owner=live.clone();
        let bound_live:Arc<dyn Fn()->bool+Send+Sync>=Arc::new(move ||window_reader.is_active() && window_owner());
        let token=Arc::new(std::sync::atomic::AtomicU64::new(0));
        let retired=Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel:Arc<dyn Fn()+Send+Sync>={let token=token.clone();let retired=retired.clone();Arc::new(move ||{
            retired.store(true,std::sync::atomic::Ordering::Release);reader.cancel();
            let token=token.load(std::sync::atomic::Ordering::Acquire);if token!=0{unsafe{CVPickerCancelFromAnyThread(token)}}
        })};
        let (send,pending)=mpsc::sync_channel(1);
        let wake_start=wake.clone();
        backend.request_ios_presenter(generation,revision,bound_live,cancel.clone(),Box::new(move |presenter|{
            let result=match presenter {
                Ok(presenter) if !retired.load(std::sync::atomic::Ordering::Acquire) && live()=>unsafe{IosDocumentRequest::start_admitted(request,presenter,title,live.clone(),wake)},
                _=>Err(LibraryError::Denied),
            };
            if let Ok(session)=&result{token.store(session.token,std::sync::atomic::Ordering::Release);if retired.load(std::sync::atomic::Ordering::Acquire){unsafe{CVPickerCancelFromAnyThread(session.token)}}}
            let _=send.send(result);wake_start();
        })).map_err(|_|LibraryError::Unavailable)?;
        Ok(Self{started: std::time::Instant::now(),pending,session:None,cancel})
    }
    pub fn poll(&mut self,core:&Core)->Result<Option<LibraryResult>,LibraryError>{
        if self.started.elapsed() >= std::time::Duration::from_secs(120) {
            (self.cancel)();
            return Err(LibraryError::Unavailable);
        }
        if self.session.is_none(){match self.pending.try_recv(){Ok(result)=>self.session=Some(result?),Err(mpsc::TryRecvError::Empty)=>return Ok(None),Err(_)=>return Err(LibraryError::Unavailable)}}
        self.session.as_mut().ok_or(LibraryError::Unavailable)?.poll(core)
    }
}
impl Drop for BoundIosDocumentRequest{fn drop(&mut self){(self.cancel)();}}

#[cfg(test)]
mod tests {
    use super::*;
    use LibraryError::{
        Denied, InvalidContent, InvalidEncoding, InvalidFile, SizeLimit, Unavailable, Unsupported,
    };

    #[test]
    fn reader_errors_survive_the_native_round_trip() {
        for error in [
            Denied, InvalidFile, Unavailable, SizeLimit, InvalidEncoding, InvalidContent, Unsupported,
        ] {
            assert_eq!(completion(read_code(Err(error)), Ok(())), Err(error));
        }
        assert_eq!(read_code(Err(Unsupported)), 8);
        assert_eq!(completion(4, Ok(())), Err(Unavailable));
        assert_eq!(completion(99, Ok(())), Err(Unavailable));
    }

    #[test]
    fn withdrawal_takes_precedence_over_dismissal_and_success() {
        assert_eq!(completion(1, Ok(())), Ok(Completion::Cancelled));
        assert_eq!(completion(0, Ok(())), Ok(Completion::Selected));
        for code in [0, 1, 2, UNSUPPORTED] {
            assert_eq!(completion(code, Err(Denied)), Err(Denied));
        }
    }
}
