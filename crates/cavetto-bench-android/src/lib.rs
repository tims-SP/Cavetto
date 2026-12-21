//! Spec: docs/specs/devtools-and-ci-runbook.md, docs/specs/rune-backend.md (CON-BENCHMARK-MATRIX, CON-ANDROID-RUNE, CTR-MATRIX-SPEC-V2)
//! An independent Rune Android window, without development or network controls.
//! Each APK embeds a single SpiderMonkey workload.

#[cfg(target_os = "android")]
mod android_bench_entry {
    use cavetto_bench_core::{start_bench_session, BENCH_FRAMEWORK};
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int};
    use std::sync::Arc;
    use std::time::Instant;

    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    fn log_info(msg: &str) {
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
            let prio = if record.level() == log::Level::Error {
                6
            } else {
                5
            };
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

    fn emit_report(mut line: &str) {
        // Preserve UTF-8 boundaries so diagnostics can also cross logcat's entry limit.
        let mut chunks = Vec::new();
        while !line.is_empty() {
            let (chunk, rest) = line.split_at(line.floor_char_boundary(1800));
            chunks.push(chunk);
            line = rest;
        }
        let total = chunks.len();
        for (idx, chunk) in chunks.into_iter().enumerate() {
            log_info(&format!(
                "CAVETTO_PERF_CHUNK:{BENCH_FRAMEWORK}:{idx}:{total}:{chunk}"
            ));
        }
        log_info(&format!("CAVETTO_PERF_DONE:{BENCH_FRAMEWORK}"));
    }

    fn start() {
        let process_start = Instant::now();
        if log::set_logger(&ANDROID_LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }
        let Some(dir) = rune::android::files_dir() else {
            log_info("CAVETTO_BENCH_ERROR: no private Android files directory");
            return;
        };
        let out_file = dir.join(format!("bench-{BENCH_FRAMEWORK}.json"));
        if let Err(error) = start_bench_session(
            process_start,
            None,
            Some(out_file),
            2000,
            Arc::new(emit_report),
        )
        .and_then(|session| session.run(1280.0, 800.0))
        {
            log_info(&format!("CAVETTO_BENCH_ERROR:{error}"));
        }
    }

    rune::android_main!(start);
}
