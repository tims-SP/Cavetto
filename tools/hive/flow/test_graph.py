"""Real SQLite and threads, deliberately no external engine or project mutation."""
import tempfile, unittest, threading, time, sqlite3
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch

from graph import Flow, Spec, Action, Result, Halt, ProviderPaused
from capacity import ProviderWindow


class FlowTest(unittest.TestCase):
    def setUp(self):
        space=tempfile.TemporaryDirectory()
        self.addCleanup(space.cleanup)
        self.db=Path(space.name)/"queue.sqlite"
        self.calls=[]
        self.actions={"local":Action(self.record), "split":Action(self.split, children=("local","split"))}
    def record(self,ctx):
        self.calls.append(ctx.name)
        return Result({"n":ctx.attempt})
    def split(self,ctx):
        self.calls.append(ctx.name)
        return Result({"plan":True}, children=[Spec("build","local"),Spec("verify","local",after=("build",))])
    def flow(self,label="pilot",**args):
        args.setdefault('window',ProviderWindow(self.db.parent))
        return Flow(self.db,label,'a'*40,'b'*40,self.actions,**args)

    def test_recursive_split_barrier_and_restart(self):
        p=self.flow()
        p.add([Spec('work','split'),Spec('last','local',after=('work',))])
        p._execute(p.claim())
        self.assertEqual(p.states()['work'],'waiting')
        q=self.flow()
        self.assertTrue(all(v=='done' for v in q.run().values()))
        self.assertEqual(self.calls,['work','work/build','work/verify','last'])
        q.add([Spec('work','split')])
        q.run()
        self.assertEqual(len(self.calls),4)
        with self.assertRaises(ValueError):q.add([Spec('work','local')])
        with self.assertRaises(ValueError):Flow(self.db,"pilot",'e'*40,'b'*40,self.actions)
    def test_task_limit_can_only_shorten_an_action_and_survives_reconnect(self):
        self.actions['local'] = Action(self.record, timeout=1435)
        p = self.flow()
        for bad in (True, 0, -1, 1436, float('nan'), '360'):
            with self.subTest(limit=bad), self.assertRaises(ValueError):
                p.add([Spec('short','local',timeout=bad)])
        p.add([Spec('short','local',timeout=360),Spec('long','local')])
        q = self.flow()
        with self.assertRaises(ValueError):
            q.add([Spec('short','local',timeout=361)])
        with patch('graph.time.time',return_value=1000):
            claimed = q.claim_many(2)
            self.assertEqual(len(claimed),2)
            with q.transaction() as c:
                ends = dict(c.execute('SELECT id,deadline FROM flow_deadline'))
                self.assertEqual(ends,{'pilot:short':1360,'pilot:long':2435})
                raw = c.execute("SELECT definition FROM flow_node WHERE id='pilot:long'").fetchone()[0]
                self.assertNotIn('timeout',raw)
            for claim in claimed:
                q._execute(claim)
        self.assertEqual(set(q.states().values()), {'done'})

    def test_children_do_not_bypass_contract_or_budget(self):
        for label,children in [
            ('escape',[Spec('../y','local')]),('role',[Spec('b','unlisted')]),
            ('wrong',[Spec('b','public')]),('budget',[Spec('a','local'),Spec('b','local')]),
            ('cycle',[Spec('a','local',after=('a',))]),
        ]:
            self.actions["public"]=Action(self.record)
            self.actions["split"]=Action(lambda c:Result({},children=children),children=("local",))
            p=self.flow(label,max_nodes=2)
            p.add([Spec('main','split')])
            self.assertEqual(p.run(),{"main":"blocked"},label)
        self.assertFalse(self.calls)
    def test_recursive_bound_blocks_join_without_losing_independent_work(self):
        self.actions["split"]=Action(lambda c:Result({},children=[Spec('nested','split')]),children=("split",))
        p=self.flow(max_depth=1)
        p.add([Spec('r','split'),Spec('join','local',after=('r',)),Spec('other','local')])
        self.assertEqual(p.run(),dict({'r/nested':'blocked'},r='blocked',join='blocked',other='done'))
        self.assertEqual(self.calls,['other'])
    def test_priority_and_resource_contention(self):
        self.actions['compile']=Action(self.record,resources=lambda spec:('cargo',))
        p=self.flow()
        p.add([Spec('easy','local',risk=2),Spec('unlock','compile'),
               Spec('release','local',after=('unlock',),risk=5)])
        q=self.flow('second')
        q.add([Spec('other','compile')])
        claim=p.claim()
        self.assertTrue(claim[0].key.endswith(':unlock'))
        self.assertIsNone(q.claim())
        p._execute(claim)
        q.run()
        p.run()
        self.assertEqual(self.calls[0:2],['unlock','other'])
    def test_expired_owner_never_publishes_children(self):
        p=self.flow(lease=10)
        p.add([Spec('root','split')])
        with patch('ready.time.time',return_value=1000):
            claim=p.claim()
        fresh=p.claim()
        self.assertFalse(p.finish(claim,Result({},children=[Spec("late","local")])))
        self.assertTrue(p.finish(fresh,Result({'ok':True})))
        self.assertEqual(p.states(),{'root':'done'})
    def test_pause_preserves_receipts_and_supersede_invalidates_in_flight(self):
        p=self.flow()
        p.add([Spec('root','split'),Spec('follow','local',after=('root',))])
        c=p.claim()
        p.pause()
        self.assertIsNone(p.claim())
        p.finish(c,Result({},children=[Spec('x','local')]))
        p.resume()
        c=p.claim()
        p.supersede()
        self.assertFalse(p.finish(c,Result({})))
        self.assertEqual(set(p.states().values()),{'stale'})
        with self.assertRaises(ValueError):p.resume()
    def test_workers_accept_new_tasks_while_running(self):
        entered=threading.Event()
        signal=threading.Event()
        def slow(ctx):
            entered.set()
            self.assertTrue(signal.wait(3))
            return Result({})
        def fast(ctx):
            signal.set()
            return Result({})
        self.actions.update(wait=Action(slow),wake=Action(fast))
        p=self.flow()
        p.add([Spec('slow','wait')])
        with ThreadPoolExecutor(max_workers=1) as ex:
            future=ex.submit(p.run)
            self.assertTrue(entered.wait(2))
            self.flow().add([Spec('fast','wake')])
            self.assertEqual(set(future.result(timeout=5).values()),{'done'})
    def test_two_dispatchers_no_duplicate_and_no_drop(self):
        p=self.flow()
        p.add([Spec('n'+str(n),'local') for n in range(75)])
        with ThreadPoolExecutor(max_workers=2) as ex:
            for result in ex.map(lambda q:q.run(),[p,self.flow()]):
                self.assertEqual(list(result.values()).count('done'),75)
        self.assertEqual(sorted(self.calls),sorted(p.states()))
    def test_deferred_job_releases_slot_and_attempt(self):
        count=[]
        def upstream(c):
            count.append(c.attempt)
            if len(count)==1:raise ProviderPaused(time.time()+0.08)
            return Result({})
        self.actions["remote"]=Action(upstream,remote=True)
        p=self.flow()
        p.add([Spec("net","remote",attempts=1),Spec("local","local")])
        self.assertEqual(set(p.run().values()),{"done"})
        self.assertEqual(count,[1,1])
    def test_halt_without_retry_follows_only_failed_path(self):
        self.actions['critical']=Action(lambda _:(_ for _ in ()).throw(Halt("contract change")))
        p=self.flow()
        p.add([Spec('change','critical'),Spec('end','local',after=('change',)),Spec('else','local')])
        self.assertEqual(p.run(),{'change':'blocked','end':'blocked','else':'done'})
        with sqlite3.connect(self.db) as c:
            self.assertEqual(c.execute("select sum(attempt) from job").fetchone()[0],2)
            self.assertFalse(c.execute('select * from writer').fetchall())
if __name__=='__main__':unittest.main()
