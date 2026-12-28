"""Check the fixed Reader and Board sample without launching a Host."""
from hashlib import sha256
import json
from pathlib import Path
from struct import unpack
import re

HERE = Path(__file__).resolve().parent


def require(condition, label):
    if not condition:
        raise ValueError(label)


def valid_hash(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) is not None


def picture(name, expected, size):
    data = (HERE / name).read_bytes()
    require(data[:8] == b"\x89PNG\r\n\x1a\n" and unpack(">II", data[16:24]) == tuple(size), name)
    require(sha256(data).hexdigest() == expected, name)


def board(row):
    require(row["size"] == [1180, 920] and (row["clicks"], row["screens"]) == (26, 6), "Board window")
    titles = row["titles"]
    require(len(set(titles)) == len(titles) == 6, "six titles")
    body = [f"A short passage from {title}." for title in titles]
    items = "".join(f'<item><guid isPermaLink="false">entry-{i}</guid><title>{titles[i]}</title>'
                    f'<description>{body[i]}</description></item>' for i in range(5, -1, -1))
    rss = f'<rss version="2.0"><channel><title>Notes</title>{items}</channel></rss>'
    require(sha256(rss.encode()).hexdigest() == row["feedSha256"], "feed order")
    content = f"{titles[0]}\n\n{body[0]}\n".encode()
    digest = sha256(content).hexdigest()
    require(row["receipt"] == {"status": "saved", "bytes": len(content), "sha256": digest,
                               "file": f"Documents/article-{digest[:16]}.txt"}, "saved article")
    rev = row["revisions"]
    phases = "collected picker verified results nextPage picked returned opened files".split()
    sequence = [rev[key] for key in phases]
    require(sequence == sorted(set(sequence)) and sequence[0] > 0, "Board scene order")
    require(row["readback"] == {"first": [rev["collected"], titles[0]], "second": [rev["picked"], titles[5]],
                                "restored": [rev["returned"], titles[0]], "read": [rev["opened"], titles[0]]},
            "painted selection")
    observations = row["settled"]
    times = [item["atMs"] for item in observations]
    require(len(times) == 3 and 0 < times[0] < times[1] < times[2], "observation times")
    for sample in observations:
        require(sample["pickerAbsent"] is True and sample["exportUnchanged"] is True
                and sample["revision"] == rev["returned"], "quiet return")
    require(row["final"] == {"savedBytes": digest, "onlyOriginal": True, "pickerAbsent": True,
                             "indexUnchanged": True, "originalOpened": True}, "final export")
    picture("board-page-two.png", row["secondSha256"], row["size"])
    picture("board-returned.png", row["returnedSha256"], row["size"])


def workspace(rows):
    for width, height in ((960, 680), (320, 568)):
        row = rows[str(width)]
        require(row["size"] == [width, height] and row["exits"] == [0, 0], "desktop sessions")
        require((row["clicks"], row["screens"]) == (21, 20), "desktop observations")
        require(row["revisions"]["control-open-reader"] < row["revisions"]["home-recent-reader"], "Reader visits")
        light = row["appearance"]
        require(light["home"] < 65 and min(light["recent"], light["restarted"]) > 190, "theme restore")
        for mode in ("dark", "light"):
            title, body = row[mode]["ink"]
            require(min(title, body) >= 4, "recorded Reader ink")
    picture("reader-narrow.png", rows["320"]["light"]["sha256"], rows["320"]["size"])


def preview(row, backend):
    expected = (77, 26) if backend == "OPFS" else (80, 27)
    require((row["clicks"], row["screens"]) == expected, backend)
    require(row["renderer"] == "cpu" and row["fallbackStage"] == "init", "renderer")
    require(len(row["frames"]) == 3 and row["firstSwitchAfterMs"] >= 31000, "startup and layout")
    require(len(row["readbacks"]) == 3 and len({a for a, _ in row["readbacks"]}) == 3
            and all(valid_hash(a) and valid_hash(b) for a, b in row["readbacks"]), "frame receipts")
    require(row["rejectedSha256"] != row["repairedSha256"], "recovery captures")
    for instances, frame, revision, opaque, spread, error in row["frames"]:
        require(instances == 8 and min(frame, revision) > 0 and 0.05 < opaque <= 1
                and spread > 5 and 0 <= error < 20, "canvas readback")
    expected_events = [
        [1, "reader-open-feed", "reader-feed-status"], [1, "article-next", "article-title"],
        [1, "collect", "board-title"], [1, "board-read", "article-title"], [1, "article-next", "article-title"],
        [2, "theme-dark", "appearance-error"], [2, "theme-dark", "appearance-summary"],
        [2, "article-resume", "article-title"], [3, "board-retry", "shell-status"],
        [3, "collect", "board-unavailable"], [3, "board-retry", "board-title"],
    ]
    require([event[:3] for event in row["events"]] == expected_events, "resume and recovery order")
    last = {}
    for boot, _, _, before, after in row["events"]:
        require(last.get(boot, 0) <= before < after, "committed scene")
        last[boot] = after
    require(row["readerCheckpoint"] == {"source": "local", "article": 2, "page": 0}, "second article")
    require(row["recovery"] == {"preservedMalformed": True, "restored": ["board", "books"]}, "isolated damage")
    if backend == "IndexedDB":
        require(row["largeListBytes"] > 1 << 20, "oversized listing")


def verify(data):
    build = data["build"]
    require(build["revision"] == "cb522927b189f9aedb112a322861f07f0b10b308" and build["profile"] == "release", "build")
    rows = [data["board"], *data["workspace"].values(), *data["preview"].values()]
    require(len(rows) == len({row["reportSha256"] for row in rows}) == 5 and all(row["exit"] == 0 for row in rows),
            "five distinct successful reports")
    require(all(valid_hash(row["reportSha256"]) for row in rows), "report hashes")
    for group, count in (("sourceSha256", 10), ("applicationsSha256", 4), ("toolsSha256", 5)):
        require(len(build[group]) == count and all(map(valid_hash, build[group].values())), group)
    board(data["board"])
    workspace(data["workspace"])
    for backend in ("OPFS", "IndexedDB"):
        preview(data["preview"][backend], backend)


if __name__ == "__main__":
    verify(json.loads((HERE / "observations.json").read_bytes()))
    print("Verified the five report projections, synthetic export and three retained screenshots")
