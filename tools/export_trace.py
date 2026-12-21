"""Export a finalized Cavetto record.inspect receipt for offline viewing.

Spec: docs/specs/evidence-replay-and-testing.md (FTR-DEV-007).
Only explicitly selected Dev CLI capture outputs can supply frames. Neither
journal payloads nor artifact paths in receipts are file access instructions.
"""
import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import struct
import sys
import tempfile
import zlib


MIB = 1024 * 1024
MAGIC = b"CAVTRACE1\n"
MAX_ENTRIES = 4096
MAX_FRAMES = 128
MAX_PIXELS = 16_777_216
FAMILIES = {"host_input", "logical_clock", "randomness", "timer_fired", "async_completion",
            "network_gateway", "storage", "native_capability", "test_control", "state_checkpoint"}
POLICIES = {"deterministic", "capture_result", "virtualized", "replay_stub", "non_replayable"}
ACTORS = {"agent", "user", "host", "runtime", "application", "framework_invoke", "test", "system"}
ACTIONS = {"click", "press", "scroll", "focus", "blur", "input", "type", "key", "drag", "move",
           "pointer_down", "pointer_up", "pointer_move", "key_down", "key_up"}
SOURCES = {"frame_png": {"window_frame", "canvas_readback", "host_frame"},
           "render_png": {"offscreen_scene", "canvas_readback"}}
REDACTED = ["payload", "intervention_ref", "manifest", "bundle", "session_id"]


class TraceError(ValueError):
    """A safe diagnostic, free of paths and untrusted receipt contents."""


def require(condition, message):
    if not condition:
        raise TraceError(message)


def read_file(path, limit):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "expected a regular input without links")
    require(0 < info.st_size <= limit, "input is empty or exceeds size limit")

    def open_regular(name, flags):
        return os.open(name, flags | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))

    with open(path, "rb", opener=open_regular) as stream:
        current = os.fstat(stream.fileno())
        require(os.path.samestat(info, current) and current.st_nlink == 1, "input changed during open")
        raw = stream.read(limit + 1)
    require(len(raw) == info.st_size, "input changed during read")
    return raw


def receipt(path, limit):
    result = json.loads(read_file(path, limit).decode("utf-8-sig"))
    require(result["schemaVersion"] == "0.2", "unsupported operation version")
    require(result["ok"] is True and result["status"] == "completed", "operation did not complete")
    return result


def integer(value, low=0, high=2**53 - 1):
    return type(value) is int and low <= value <= high


def identifier(value):
    require(isinstance(value, str) and re.fullmatch(r"[a-zA-Z0-9_.:@+-]{1,256}", value),
            "invalid recording identity")
    return value


def timestamp(value):
    require(isinstance(value, str) and re.fullmatch(
        r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,9})?(?:Z|[+-]\d\d:\d\d)", value),
        "missing or invalid timestamp")
    datetime.datetime.fromisoformat(value)
    return value


def check_journal(data):
    rec = data["recording"]
    require(type(rec["format_version"]) is int and rec["format_version"] == 2,
            "unsupported recording version")
    require(rec["completeness"] in ("complete", "partial", "incomplete") and rec["finalized_utc"],
            "stop recording before export")
    count = rec["entry_count"]
    require(integer(count, 1, MAX_ENTRIES), "recording must contain 1–4096 entries")
    require(isinstance(data["entries"], list) and len(data["entries"]) == count
            and integer(rec["last_rec_seq"]) and rec["last_rec_seq"] == count,
            "recording entry count mismatch")
    require(isinstance(rec["manifest"], dict), "missing recording manifest")
    for key in ("app_id", "generation_id", "recording_id", "artifact_digest", "session_id"):
        identifier(rec[key])
    timestamp(rec["created_utc"])
    timestamp(rec["finalized_utc"])
    # Runtime already checked the raw segment hashes before returning inspect.
    # Re-serializing its decoded entries would not reproduce the original bytes.
    require(isinstance(data["segments"], list) and 1 <= len(data["segments"]) <= count,
            "missing recording segments or too many segments")
    expected = 1
    for seg in data["segments"]:
        digest = seg["payload_sha256"]
        require(seg["recording_id"] == rec["recording_id"] and re.fullmatch("[0-9a-f]{64}", digest)
                and seg["artifact_id"] == f"objects/{digest[:2]}/{digest}", "invalid segment reference")
        require(integer(seg["start_seq"]) and seg["start_seq"] == expected
                and integer(seg["end_seq"], expected, count) and integer(seg["event_count"])
                and seg["event_count"] == seg["end_seq"] - expected + 1, "invalid segment interval")
        expected = seg["end_seq"] + 1
    require(expected == count + 1, "missing recording segments")
    return rec


