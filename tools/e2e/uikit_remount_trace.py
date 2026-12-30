"""Collect a contiguous Motion history without changing the host's bounded trace."""


import hashlib
import json


def require(ok, message):
    if not ok:
        raise AssertionError(message)


def checked_delta(response, previous, dropped):
    """Validate the latest trace suffix, including overlap with earlier reads."""
    require(isinstance(response, dict), "Missing Motion trace")
    events, stats = response.get("events"), response.get("stats")
    require(isinstance(events, list) and isinstance(stats, dict), "Malformed Motion trace")
    capacity, total, lost = (stats.get(k) for k in ("capacity", "total_emitted", "dropped_events"))
    require(all(type(x) is int for x in (capacity, total, lost, previous, dropped))
            and capacity > 0 and total >= previous >= 0, "Invalid or reset Motion counters")
    require(lost == dropped == max(0, total - capacity) and lost <= previous,
            "Inconsistent Motion snapshot or unarchived events overwritten")
    first = total - len(events) + 1
    require(lost < first <= previous + 1 and (events or total == 0),
            "Incomplete Motion trace suffix")
    for seq, event in enumerate(events, first):
        require(isinstance(event, dict) and type(event.get("seq")) is int and event["seq"] == seq,
                f"Expected contiguous Motion event {seq}")
    return events[previous + 1 - first:]


STAGES = ("active", "evicted", "settled", "closed")


def check_segment(stage, events, endpoints, frame):
    sessions = []
    for event in events:
        require(type(event.get("frame_index")) is int and 0 <= event["frame_index"] <= frame
                and isinstance(event.get("kind"), str), "Invalid Motion event frame or kind")
        if event["kind"].startswith("session_"):
            sessions.append((event["kind"], event["element_id"]))
    # Unmount can retire either endpoint first, independent of animation direction.
    allowed = {"active": [[("session_started", endpoints[0])]],
               "evicted": [[("session_evicted", node)] for node in endpoints]}
    require(sessions in allowed.get(stage, [[]]), f"Wrong transition history at {stage}: {sessions}")


class MotionArchive:
    """Drain small trace windows before their oldest unrecorded event can roll off."""

    def __init__(self, rpc):
        self.rpc = rpc
        self.last = None
        self.capacity = None
        self.frame = 0
        self.segments = []

    def record(self, stage, view, endpoints):
        require(stage == STAGES[len(self.segments)], "Unexpected Motion archive stage")
        previous = self.last["seq"] if self.last else 0
        response = self.rpc("motion", "trace", "256" if previous else "1024")
        dropped = view["trace_dropped_events"]
        delta = checked_delta(response, previous, dropped)
        stats = response["stats"]
        if self.capacity is None:
            self.capacity = stats["capacity"]
        require(stats["capacity"] == self.capacity, "Motion trace capacity changed")
        if self.last:
            overlap = len(response["events"]) - len(delta)
            require(overlap > 0 and response["events"][overlap - 1] == self.last,
                    "Missing or changed Motion checkpoint")
        frame = view["frame_index"]
        require(type(frame) is int and frame >= self.frame, "Motion clock reset")
        check_segment(stage, delta, endpoints, frame)
        self.segments.append({"stage": stage, "frame": frame, "snapshot_dropped": dropped,
                              "stats": stats, "events": delta})
        self.frame = frame
        self.last = response["events"][-1]

    def save(self, directory, cycle):
        require(len(self.segments) == len(STAGES), "Incomplete Motion archive")
        path = directory / f"cycle-{cycle}-trace.json"
        raw = (json.dumps(self.segments, separators=(",", ":")) + "\n").encode()
        path.write_bytes(raw)
        self.segments.clear()
        return {"file": path.name, "sha256": hashlib.sha256(raw).hexdigest(),
                "total_emitted": self.last["seq"], "capacity": self.capacity,
                "dropped_events": max(0, self.last["seq"] - self.capacity)}
