//! Synchronous, realm-local Brotli for Node-enabled Web previews.
use super::{
    callback, return_task_result, string_arg, CallArgs, JSContext, RawJSContext, State, Value,
};
use crate::node_binary::{TaskResult, MAX_BINARY};
use mozjs::typedarray::Uint8Array;

fn dispatch(state: &State, cx: &JSContext, args: &CallArgs) -> TaskResult {
    let meta = string_arg(cx, args, 0).map_err(|_| "ERR_INVALID_ARG_TYPE: Brotli metadata")?;
    let request =
        serde_json::from_str(&meta).map_err(|_| "ERR_INVALID_ARG_VALUE: Brotli request")?;
    let value = args.get(1).get();
    if !value.is_object() {
        return Err("ERR_INVALID_ARG_TYPE: expected Brotli Uint8Array".into());
    }
    let view = Uint8Array::from(value.to_object())
        .map_err(|_| "ERR_INVALID_ARG_TYPE: expected Brotli Uint8Array")?;
    if view.is_shared() {
        return Err("ERR_INVALID_ARG_VALUE: shared Brotli input".into());
    }
    // The argument vector roots the view. No JS runs while the codec
    // borrows its bytes or holds the application instance's stream table.
    let input = view
        .as_slice_safe(cx.no_gc())
        .ok_or("ERR_INVALID_ARG_VALUE: detached Brotli input")?;
    if input.len() > MAX_BINARY {
        return Err("ERR_BUFFER_TOO_LARGE: bounded Brotli input".into());
    }
    state
        .web_brotli
        .as_ref()
        .ok_or("ERR_INVALID_STATE: Web Brotli disabled")?
        .try_borrow_mut()
        .map_err(|_| "ERR_INVALID_STATE: Web Brotli busy")?
        .call(&request, input)
}

pub(super) unsafe extern "C" fn call(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    fn handle(state: &State, cx: &mut JSContext, args: &CallArgs) -> Result<(), String> {
        let metrics = state.web_binary.clone().ok_or("Node Web disabled")?;
        let result = dispatch(state, cx, args);
        // Only open returns a number. Retain that exact ID, not a borrow
        // of the table, across the JS allocation and GC boundary.
        let opened = result
            .as_ref()
            .ok()
            .and_then(|data| data.value.as_u64())
            .and_then(|id| u32::try_from(id).ok());
        return_task_result(cx, args, result, metrics).inspect_err(|_| {
            if let (Some(id), Some(table)) = (opened, &state.web_brotli) {
                table.borrow_mut().close(id);
            }
        })
    }
    // SAFETY: Registered as a JSNative only on the owning Web context.
    // The shared callback guards the live argument slots and catches panics.
    unsafe { callback(cx, argc, vp, handle) }
}
