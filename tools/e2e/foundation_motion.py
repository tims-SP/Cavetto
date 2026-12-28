"""Read real Shell indicators through the Dev CLI while stepping the Host clock."""
import json
import math

NAMES = ("reader", "board")
DELTAS = (45, 45, 45, 45, 90)


def check_widths(row):
    resolved = row["resolved"]
    bounds = row["bounds"]
    for name in NAMES:
        value = resolved[name]
        if not 0 <= value <= 34 or not math.isclose(value, bounds[name], abs_tol=1):
            raise ValueError(f"{name} layout and motion disagree: {row}")
    if abs(sum(resolved.values()) - 34) > 0.1:
        raise ValueError("indicators do not move together")


def check_navigation(report):
    if report["mode"] != "deterministic_test" or report["restored"] != "live_debug":
        raise ValueError("unexpected clock mode")
    rows = report["samples"]
    if tuple(row["delta_ms"] for row in rows) != DELTAS:
        raise ValueError("incomplete navigation samples")
    now, frame = report["start_us"], report["start_frame"]
    for row in rows:
        check_widths(row)
        if abs(row["now_us"] - now - row["delta_ms"] * 1000) > 5 or row["frame"] <= frame:
            raise ValueError("unexpected clock or frame progression")
        now, frame = row["now_us"], row["frame"]
    if any(abs(report["at_retarget"][name] - rows[1]["bounds"][name]) > 0.1 for name in NAMES):
        raise ValueError("jump at retarget")
    for name in NAMES:
        track = "indicator-" + name + "-width"
        changes = [e for e in report["events"] if e["track_id"] == track
                   and rows[1]["frame"] <= e["frame_index"] <= rows[-1]["frame"]
                   and e["kind"] in ("track_interrupted", "track_started", "track_completed",
                                     "track_cancelled", "track_unsupported")]
        turn = [e for e in changes if e["frame_index"] == rows[1]["frame"]
                and e["kind"] in ("track_interrupted", "track_started")]
        if ([e["kind"] for e in turn] != ["track_interrupted", "track_started"]
                or any(not math.isclose(e["value"]["value"], rows[1]["resolved"][name], abs_tol=0.01)
                       for e in turn)):
            raise ValueError(f"missing continuous retarget for {track}")
        # The previous run can end in the same frame, before this track starts again.
        after_start = changes[changes.index(turn[1]) + 1:]
        if ([e["kind"] for e in after_start] != ["track_completed"]
                or after_start[0]["frame_index"] <= rows[-2]["frame"]):
            raise ValueError(f"{track} did not complete exactly once in the final interval")
    a, b, c, d, e = [row["resolved"]["board"] for row in rows]
    if not (0 < a < b < 34 and b > c > d > e and e <= 0.01):
        raise ValueError("expected a continuous change of direction and a settled Reader")


def observed_width(hit):
    """A node may exist before paint. Only the Host can confirm zero width."""
    bounds = hit.get("bounds") if hit else None
    return bounds["width"] if bounds is not None else None


def navigation(cli, click, query, until, capture, out):
    def layout(expected=None):
        values = {}
        for name in NAMES:
            actual = observed_width(query("indicator-" + name))
            if actual is None:
                return None
            if expected and not math.isclose(actual, expected[name], abs_tol=1):
                return None
            values[name] = actual
        return values

    path = out / "motion.json"
    path.unlink(missing_ok=True)
    clock = cli("clock", "mode", "deterministic_test")["clock"]
    report = {"mode":clock["mode"], "start_us":clock["now_us"], "start_frame":clock["frame_index"],
              "samples":[], "physical_present_ms":None}

    def persist():
        path.write_text(json.dumps(report, indent=2) + "\n")

    try:
        click("nav-board")
        for index, delta in enumerate(DELTAS):
            if index == 2:
                click("nav-reader")
                report["at_retarget"] = until(layout)
            result = cli("clock", "advance", str(delta))
            presentation = result["presentation"]
            clock = result["clock"]
            if clock["mode"] != report["mode"] or presentation["frame_index"] != clock["frame_index"]:
                raise ValueError("wrong motion frame")
            resolved = {channel["element_id"].removeprefix("indicator-"):channel["value"]["value"]
                        for channel in presentation["resolved_channels"]
                        if channel["channel"] == "width"
                        and channel["element_id"] in ("indicator-reader", "indicator-board")
                        and channel["winning_track_id"] == channel["element_id"] + "-width"}
            if set(resolved) != set(NAMES):
                raise ValueError(f"missing indicator track: {presentation}")
            row = {"now_us":clock["now_us"], "frame":clock["frame_index"], "delta_ms":delta,
                   "resolved":resolved, "bounds":until(lambda: layout(resolved))}
            report["samples"].append(row)
            check_widths(row)
            persist()
            if index in (1, 2):
                capture("motion-turn" if index == 1 else "motion-reverse")
        events = cli("motion", "trace", "128")["events"]
        report["events"] = [e for e in events if e["element_id"] in ("indicator-reader", "indicator-board")]
    finally:
        report["restored"] = cli("clock", "mode", "live_debug")["clock"]["mode"]
        persist()
    check_navigation(report)
    return report


def check_reader_progress(samples, count):
    if count < 2 or [sample["delta_ms"] for sample in samples] != [90, 45, 135]:
        raise ValueError("incomplete Reader progress samples")
    if not all(math.isclose(row["bounds"], row["resolved"], abs_tol=1) for row in samples):
        raise ValueError("Reader progress layout and motion disagree")
    a, b, c = [row["resolved"] for row in samples]
    if not (64 / count > a > b > c and math.isclose(c, 32 / count, abs_tol=0.01)):
        raise ValueError(f"unexpected progress reversal: {samples}")


def reader_progress(cli, click, query, until, count):
    """Reverse a provider-owned track after remount and check actual Rune bounds."""
    if count < 2:
        raise ValueError("progress requires two articles")
    cli("clock", "mode", "deterministic_test")
    try:
        samples = []
        for button, ms in (("article-next", 90), ("article-prev", 45), (None, 135)):
            if button:
                click(button)
            channels = cli("clock", "advance", str(ms))["presentation"]["resolved_channels"]
            match = [c for c in channels if c["channel"] == "width"
                     and c["element_id"] == "@surface/1/reader-progress"
                     and c["winning_track_id"] == "@surface/1/reader-progress-width"]
            if len(match) != 1:
                raise ValueError(f"missing Reader progress track: {channels}")
            width = match[0]["value"]["value"]

            def measured():
                actual = observed_width(query("reader-progress"))
                if actual is not None and math.isclose(actual, width, abs_tol=1):
                    return actual
                return None

            samples.append({"delta_ms":ms, "resolved":width, "bounds":until(measured)})
        check_reader_progress(samples, count)
        return samples
    finally:
        cli("clock", "mode", "live_debug")
