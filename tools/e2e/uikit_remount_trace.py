"""Collect a contiguous Motion history without changing the host's bounded trace."""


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
