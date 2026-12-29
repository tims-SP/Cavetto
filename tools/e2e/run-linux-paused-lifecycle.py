"""Linux Foundation: a refused reload must not park the paused Shell input loop."""
import json
from pathlib import Path
import time

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require, until


def drive(options, env, *, host, cli, **_):
    require(options.profile == "debug" and options.feed.resolve() == Path("tests/fixtures/foundation.xml").resolve(),
            "Use --profile debug --feed tests/fixtures/foundation.xml")
    view = FoundationWindow(options, env, host, cli)
    report = view.report

    def pause():
        return cli("debug", "pause").get("pause")

    def elapsed(start):
        return round(1000 * (time.monotonic() - start))

    def idle(stage):
        state = cli("status")["telemetry"]
        queue = state["js_queue"]
        report[stage] = {k: queue[k] for k in ("pending", "native_pending", "rejected", "cancelled")}
        require(not any(report[stage].values()), stage + ": command backlog")
        require(not any(state[k] for k in ("failed_dispatches", "stale_dispatches", "failed_publishes")),
                stage + ": stale or failed input")

    try:
        with view.session():
            view.click("nav-reader", "article-title", "First article")
            held = until(pause, "Shell interrupt", timeout=10)
            try:
                require(held["frames"] and held["reason"] == "interrupt", "Missing paused frame")
                report["generation"] = held["generation_id"]
                started = time.monotonic()
                # Hold beyond the normal JS turn and reload transaction budgets.
                time.sleep(12)
                before = time.monotonic()
                try:
                    cli("app", "reload")
                except RuntimeError as error:
                    require("HOST_ERROR" in str(error), "Unexpected reload failure")
                else:
                    raise AssertionError("Reload replaced a live paused generation")
                report["refusalMs"] = elapsed(before)
                require(report["refusalMs"] < 5000, "Reload waited for a parked worker")
                before = time.monotonic()
                view.click("article-next", "article-title", "Second article")
                report["clickToObservationMs"] = elapsed(before)
                require(report["clickToObservationMs"] < 5000, "Reader blocked after refused reload")
                view.snapshot("while-paused")
                idle("heldQueue")
                current = cli("debug", "stack", held["pause_id"])["pause"]
                require(all(current[k] == held[k] for k in ("generation_id", "pause_id", "frames")),
                        "Lost original Shell stop")
                report["heldMs"] = elapsed(started)
            finally:
                before = time.monotonic()
                require(cli("debug", "detach")["detached"], "Detach failed")
                report["detachMs"] = elapsed(before)

            # A real Shell action fences all previously accepted input.
            view.click("nav-board", "board-empty")
            idle("detachedQueue")
            reload = cli("app", "reload")
            report["reloaded"] = reload["new_generation"]
            require(reload["old_generation"] == held["generation_id"] and
                    report["reloaded"] != held["generation_id"], "Deferred or missing reload")
            view.click("nav-reader", "article-title", "First article")
            view.click("article-resume", "article-title", "Second article")
            view.snapshot("restored")
            idle("reloadedQueue")
            closing = until(pause, "pause before window close", timeout=10)
            require(closing["generation_id"] == report["reloaded"] and closing["frames"],
                    "Expected a live stop on the reloaded Shell")
            # FoundationWindow.session sends Alt+F4 and checks the process exit.
            before = time.monotonic()
        report["closeMs"] = elapsed(before)
        require(report["closeMs"] < 5000, "Window waited on paused Shell")
        report["passed"] = True
    finally:
        (options.out / "result.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 680)
