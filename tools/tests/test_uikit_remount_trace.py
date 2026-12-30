"""Strict delta accounting for long Motion remount runs."""
import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from tools.e2e.uikit_remount import check_transition
from tools.e2e.uikit_remount_trace import MotionArchive, STAGES, checked_delta


def make_events(first, last):
    return [{'seq': seq, 'kind': 'scroll', 'dy': seq} for seq in range(first, last + 1)]


def make_response(total, capacity, dropped_events=0):
    return {
        'events': make_events(dropped_events + 1, total),
        'stats': {
            'capacity': capacity,
            'total_emitted': total,
            'dropped_events': dropped_events,
        },
    }


class CheckedDeltaTest(unittest.TestCase):
    def assert_rejected(self, response, previous, dropped):
        with self.assertRaises(AssertionError):
            checked_delta(response, previous, dropped)

    def test_natural_scroll(self):
        self.assertEqual(
            checked_delta(make_response(4, 8), 0, 0),
            make_events(1, 4),
        )
        second = make_response(7, 8)
        self.assertEqual(checked_delta(second, 4, 0), make_events(5, 7))
        self.assertEqual(checked_delta(second, 7, 0), [])

    def test_dropped_events_with_previously_collected_prefix(self):
        response = make_response(4145, 4096, 49)
        delta = checked_delta(response, 4061, 49)
        self.assertEqual(len(delta), 84)
        self.assertEqual([e['seq'] for e in delta], list(range(4062, 4146)))
        self.assert_rejected(response, 0, 49)

    def test_dropped_event_count_must_match_snapshot(self):
        response = make_response(4145, 4096, 49)
        response['stats']['dropped_events'] = 48
        self.assert_rejected(response, 4061, 49)

        response = make_response(4145, 4096, 49)
        self.assert_rejected(response, 4061, 48)

    def test_counters_do_not_authorize_partial_or_reset_history(self):
        self.assertEqual(checked_delta(make_response(0, 8), 0, 0), [])
        self.assert_rejected(make_response(9, 8, 2), 4, 2)
        self.assert_rejected(make_response(9, 8, 0), 4, 0)
        self.assert_rejected(make_response(6, 8, 1), 3, 1)
        tail = make_response(10, 8, 2)
        tail["events"] = make_events(7, 10)
        self.assertEqual(checked_delta(tail, 8, 2), make_events(9, 10))
        self.assert_rejected(tail, 5, 2)
        tail["events"].clear()
        self.assert_rejected(tail, 10, 2)

    def test_capacity_overflow_rejected(self):
        self.assert_rejected(make_response(4, 3), 0, 0)

    def test_truncated_retreating_or_head_missing_snapshot_rejected(self):
        response = make_response(6, 8)
        response['events'] = response['events'][:-1]
        self.assert_rejected(response, 3, 0)

        self.assert_rejected(make_response(5, 8), 6, 0)

        response = make_response(5, 8)
        response['events'] = make_events(2, 5)
        self.assert_rejected(response, 0, 0)

    def test_gap_duplicate_disorder_and_future_seq_rejected(self):
        cases = [
            ([1, 2, 4, 5], 5),
            ([1, 1, 2, 3], 3),
            ([1, 3, 2], 3),
            ([1, 2, 3, 4], 3),
        ]
        for raw_seqs, total in cases:
            with self.subTest(raw_seqs=raw_seqs):
                response = {
                    'events': [{'seq': seq} for seq in raw_seqs],
                    'stats': {
                        'capacity': 8,
                        'total_emitted': total,
                        'dropped_events': 0,
                    },
                }
                self.assert_rejected(response, 0, 0)

    def test_type_confusion_rejected(self):
        self.assert_rejected(None, 0, 0)
        self.assert_rejected([], 0, 0)
        self.assert_rejected({'events': [], 'stats': []}, 0, 0)

        for seq_value in (True, '2', 2.0, None):
            response = make_response(3, 8)
            response['events'][0]['seq'] = seq_value
            self.assert_rejected(response, 0, 0)

        response = make_response(3, 8)
        response['events'][1] = 2
        self.assert_rejected(response, 0, 0)

        for field, value in (
            ('capacity', '8'),
            ('capacity', 8.0),
            ('total_emitted', '3'),
            ('total_emitted', 3.0),
            ('dropped_events', '0'),
            ('dropped_events', 0.0),
        ):
            response = make_response(3, 8)
            response['stats'][field] = value
            self.assert_rejected(response, 0, 0)

        response = make_response(1, 1)
        response['stats']['capacity'] = True
        self.assert_rejected(response, 0, 0)

        response = make_response(1, 8)
        response['stats']['total_emitted'] = True
        self.assert_rejected(response, 0, 0)

        response = make_response(3, 8)
        response['stats']['dropped_events'] = False
        self.assert_rejected(response, 0, 0)

        self.assert_rejected(make_response(3, 8), True, 0)
        self.assert_rejected(make_response(3, 8), '0', 0)
        self.assert_rejected(make_response(3, 8), 0.0, 0)
        self.assert_rejected(make_response(3, 8), 0, True)
        self.assert_rejected(make_response(3, 8), 0, '0')


