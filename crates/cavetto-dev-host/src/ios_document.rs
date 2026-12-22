//! iOS-only consumer of the existing picker FFI and Core coordinated read API.
//! No UI capability is enabled here. A real current-window presenter is required.
use cavetto_core::{Core, Subject, file_import::{CoordinatedDocumentRequest, CoordinatedDocumentRead, DocumentCheck, ImportLimit, LibraryError, LibraryResult}};
use std::{collections::HashMap, ffi::{c_char,c_void,CStr,CString}, path::Path, os::unix::ffi::OsStrExt,
    sync::{Arc,Mutex,OnceLock,mpsc::{self,Receiver,SyncSender}}};
unsafe extern "C" {
    fn CVPickerStart(presenter:*mut c_void, app:*const c_char, read:extern "C" fn(u64,*const c_char)->i32, done:extern "C" fn(u64,i32))->u64;
    fn CVPickerCancelFromAnyThread(token:u64);
}
struct Pending { reader:CoordinatedDocumentRead, done:SyncSender<i32>, wake:Arc<dyn Fn()+Send+Sync> }
static PENDING:OnceLock<Mutex<HashMap<u64,Pending>>>=OnceLock::new();
fn pending()->&'static Mutex<HashMap<u64,Pending>>{PENDING.get_or_init(Mutex::default)}
extern "C" fn read(token:u64,path:*const c_char)->i32 {
    if path.is_null(){return 3;}
    let reader=pending().lock().ok().and_then(|entries|entries.get(&token).map(|entry|entry.reader.clone()));
    let Some(reader)=reader else{return 1};
    // FFI guarantees this borrowed coordinated path lives for the synchronous call.
    let bytes=unsafe{CStr::from_ptr(path)}.to_bytes();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.read(Path::new(std::ffi::OsStr::from_bytes(bytes)))));
    let result = match result { Ok(result) => result, Err(_) => { reader.cancel(); return 4; } };
    match result {
        Ok(())=>0,Err(LibraryError::Denied)=>2,Err(LibraryError::SizeLimit)=>5,
        Err(LibraryError::InvalidEncoding)=>6,Err(LibraryError::InvalidContent)=>7,Err(_)=>4,
    }
}
extern "C" fn done(token:u64,result:i32){
    let entry=pending().lock().ok().and_then(|mut entries|entries.remove(&token));
    if let Some(entry)=entry {
        if result!=0 {entry.reader.cancel();}
        let _=entry.done.send(result);
        let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (entry.wake)()));
    }
}
/// Owned by the same Host/Workspace request that supplied the trusted gesture.
pub struct IosDocumentRequest {token:u64,request:Option<CoordinatedDocumentRequest>,done:Receiver<i32>}
impl IosDocumentRequest {
    /// # Safety
    /// Run on the main thread. `presenter` must be borrowed from this live window's
    /// public backend hook, never a global keyWindow. The pointer is not retained.
    /// No current Rune hook exists yet; callers must not synthesize this pointer.
    pub unsafe fn start(core:&Core,subject:&Subject,presenter:*mut c_void,limit:ImportLimit,
        validate:Option<DocumentCheck>,wake:Arc<dyn Fn()+Send+Sync>)->Result<Self,LibraryError>{
        if presenter.is_null(){return Err(LibraryError::Denied);}
        // Core's real platform-support gate is authoritative and remains closed on iOS.
        let request=core.begin_coordinated_document(subject,limit,validate)?;
        let title=CString::new(subject.app()).map_err(|_|LibraryError::Denied)?;
        let (send,receive)=mpsc::sync_channel(1);
        let token=unsafe{CVPickerStart(presenter,title.as_ptr(),read,done)};
        if token==0{return Err(LibraryError::Unavailable);}
        // CVPickerStart defers all callbacks until the next main queue turn.
        if let Ok(mut entries)=pending().lock() { entries.insert(token,Pending{reader:request.reader(),done:send,wake}); }
        else { unsafe{CVPickerCancelFromAnyThread(token)}; return Err(LibraryError::Unavailable); }
        Ok(Self{token,request:Some(request),done:receive})
    }
    pub fn poll(&mut self,core:&Core)->Result<Option<LibraryResult>,LibraryError>{
        let result=match self.done.try_recv(){Ok(result)=>result,Err(mpsc::TryRecvError::Empty)=>return Ok(None),Err(_)=>return Err(LibraryError::Unavailable)};
        let request=self.request.take().ok_or(LibraryError::Denied)?;
        if result==0 {core.finish_coordinated_document(request).map(Some)}
        else {drop(request);match result {1=>Ok(Some(LibraryResult::Cancelled)),2=>Err(LibraryError::Denied),5=>Err(LibraryError::SizeLimit),6=>Err(LibraryError::InvalidEncoding),7=>Err(LibraryError::InvalidContent),_=>Err(LibraryError::InvalidFile)}}
    }
}
impl Drop for IosDocumentRequest {
    fn drop(&mut self){self.request.take();if let Ok(mut entries)=pending().lock(){if let Some(entry)=entries.remove(&self.token){entry.reader.cancel();}}unsafe{CVPickerCancelFromAnyThread(self.token)};}
}
