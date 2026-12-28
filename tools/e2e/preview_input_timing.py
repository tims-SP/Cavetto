"""Bind optional page-local User Timing samples to confirmed Preview inputs."""
import math

if __package__:
    from .uikit_viewport import uikit_frame
else:
    from uikit_viewport import uikit_frame

MAX_INPUT_SAMPLES = 8
MAX_EXTRA_ACKS = 8


def _require(valid, field):
    if not valid:
        raise AssertionError(f"Invalid Preview input timing ({field})")


def _identity(value):
    _require(type(value) is int and 0 < value < 2**53, "identity")
    return value


def _clock(value):
    _require(type(value) in (int, float) and 0 <= value < 2**53 and math.isfinite(value), "clock")
    return value


def _page_frames(state):
    """Read both counters from a single bridge snapshot, even on reload."""
    reports = state["browserReports"]
    measurement = reports["scrollMeasurement"]
    local = _identity(measurement["frame"])
    total = _identity(state["frameSeq"])
    _require(_identity(measurement["version"]) == 1 and _identity(reports["framesPainted"]) == local <= total,
             "page frame counters")
    return local, total - local


def page_offset(state):
    """Only measured runs recheck the same page and offset after the actions."""
    if not state.get("inputMarks"):
        return 0
    return _page_frames(state)[1]


def _group_marks(marks):
    """A successful in-flight delivery belongs only to the preceding input."""
    groups = []
    for entry in marks:
        _require(isinstance(entry, dict), "mark")
        if "forInput" not in entry:
            groups.append((entry, []))
            continue
        _require(_identity(entry["forInput"]) == len(groups), "input order")
        sample, frames = groups[-1]
        _require(entry["pageBootId"] == sample["pageBootId"] and _identity(entry["generation"]) == sample["generation"]
                 and _identity(entry["revision"]) == sample["revision"], "in-flight origin")
        frame = _identity(entry["frame"])
        previous = frames[-1] if frames else _identity(sample["acknowledgedFrame"])
        _require(len(frames) < MAX_EXTRA_ACKS and previous < frame <= _identity(sample["frame"]), "in-flight frame")
        frames.append(frame)
    return groups


def input_timings(initial, final, actions):
    """Legacy kits emit no marks. Once advertised, the entire series must match."""
    first = initial.get("inputMarks", [])
    marks = final.get("inputMarks", [])
    if first == marks == []:
        return None
    _require(first == [1] and type(first[0]) is int and isinstance(marks, list)
             and len(actions) <= MAX_INPUT_SAMPLES and len(marks) <= 1 + len(actions) * (1 + MAX_EXTRA_ACKS)
             and marks[:1] == first and type(marks[0]) is int, "series")
    try:
        groups = _group_marks(marks[1:])
        _require(len(groups) == len(actions), "series")
        return _measure(initial, final, actions, groups)
    except (KeyError, TypeError, ValueError) as error:
        raise AssertionError("Missing or inconsistent Preview input timing proof") from error


def _measure(initial, final, actions, samples):
    page = initial["browserReports"]["pageBootId"]
    generation = _identity(initial["generation"])
    _require(isinstance(page, str) and page.strip() and final["browserReports"]["pageBootId"] == page
             and initial["browserReports"]["workerBooted"] is True and final["browserReports"]["workerBooted"] is True
             and _identity(final["generation"]) == generation, "page")
    page_frame, offset = _page_frames(initial)
    final_page_frame, final_offset = _page_frames(final)
    _require(offset == final_offset, "page frame offset")
    bridge_frame = initial["frameSeq"]
    revision = _identity(initial["sceneRevision"])
    previous = _clock(initial["browserReports"]["firstInteractiveMs"])
    result = []
    for action, (sample, in_flight) in zip(actions, samples, strict=True):
        _require(sample["pageBootId"] == page and _identity(sample["generation"]) == generation, "origin")
        before = _identity(sample["beforeFrame"])
        observed = _identity(sample["observedFrame"])
        acknowledged = _identity(sample["acknowledgedFrame"])
        returned = _identity(sample["frame"])
        _require(page_frame <= before <= observed <= acknowledged <= returned, "page frame")
        # dispatch_host_input takes the maximum of the bridge's acknowledged
        # total and the page-local command result. Only the former has an offset.
        # Another delivery can reach the bridge while it processes the command
        # result. Never fill holes between independently acknowledged packets.
        totals = [max(_identity(offset + frame), returned) for frame in (acknowledged, *in_flight)]
        expected = next((frame for frame in totals if action["frameId"] == f"web-frame-{frame}"), None)
        _require(expected is not None, "bridge frame")
        bridge_frame = uikit_frame(action, "web-frame-", legacy=False, previous=bridge_frame, web_offset=offset)
        # Pending input is confirmed by render.stats, whose drawn_frames is local.
        page_frame = returned if action["frameChanged"] else action["paint"]["drawn_frames"]
        _require(page_frame >= returned, "pending paint predates command")
        current = _identity(sample["revision"])
        _require(_identity(sample["beforeRevision"]) == revision <= current
                 and _identity(action["sceneRevision"]) == _identity(action["frameReceipt"]["scene_revision"]) == current,
                 "revision")
        received, dispatch, dispatched = (_clock(sample[k]) for k in ("received", "dispatch", "dispatched"))
        _require(previous <= received <= dispatch <= dispatched, "dispatch")
        previous = dispatched
        changed = current > revision
        revision = current
        # A later poll can prove progress, but cannot time a pending input.
        if not action["frameChanged"]:
            _require(action["paint"]["generation"] == generation, "pending frame generation")
            # This ordered trace requires the next beforeRevision (or the final
            # state) to equal current. A newer paint would imply a revision rollback.
            _require(action["paint"]["revision"] == current, "pending frame revision")
        if not action["frameChanged"] or not changed:
            result.append(None)
            continue
        commit = sample["commit"]
        drawn = _identity(commit["frame"])
        _require(_identity(commit["revision"]) == current and before < drawn <= observed, "draw")
        start, end, draw = (_clock(commit[k]) for k in ("start", "end", "draw"))
        # Drawing can precede the Worker acknowledgement. These intervals overlap.
        _require(dispatch <= start <= end <= dispatched and end <= draw, "commit")
        previous = max(dispatched, draw)
        result.append({"generation": generation, "firstDrawnFrame": drawn,
                       "pageFrameOffset": offset, "acknowledgedPageFrame": acknowledged, "returnedPageFrame": returned,
                       "dispatchAndWaitMs": round(dispatched - dispatch, 3),
                       "commitCallMs": round(end - start, 3), "commitToDrawMs": round(draw - end, 3),
                       "inputToDrawMs": round(draw - received, 3)})
        if in_flight:
            result[-1]["inFlightPageFrames"] = in_flight
    _require(_identity(final["sceneRevision"]) == revision and final_page_frame >= page_frame
             and final["frameSeq"] >= bridge_frame, "final frame")
    return result
