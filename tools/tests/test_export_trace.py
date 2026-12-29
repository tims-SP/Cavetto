"""Independent recording v2 fixtures plus captured Dev CLI images and receipts."""
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib

from tools import export_trace

ROOT = Path(__file__).resolve().parents[2]
ANCHORS = ROOT / "docs/evidence/rune-linux-2026-12-19/anchors"
DATE = "2026-12-19T12:20:00.123456789+00:00"


def png(platform):
    return ANCHORS / platform / "uikit-cli-screenshots/00-separator.png"


def journal(platform="linux"):
    # These receipts are from two archived captures. The journal is synthetic.
    session = json.loads(png(platform).with_suffix(".json").read_bytes())["sessionId"]
    rec = {"session_id": session, "app_id": "showcase", "generation_id": "gen-1",
           "recording_id": "rec-test", "format_version": 2, "artifact_digest": "rev-gen-1",
           "entry_count": 3, "last_rec_seq": 3, "completeness": "partial", "created_utc": DATE,
           "finalized_utc": DATE, "manifest": {"note": "SECRET"}, "bundle_artifact_id": "SECRET.js"}
    entries = [{"rec_seq": n, "family": "host_input", "origin_actor": "agent", "timestamp_utc": DATE,
                "replay_policy": "deterministic", "payload": {"action": "click", "value": "SECRET"},
                "intervention_ref": {"name": "SECRET"}, "expected_scene_rev": 5 + n}
               for n in range(1, 4)]
    entries[1].update(origin_actor="SECRET", family="network_gateway", replay_policy="non_replayable",
                      payload={"url": "https://example.invalid/?key=SECRET"})
    digest = hashlib.sha256(json.dumps(entries).encode()).hexdigest()
    segment = {"recording_id": "rec-test", "payload_sha256": digest, "start_seq": 1, "end_seq": 3,
               "artifact_id": f"objects/{digest[:2]}/{digest}", "event_count": 3}
    return {"ok": True, "schemaVersion": "0.2", "status": "completed", "sessionId": "later-session",
            "data": {"recording": rec, "segments": [segment], "entries": entries}}


class ExportTraceTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "inspect.json"
        self.dest = self.path.with_suffix(".cavtrace")
        self.write(journal())

    def write(self, doc):
        self.path.write_text(json.dumps(doc), encoding="utf-8")

    def run_cli(self, *args):
        return subprocess.run([sys.executable, ROOT / "tools/export_trace.py", self.path, *args],
                              capture_output=True, text=True, timeout=10)

    def test_executable_events_remain_private_while_action_summary_exports(self):
        doc = journal()
        doc["data"]["entries"][0]["payload"] = {
            "action": "click", "targetId": "private-target",
            "events": [{"event_type": "click", "value": "PRIVATE_EVENT_CONTENT"}],
        }
        self.write(doc)
        prefix, _, index = export_trace.export_trace(self.path, [], 1, 1)
        self.assertEqual(index["entries"][0]["action"], "click")
        self.assertNotIn(b"PRIVATE_EVENT_CONTENT", prefix)
        self.assertNotIn(b"private-target", prefix)
        self.assertNotIn(b"recorded_sdk_manifest", prefix)

    def test_real_capture_pairs_range_deduplication_and_redaction(self):
        for platform, source in [("linux", "window_frame"), ("web", "canvas_readback")]:
            with self.subTest(platform=platform):
                self.write(journal(platform))
                path = png(platform)
                dest = self.dest.with_name(platform + ".cavtrace")
                result = self.run_cli("--out", dest, "--frame", f"1={path}", "--frame", f"3={path}")
                self.assertEqual(result.returncode, 0, result.stderr)
                raw = dest.read_bytes()
                self.assertEqual(raw[:10], b"CAVTRACE1\n")
                size = struct.unpack_from("<I", raw, 10)[0]
                data = raw[46:46 + size]
                self.assertEqual(hashlib.sha256(data).digest(), raw[14:46])
                self.assertNotIn(b"SECRET", data)
                self.assertNotIn(b"sess-", data)
                self.assertEqual(raw[46 + size:], path.read_bytes())
                index = json.loads(data)
                self.assertEqual(index["recording"]["completeness"], "partial")
                self.assertEqual(len(index["assets"]), 1)
                a, b, c = index["entries"]
                self.assertEqual(a["action"], "click")
                self.assertEqual(a["frame"]["capture_source"], source)
                self.assertEqual(a["frame"], c["frame"])
                self.assertIsNone(b["frame"])
                self.assertEqual(b["origin_actor"], "redacted")
                self.assertIsNone(b["action"])
                self.assertEqual(json.loads(result.stdout)["missing_frames"], 1)
                prefix, assets, idx = export_trace.export_trace(self.path, [], 2, 3)
                self.assertEqual(list(assets), [])
                self.assertEqual([e["rec_seq"] for e in idx["entries"]], [2, 3])
                self.assertEqual(len(prefix), 46 + struct.unpack_from("<I", prefix, 10)[0])

    def linked_receipts(self, platform="linux", seq=3):
        doc = journal(platform)
        path = self.path.with_name("linked.png")
        path.write_bytes(png(platform).read_bytes())
        sidecar = json.loads(png(platform).with_suffix(".json").read_bytes())
        data = sidecar["data"]
        step = {"rec_seq": seq, "recording_id": "rec-test", "scene_revision": 5 + seq,
                "operation_id": sidecar["operationId"], "sha256": data["artifact"]["sha256"],
                "capture_source": data["captureSource"]}
        data["recordingStep"] = dict(step)
        doc["data"]["recording"]["manifest"]["capture_links_v1"] = [step]
        self.write(doc)
        path.with_suffix(".json").write_text(json.dumps(sidecar), encoding="utf-8")
        return doc, path, sidecar

    def test_capture_uses_registered_step_and_matches_after_range_selection(self):
        for platform in ("web", "linux"):
            with self.subTest(platform=platform):
                doc, path, sidecar = self.linked_receipts(platform)
                prefix, _, idx = export_trace.export_trace(self.path, [], start=2, captures=[path])
                self.assertEqual(idx["version"], 2)
                self.assertNotIn(sidecar["operationId"].encode(), prefix)
                self.assertIsNone(idx["entries"][0]["frame"])
                entry = idx["entries"][1]
                self.assertEqual(entry["rec_seq"], 3)
                self.assertEqual(entry["frame"]["scene_revision"], 8)
                self.assertEqual(entry["frame"]["capture_source"], sidecar["data"]["captureSource"])
                with self.assertRaisesRegex(export_trace.TraceError, "outside"):
                    export_trace.export_trace(self.path, [], end=2, captures=[path])
                with self.assertRaisesRegex(export_trace.TraceError, "duplicate"):
                    export_trace.export_trace(self.path, [], captures=[path, path])
                with self.assertRaisesRegex(export_trace.TraceError, "legacy"):
                    export_trace.export_trace(self.path, [f"1={path}"])
                doc["data"]["entries"][2]["expected_scene_rev"] = None
                self.write(doc)
                with self.assertRaisesRegex(export_trace.TraceError, "revision"):
                    export_trace.export_trace(self.path, [], captures=[path])

    def test_capture_refuses_reassignment_missing_registration_and_manual_downgrade(self):
        for key, value in [("recording_id", "other"), ("rec_seq", 1), ("scene_revision", 7),
                           ("operation_id", "other"), ("sha256", "0" * 64), ("capture_source", "host_frame")]:
            with self.subTest(key=key):
                _, path, receipt = self.linked_receipts()
                receipt["data"]["recordingStep"][key] = value
                path.with_suffix(".json").write_text(json.dumps(receipt), encoding="utf-8")
                with self.assertRaises(export_trace.TraceError):
                    export_trace.export_trace(self.path, [], captures=[path])
        doc, path, receipt = self.linked_receipts()
        del receipt["data"]["recordingStep"]
        path.with_suffix(".json").write_text(json.dumps(receipt), encoding="utf-8")
        for opts in (["--frame", f"3={path}"], ["--capture", path]):
            self.assertNotEqual(self.run_cli(*opts, "--out", self.dest).returncode, 0)
            self.assertFalse(self.dest.exists())
        doc, path, _ = self.linked_receipts()
        doc["data"]["recording"]["manifest"]["capture_links_v1"] *= 2
        self.write(doc)
        with self.assertRaisesRegex(export_trace.TraceError, "uniquely"):
            export_trace.export_trace(self.path, [], captures=[path])
        doc["data"]["recording"]["manifest"]["capture_links_v1"] = []
        self.write(doc)
        with self.assertRaisesRegex(export_trace.TraceError, "not registered"):
            export_trace.export_trace(self.path, [], captures=[path])

    def test_dry_run_and_conflicting_output(self):
        preview = self.run_cli("--dry-run", "--frame", f"1={png('linux')}")
        self.assertFalse(json.loads(preview.stdout)["written"])
        self.assertEqual(list(self.path.parent.iterdir()), [self.path])
        self.dest.write_bytes(b"keep")
        result = self.run_cli("--out", self.dest)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.dest.read_bytes(), b"keep")

    def test_rejects_bad_operation_version_segments_and_gaps(self):
        for change in (lambda doc: doc.update(ok=False), lambda doc: doc.update(schemaVersion="0.1"),
                       lambda doc: doc["data"]["recording"].update(format_version=1),
                       lambda doc: doc["data"]["recording"].update(finalized_utc=None),
                       lambda doc: doc["data"]["recording"].update(entry_count=4097),
                       lambda doc: doc["data"]["entries"][1].update(rec_seq=1),
                       lambda doc: doc["data"]["segments"][0].update(artifact_id="../../secret"),
                       lambda doc: doc["data"].update(segments=[])):
            doc = journal()
            change(doc)
            self.write(doc)
            with self.assertRaises(export_trace.TraceError):
                export_trace.export_trace(self.path, [])

    def test_rejects_unsafe_missing_and_mismatched_frames_before_publication(self):
        bad = self.path.with_name("bad.png")
        source = png("linux")
        sidecar = json.loads(source.with_suffix(".json").read_bytes())
        bad.write_bytes(source.read_bytes())
        for changes in ({"generation_id": "gen-2"}, {"mime_type": "text/html"},
                        {"operation_id": "other"}, {"sha256": "0" * 64}):
            doc = json.loads(json.dumps(sidecar))
            doc["data"]["artifact"].update(changes)
            bad.with_suffix(".json").write_text(json.dumps(doc), encoding="utf-8")
            with self.assertRaises(export_trace.TraceError):
                export_trace.export_trace(self.path, [f"1={bad}"])
        for frame in ("2=missing.png", f"1={png('web')}", f"4={source}"):
            result = self.run_cli("--out", self.dest, "--frame", frame)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(self.dest.exists())
        with self.assertRaisesRegex(export_trace.TraceError, "duplicate"):
            export_trace.export_trace(self.path, [f"1={source}"] * 2)

    def test_checks_pixels_and_rejects_private_metadata_even_with_valid_crc(self):
        raw = png("linux").read_bytes()
        text = b"tEXtComment\0SECRET"
        chunk = struct.pack(">I", len(text) - 4) + text + struct.pack(">I", zlib.crc32(text))
        for invalid in (raw[:33] + chunk + raw[33:], raw + b"extra", raw[:33] + raw[-12:]):
            with self.assertRaises(export_trace.TraceError):
                export_trace.check_png(invalid, 1280, 700)
