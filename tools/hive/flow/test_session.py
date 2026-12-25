"""No real endpoints, account state, user profiles, or credentials."""
from unittest.mock import patch
from unittest import TestCase
from tempfile import TemporaryDirectory
from pathlib import Path
import json,os,subprocess as sp,time,threading
from graph import I,Flow,Halt,Result,Action,Spec
from ledger import snapshot,timing
import opencode_session as provider,engine,capacity

class SessionTests(TestCase):
    def setUp(self):
        d=TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.root=Path(d.name)
        self.window=capacity.ProviderWindow(self.root)
        self.enterContext(patch.object(capacity,'WINDOW',self.window))
        self.log=self.root/'reply.json'

    def cool(self):
        self.window.limited(self.window.enter(time.time()-90),time.time()-75)

    def test_probe_has_no_review_material_and_never_owns_the_response(self):
        self.cool()
        with patch.object(engine,'run',side_effect=[(0,'{"ready":true}',''),(0,'{"verdict":"repair"}','')]) as invoke:
            result=engine.provider_call(self.root,'CONTENT'*3000,self.log,'review')
        self.assertEqual(result,{'verdict':'repair'})
        p,actual=invoke.call_args_list
        self.assertNotIn('CONTENT',p.kwargs['stdin'])
        self.assertEqual((p.kwargs['timeout'],actual.kwargs['timeout']),(45,420))
        self.assertEqual(self.window.status()['failures'],0)
        self.assertEqual(json.loads(self.log.read_text()),result)
        self.assertEqual(len(list(self.root.glob('*.probe.meta.json'))),1)

    def test_bad_probe_withholds_work_and_honors_retry_after(self):
        self.cool()
        with patch.object(engine,'run',return_value=(1,'','HTTP 429 Retry-After: 331 PRIVATE')) as invoke:
            with self.assertRaises(capacity.ProviderPaused) as declined:
                engine.provider_call(self.root,'WORK',self.log,'review')
            self.assertGreater(declined.exception.until,time.time()+325)
            self.assertNotIn('WORK',invoke.call_args.kwargs['stdin'])
            self.assertEqual(invoke.call_count,1)
        self.assertNotIn('PRIVATE',''.join(p.read_text() for p in self.root.glob('*.json')))
        self.assertFalse(self.log.exists())

    def test_malformed_probe_keeps_the_gate_closed(self):
        self.cool()
        with patch.object(engine,'run',return_value=(0,'{"ready":false}','')) as invoke:
            with self.assertRaises(capacity.ProviderPaused):
                engine.provider_call(self.root,'work',self.log,'develop')
            self.assertEqual(invoke.call_count,1)
        self.assertEqual(self.window.status()['failures'],2)

    def test_process_isolation_no_inherited_credentials(self):
        with patch.object(provider,'_key','FAKE_TEST_SENTINEL'):
            def stub(wd,argv,**kw):
                root=Path(kw['env']['HOME'])
                self.assertNotIn('FAKE_TEST_SENTINEL',str(kw))
                self.assertNotIn('PRIVATE_ENV',kw['env'])
                self.assertNotEqual(root,Path.home())
                self.assertEqual(kw['env']['DSH_PERMISSION_MODE'],'read-only')
                self.assertEqual(len(kw['pass_fds']),1)
                self.assertTrue((root/'.config/dsh-agent/minimax.json').is_symlink())
                return 0,'{}',''
            with patch.dict(os.environ,{'PRIVATE_ENV':'excluded'}):
                self.assertEqual(provider.call(stub,self.root,engine.AGENT,1,'task'),(0,'{}',''))
            self.assertRaises(ValueError,provider.call,stub,self.root,engine.AGENT,2,'FAKE_TEST_SENTINEL')
            self.assertEqual(provider.call(lambda *a,**k:(0,'FAKE_TEST_SENTINEL',''),self.root,engine.AGENT,1,'task')[0],77)
        self.assertTrue(provider.locked())

    def test_detached_view_does_not_hold_a_writer(self):
        db=self.root/'queue'
        f=Flow(db,'sample','1'*40,'3'*40,{'check':Action(lambda x:Result({}))},window=self.window)
        f.add([Spec('entry','check')])
        with snapshot(db,detached=True) as c:
            self.assertEqual(c.execute('select state from job').fetchone()[0],'ready')
            self.assertEqual(f.run(),{'entry':'done'})
            self.assertEqual(c.execute('select state from job').fetchone()[0],'ready')
        with snapshot(db) as c:
            self.assertEqual(c.execute('select state from job').fetchone()[0],'done')

    def test_model_counts_do_not_include_another_provider(self):
        path=self.root/'log'
        path.write_text(''.join(json.dumps(dict(model=m,begin=b,end=e,slot=i,outcome=s))+'\n'
            for i,(m,b,e,s) in enumerate([('a',1,4,'json'),('b',1,7,'json'),('a',2,6,'timeout'),('a',2,2.1,'paused')])))
        self.assertEqual(timing(path)['peak'],3)
        stats=timing(path,model='a')
        self.assertEqual((stats['peak'],stats['calls']),(2,2))
        self.assertEqual(stats['outcomes'],dict(timeout=1,json=1))
