"""Exercise a paused Shell and live Reader in one native Foundation runtime."""
import hashlib
import json
from pathlib import Path

from PIL import Image

from foundation_x11 import FoundationWindow, run_linux_check
from project_sdk import require, until


def drive(options, env, *, host, cli, storage, **_):
    require(options.profile == "debug" and options.feed.resolve() == Path("tests/fixtures/foundation.xml").resolve(),
            "Use --profile debug --feed tests/fixtures/foundation.xml")
    view = FoundationWindow(options, env, host, cli)
    report = view.report
    report["samples"] = []

    def identity(context):
        return tuple(context[k] for k in ("runtime_process_instance_id", "session_id", "generation_id"))

    def sample(stage, stale=0):
        status = cli("status")
        if stage != "restored":
            require(identity(status["session"]) == original, stage + ": runtime or session changed")
        state = status["telemetry"]
        queue = state["js_queue"]
        row = {k: state[k] for k in ("failed_dispatches", "stale_dispatches", "failed_publishes")}
        row.update({k: queue[k] for k in ("native_pending", "pending", "rejected", "cancelled", "peak")})
        report["samples"].append(dict(row, stage=stage))
        require(row.pop("stale_dispatches") == stale, stage + ": unexpected stale count")
        require(not any(value for key, value in row.items() if key != "peak"), stage + ": input queue or error")

    def title_pixels(stage):
        node, _ = view.node("article-title")
        x, y, w, h = view.bounds(node)
        require(w > 0 and h > 0, "Unpainted article title")
        with Image.open(view.snapshot(stage)) as image:
            return hashlib.sha256(image.crop((x, y, x + w, y + h)).tobytes()).hexdigest()

    def clicks():
        accepted = []
        for row in cli("trace", "--event", "host.input.dispatched", "--limit", "64")["events"]:
            event = row["envelope"]
            payload = event["payload"]
            if payload.get("target_element_id") == "article-next" and payload["input_kind"] == "click":
                require(payload["backend"] == "rune" and event["origin"]["channel"] == "host_ui"
                        and event["origin"]["actor"] == "user", "Expected native Rune input")
                require(identity(event["context"]) == original, "Wrong input runtime, session or generation")
                accepted.append(row["store_sequence"])
        return accepted

    def progress():
        # Only the disposable profile created by run_linux_check.
        files = list(storage.parents[1].rglob("reader-session-progress.json"))
        require(len(files) == 1, "Expected a single Reader checkpoint")
        return json.loads(files[0].read_bytes())

    def pause():
        return cli("debug", "pause").get("pause")

    try:
        with view.session():
            target, = cli("debug", "targets")["targets"]
            require(target["execution_mode"] == "native-window" and target["scope_debug_supported"]
                    and target["framework"] == "foundation", "Expected the native Foundation debugger")
            view.click("nav-reader", "article-title", "First article")
            pixels = report["titles"] = [title_pixels("before")]
            original = identity(cli("status")["session"])
            view.node("skin-switch", "Sidebar")
            sample("before")
            stop = until(pause, "Shell interrupt", timeout=10)
            try:
                require(stop["frames"] and stop["reason"] == "interrupt", "No Shell interrupt")
                report["generation"] = stop["generation_id"]
                require(report["generation"] == original[2], "Wrong Shell generation")
                # Exercise a Shell ordering barrier before any native Reader input.
                try:
                    cli("invoke", "skin-switch", "--action", "click")
                except RuntimeError as error:
                    require(str(error).endswith(", HOST_ACTION_EXPIRED)"), "Expected pre-admission expiry")
                    report["pausedInvoke"] = "HOST_ACTION_EXPIRED"
                else:
                    raise AssertionError("Shell invoke completed during pause")
                # Issue repeats before the next paint. The number of paints is
                # platform dependent. Account for every click without replay.
                x, y, w, h = view.bounds(view.node("article-next")[0])
                view.window.command("mousemove", "--window", view.window.wid, x + w // 2, y + h // 2,
                                    "click", "--repeat", 5, "--delay", 5, 1)

                def drained():
                    state = cli("status")["telemetry"]
                    stale = state["stale_dispatches"]
                    report["burst"] = {"stale": stale, "pending": state["js_queue"]["native_pending"],
                                       "accepted": clicks()}
                    return report["burst"] if len(report["burst"]["accepted"]) + stale == 5 else None

                burst = until(drained, "five native clicks accounted for while paused", timeout=5)
                stale = burst["stale"]
                require(0 < stale < 5, "Burst must exercise both dispatch and stale rejection")
                sample("burst", stale)
                if len(burst["accepted"]) % 2:
                    view.click("article-next", "article-title", "First article")
                report["checkpoints"] = []
                for i, title in enumerate(("Second article", "First article", "Second article"), 1):
                    view.click("article-next", "article-title", title)
                    pixels.append(title_pixels("held-" + str(i)))
                    saved = progress()
                    report["checkpoints"].append(saved)
                    require(saved["page"] == 0 and saved["id"], "Invalid Reader checkpoint")
                    held = cli("debug", "stack", stop["pause_id"])["pause"]
                    require(all(held[k] == stop[k] for k in ("generation_id", "pause_id", "frames")),
                            "Shell resumed during Reader input")
                    sample("held-" + str(i), stale)
                require(pixels[0] != pixels[1] and pixels[:2] == pixels[2:], "Title pixels did not alternate")
                first, other, last = report["checkpoints"]
                digest = hashlib.sha256(
                    b"Second article\nhttps://example.org/second\n\nAnother article for the reading queue.\n"
                ).hexdigest()
                require(first == last and first != other and last["id"] == digest, "Wrong article saved")
                report["accepted"] = clicks()
                expected = len(burst["accepted"]) + len(burst["accepted"]) % 2 + 3
                require(len(report["accepted"]) == len(set(report["accepted"])) == expected,
                        "Missing or duplicated native clicks")
            finally:
                require(cli("debug", "detach")["detached"], "Detach failed")
            sample("detached", stale)
            view.click("nav-board", "board-empty")
            # The navigation fences the expired invoke. The same action must
            # still work once on the live Shell after debugger disconnect.
            _, before = view.node("skin-switch", "Sidebar")
            action = cli("invoke", "skin-switch", "--action", "click")["outcome"]
            require(action["route"] == "framework_invoke" and action["frameworkFlushed"],
                    "Live Shell invoke did not flush")
            view.node("skin-switch", "Top tabs", before + 1)
            view.click("skin-switch", "skin-switch", "Sidebar")
            resumed = until(pause, "reattached Shell", timeout=10)
            try:
                try:
                    cli("debug", "stack", stop["pause_id"])
                except RuntimeError as error:
                    require("STALE_PAUSE" in str(error), "Unexpected stale stack error")
                    report["stalePauseRejected"] = True
                else:
                    raise AssertionError("Detached pause still granted stack access")
                require(resumed["generation_id"] == stop["generation_id"] and resumed["pause_id"] != stop["pause_id"],
                        "Expected a new stop in the same generation")
            finally:
                cli("debug", "continue", resumed["pause_id"])
            require(clicks() == report["accepted"] and progress() == last, "Replayed Reader input")
            sample("resumed", stale)
            # Reload after detach to force the Reader to load its saved position.
            report["reload"] = cli("app", "reload")["new_generation"]
            require(report["reload"] != report["generation"], "Reader was not reloaded")
            view.click("nav-reader", "article-title", "First article")
            view.click("article-resume", "article-title", "Second article")
            require(title_pixels("restored") == pixels[1], "Wrong restored title pixels")
            require(progress() == last, "Restored a different checkpoint")
            sample("restored", stale)
        report["passed"] = True
    finally:
        (options.out / "result.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run_linux_check(drive, __doc__, 960, 680)
