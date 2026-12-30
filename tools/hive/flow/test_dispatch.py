import tempfile, unittest, threading, time, sqlite3, subprocess as sp
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch
from graph import Flow, Spec, Result, Action, Halt
from capacity import ProviderWindow, ProviderPaused, LIMIT
from rescue import promote

class DispatchTest(unittest.TestCase):
    def setUp(self):
        space=tempfile.TemporaryDirectory()
        self.addCleanup(space.cleanup)
        self.db=Path(space.name)/'db'
        self.window=ProviderWindow(self.db.parent)
        self.count=[]
        self.actions={'work':Action(self.record),'remote':Action(self.record,True)}
    def record(self,ctx):
        self.count.append(ctx.name)
        return Result({'name':ctx.name})
    def pool(self,name='one',**opts):
        return Flow(self.db,name,'b'*40,'c'*40,self.actions,window=self.window,**opts)
    def test_claim_capacity_is_not_held_by_executor_waiting_on_local_slots(self):
        p=self.pool()
        p.add([Spec('a'+str(i),'work') for i in range(27)])
        batch=p.claim_many(35)
        self.assertEqual(len(batch),LIMIT)
        self.assertFalse(p.claim_many(1))
        for claim in batch:p._execute(claim)
        self.assertEqual(set(p.run().values()),{'done'})
    def test_batched_claim_obeys_exclusion_and_propagation(self):
        self.actions['write']=Action(self.record,resources=lambda s:('src',))
        p=self.pool()
        p.add([Spec('w0','write'),Spec('w1','write'),Spec('next','remote',after=('w1',),risk=5),Spec('local','work',risk=4)])
        self.assertEqual([task[0].key for task in p.claim_many(5)],['one:w1','one:local'])
    def test_expired_during_expansion_rolls_back(self):
        self.actions['parent']=Action(self.record,children=('work',))
        p=self.pool(lease=1)
        p.add([Spec('plan','parent')])
        c=p.claim()
        add=p._insert
        def expanded(db,sub,parent):
            add(db,sub,parent)
            db.execute('UPDATE job SET until_time=0 WHERE id=?',(parent,))
        with patch.object(p,'_insert',side_effect=expanded):
            self.assertFalse(p.finish(c,Result({},[Spec('accidental','work')])))
        self.assertNotIn('plan/accidental',p.states())
    def test_timeout_revokes_late_token_without_retrying_local_side_effects(self):
        self.actions['long']=Action(self.record,timeout=2)
        p=self.pool(lease=5)
        p.add([Spec('work','long',attempts=1)])
        with patch('graph.time.time',return_value=1000):
            task=p.claim()
            self.assertTrue(p.renew(task[-1]))
        with patch('graph.time.time',return_value=1003):
            self.assertFalse(p.renew(task[-1]))
            self.assertFalse(p.finish(task,Result({})))
            self.assertIsNone(p.claim())
            self.assertEqual(p.states()['work'],'blocked')
    def test_deferred_time_cannot_reopen_a_stale_run_in_another_pool(self):
        p=self.pool(lease=4)
        p.add([Spec('old','work')])
        with patch('graph.time.time',return_value=1000):old=p.claim()
        p.supersede()
        b=self.pool('two')
        b.add([Spec('next','work')])
        b.run()
        self.assertEqual(p.states()['old'],'stale')
        self.assertFalse(p.finish(old,Result({})))
    def test_terminal_join_exposes_failed_parent_and_protected_original_data(self):
        def fail(ctx):raise Halt('invalid basis')
        self.actions['split']=Action(lambda c:Result({'anchor':'original'},[Spec('stop','deny')]),children=('deny',))
        self.actions['deny']=Action(fail)
        p=self.pool()
        p.add([Spec('p','split'),Spec('end','work',after=('p',))])
        p.run()
        with p.transaction() as c:
            self.assertIn('original',c.execute("select result from job where id='one:p'").fetchone()[0])
            self.assertNotIn('invalid basis',c.execute("select note from event where id='one:end' order by rowid desc limit 1").fetchone()[0])
    def test_reopened_run_has_fenced_deadline_and_handler(self):
        self.actions['work']=Action(self.record,timeout=22)
        self.pool()
        self.actions['work']=Action(self.record,timeout=23)
        with self.assertRaises(ValueError):self.pool()
    def test_worker_runs_when_rate_limited_while_on_device_is_available(self):
        p=self.pool()
        p.add([Spec('net','remote',risk=5),Spec('local','work')])
        self.window.limited(self.window.enter(time.time()),time.time())
        tasks=p.claim_many(8)
        self.assertEqual([c[0].role for c in tasks],['work'])

if __name__=='__main__':unittest.main()
