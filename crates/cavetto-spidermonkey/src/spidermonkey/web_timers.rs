//! Dedicated Node Web Workers use WASI's monotonic clock for this realm only.
use super::{
    api, callback, drain_jobs, exception, rooted, CallArgs, HandleValueArray, JSContext,
    RawJSContext, State, Value,
};
use mozjs::{
    jsval::{BooleanValue, DoubleValue, NullValue, UndefinedValue},
    rust::{HandleObject, HandleValue, MutableHandleValue},
};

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

fn invoke(
    cx: &mut JSContext,
    global: HandleObject,
    driver: HandleValue,
    argument: Option<Value>,
    result: MutableHandleValue,
) -> Result<(), String> {
    rooted!(&in(cx) let flag = argument.unwrap_or_else(UndefinedValue));
    let args = HandleValueArray {
        length_: if argument.is_some() { 1 } else { 0 },
        elements_: flag.as_ptr(),
    };
    // SAFETY: The bootstrap function, global, argument and output are all
    // rooted in this Worker realm on its owning thread for the call.
    if !unsafe { api::JS_CallFunctionValue(cx, global, driver, &args, result) } {
        return Err(exception(cx));
    }
    Ok(())
}

pub(super) fn ticks(
    cx: &mut JSContext,
    global: HandleObject,
    driver: HandleValue,
) -> Result<bool, String> {
    rooted!(&in(cx) let mut result = UndefinedValue());
    invoke(cx, global, driver, Some(NullValue()), result.handle_mut())?;
    if !result.get().is_boolean() {
        return Err("invalid Web timer ticks result".into());
    }
    Ok(result.get().to_boolean())
}

pub(super) fn delay(
    cx: &mut JSContext,
    global: HandleObject,
    driver: HandleValue,
) -> Result<Option<u32>, String> {
    rooted!(&in(cx) let mut result = UndefinedValue());
    invoke(cx, global, driver, None, result.handle_mut())?;
    let value = result.get();
    if value.is_number() {
        let ms = value.to_number();
        if ms == -1.0 {
            return Ok(None);
        }
        if (0.0..=i32::MAX as f64).contains(&ms) && ms.fract() == 0.0 {
            return Ok(Some(ms as u32));
        }
    }
    Err("invalid Web timer delay".into())
}

pub(super) fn wake(
    cx: &mut JSContext,
    global: HandleObject,
    state: &State,
    driver: HandleValue,
) -> Result<(), String> {
    // A late wake may cover many handles. Bound each turn and return the
    // remaining deadline to the browser through the ordinary scene response.
    rooted!(&in(cx) let mut result = UndefinedValue());
    for index in 0..64 {
        invoke(
            cx,
            global,
            driver,
            Some(BooleanValue(index == 0)),
            result.handle_mut(),
        )?;
        if !result.get().is_boolean() {
            return Err("invalid Web timer wake result".into());
        }
        if !result.get().to_boolean() {
            break;
        }
        drain_jobs(cx, global, state, driver)?;
        if let Some(error) = state.error.take() {
            return Err(error);
        }
    }
    Ok(())
}
