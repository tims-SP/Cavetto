#!/usr/bin/env python3
"""Observe a Rune Web benchmark run, its report and the same page's final frame."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", required=True)
    parser.add_argument("--screenshot", type=Path, required=True)
    parser.add_argument("--dom", type=Path, required=True)
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--timeout-ms", type=int, default=240000)
    parser.add_argument("--executable", default=shutil.which("google-chrome") or shutil.which("chromium"))
    args = parser.parse_args()
    if not args.executable:
        raise SystemExit("missing system Chromium or Chrome")
    for path in (args.screenshot, args.dom, args.log):
        path.parent.mkdir(parents=True, exist_ok=True)

    def is_report(response):
        return (response.request.method == "POST" and urlsplit(response.url).path == "/__bench_report"
                and urlsplit(response.url).netloc == urlsplit(args.url).netloc)

    events = []
    with sync_playwright() as engine:
        browser = engine.chromium.launch(executable_path=args.executable)
        page = browser.new_page(viewport={"width": 1200, "height": 950}, device_scale_factor=1)
        page.on("console", lambda item: events.append(f"console:{item.type}:{item.text}"))
        page.on("pageerror", lambda exc: events.append(f"pageerror:{exc}"))
        page.on("requestfailed", lambda req: events.append(f"requestfailed:{req.url}:{req.failure}"))
        try:
            with page.expect_response(is_report, timeout=args.timeout_ms) as received:
                page.goto(args.url, wait_until="domcontentloaded", timeout=30000)
            report = received.value.request.post_data_json
            events.append("report:" + json.dumps(report, ensure_ascii=False))
            if not received.value.ok or report.get("backend") != "rune" or report.get("os") != "web":
                raise RuntimeError("Web bench report missing or rejected")
            burst = report.get("immediate_burst_120", {})
            if (burst.get("steps") != 120 or burst.get("total_ops", 0) <= 0
                    or burst.get("frame_flush_total_us", 0) <= 0 or report.get("cold_start_ms", 0) <= 0):
                raise RuntimeError("Incomplete Web measurements")
            canvas = page.locator("canvas[data-rune-canvas]")
            if not canvas.is_visible() or not canvas.evaluate("el => el.width > 0 && el.height > 0"):
                raise RuntimeError("Missing Rune input surface")
            if page.locator("[data-rune-error]").count() or any(e.startswith("pageerror:") for e in events):
                raise RuntimeError("Browser reported a runtime error")
        finally:
            args.dom.write_text(page.content(), encoding="utf-8")
            args.log.write_text("\n".join(events) + "\n", encoding="utf-8")
            page.screenshot(path=str(args.screenshot), timeout=30000)
            browser.close()
    print("CAVETTO_WEB_REALTIME_WASM_REPLAY_DOM_PASS", flush=True)


if __name__ == "__main__":
    main()
