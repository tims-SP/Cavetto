#![allow(
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    improper_ctypes,
    dead_code,
    unused_imports
)]
//! Temporary SpiderMonkey memory/CPU probe. Not part of the repository.
//! Usage: memprobe <scenario> [out.json]

use std::io::Write;
use std::ptr;
use std::time::{Duration, Instant};

use mozjs::jsapi::{
    GCReason, JSGCParamKey, JS_GC, JS_GetGCParameter, JS_NewGlobalObject, JS_SetGCParameter,
    OnNewGlobalHookOption,
};
use mozjs::jsval::UndefinedValue;
use mozjs::rooted;
use mozjs::rust::wrappers2::*;
use mozjs::rust::{
    evaluate_script, CompileOptionsWrapper, JSEngine, RealmOptions, Runtime, SIMPLE_GLOBAL_CLASS,
};

struct ProcStat {
    rss_kb: u64,
    hwm_kb: u64,
    threads: u64,
    cpu_ms: u64,
}

fn proc_stat() -> ProcStat {
    let mut out = ProcStat { rss_kb: 0, hwm_kb: 0, threads: 0, cpu_ms: 0 };
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        for line in s.lines() {
            if let Some(v) = line.strip_prefix("VmRSS:") {
                out.rss_kb = v.trim().trim_end_matches(" kB").trim().parse().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("VmHWM:") {
                out.hwm_kb = v.trim().trim_end_matches(" kB").trim().parse().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("Threads:") {
                out.threads = v.trim().parse().unwrap_or(0);
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string("/proc/self/stat") {
        if let Some(end) = s.rfind(')') {
            let fields: Vec<&str> = s[end + 2..].split_whitespace().collect();
            if fields.len() > 12 {
                let utime: u64 = fields[11].parse().unwrap_or(0);
                let stime: u64 = fields[12].parse().unwrap_or(0);
                out.cpu_ms = (utime + stime) * 1000 / 100;
            }
        }
    }
    out
}

struct EngineStat {
    gc_bytes: u64,
    gc_number: u64,
    max_bytes: u64,
}

fn engine_stat(rt: &Runtime) -> EngineStat {
    unsafe {
        let cx = rt.cx_no_gc().raw_cx_no_gc();
        EngineStat {
            gc_bytes: JS_GetGCParameter(cx, JSGCParamKey::JSGC_BYTES) as u64,
            gc_number: JS_GetGCParameter(cx, JSGCParamKey::JSGC_NUMBER) as u64,
            max_bytes: JS_GetGCParameter(cx, JSGCParamKey::JSGC_MAX_BYTES) as u64,
        }
    }
}

fn force_gc(rt: &mut Runtime) {
    unsafe { JS_GC(rt.cx().raw_cx(), GCReason::API) }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let scenario = args.get(1).cloned().unwrap_or_else(|| "empty".to_string());
    let out_path = args.get(2).cloned();

    let t0 = Instant::now();
    let engine = JSEngine::init().expect("engine init");
    let mut rt = Runtime::new(engine.handle());
    let options = RealmOptions::default();
    let global = unsafe {
        JS_NewGlobalObject(
            rt.cx().raw_cx(),
            &SIMPLE_GLOBAL_CLASS,
            ptr::null_mut(),
            OnNewGlobalHookOption::FireOnNewGlobalHook,
            &*options,
        )
    };
    rooted!(&in(rt.cx()) let global = global);
    let init_ms = t0.elapsed().as_millis();

    macro_rules! eval {
        ($name:expr, $src:expr) => {{
            let res = {
                rooted!(&in(rt.cx()) let mut rval = UndefinedValue());
                let opts = CompileOptionsWrapper::new(rt.cx_no_gc(), std::ffi::CString::new($name).unwrap(), 1);
                evaluate_script(rt.cx(), global.handle(), $src, rval.handle_mut(), opts)
            };
            res.map_err(|_| format!("eval failed: {}", $src.chars().take(60).collect::<String>()))
        }};
    }

    force_gc(&mut rt);
    let base_proc = proc_stat();
    let base_eng = engine_stat(&rt);

    let mut samples: Vec<(u128, u64, u64, u64)> = Vec::new();
    let mut heap_peak = base_eng.gc_bytes;
    let mut rss_peak = base_proc.rss_kb;
    let mut err: Option<String> = None;
    let mut loops = 0u32;

    macro_rules! tick {
        () => {{
            let p = proc_stat();
            let e = engine_stat(&rt);
            heap_peak = heap_peak.max(e.gc_bytes);
            rss_peak = rss_peak.max(p.rss_kb);
            samples.push((t0.elapsed().as_millis(), p.rss_kb, e.gc_bytes, e.gc_number));
        }};
    }

    let work_start = Instant::now();
    let mut result: Result<(), String> = Ok(());

    macro_rules! step {
        ($r:expr) => {
            if result.is_ok() {
                if let Err(e) = $r {
                    result = Err(e);
                }
            }
        };
    }

    match scenario.as_str() {
        "empty" => {
            step!(eval!("empty.js", "1"));
        }
        "idle_5s" => {
            std::thread::sleep(Duration::from_secs(1));
            tick!();
            std::thread::sleep(Duration::from_secs(4));
        }
        "churn_2m" => {
            step!(eval!("churn.js", "globalThis.bag = [];"));
            for i in 0..10 {
                let src = format!("for (let k = 0; k < 200000; k++) {{ bag.push({{ i: k, s: 'x' + k, a: [k, k+1, k+2] }}); }} bag.length = 0; {i};");
                step!(eval!("churn.js", &src));
                loops += 1;
                tick!();
            }
        }
        "retain_100k" => {
            step!(eval!("retain.js", "globalThis.keep = [];"));
            for i in 0..10 {
                let src = format!("for (let k = 0; k < 10000; k++) {{ keep.push({{ id: k + {i}*10000, name: 'item-' + k, vals: [k, k*2, k*3] }}); }} {i};");
                step!(eval!("retain.js", &src));
                loops += 1;
                tick!();
            }
        }
        "retain_1m" => {
            step!(eval!("retain1m.js", "globalThis.keep = [];"));
            for i in 0..20 {
                let src = format!("for (let k = 0; k < 50000; k++) {{ keep.push({{ id: k + {i}*50000, name: 'item-' + k, vals: [k, k*2, k*3] }}); }} {i};");
                step!(eval!("retain1m.js", &src));
                loops += 1;
                tick!();
            }
        }
        "strings_64m" => {
            step!(eval!("strings.js", "globalThis.parts = []; globalThis.out = '';"));
            for i in 0..32 {
                let src = format!("parts.push('x'.repeat(2 * 1024 * 1024)); {i};");
                step!(eval!("strings.js", &src));
                loops += 1;
                tick!();
            }
            step!(eval!("strings.js", "out = parts.join(''); parts.length = 0; out.length;"));
            tick!();
        }
        "arraybuffer_256m" => {
            step!(eval!("ab.js", "globalThis.buf = null;"));
            for i in 0..4 {
                let src = format!("buf = new Uint8Array(64 * 1024 * 1024); for (let k = 0; k < buf.length; k += 4096) {{ buf[k] = k & 255; }} {i};");
                step!(eval!("ab.js", &src));
                loops += 1;
                tick!();
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        "json_parse_50m" => {
            step!(eval!("json.js", "globalThis.doc = null; globalThis.text = '';"));
            step!(eval!("json.js", "const rows = []; for (let i = 0; i < 200000; i++) { rows.push({ id: i, name: 'name-' + i, tags: ['a','b','c'], n: i * 1.5 }); } text = JSON.stringify(rows); text.length;"));
            tick!();
            step!(eval!("json.js", "doc = JSON.parse(text); text = ''; doc.length;"));
            tick!();
        }
        "closures_500k" => {
            step!(eval!("closure.js", "globalThis.fns = [];"));
            for i in 0..10 {
                let src = format!("for (let k = 0; k < 50000; k++) {{ const v = k; fns.push(function () {{ return v + 1; }}); }} {i};");
                step!(eval!("closure.js", &src));
                loops += 1;
                tick!();
            }
        }
        "busy_2s" => {
            step!(eval!("busy.js", "const __t0 = Date.now(); let __n = 0; while (Date.now() - __t0 < 2000) { __n++; } __n;"));
            tick!();
        }
        "oom_cap_256m" => {
            unsafe {
                JS_SetGCParameter(rt.cx().raw_cx(), JSGCParamKey::JSGC_MAX_BYTES, 256 * 1024 * 1024)
            };
            let r = eval!(
                "oom.js",
                "globalThis.keep = []; let n = 0; try { while (n < 8000000) { keep.push({ i: n, pad: 'p'.repeat(8) }); n++; } } catch (e) { 'caught:' + (e && e.name) + ':' + n; }"
            );
            if let Err(e) = r {
                err = Some(e);
            }
            tick!();
        }
        "steady_60s" => {
            step!(eval!("steady.js", "globalThis.pool = [];"));
            let deadline = Instant::now() + Duration::from_secs(60);
            let mut i = 0u64;
            while Instant::now() < deadline {
                let src = format!("for (let k = 0; k < 20000; k++) {{ pool.push({{ i: k, s: 'v' + k }}); }} if (pool.length > 40000) pool.length = 0; {i};");
                step!(eval!("steady.js", &src));
                i += 1;
                tick!();
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        other => result = Err(format!("unknown scenario {other}")),
    }

    if let Err(e) = result {
        err = Some(e);
    }

    let work_ms = work_start.elapsed().as_millis();
    let before_gc = engine_stat(&rt);
    force_gc(&mut rt);
    let after_gc = engine_stat(&rt);
    let end_proc = proc_stat();
    let p = proc_stat();
    heap_peak = heap_peak.max(after_gc.gc_bytes);
    rss_peak = rss_peak.max(p.rss_kb);
    samples.push((t0.elapsed().as_millis(), p.rss_kb, after_gc.gc_bytes, after_gc.gc_number));
    drop(rt);

    let payload = serde_json::json!({
        "scenario": scenario,
        "init_ms": init_ms,
        "work_ms": work_ms,
        "loops": loops,
        "error": err,
        "engine": {
            "base_gc_bytes": base_eng.gc_bytes,
            "peak_gc_bytes": heap_peak,
            "before_gc_bytes": before_gc.gc_bytes,
            "after_gc_bytes": after_gc.gc_bytes,
            "gc_count": after_gc.gc_number,
            "max_bytes": after_gc.max_bytes,
        },
        "proc": {
            "base_rss_kb": base_proc.rss_kb,
            "peak_rss_kb": rss_peak,
            "end_rss_kb": end_proc.rss_kb,
            "hwm_kb": end_proc.hwm_kb,
            "threads": end_proc.threads,
            "cpu_ms": end_proc.cpu_ms,
        },
        "samples": samples.iter().map(|s| serde_json::json!({
            "t_ms": s.0, "rss_kb": s.1, "gc_bytes": s.2, "gc_number": s.3
        })).collect::<Vec<_>>(),
    });

    let text = serde_json::to_string_pretty(&payload).unwrap();
    if let Some(path) = out_path {
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }
    println!("{text}");
    std::process::exit(0);
}
