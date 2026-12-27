"""Temporary checkouts and local SQLite tests for preparation and handoff boundaries."""
import json,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
from types import SimpleNamespace
from station import Registry,Plan
from graph import Halt,identity,progress_head
from routing import primary_review
from field_intake import make
import assessment_gate as gate

class Fixture(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        for sub in ('plans','logs','verified','locks'):(self.root/sub).mkdir()
        for m in ['assessment_gate','workshop','graph']:
            obj=patch(m+'.I',self.root)
            obj.start()
            self.addCleanup(obj.stop)
        self.sha='b'*40
        self.base='a'*40

class Prepare(Fixture):
    def setUp(self):
        super().setUp()
        self.repo=self.root/'verified'/'source'
        self.repo.mkdir()
        self.master='exp-master'
        self.worker='exp-worker'
        self.inputs=['apps/demo.ts']
        self.args=('source',self.sha,self.base,self.worker,self.inputs)
        self.plan=SimpleNamespace(revision=self.sha,base=self.base)
    def prepare(self,cmd,*,cwd,env,**kw):
        self.assertEqual(cwd,self.repo)
        self.assertEqual(env['N'],str(self.repo))
        self.assertEqual(cmd[2:],self.inputs)
        self.assertEqual(env['BASE'], self.base)
        self.assertEqual(kw['timeout'],gate.PREFLIGHT_SECONDS)
        self.report(cmd[1])
        return 0
    def report(self,key,code=2,rev=None):
        folder=self.root/'plans'/key
        folder.mkdir(exist_ok=True)
        (folder/'work-sha').write_text(rev or self.sha)
        (folder/'plan').write_text('plan '+self.base+' -> worktree  0.1s\n'+json.dumps(dict.fromkeys(
            ('direct','consumers','components','contracts','features','tasks'),[])))
        (folder/'audit').write_text('工作树 '+self.sha+' 基线 '+self.base+' 0.13 s\n本次检查退出码 '+str(code))
        return folder
    def test_once_per_incomplete_report_and_keep_first_attempt(self):
        self.report(self.master,0)
        folder=self.report(self.worker,3)
        with patch.object(gate,'git',side_effect=[self.sha,'']*2),patch.object(gate,'checkout',return_value=self.repo) as restore,patch.object(gate.matrix,'run_logged',side_effect=self.prepare) as run:
            for _ in range(2):self.assertEqual(gate.prepare_focus(*self.args),self.repo)
        restore.assert_called_once_with('source',self.sha)
        self.assertEqual(run.call_count,1)
        self.assertTrue(gate.complete(folder,self.plan))
        self.assertTrue((self.root/'logs/preflight-retries/exp-worker/1/audit').read_text().endswith('3'))
    def test_new_pair_uses_pinned_source(self):
        with patch.object(gate,'git',side_effect=[self.sha,'']),patch.object(gate,'checkout',return_value=self.repo),patch.object(gate.matrix,'run_logged',side_effect=self.prepare) as run:
            self.assertEqual(gate.prepare_focus(*self.args),self.repo)
            self.assertEqual([x.args[0][1] for x in run.call_args_list],[self.master,self.worker])
    def test_unchanged_on_dirty_source_or_foreign_plan(self):
        folder=self.report(self.worker,rev='c'*40)
        with patch.object(gate,'git',side_effect=[self.sha,'dirty',self.sha,'']),patch.object(gate,'checkout') as restore:
            for _ in range(2):self.assertRaises(Halt,gate.prepare_focus,*self.args)
            restore.assert_not_called()
        self.assertEqual((folder/'work-sha').read_text(),'c'*40)
    def test_worker_abort_cannot_be_claimed(self):
        self.report(self.master)
        def abort(*args,**kwargs):
            self.report(self.worker,3)
            return 0
        with patch.object(gate,'git',side_effect=[self.sha,'']),patch.object(gate,'checkout',return_value=self.repo),patch.object(gate.matrix,'run_logged',side_effect=abort):
            self.assertRaises(Halt,gate.prepare_focus,*self.args)
    def test_cannot_follow_a_link_to_another_plan(self):
        other=self.report(self.master)
        folder=self.root/'plans'/self.worker
        folder.symlink_to(other)
        with patch.object(gate,'git',side_effect=[self.sha,'']),patch.object(gate,'checkout') as restore:
            self.assertRaises(Halt,gate.prepare_focus,*self.args)
            restore.assert_not_called()
        self.assertFalse(gate.complete(folder,self.plan))

class Primary(Fixture):
    def setUp(self):
        super().setUp()
        self.r=Registry(self.root/'db')
        self.p=Plan('main-verify',self.sha,topics=['M1-CI'],base=self.base)
        self.r.put(self.p)
        scoped=patch('station.scoped')
        self.scoped=scoped.start()
        self.addCleanup(scoped.stop)
    def test_auto_assess_exactly_once(self):
        name=primary_review(self.r,self.p.name)
        self.assertRaisesRegex(Halt,'waiting for upstream',self.r.load,name)
        with self.r.pool.transaction() as c:
            spec,stamp=c.execute('SELECT spec,stamp FROM flow_plan WHERE name=?',(name,)).fetchone()
        self.assertEqual((spec,stamp),(make(name,self.p).record(),identity(spec)))
        self.assertEqual(primary_review(self.r,self.p.name),name)
        self.assertEqual(self.scoped.call_count,2)
    def test_declared_provider_is_preserved(self):
        self.r.put(make('paused',self.p))
        self.assertEqual(primary_review(self.r,self.p.name),'paused')
        self.r.put(make('second',self.p))
        self.assertRaises(Halt,primary_review,self.r,self.p.name)
    def test_changed_scope_blocks_reroute(self):
        self.r.put(make('paused',self.p))
        with self.r.pool.transaction() as c:c.execute("UPDATE flow_plan SET stamp='' WHERE name='paused'")
        self.assertRaises(Halt,primary_review,self.r,self.p.name)
    def test_occupied_directory_is_not_adopted(self):
        key='assess-'+self.p.revision[:10]+'-'+identity(self.p.record())[:12]
        (self.root/'logs'/key).mkdir()
        self.assertRaises(Halt,primary_review,self.r,self.p.name)

class SingleLocal(unittest.TestCase):
    def test_eligibility(self):
        template=dict(state='ready',role='measure',created=0)
        rows=dict(a=dict(template),b=dict(template,state='done',result='{"verdict":"passed"}'),
                  collect=dict(template,role='aggregate'))
        edges=dict(collect=['a','b'],b=[])
        def pick():return progress_head([((1,1,1,1),'a',False)],rows,edges,31,1)
        self.assertEqual(pick()[0],'a')
        for state in ('blocked','running'):
            rows['b']['state']=state
            self.assertIsNone(pick())
        rows['b']['state']='done'
        for value in ('failed','skipped','unknown'):
            rows['b']['result']=json.dumps(dict(verdict=value,case='b'))
            self.assertIsNone(pick())
        rows['b']['result']='{"verdict":"skipped","case":"b"}'
        edges['b']=['fix']
        rows['fix']=dict(template,role='linux',parent='b',state='done',result='{"verdict":"passed","case":"c"}')
        self.assertIsNone(pick())
        rows['fix']['result']='{"verdict":"passed","case":"b"}'
        self.assertEqual(pick()[0],'a')
