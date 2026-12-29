#!/usr/bin/env python3
"""Check Home reset consent across layout edits, cancellation and real process restarts."""
import json

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require


def drive(options, env, *, host, cli, **_):
    view = FoundationWindow(options, env, host, cli)
    report = view.report
    report["passed"] = False

    def disarmed(stage):
        for control in ("home-reset-confirm", "home-reset-cancel"):
            result = cli("query", "--id", control)
            require(result["boundsConsistent"] and not result.get("matches"),
                    f"{stage}: stale {control} still present")
        view.node("home-reset")

    def arm():
        view.click("home-reset", "home-reset-confirm")
        view.node("home-reset-cancel")

    def layout(rows):
        view.node("home-count", f"{len(rows)} of {len(rows)} visible")
        for i, row in enumerate(rows, 1):
            expected = f"{i} / {len(rows)} · {row}"
            if i == 1:
                view.node("home-placement", expected)
            else:
                view.click("home-next", "home-placement", expected)

    default = ["Files · Standard", "News · Standard"]
    edited = ["News · Standard", "News · Standard", "Files · Wide", "Files · Standard"]
    try:
        with view.session():
            view.click("home-edit", "home-placement", "1 / 2 · Files · Standard")
            for action, expected in [
                ("add-news", "1 / 3 · Files · Standard"),
                ("resize", "1 / 3 · Files · Wide"),
                ("duplicate", "1 / 4 · Files · Wide"),
                ("remove", "1 / 3 · News · Standard"),
                ("add-files", "1 / 4 · News · Standard"),
            ]:
                arm()
                view.click("home-" + action, "home-placement", expected)
                disarmed(action)
            arm()
            view.click("home-reset-cancel", "home-reset")
            disarmed("cancel")
            layout(edited)
            view.snapshot("cancelled")

        with view.session():
            view.click("home-edit", "home-placement", "1 / 4 · News · Standard")
            disarmed("reopen")
            layout(edited)
            view.snapshot("reopened")
            arm()
            view.click("home-reset-confirm", "home-placement", "1 / 2 · Files · Standard")
            disarmed("confirmed")
            layout(default)
            view.node("home-status", "Layout reset")
            events = cli("trace", "--event", "host.input.dispatched", "--limit", "64")["events"]
            clicks = [row["envelope"]["payload"] for row in events
                      if row["envelope"]["payload"].get("target_element_id") == "home-reset-confirm"
                      and row["envelope"]["payload"]["input_kind"] == "click"]
            require(len(clicks) == 1 and clicks[0]["backend"] == "rune", "Expected one Rune confirmation click")
            report["confirmClicks"] = len(clicks)
            view.snapshot("confirmed")

        with view.session():
            view.click("home-edit", "home-placement", "1 / 2 · Files · Standard")
            disarmed("reopen after reset")
            layout(default)
            view.snapshot("restored")
        report["passed"] = True
    finally:
        (options.out / "result.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 1280, 1000)
