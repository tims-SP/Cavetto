import unittest
from validate_trace import validate


class ArchiveTest(unittest.TestCase):
    def test_bad_receipts(self):
        def sample(i):
            return dict(
                round=i, owner=i, rssKiB=12, trace=dict(total_emitted=i, capacity=4096, dropped_events=0)
            )

        def event(i):
            return dict(seq=i, kind="session_evicted")

        rows = [sample(1), sample(2)]
        events = [event(1), event(2)]
        self.assertEqual(validate(rows, iter(events), 2)["events"], 2)
        for invalid in (
            [event(1)],
            [event(1), event(3)],
            [event(1), event(1)],
            events + [event(3)],
            [event(True), event(2)],
            [event(1), dict(event(2), kind="track_sampled")],
        ):
            with self.assertRaises(ValueError):
                validate(rows, iter(invalid), 2)
        for bad in (
            dict(sample(2), owner=1),
            dict(sample(2), round=1),
            dict(sample(2), trace=dict(sample(2)["trace"], dropped_events=1)),
        ):
            with self.assertRaises(ValueError):
                validate([sample(1), bad], iter(events), 2)
