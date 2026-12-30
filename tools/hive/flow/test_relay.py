"""A stopped handoff cannot create a second product writer."""
from types import SimpleNamespace as Item
from unittest import TestCase
from unittest.mock import patch,call
from pathlib import Path
from tempfile import TemporaryDirectory
import sqlite3
import relay
from graph import Halt

class RelayTests(TestCase):
    def setUp(self):
        def mock(key,**kwargs):
            p=patch(key,**kwargs)
            self.addCleanup(p.stop)
            return p.start()
        mock('recipes.registered',return_value={
            k:Item(source=Item(AUTO_PREPARE=True,PREVIOUS=parent))
            for k,parent in [('one','base'),('two','one'),('three','two')]})
        self.parent=mock('routing.Routing.run',side_effect=lambda *a,**k:(('side',),{}))
        self.plan=mock('recipes.plan',side_effect=lambda step,dep:Item(name=step,revision=step*8))
        self.check=mock('delivery_setup.product')
        self.put=mock('relay.declare')
        self.ready=mock('relay.ready',return_value=True)
        self.r=relay.Relay('suite',('one','two'))
    def tick(self,*names,blocked=None,local=False):
        return self.r.run(Item(db='db'),names,blocked or {},discover=False,local_only=local)
    def test_skips_unrelated_local_incomplete_and_held(self):
        self.tick('unrelated')
        self.tick('suite',local=True)
        self.tick('suite',blocked={'suite':{'base':'incomplete'}})
        self.ready.return_value=False
        self.assertEqual(self.tick('suite'),(('side',),{}))
        self.ready.assert_called_once_with('db','suite')
        self.plan.assert_not_called()
        self.put.assert_not_called()
    def test_once_per_contiguous_delivery(self):
        self.assertEqual(self.tick('suite'),(('side','one'),{}))
        self.tick('suite')
        self.assertEqual(self.tick('suite','one-verify'),(('side','two'),{}))
        self.tick('two-verify')
        self.assertEqual(self.r.admitted,[('one','suite','one'*8),('two','one-verify','two'*8)])
        self.assertEqual(self.plan.call_args_list,[call('one',('suite',)),call('two',('one-verify',))])
        self.assertEqual(self.check.call_args_list,[call('one'*8),call('two'*8)])
        self.assertEqual(self.put.call_count,2)
    def test_stale_head_stops_writes_without_stopping_other_branches(self):
        self.check.side_effect=Halt('changed')
        self.assertEqual(self.tick('suite'),(('side',),{'one-prerequisite':'Halt'}))
        self.assertEqual(self.tick('suite'),(('side',),{}))
        self.check.assert_called_once()
        self.put.assert_not_called()
        self.assertTrue(self.r.stopped)
    def test_unverified_predecessor(self):
        self.plan.side_effect=Halt('requires repair')
        self.tick('suite')
        self.assertTrue(self.r.stopped)
        self.assertFalse(self.r.admitted)
        self.check.assert_not_called()
        self.put.assert_not_called()
    def test_reject_skips_and_loops(self):
        for steps in [(),('one','three'),('three','one'),('one','one'),('absent',),('suite',)]:
            with self.subTest(steps=steps),self.assertRaises(Halt):relay.Relay('suite',steps)

class ReadyTests(TestCase):
    def test_only_completed_run_with_one_aggregate(self):
        with TemporaryDirectory() as folder:
            db=Path(folder)/'db'
            c=sqlite3.connect(db,isolation_level=None)
            self.addCleanup(c.close)
            c.executescript("""
               CREATE TABLE flow_run(name,state);
               CREATE TABLE flow_node(run,id);
               CREATE TABLE job(id,role,state);
               INSERT INTO flow_run VALUES ('suite','open');
               INSERT INTO flow_node VALUES ('suite',1),('suite',2);
               INSERT INTO job VALUES (1,'case','done'),(2,'aggregate','ready');
            """)
            self.assertFalse(relay.ready(db,'suite'))
            c.execute("UPDATE job SET state='done'")
            self.assertTrue(relay.ready(db,'suite'))
            c.execute("UPDATE job SET role='aggregate'")
            self.assertFalse(relay.ready(db,'suite'))
            c.execute("UPDATE job SET role='case' WHERE id=2")
            c.execute("UPDATE flow_run SET state='closed'")
            self.assertFalse(relay.ready(db,'suite'))
            self.assertFalse(relay.ready(db,'unknown'))
            c.close()
