//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX, CTR-MATRIX-SPEC-V2, CTR-BROWSER-BENCH-V2)
//! `cavetto-bench-runner`: Pure standalone Release benchmark executable (1 framework per binary).

use cavetto_bench_core::start_bench_session;
use clap::Parser;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "cavetto-bench-runner")]
struct Args {
    /// Optional external JS bundle override path (defaults to compile-time embedded single framework bundle)
    #[arg(long)]
    bundle: Option<PathBuf>,
    /// Output JSON path
    #[arg(long)]
    out: Option<PathBuf>,
    /// Hold window open (ms) after completion for optional OS screenshot check
    #[arg(long, env = "CAVETTO_BENCH_HOLD_MS", default_value_t = 0)]
    hold_ms: u64,
    #[arg(long, default_value_t = 1280.0)]
    width: f32,
    #[arg(long, default_value_t = 800.0)]
    height: f32,
}

fn main() -> Result<(), String> {
    let process_start = Instant::now();
    let args = Args::parse();

    #[cfg(target_os = "ios")]
    let hold_ms = if args.hold_ms == 0
        && args.out.is_none()
        && std::env::var_os("CAVETTO_BENCH_HOLD_MS").is_none()
    {
        u64::MAX
    } else {
        args.hold_ms
    };
    #[cfg(not(target_os = "ios"))]
    let hold_ms = args.hold_ms;

    let session = start_bench_session(
        process_start,
        args.bundle,
        args.out,
        hold_ms,
        Arc::new(|json_line| {
            println!("CAVETTO_PERF_RESULT:{json_line}");
            let _ = std::io::Write::flush(&mut std::io::stdout());
        }),
    )?;
    session.run(args.width, args.height)
}
