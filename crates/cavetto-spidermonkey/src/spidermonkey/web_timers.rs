//! Dedicated Node Web Workers use WASI's monotonic clock for this realm only.
use super::{callback, CallArgs, JSContext, RawJSContext, State, Value};
use mozjs::jsval::DoubleValue;

pub(super) unsafe extern "C" fn clock(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    fn read(state: &State, _: &mut JSContext, args: &CallArgs) -> Result<(), String> {
        let start = state.web_clock.ok_or("Web timer clock unavailable")?;
        args.rval()
            .set(DoubleValue(start.elapsed().as_secs_f64() * 1000.0));
        Ok(())
    }
    // SAFETY: The registered JSNative callback receives the owner's live
    // context and argument slots, including its return value slot.
    unsafe { callback(cx, argc, vp, read) }
}
