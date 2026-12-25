"""Counterexamples for archived remount histories, independent of the recorder."""
import copy
import hashlib
import io
import json
import unittest
import zipfile

from tools.verify_remount import verify_long_segment, verify_long_cycles, verify_remount_pair


def segment(stage, first, frame, *events):
    total = first + len(events) - 1
    stats = dict(total_emitted=total, capacity=4096, dropped_events=max(0, total - 4096))
    return dict(stage=stage, frame=frame, stats=stats, snapshot_dropped=stats["dropped_events"],
                events=[dict(seq=i, frame_index=frame, kind=kind, element_id=node)
                        for i, (kind, node) in enumerate(events, first)])


class LongTraceTests(unittest.TestCase):
    def test_overflow_accepts_only_previously_archived_events(self):
        events = [("track_started", "box")] * 2
        valid = segment("active", 4099, 10, *events)
        self.assertEqual(verify_long_segment(valid, 4098, 4096), 4100)
        for previous in (0, 4097, 4099, 4098.0):
            with self.subTest(previous=previous), self.assertRaises(ValueError):
                verify_long_segment(valid, previous, 4096)
        for key, value in (("capacity", 4096.0), ("capacity", 4095), ("total_emitted", 4099),
                           ("total_emitted", 4100.0), ("dropped_events", True), ("dropped_events", 3)):
            bad = copy.deepcopy(valid)
            bad["stats"][key] = value
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                verify_long_segment(bad, 4098, 4096)
        for seq in (4099.0, 4100, 4098, True):
            bad = copy.deepcopy(valid)
            bad["events"][0]["seq"] = seq
            with self.subTest(seq=seq), self.assertRaises(ValueError):
                verify_long_segment(bad, 4098, 4096)
        bad = copy.deepcopy(valid)
        bad["events"].pop()
        with self.assertRaises(ValueError):
            verify_long_segment(bad, 4098, 4096)

    def history(self):
        return [
            segment("active", 1, 5, ("session_started", "hero-thumb")),
            segment("evicted", 2, 5, ("session_evicted", "hero-detail")),
            segment("settled", 3, 13),
            segment("closed", 3, 13),
        ]

    def replay(self, data, *, forged=False):
        with zipfile.ZipFile(io.BytesIO(), "w") as z:
            raw = json.dumps(data).encode()
            name = "cycle-1-trace.json"
            z.writestr("remount/screens/" + name, raw)
            meta = dict(file=name, sha256="0" * 64 if forged else hashlib.sha256(raw).hexdigest(),
                        total_emitted=2, capacity=4096, dropped_events=0)
            return verify_long_cycles(z, [{"trace": meta}])

    def test_stage_order_session_ownership_and_snapshot_must_agree(self):
        self.assertEqual(self.replay(self.history()), 2)
        with self.assertRaises(ValueError):
            self.replay(self.history(), forged=True)
        with self.assertRaises(ValueError):
            self.replay(self.history()[:-1])
        for index, key, value in ((0, "frame", 4), (1, "stage", "active"), (2, "snapshot_dropped", True),
                                  (3, "frame", 11), (3, "snapshot_dropped", 1)):
            bad = self.history()
            bad[index][key] = value
            with self.subTest(index=index, key=key), self.assertRaises(ValueError):
                self.replay(bad)
        for index, key, value in ((0, "element_id", "hero-detail"), (1, "element_id", "other"),
                                  (1, "kind", "session_started"), (1, "frame_index", 4)):
            bad = self.history()
            bad[index]["events"][0][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.replay(bad)

    def test_pair_may_not_mix_short_and_archived_runs(self):
        v1 = {"bundle_sha256": "a" * 64, "cycles": 3}
        v2 = dict(v1, trace_events=622)
        with self.assertRaises(ValueError):
            verify_remount_pair({"linux": {"remount": v1}, "web": {"remount": v2}})