class TraceRecordTest(unittest.TestCase):
    endpoints = ("hero-detail", "hero-thumb")

    def setUp(self):
        self.trace = make_response(1, 8)
        self.trace["events"] = [dict(seq=1, kind="session_started", element_id="hero-detail", frame_index=4)]
        self.view = dict(frame_index=4, trace_dropped_events=0)
        self.archive = MotionArchive(lambda *args: self.trace)

    def evict(self, node="hero-detail"):
        self.trace["events"].append(dict(seq=2, kind="session_evicted", element_id=node, frame_index=4))
        self.trace["stats"] = dict(capacity=8, dropped_events=0, total_emitted=2)

    def test_reverse_source_can_retire_first_and_empty_segments_are_saved(self):
        self.archive.record("active", self.view, self.endpoints)
        self.evict()
        for stage in STAGES[1:]:
            self.archive.record(stage, self.view, self.endpoints)
        with TemporaryDirectory() as d:
            meta = self.archive.save(Path(d), 7)
            raw = (Path(d) / "cycle-7-trace.json").read_bytes()
            self.assertEqual(meta["sha256"], hashlib.sha256(raw).hexdigest())
            self.assertEqual(meta["total_emitted"], 2)
            self.assertEqual([len(s["events"]) for s in json.loads(raw)], [1, 1, 0, 0])
            with self.assertRaises(AssertionError):
                self.archive.save(Path(d), 8)

    def test_rolling_window_keeps_exact_checkpoint_across_saved_cycles(self):
        history = []
        with TemporaryDirectory() as d:
            for cycle in range(1, 5):
                for stage in STAGES:
                    if stage in ("active", "evicted"):
                        history.append(dict(seq=len(history) + 1, frame_index=cycle,
                                            element_id=self.endpoints[0],
                                            kind="session_started" if stage == "active" else "session_evicted"))
                    lost = max(0, len(history) - 3)
                    self.trace = make_response(len(history), 3, lost)
                    self.trace["events"] = history[-3:]
                    view = dict(frame_index=cycle, trace_dropped_events=lost)
                    if cycle > 1 and stage == "active":
                        checkpoint = self.trace["events"][-2]
                        self.trace["events"][-2] = dict(checkpoint, element_id=self.endpoints[1])
                        with self.assertRaisesRegex(AssertionError, "checkpoint"):
                            self.archive.record(stage, view, self.endpoints)
                        self.trace["events"][-2] = checkpoint
                    self.archive.record(stage, view, self.endpoints)
                meta = self.archive.save(Path(d), cycle)
                self.assertEqual(meta["total_emitted"], 2 * cycle)
                self.assertEqual(meta["dropped_events"], max(0, 2 * cycle - 3))
                segments = json.loads((Path(d) / f"cycle-{cycle}-trace.json").read_bytes())
                self.assertEqual([s["stage"] for s in segments], list(STAGES))
                self.assertEqual([s["events"] for s in segments], [[history[-2]], [history[-1]], [], []])

    def test_changed_overlap_wrong_owner_reset_and_missing_checkpoint(self):
        self.archive.record("active", self.view, self.endpoints)
        self.evict("stranger")
        with self.assertRaises(AssertionError):
            self.archive.record("evicted", self.view, self.endpoints)
        self.trace["events"][1]["element_id"] = "hero-thumb"
        with self.assertRaises(AssertionError):
            self.archive.record("evicted", dict(self.view, frame_index=3), self.endpoints)
        self.trace["events"][0] = dict(self.trace["events"][0], kind="diagnostic_emitted")
        with self.assertRaises(AssertionError):
            self.archive.record("evicted", self.view, self.endpoints)
        self.trace["events"].pop(0)
        with self.assertRaises(AssertionError):
            self.archive.record("evicted", self.view, self.endpoints)

    def test_wrong_direction_capacity_change_and_extra_session(self):
        with self.assertRaises(AssertionError):
            self.archive.record("active", self.view, self.endpoints[::-1])
        self.archive.record("active", self.view, self.endpoints)
        self.evict()
        self.trace["stats"]["capacity"] = 10
        with self.assertRaises(AssertionError):
            self.archive.record("evicted", self.view, self.endpoints)
        self.trace["stats"] = dict(capacity=8, dropped_events=0, total_emitted=3)
        self.trace["events"].append(dict(self.trace["events"][0], seq=3))
        with self.assertRaises(AssertionError):
            self.archive.record("evicted", self.view, self.endpoints)

    def test_v1_still_requires_zero_overwrites(self):
        view = dict(self.view, clock_mode="deterministic_test", sessions=[{}])
        for value in (1, False):
            with self.assertRaisesRegex(AssertionError, "overwritten"):
                check_transition(dict(snapshot=dict(view, trace_dropped_events=value),
                                      presentation=dict(proxies=[])), self.endpoints, True)


if __name__ == "__main__":
    unittest.main()
