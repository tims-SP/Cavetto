import sqlite3,tempfile,unittest
from types import SimpleNamespace
from pathlib import Path
from unittest.mock import patch,Mock
from graph import Halt
from refill import demand,Pipeline,LIMIT

REV='c'*40
def group(tag='a',remaining=1):
    return dict(revision=REV,added=['field-'+tag,'assess-'+tag],batches=[dict(cases=19)],remaining=['later']*remaining)

class RefillTests(unittest.TestCase):
    def setUp(self):
        d=tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.reg=SimpleNamespace(db=Path(d.name)/'queue')
        self.c=c=sqlite3.connect(self.reg.db,isolation_level=None)
        self.addCleanup(c.close)
        c.executescript("""
            CREATE TABLE flow_run(name,state,revision);
            CREATE TABLE flow_node(run,id);
            CREATE TABLE job(id,role,state);
            CREATE TABLE flow_plan(name,spec);
        """)
        c.execute("INSERT INTO flow_run VALUES('field-a','open',?)",(REV,))
        for i in range(30):
            c.execute("INSERT INTO flow_node VALUES ('field-a',?)",(i,))
            c.execute("INSERT INTO job VALUES (?,'measure','ready')",(i,))
        self.parent=Mock(after=None)
        self.parent.run.side_effect=lambda *a,**k:(('parallel',),{})
        self.pipeline=Pipeline(self.parent,1,19,['M1-CI'],group())
        def fixture(name,**kw):
            p=patch(name,**kw)
            self.addCleanup(p.stop)
            return p.start()
        self.budget=fixture('refill.disk_budget',return_value={'admitted':1})
        self.head=fixture('refill.git',side_effect=lambda repo,arg,*a:REV if arg=='rev-parse' else '')
        self.frontier=fixture('refill.frontier',return_value=group('b'))
    def tick(self,*names,local=False,blocked=None):
        return self.pipeline.run(self.reg,names,blocked or {},discover=False,local_only=local)
    def finish(self,n=15):
        self.c.execute("UPDATE job SET state='done' WHERE id<?",(n,))
    def test_advance_before_tail_exactly_once(self):
        self.finish(14)
        self.tick('field-a')
        self.frontier.assert_not_called()
        self.finish()
        self.assertEqual(self.tick('field-a'),(('parallel','field-b','assess-b'),{}))
        self.tick('field-a','field-b')
        self.frontier.assert_called_once_with(revision=REV,apply=True,width=19,topics=('M1-CI',),groups=1,workers=None)
    def test_refill_preserves_requested_worker_count(self):
        self.pipeline=Pipeline(self.parent,1,19,['M1-CI'],group(),workers=LIMIT)
        self.finish()
        self.tick('field-a')
        self.assertEqual(self.frontier.call_args.kwargs['workers'],LIMIT)
    def test_full_backlog_and_low_disk_defer(self):
        self.finish()
        self.c.execute("UPDATE job SET role='assess',state='ready'")
        self.c.execute("INSERT INTO flow_node VALUES('field-a',40)")
        self.c.execute("INSERT INTO job VALUES(40,'measure','done')")
        for i in range(LIMIT*2):
            self.c.execute("INSERT INTO flow_node VALUES('field-a',?)",(50+i,))
            self.c.execute("INSERT INTO job VALUES(?,'design','running')",(50+i,))
        self.assertEqual(demand(self.c,REV,'field-a'),'enough')
        self.c.execute("UPDATE job SET state='done'")
        self.budget.return_value={'admitted':0}
        self.tick('field-a')
        self.frontier.assert_not_called()
        self.budget.return_value={'admitted':1}
        self.tick('field-a')
        self.assertEqual(self.frontier.call_count,1)
    def test_primary_does_not_inherit_from_unrelated_sources(self):
        self.finish()
        self.tick('unrelated')
        self.tick('field-a',local=True)
        self.tick('field-a',blocked={'field-a':{'other':'pending'}})
        self.c.execute("UPDATE flow_run SET state='paused'")
        self.tick('field-a')
        self.frontier.assert_not_called()
    def test_followup_checks_actual_revision(self):
        self.finish()
        self.parent.after=SimpleNamespace(reports=[group()])
        self.pipeline=Pipeline(self.parent,2,25,[])
        self.head.side_effect=None
        self.head.return_value='f'*40
        self.tick('field-a')
        self.frontier.assert_not_called()
        self.assertEqual(self.pipeline.status,'moved')
    def test_race_cannot_repeat_or_block_existing_children(self):
        self.finish()
        self.frontier.side_effect=Halt('another coordinator')
        self.assertEqual(self.tick('field-a'),(('parallel',),{'*refill':'Halt'}))
        self.tick('field-a')
        self.frontier.assert_called_once()
    def test_coverage_and_bounds(self):
        self.assertEqual(Pipeline(self.parent,1,25,[],group('a',0)).status,'covered')
        for n in (True,0,4):
            with self.assertRaises(ValueError):Pipeline(self.parent,n,25,[])
        with self.assertRaises(Halt):Pipeline(self.parent,1,25,[],dict(group(),added=['field-a','assess-z']))
