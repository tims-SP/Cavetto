"""Exercise a private lock directory, even while real product calls are running."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from tempfile import TemporaryDirectory
import threading
import unittest
from unittest.mock import patch
from ready import LIMIT
import capacity


class SlotTest(unittest.TestCase):
    def test_fill_budget_once_and_release_after_error(self):
        with TemporaryDirectory() as d, patch.object(capacity,'ROOT',Path(d)):
            rendezvous=threading.Barrier(LIMIT,timeout=10)
            def work(i):
                with capacity.worker_slot() as n:
                    rendezvous.wait()
                    return n
            with ThreadPoolExecutor(max_workers=LIMIT) as ex:
                for _ in range(2):
                    self.assertEqual(sorted(ex.map(work,range(LIMIT))),list(range(LIMIT)))
            with self.assertRaises(RuntimeError):
                with capacity.worker_slot() as slot:
                    raise RuntimeError('worker stopped')
            with capacity.worker_slot() as again:
                self.assertEqual(again,slot)

if __name__=='__main__':unittest.main()
