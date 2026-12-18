//! Spec: docs/specs/devtools-and-ci-runbook.md, docs/specs/gpui-backend.md (CON-BENCHMARK-MATRIX, CON-ANDROID-GPUI, CTR-MATRIX-SPEC-V1)
//! `cavetto-bench-android`: Standalone pure Release benchmark host on Zed v1.30.2 `gpui_android` lineage (`cavetto-gpui-android-backend`).
//! Zero `cavetto-dev` / HTTP / Inspector / Debugger dependencies; embeds 1 framework SpiderMonkey JS bundle per APK.
#![cfg_attr(not(target_os = "android"), allow(unused_crate_dependencies))]

#[cfg(target_os = "android")]
mod android_bench_entry {
    use android_activity::AndroidApp;
    use gpui::{prelude::*, App, Context, WindowOptions};
    use cavetto_bench_core::{start_bench_session, BenchHostView, BENCH_FRAMEWORK};
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int};
    use std::sync::Arc;
    use std::time::Instant;

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    fn log_info(msg: &str) {
        // Split very long JSON payloads into <=3600 byte chunks if needed, or emit single line when <3800
        if let (Ok(tag), Ok(text)) = (CString::new("cavetto-bench-android"), CString::new(msg)) {
            // SAFETY: tag/text 由 CString::new 成功构造，指针指向以 NUL 结尾且在本调用期间存活的缓冲区；
            // __android_log_write 仅读取这两个 C 字符串与有效优先级值 4。
            unsafe {
                __android_log_write(4, tag.as_ptr(), text.as_ptr());
            }
        }
    }

    struct AndroidLogSink;

    impl log::Log for AndroidLogSink {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Warn
        }

        fn log(&self, record: &log::Record<'_>) {
            if !self.enabled(record.metadata()) {
                return;
            }
            let prio = if record.level() == log::Level::Error { 6 } else { 5 };
            let msg = format!("[{}] {}", record.target(), record.args());
            if let (Ok(tag), Ok(text)) = (CString::new("cavetto-bench-rust"), CString::new(msg)) {
                // SAFETY: tag/text 由 CString::new 成功构造，指针指向以 NUL 结尾且在本调用期间存活的缓冲区；
                // prio 由日志级别映射为 5/6, __android_log_write 仅读取 C 字符串。
                unsafe {
                    __android_log_write(prio, tag.as_ptr(), text.as_ptr());
                }
            }
        }

        fn flush(&self) {}
    }

    static ANDROID_LOGGER: AndroidLogSink = AndroidLogSink;

    #[no_mangle]
    #[expect(improper_ctypes_definitions, reason = "android_main signature is fixed by the Android/GPUI entry-point contract over the C ABI")]
    pub extern "C" fn android_main(app: AndroidApp) {
        let process_start = Instant::now();
        let _ = log::set_logger(&ANDROID_LOGGER);
        log::set_max_level(log::LevelFilter::Warn);

        let files_dir = app
            .internal_data_path()
            .unwrap_or_else(|| std::path::PathBuf::from("/data/local/tmp/cavetto-bench"));
        let _ = std::fs::create_dir_all(&files_dir);
        let out_file = files_dir.join(format!("bench-{BENCH_FRAMEWORK}.json"));

        cavetto_gpui_android_backend::set_android_app(app);

        let session = start_bench_session(
            process_start,
            None,
            Some(out_file.clone()),
            2000,
            "official-zed-v1.30.2-gpui_android",
            Arc::new(move |json_line| {
                let bytes = json_line.as_bytes();
                let chunk_sz = 1800usize;
                let total = bytes.len().div_ceil(chunk_sz).max(1);
                for (idx, chunk) in bytes.chunks(chunk_sz).enumerate() {
                    if let Ok(s) = std::str::from_utf8(chunk) {
                        log_info(&format!("CAVETTO_PERF_CHUNK:{BENCH_FRAMEWORK}:{idx}:{total}:{s}"));
                    }
                }
                log_info(&format!("CAVETTO_PERF_DONE:{BENCH_FRAMEWORK}"));
                println!("CAVETTO_PERF_RESULT:{json_line}");
            }),
        )
        .expect("start_bench_session on Android");

        gpui_platform::application().run(move |cx: &mut App| {
            let shared_w = session.shared.clone();
            let js_tx_w = session.js_tx.clone();
            let wake_rx_w = session.wake_rx.clone();
            let _ = cx
                .open_window(WindowOptions::default(), move |_, cx| {
                    cx.new(|cx: &mut Context<BenchHostView>| {
                        BenchHostView::new(shared_w, js_tx_w, wake_rx_w, cx)
                    })
                })
                .expect("open cavetto_gpui_android_backend bench window");
            log_info(&format!("CAVETTO_ANDROID_BENCH_READY:{BENCH_FRAMEWORK}"));
        });
    }
}

#[cfg(not(target_os = "android"))]
pub fn android_bench_crate_info() -> &'static str {
    "cavetto-bench-android-v1.30.2"
}