def project(entry, sequence):
    require(integer(entry["rec_seq"]) and entry["rec_seq"] == sequence, "recording sequence gap")
    family = entry["family"]
    require(family in FAMILIES and entry["replay_policy"] in POLICIES, "unsupported recording entry")
    actor = entry["origin_actor"]
    revision = entry["expected_scene_rev"]
    require(revision is None or integer(revision), "invalid scene revision")
    payload = entry["payload"]
    action = payload.get("action") if family == "host_input" and isinstance(payload, dict) else None
    return {"rec_seq": sequence, "family": family, "replay_policy": entry["replay_policy"],
            "origin_actor": actor if actor in ACTORS else "redacted", "expected_scene_rev": revision,
            "timestamp_utc": timestamp(entry["timestamp_utc"]),
            "action": action if isinstance(action, str) and action in ACTIONS else None, "frame": None}


def check_png(raw, width, height):
    """Allow only bounded, single-image 8-bit RGB(A) captures without text or profiles."""
    require(raw.startswith(b"\x89PNG\r\n\x1a\n"), "expected PNG")
    offset = 8
    compressed = bytearray()
    channels = None
    seen = set()
    for _ in range(4096):
        length, kind = struct.unpack_from(">I4s", raw, offset)
        end = offset + length + 8
        require(end + 4 <= len(raw) and zlib.crc32(raw[offset + 4:end]) == struct.unpack_from(">I", raw, end)[0],
                "invalid PNG chunk")
        chunk = raw[offset + 8:end]
        if offset == 8:
            require(kind == b"IHDR" and length == 13 and chunk[:8] == struct.pack(">II", width, height)
                    and chunk[8:] in (b"\x08\x02\0\0\0", b"\x08\x06\0\0\0"), "unsupported PNG geometry or format")
            channels = 3 if chunk[9] == 2 else 4
        elif kind == b"IDAT":
            compressed.extend(chunk)
        elif kind == b"IEND":
            require(length == 0 and end + 4 == len(raw), "unexpected bytes after PNG")
            break
        else:
            sizes = {b"sRGB": 1, b"gAMA": 4, b"cHRM": 32, b"pHYs": 9}
            require(not compressed and kind not in seen and sizes.get(kind) == length, "unsupported PNG metadata")
            seen.add(kind)
        offset = end + 4
    else:
        raise TraceError("PNG chunk limit exceeded")
    stride = width * channels + 1
    decoder = zlib.decompressobj()
    pixels = decoder.decompress(compressed, height * stride + 1)
    require(decoder.eof and not decoder.unused_data and len(pixels) == height * stride
            and max(pixels[::stride]) <= 4, "invalid PNG pixel data")


def recording_step(data, rec):
    """The step must occur in both the capture receipt and the finalized journal."""
    links = rec["manifest"].get("capture_links_v1")
    step = data.get("recordingStep")
    require(isinstance(links, list) and len(links) <= MAX_FRAMES and isinstance(step, dict),
            "missing runtime capture link")
    art = data["artifact"]
    seq = step.get("rec_seq")
    rev = step.get("scene_revision")
    require(integer(seq, 1, rec["entry_count"]) and integer(rev)
            and step == {"rec_seq": seq, "scene_revision": rev, "recording_id": rec["recording_id"],
                         "operation_id": art["operation_id"], "sha256": art["sha256"],
                         "capture_source": data["captureSource"]},
            "capture step identity mismatch")
    # Compare serialized forms to distinguish JSON true from integer 1.
    registered = [link for link in links if isinstance(link, dict)
                  and link.get("operation_id") == art["operation_id"]]
    require(len(registered) == 1 and json.dumps(registered[0], sort_keys=True) == json.dumps(step, sort_keys=True),
            "capture not registered uniquely in this recording")
    return seq, rev


def capture(path, rec, *, linked):
    require(path.suffix.lower() == ".png", "select a capture PNG with a matching JSON receipt")
    result = receipt(path.with_suffix(".json"), MIB)
    data = result["data"]
    art = data["artifact"]
    identifier(result["operationId"])
    require(result["sessionId"] == art["session_id"] == rec["session_id"]
            and art["generation_id"] == rec["generation_id"] and art["operation_id"] == result["operationId"],
            "capture session, generation or operation mismatch")
    source = data["captureSource"]
    require(art["mime_type"] == "image/png" and source in SOURCES.get(art["kind"], ()),
            "unsupported capture source")
    if linked:
        step = recording_step(data, rec)
    else:
        require("recordingStep" not in data and "capture_links_v1" not in rec["manifest"],
                "use --capture for current recordings, manual association is legacy only")
        step = None
    width, height = data["width"], data["height"]
    require(integer(width, 1, 16384) and integer(height, 1, 16384) and width * height <= MAX_PIXELS,
            "capture exceeds pixel limits")
    raw = read_file(path, 8 * MIB)
    digest = hashlib.sha256(raw).hexdigest()
    require(integer(art["byte_size"]) and len(raw) == art["byte_size"] and digest == art["sha256"]
            and art["artifact_id"] == f"art-{digest[:16]}"
            and art["relative_key"] == f"objects/{digest[:2]}/{digest}", "capture integrity mismatch")
    return raw, {"sha256": digest, "byte_size": len(raw), "width": width, "height": height}, source, step


