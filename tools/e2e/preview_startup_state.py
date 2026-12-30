"""One Preview state read, with bounded diagnostics only on failure."""

import math
import time


STATE_TIMEOUT = 10  # Same request limit as Preview's own initial /bridge/state read.

# The page clock starts only once evaluate is running. Its times cannot
# identify which side of the browser round trip consumed the remaining time.
_READ = """async timeoutMs => {
  const signal = AbortSignal.timeout(timeoutMs);
  const start = performance.now();
  let phase = "headers", headersMs = null;
  function finish(state) {
    if (state && typeof state === "object" && !Array.isArray(state)) {
      state._stateRead = {phase, headersMs, pageMs:performance.now() - start};
    }
    return state;
  }
  try {
    const response = await fetch('/bridge/state', {cache:'no-store', signal});
    headersMs = performance.now() - start;
    if (!response.ok) {
      phase = "http";
      return finish({fetchFailure:"http", status:response.status});
    }
    phase = "body";
    const state = await response.json();
    if (state?.browserReports) {
      phase = "marks";
      state.inputMarks = performance.getEntriesByName("cavetto.preview.input", "mark").map(m => m.detail);
    }
    phase = "complete";
    return finish(state);
  } catch {
    return finish({fetchFailure:signal.aborted ? "timeout" : "unavailable"});
  }
}"""


def _page_timing(timing):
    if not isinstance(timing, dict):
        return {}
    phase = timing.get("phase")
    total = timing.get("pageMs")
    headers = timing.get("headersMs")
    if type(total) not in (int, float) or not 0 <= total < 2**53:
        return {}
    if phase == "headers" and headers is None:
        return {"pagePhase": phase, "pageMs": round(total, 3)}
    if (phase in ("body", "marks", "complete", "http")
            and type(headers) in (int, float) and 0 <= headers <= total):
        return {"pagePhase": phase, "pageMs": round(total, 3), "headersMs": round(headers, 3)}
    return {}


def read_startup_state(page, end, report, attempt=1):
    """Preserve the original deadline even when a valid response arrives late."""
    start = time.monotonic()
    cutoff = min(end, start + STATE_TIMEOUT)
    if start >= cutoff:
        report["stateRead"] = dict(attempt=attempt, timeoutMs=0, deadlineReached=True, outcome="notStarted")
        raise TimeoutError("Timed out reading startup state")
    timeout = math.ceil((cutoff - start) * 1000)

    def record(finish, outcome):
        report["stateRead"] = dict(attempt=attempt, timeoutMs=timeout, elapsedMs=round((finish - start) * 1000, 3),
                                   deadlineReached=finish >= cutoff, outcome=outcome)

    try:
        state = page.evaluate(_READ, timeout)
    except Exception:
        record(time.monotonic(), "evaluationError")
        raise
    finish = time.monotonic()
    if isinstance(state, dict):
        failure = state.get("fetchFailure")
        timing = state.pop("_stateRead", None)
    else:
        failure, timing = "malformed", None
    if finish >= cutoff or failure:
        outcome = "state"
        if failure:
            outcome = failure if failure in ("timeout", "http", "unavailable") else "malformed"
        record(finish, outcome)
        report["stateRead"].update(_page_timing(timing))
        if failure == "http" and type(state.get("status")) is int and 100 <= state["status"] <= 599:
            report["httpStatus"] = state["status"]
    if finish >= cutoff or failure == "timeout":
        raise TimeoutError("Timed out reading startup state")
    if not isinstance(state, dict):
        raise AssertionError("Malformed startup state")
    if failure:
        raise RuntimeError("Preview startup state unavailable")
    if state["hostErrors"]:
        report["hostErrorCount"] = len(state["hostErrors"])
        raise AssertionError("Host error during startup")
    return state
