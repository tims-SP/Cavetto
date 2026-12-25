"""Independent replay for the supplementary long-running probe."""

import json, sys
from pathlib import Path


def require(ok, issue):
    if not ok:
        raise ValueError(issue)


def validate(rows, events, n):
    last = 0
    owners = set()
    rss = []
    for i, row in enumerate(rows, 1):
        require(type(row["round"]) is int and i == row["round"], "round sequence")
        owner = row["owner"]
        require(type(owner) is int and owner > 0 and owner not in owners, "stale scene owner")
        owners.add(owner)
        require(type(row["rssKiB"]) is int and row["rssKiB"] > 0, "missing RSS")
        rss.append(row["rssKiB"])
        stat = row["trace"]
        high = stat["total_emitted"]
        require(type(high) is int and high > last and stat["capacity"] == 4096, "invalid trace count")
        require(
            type(stat["dropped_events"]) is int and stat["dropped_events"] == max(0, high - 4096),
            "incorrect eviction count",
        )
        batch = []
        for seq in range(last + 1, high + 1):
            event = next(events, None)
            require(event and type(event["seq"]) is int and event["seq"] == seq, "trace sequence gap")
            batch.append(event["kind"])
        require(batch.count("session_evicted") == 1, "missing or duplicated transition eviction")
        last = high
    require(len(rss) == n and next(events, None) is None, "partial or surplus trace")
    return {
        "rounds": n,
        "distinctOwners": len(owners),
        "events": last,
        "ringEvictions": max(0, last - 4096),
        "rssKiB": {str(i): rss[i - 1] for i in sorted(set([1, n] + list(range(64, n, 64))))},
    }


def check_archive(folder, n):
    with (folder / "measurements.jsonl").open() as rows, (folder / "events.jsonl").open() as events:
        return validate(map(json.loads, rows), map(json.loads, events), n)


if __name__ == "__main__":
    p = Path(sys.argv[1])
    print(json.dumps(check_archive(p, int(sys.argv[2])), indent=2))
