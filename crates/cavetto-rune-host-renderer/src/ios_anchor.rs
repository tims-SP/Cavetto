//! iOS-only, UI-thread-owned NativeView anchor for this Rune/Core window.
//! No global UIWindow lookup and no capability decision lives here.
use std::{cell::RefCell, sync::Arc};
use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};
unsafe extern "C" { fn CVPickerPresenterForView(view:*mut std::ffi::c_void)->*mut std::ffi::c_void; }
fn eligible(live:&Arc<dyn Fn()->bool+Send+Sync>)->bool { std::panic::catch_unwind(std::panic::AssertUnwindSafe(||live())).unwrap_or(false) }
fn cancel_binding(cancel:&Arc<dyn Fn()+Send+Sync>) { let _=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||cancel())); }
type Binding = (Arc<dyn Fn()->bool+Send+Sync>, Arc<dyn Fn()+Send+Sync>);
pub(super) struct Anchor { pub(super) slot:rune::NativeView, bindings:RefCell<Vec<Binding>> }
impl Anchor {
    pub(super) fn new()->Self {Self{slot:rune::NativeView::new(),bindings:RefCell::new(Vec::new())}}
    pub(super) fn retire(&self) {let bindings=std::mem::take(&mut *self.bindings.borrow_mut());for (_,cancel) in bindings {cancel_binding(&cancel);}}
    pub(super) fn revalidate(&self) {
        let bindings=std::mem::take(&mut *self.bindings.borrow_mut());
        let mut retained=Vec::new();
        for (live,cancel) in bindings {if eligible(&live){retained.push((live,cancel));}else{cancel_binding(&cancel);}}
        self.bindings.borrow_mut().extend(retained);
    }
    pub(super) fn with_presenter(&self, live:Arc<dyn Fn()->bool+Send+Sync>, cancel:Arc<dyn Fn()+Send+Sync>,
        action:Box<dyn FnOnce(Result<*mut std::ffi::c_void,String>)+Send>) {
        // in_window is momentary eligibility only, never an unmount signal.
        if !eligible(&live) || !self.slot.is_backed() || !self.slot.in_window() {action(Err("iOS anchor not eligible".into()));return;}
        let handle=match self.slot.window_handle(){Ok(handle)=>handle,Err(_)=>{action(Err("iOS anchor unavailable".into()));return;}};
        let RawWindowHandle::UiKit(raw)=handle.as_raw() else{action(Err("not an iOS anchor".into()));return;};
        // Only this mounted slot's borrowed UIView enters UIKit, on the UI thread.
        let presenter=unsafe{CVPickerPresenterForView(raw.ui_view.as_ptr())};
        if presenter.is_null() || !eligible(&live){action(Err("iOS window not foreground/current".into()));return;}
        self.bindings.borrow_mut().push((live,cancel));
        action(Ok(presenter));
    }
}
impl Drop for Anchor {fn drop(&mut self){self.retire();}}
