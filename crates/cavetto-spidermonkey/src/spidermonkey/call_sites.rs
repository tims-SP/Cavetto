//! Collect structured, synchronous call sites from the current Node realm.
use super::{
    CallArgs, JSContext, NonNull, RawJSContext, State, Value, api, callback, js, jsstr_to_string,
    parse_json, ptr,
};
use mozjs::{rooted, rust::CapturedJSStack};
use serde_json::json;

// SAFETY: Registered only as a JSNative. SpiderMonkey supplies the current
// owning thread's live context and argument vector for the entire callback.
pub(super) unsafe extern "C" fn capture(cx: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    // SAFETY: callback borrows the live native frame and contains Rust panics.
    unsafe { callback(cx, argc, vp, collect) }
}

fn collect(_: &State, cx: &mut JSContext, args: &CallArgs) -> Result<(), String> {
    let count = args.get(0).get();
    if !count.is_int32() || !(1..=200).contains(&count.to_int32()) {
        return Err("Invalid frame count".into());
    }
    let count = count.to_int32() as u32;
    let mut rows = Vec::with_capacity(count as usize);
    {
        rooted!(&in(cx) let root = ptr::null_mut::<js::JSObject>());
        // SAFETY: root belongs to this context and lives until the stack has
        // been walked. The extra frame is our public getCallSites wrapper.
        let mut stack = unsafe { CapturedJSStack::new(cx, root, Some(count + 1)) }
            .ok_or("Cannot capture call sites")?;
        let mut wrapper = true;
        stack.for_each_stack_frame(|cx, frame| {
            if std::mem::take(&mut wrapper) || frame.get().is_null() {
                return;
            }
            use js::{SavedFrameResult::Ok as Read, SavedFrameSelfHosted::Include};
            rooted!(&in(cx) let mut source = ptr::null_mut::<js::JSString>());
            rooted!(&in(cx) let mut name = ptr::null_mut::<js::JSString>());
            let mut id = 0;
            let mut line = 0;
            let mut column = js::TaggedColumnNumberOneOrigin { value_: 1 };
            // SAFETY: frame is a live SavedFrame supplied by the rooted walker.
            // All output slots belong to this call. Strings remain rooted during
            // conversion, and no JS pointer leaves the owning context.
            let (file, function) = unsafe {
                let principals = ptr::null_mut();
                if api::GetSavedFrameSource(cx, principals, frame, source.handle_mut(), Include)
                    != Read
                    || api::GetSavedFrameFunctionDisplayName(
                        cx,
                        principals,
                        frame,
                        name.handle_mut(),
                        Include,
                    ) != Read
                    || api::GetSavedFrameSourceId(cx, principals, frame, &mut id, Include) != Read
                    || api::GetSavedFrameLine(cx, principals, frame, &mut line, Include) != Read
                    || api::GetSavedFrameColumn(cx, principals, frame, &mut column, Include) != Read
                {
                    return;
                }
                let Some(file) = NonNull::new(source.get()) else {
                    return;
                };
                let file = jsstr_to_string(cx, file);
                let function = NonNull::new(name.get())
                    .map(|s| jsstr_to_string(cx, s))
                    .unwrap_or_default();
                (file, function)
            };
            if file != "self-hosted" {
                rows.push(json!([function, id, file, line, column.value_]));
            }
        });
    }
    // SAFETY: SpiderMonkey owns this native output slot for the callback.
    let out = unsafe { mozjs::rust::MutableHandle::from_raw(args.rval()) };
    if !parse_json(cx, &json!(rows).to_string(), out) {
        return Err("Cannot encode call sites".into());
    }
    Ok(())
}