def export_trace(journal, frames, start=1, end=None, *, captures=()):
    data = receipt(journal, 8 * MIB)["data"]
    rec = check_journal(data)
    last = rec["entry_count"] if end is None else end
    require(1 <= start <= last <= rec["entry_count"], "invalid recording range")
    entries = [project(entry, i) for i, entry in enumerate(data["entries"], 1)][start-1:last]
    public = {key: rec[key] for key in ("recording_id", "app_id", "generation_id", "artifact_digest",
                                        "format_version", "created_utc", "finalized_utc", "completeness", "entry_count")}
    require(not (frames and captures), "cannot mix manual and runtime-linked captures")
    index = {"format": "cavetto.trace", "version": 2 if captures else 1, "recording": public, "redacted": REDACTED,
             "entries": entries, "assets": []}
    require(len(frames) + len(captures) <= MAX_FRAMES, "too many frame references")
    assets = {}
    total = pixels = inspected = 0
    for spec in captures or frames:
        if captures:
            raw, asset, source, step = capture(Path(spec), rec, linked=True)
            seq, revision = step
        else:
            sequence, sep, name = spec.partition("=")
            require(sep and sequence.isdecimal() and name, "expected --frame STEP=CAPTURE.png")
            seq = int(sequence)
            raw, asset, source, _ = capture(Path(name), rec, linked=False)
            revision = None
        require(start <= seq <= last, "frame outside selected range")
        entry = entries[seq - start]
        require(entry["frame"] is None, "duplicate frame for step")
        if captures:
            require(revision == entry["expected_scene_rev"], "capture scene revision mismatch")
        inspected += len(raw)
        require(inspected <= 128 * MIB, "capture read budget exceeded")
        digest = asset["sha256"]
        if digest not in assets:
            total += len(raw)
            pixels += asset["width"] * asset["height"]
            require(total <= 32 * MIB and pixels <= 4 * MAX_PIXELS, "capture budget exceeded")
            check_png(raw, asset["width"], asset["height"])
            assets[digest] = raw
            index["assets"].append(asset)
        else:
            require(asset in index["assets"], "conflicting frame dimensions")
        entry["frame"] = {"sha256": digest, "capture_source": source}
        if captures:
            entry["frame"]["scene_revision"] = revision
    encoded = json.dumps(index, separators=(",", ":")).encode()
    require(len(encoded) <= 2 * MIB, "trace index exceeds 2 MiB")
    header = MAGIC + struct.pack("<I", len(encoded)) + hashlib.sha256(encoded).digest()
    require(len(header) + len(encoded) + total <= 32 * MIB, "trace exceeds 32 MiB")
    return header + encoded, assets.values(), index


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("journal", type=Path, help="JSON result of cavetto-dev record inspect ID")
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--capture", action="append", default=[], type=Path, metavar="CAPTURE.png",
                           help="include a runtime-linked capture (pixels may be sensitive)")
    selection.add_argument("--frame", action="append", default=[], metavar="STEP=CAPTURE.png",
                           help="legacy receipts only, manual association (pixels may be sensitive)")
    parser.add_argument("--start", type=int, default=1)
    parser.add_argument("--end", type=int)
    output = parser.add_mutually_exclusive_group(required=True)
    output.add_argument("--out", type=Path, help="new .cavtrace file, never overwrite")
    output.add_argument("--dry-run", action="store_true", help="review disclosure and size without writing")
    args = parser.parse_args()
    try:
        prefix, assets, index = export_trace(args.journal, args.frame, args.start, args.end, captures=args.capture)
        if args.out:
            # Publish only a complete, private file. link fails if the name already exists.
            staged = tempfile.NamedTemporaryFile(dir=args.out.parent, delete=False)
            try:
                with staged:
                    staged.write(prefix)
                    staged.writelines(assets)
                os.link(staged.name, args.out)
            finally:
                Path(staged.name).unlink(missing_ok=True)
        linked = [e["rec_seq"] for e in index["entries"] if e["frame"]]
        print(json.dumps({"written": bool(args.out), "recording": index["recording"], "version": index["version"],
                          "range": [args.start, index["entries"][-1]["rec_seq"]],
                          "bytes": len(prefix) + sum(map(len, assets)), "assets": len(index["assets"]),
                          "frames": len(linked), "steps_with_frames": linked, "missing_frames": len(index["entries"]) - len(linked),
                          "redacted": REDACTED, "pixels_redacted": False}))
    except TraceError as error:
        parser.error(str(error))
    except FileExistsError:
        parser.error("output already exists")
    except OSError:
        parser.error("missing or inaccessible input or output file")
    except (ValueError, KeyError, TypeError, RecursionError, struct.error, zlib.error):
        parser.error("invalid recording or capture data")


if __name__ == "__main__":
    main()
