import sqlite3,unittest,tempfile
from pathlib import Path
from unittest.mock import patch
from ledger import snapshot
from ready import open_queue,Pool

def fault(code):
    exc=sqlite3.OperationalError('open failed')
    exc.sqlite_errorcode=code
    return exc

class QueueOpenTests(unittest.TestCase):
    def test_reader_and_writer_can_recover_before_begin(self):
        with tempfile.TemporaryDirectory() as tmp:
            file=Path(tmp)/'queue'
            pool=Pool(file,[])
            original=sqlite3.connect
            def transient(*a,**kw):
                if connect.call_count in (1,3):raise fault(sqlite3.SQLITE_CANTOPEN | (1<<8))
                return original(*a,**kw)
            with patch('ready.sqlite3.connect',side_effect=transient) as connect,patch('ready.time.sleep') as sleep:
                with pool.transaction() as c:c.execute("INSERT INTO event VALUES (1,'id',1,'done','ok')")
                with snapshot(file) as c:
                    self.assertEqual(c.execute('SELECT COUNT(*) FROM event').fetchone()[0],1)
                    with self.assertRaises(sqlite3.OperationalError):c.execute('DELETE FROM event')
                self.assertEqual(connect.call_count,4)
                self.assertEqual(sleep.call_count,2)
    def test_never_replays_a_callback(self):
        with tempfile.TemporaryDirectory() as tmp:
            pool=Pool(Path(tmp)/'queue',[])
            with patch('ready.sqlite3.connect',wraps=sqlite3.connect) as opened:
                with self.assertRaises(sqlite3.OperationalError),pool.transaction() as c:
                    c.execute("INSERT INTO event VALUES (1,'id',1,'done','ok')")
                    raise fault(sqlite3.SQLITE_BUSY)
                opened.assert_called_once()
            with pool.transaction() as c:self.assertEqual(c.execute('SELECT COUNT(*) FROM event').fetchone()[0],0)
    def test_capped_and_selective(self):
        for code,n in [(sqlite3.SQLITE_BUSY,4),(sqlite3.SQLITE_CANTOPEN,4),(sqlite3.SQLITE_FULL,1),(None,1)]:
            with patch('ready.sqlite3.connect',side_effect=fault(code)) as connect,patch('ready.time.sleep'):
                with self.assertRaises(sqlite3.OperationalError):open_queue('no')
                self.assertEqual(connect.call_count,n)
    def test_slow_database_open_does_not_repeat(self):
        with patch('ready.time.monotonic',side_effect=(0,45)),patch('ready.sqlite3.connect',side_effect=fault(sqlite3.SQLITE_BUSY)) as connect:
            with self.assertRaises(sqlite3.OperationalError):open_queue('no')
            connect.assert_called_once()
