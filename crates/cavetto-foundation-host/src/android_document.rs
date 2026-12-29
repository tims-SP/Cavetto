//! JNI-only SAF bridge. Java owns cache allocations; Core still admits every selected document.
use cavetto_capability_gateway::android_file_dialog::{self, Host};
use jni::{objects::{GlobalRef, JClass, JString, JValue}, sys::{jboolean,jlong}, JNIEnv, JavaVM};
use std::{path::PathBuf,sync::OnceLock};
static JAVA: OnceLock<(JavaVM,GlobalRef,PathBuf)> = OnceLock::new();
fn call(name: &str, id: Option<u64>) -> bool {
    let Some((vm,class,_))=JAVA.get() else{return false};
    let Ok(mut env)=vm.attach_current_thread() else{return false};
    let result=if let Some(id)=id { env.call_static_method(class,"dispatch","(JZ)Z",&[JValue::Long(id as i64),JValue::Bool((name=="present") as u8)]) }
        else {env.call_static_method(class,"available","()Z",&[])};
    result.and_then(|v|v.z()).unwrap_or(false)
}
fn available()->bool{call("available",None)}
fn present(id:u64)->bool{call("present",Some(id))}
fn cancel(id:u64){let _=call("cancel",Some(id));}
#[no_mangle]
extern "system" fn Java_app_cavetto_devhost_DocumentPickerSession_registerHost(mut env:JNIEnv,class:JClass,root:JString){
    let Ok(root)=env.get_string(&root).map(String::from) else{return};
    let Ok(root)=std::fs::canonicalize(root) else{return};
    if let (Ok(vm),Ok(class))=(env.get_java_vm(),env.new_global_ref(class)){JAVA.get_or_init(||(vm,class,root));android_file_dialog::register(Host{available,present,cancel});}
}
#[no_mangle]
extern "system" fn Java_app_cavetto_devhost_DocumentPickerSession_complete(mut env:JNIEnv,_:JClass,id:jlong,path:JString,failed:jboolean)->jboolean{
    if id<=0{return 0;}
    let result=if failed!=0 {Err("Android document selection failed".into())}
    else if path.is_null(){Ok(None)} else {
        let value=env.get_string(&path).map(String::from).ok().map(PathBuf::from);
        match (JAVA.get(),value){(Some((_,_,root)),Some(path))=>match std::fs::canonicalize(&path){
            Ok(actual) if actual==path && actual.starts_with(root.join("cavetto-saf")) && actual!=root.join("cavetto-saf")=>
                match std::fs::symlink_metadata(&path){Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() && meta.len()<=32*1024*1024=>Ok(Some(path)),_=>Err("Invalid Android document".into())},
            _=>Err("Invalid Android document".into())},_=>Err("Android document host detached".into())}
    };
    android_file_dialog::complete(id as u64,result) as u8
}
