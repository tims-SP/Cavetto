"""Isolated acceptance cases for receipt intake, platform barriers and loading."""
import unittest,tempfile,json,hashlib,subprocess
import frontier
from collections import Counter
from pathlib import Path
from dataclasses import replace
from unittest.mock import patch
from station import Plan,Registry
from graph import Halt,Flow,Action,Spec,Result,identity
from field_intake import check_architecture,make,source,sample,preflight
from partial_review import subset,assess
from assessment_gate import complete
from recipes import followups
from field_suite import select
from ledger import snapshot

class AssessmentTest(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        self.reg=Registry(self.root/'db')
        self.p=Plan('origin','e'*40,topics=('M8-WINDOWS','M1-RUNE'),base='d'*40)
        self.reg.put(self.p)

    def proof(self,k,data):
        t=self.root/'logs'/self.p.name/k
        t.parent.mkdir(exist_ok=True,parents=True)
        raw=json.dumps(data).encode()
        t.write_bytes(raw)
        return {'path':str(t.relative_to(self.root)),'sha256':hashlib.sha256(raw).hexdigest()}

    def fixture(self,*,drop=(),mismatch=False,skip=()):
        cases={}
        outcomes={}
        for key,(topic,kind,path) in select(self.p.topics).items():
            if key in drop:continue
            skipped=topic=='M8-WINDOWS' or key in skip
            verdict='skipped' if skipped else 'passed'
            outcomes[key]=verdict
            cases[key]=[dict(path='renamed' if mismatch else path,task=topic,case=key,platform='local',tests=1,
                         exit=0,skips=int(skipped),verdict=verdict,evidence=self.proof(key,verdict))]
        ref=self.proof('summary',dict(cases=cases,outcomes=outcomes,revision=self.p.revision,base=self.p.base))
        payload=dict(evidence=ref,failed=[],skipped=sorted(k for k,v in outcomes.items() if v=='skipped'),
                     counts=dict(Counter(outcomes.values())))
        return payload

    def test_boot_assessment_requires_both_input_timing_and_startup_receipts(self):
        from field_intake import evidence
        for module in ('field_intake','delivery','workshop'):
            self.enterContext(patch(module+'.I',self.root))
        self.enterContext(patch('field_intake.architecture_base',return_value=self.p.base))
        timing='preview_input_timing'
        for name,options,error in (
                ('missing',dict(drop=[timing]),'wrong scope'),
                ('timing',dict(skip=[timing]),'no completed positive control'),
                ('startup',dict(skip=['preview_startup']),'no completed positive control'),
                ('complete',{},None)):
            with self.subTest(name=name):
                self.p=replace(self.p,name='boot-'+name,topics=('M2-BOOT',))
                review=make('review-'+name,self.p)
                self.reg.put(self.p)
                self.reg.put(review)
                result=self.fixture(**options)
                flow=Flow(self.reg.db,self.p.name,self.p.revision,self.p.base,
                          {'aggregate':Action(lambda _:Result(result))})
                flow.add([Spec('summary','aggregate')])
                flow.run()
                if error:
                    with self.assertRaisesRegex(Halt,error):evidence(self.p,self.reg)
                    if result['skipped']:
                        self.assertEqual(self.reg.blocked()[review.name],{self.p.name:'incomplete'})
                else:
                    _,facts=evidence(source(review,self.reg),self.reg)
                    self.assertEqual(set(facts),set(select(self.p.topics)))
                    self.assertEqual(facts[timing]['task'],'M2-BOOT')

    def test_pinned_scope_cannot_be_expanded_or_swapped(self):
        p=make('proof',self.p)
        self.assertEqual(source(p,self.reg).record(),self.p.record())
        for other in (replace(p,revision='b'*40),replace(p,topics=['M1-PAINT']),replace(p,contract='2'*64)):
            self.assertRaises(Halt,source,other,self.reg)
        for other in (replace(p,observation='x'),replace(p,linux=True),replace(p,after=())):
            self.assertRaises(ValueError,other.record)
        self.assertRaises(Halt,make,'obs',replace(self.p,topics=()))

    def test_review_requires_the_field_architecture_target(self):
        with patch('field_intake.architecture_base',return_value=self.p.base):
            check_architecture(self.p,{})
        with patch('field_intake.architecture_base',return_value='c'*40):
            check_architecture(self.p,{'architecture_base':'c'*40})
            self.assertRaises(Halt,check_architecture,self.p,{})
            self.assertRaises(Halt,check_architecture,self.p,{'architecture_base':'b'*40})

    def test_sample_retains_real_line_numbers_and_bounds(self):
        lines=['blank']*800
        for n in range(12,795,10):lines[n]='def test_flag_'+str(n)+'():'
        for n in range(13,796,10):lines[n]='    assert x > 7'
        out=sample(lines)
        self.assertTrue(1<len(out)<=52)
        self.assertTrue(any(i>700 for i in out))
        self.assertTrue(all(s==lines[i-1] for i,s in out.items()))
        self.assertLessEqual(len(sample(['z'*250])[1]),138)

    def test_gap_can_feed_read_only_work_but_never_acceptance(self):
        outcome=self.fixture()
        f=Flow(self.reg.db,self.p.name,self.p.revision,self.p.base,{'aggregate':Action(lambda _:Result(outcome))})
        f.add([Spec('summary','aggregate')])
        f.run()
        wait=make('full',self.p)
        self.reg.put(wait)
        p,parent,facts,ref=assess('observed','origin',self.reg,root=self.root)
        self.assertEqual(p.topics,['M1-RUNE'])
        self.assertEqual(set(facts),set(select(p.topics)))
        self.assertEqual(ref,outcome['evidence'])
        self.reg.put(p)
        self.assertEqual(self.reg.blocked(),{'full':{'origin':'incomplete'}})
        self.assertEqual(self.reg.pending(),['observed'])
        self.assertRaises(Halt,self.reg.put,replace(self.p,name='down',after=('observed',)))
        f.pause()
        self.assertRaises(Halt,assess,'observed','origin',self.reg,root=self.root)
        self.assertEqual(self.reg.blocked(),{'full':{'origin':'paused'}})

    def test_missing_changed_or_failed_test_gives_no_positive_scope(self):
        for kw in ({'drop':['rune_dependencies']},{'mismatch':True}):
            self.assertRaises(ValueError,subset,self.p,self.fixture(**kw),root=self.root)
        normal=self.fixture()
        self.assertRaises(Halt,subset,self.p,dict(normal,failed=['surface_effects']),root=self.root)
        (self.root/'logs/origin/surface_effects').write_text('not the verified log')
        self.assertRaises(ValueError,subset,self.p,normal,root=self.root)

    def test_profile_sample_requires_nonempty_receipts_with_the_current_owner(self):
        self.p=replace(self.p,topics=('M1-PROFILE','M8-WINDOWS'))
        result=self.fixture()
        topics,facts=subset(self.p,result,root=self.root)
        self.assertEqual(topics,['M1-PROFILE'])
        self.assertEqual(set(facts),{'desktop_release','node.web_application'})
        self.assertEqual(facts['node.web_application']['task'],'M1-PROFILE')
        self.assertEqual(facts['desktop_release']['task'],'M1-PROFILE')
        report=json.loads((self.root/result['evidence']['path']).read_text())
        row=report['cases']['desktop_release'][0]
        row['task']='M1-INSTALL'
        with self.assertRaisesRegex(Halt,'test scope differs'):
            subset(self.p,dict(result,evidence=self.proof('previous',report)),root=self.root)
        row.update(task='M1-PROFILE',tests=0)
        with self.assertRaisesRegex(ValueError,'empty test'):
            subset(self.p,dict(result,evidence=self.proof('empty',report)),root=self.root)

    def test_partial_review_requires_each_offline_receipt_and_keeps_other_topics(self):
        owners={'project_sdk':'M1-REMOUNT','linux_save_revocation':'M1-SAVE',
                'preview_startup_state':'M2-BOOT','web_nested_scroll':'M1-SCROLL',
                'x11_nested_scroll':'M1-SCROLL','uikit_remount_sources':'M1-REMOUNT',
                'project_calendar':'M1-CANVAS','project_storage':'M3-STORAGE',
                'uikit_remount_scroll':'M1-REMOUNT','install_recovery':'M5-SIGN'}
        scoped=sorted(set(owners.values()))
        self.p=replace(self.p,name='offline',topics=(*scoped,'M8-WINDOWS'))
        self.reg.put(self.p)
        topics,facts=subset(self.p,self.fixture(),root=self.root)
        self.assertCountEqual(topics,scoped)
        self.assertEqual({k:r['task'] for k,r in facts.items() if k in owners},owners)
        for key,owner in owners.items():
            with self.subTest(case=key):
                with self.assertRaisesRegex(Halt,'test scope differs'):
                    subset(self.p,self.fixture(drop=[key]),root=self.root)
                topics,facts=subset(self.p,self.fixture(skip=[key]),root=self.root)
                self.assertCountEqual(topics,set(owners.values())-{owner})
                self.assertEqual(set(facts),set(select(topics)))

    def test_selection_review_requires_books_and_every_image_receipt(self):
        self.p=replace(self.p,name='selection',topics=('M1-SELECTION','M8-WINDOWS'))
        self.reg.put(self.p)
        required={'books_removal','ts.foundation-image-tags','ts.foundation-images-search',
                  'ts.foundation-images-selection','ts.foundation-tag-feedback','ts.web-image-tag-failure',
                  'ts.web-image-export-source'}
        topics,facts=subset(self.p,self.fixture(),root=self.root)
        self.assertEqual(topics,['M1-SELECTION'])
        self.assertEqual({key:row['task'] for key,row in facts.items()},
                         dict.fromkeys(required,'M1-SELECTION'))
        for key in sorted(required):
            with self.subTest(case=key):
                with self.assertRaisesRegex(Halt,'test scope differs'):
                    subset(self.p,self.fixture(drop=[key]),root=self.root)
                with self.assertRaisesRegex(Halt,'no independently completed topic'):
                    subset(self.p,self.fixture(skip=[key]),root=self.root)

    def prepare_interrupted_sample(self):
        items = {'batches':[dict(topics=list(self.p.topics),linux=True)]}
        self.p, review = next(frontier.pairs(self.p.revision,self.p.base,items))
        self.reg.put(self.p)
        self.reg.put(review)
        result = self.fixture()
        flow = Flow(self.reg.db,self.p.name,self.p.revision,self.p.base,
                    {'aggregate':Action(lambda _:Result(result))})
        flow.add([Spec('summary','aggregate')])
        flow.run()
        self.enterContext(patch.object(frontier,'BASE',self.p.base))
        self.enterContext(patch.object(frontier,'I',self.root))
        self.enterContext(patch.object(frontier,'Registry',wraps=Registry,return_value=self.reg))
        self.enterContext(patch.object(frontier,'workspace_space',return_value=5*1024**3))
        self.enterContext(patch.object(frontier,'git',side_effect=lambda _r,cmd,*_a:
                                       self.p.revision if cmd=='rev-parse' else ''))
        rows=[dict(id=name,ready='ready',risk=5,unlocks=[],critical=1,downstream=0)
              for name in self.p.topics]
        self.enterContext(patch.object(frontier,'catalog',return_value=rows))
        return review

    def test_auto_reconnects_to_a_missing_or_unstarted_sample_without_credit(self):
        review = self.prepare_interrupted_sample()
        child = review.name+'-local'
        before = self.reg.pending()
        self.assertFalse(frontier.pending_reviews(groups=1)['reviews'])
        self.assertFalse(frontier.autonomous(groups=1,topics=['M1-RUNE'])['names'])
        with patch.object(frontier,'workspace_space',return_value=0):
            limited = frontier.autonomous(groups=1)
            self.assertFalse(limited['names'])
            self.assertIn(review.name,limited['deferred_space'])
        for apply in (False, True):
            selection = frontier.autonomous(groups=1,apply=apply)
            self.assertEqual(selection['names'],[review.name])
            self.assertEqual(selection['advisory'][review.name],dict(
                field=self.p.name,name=child,topics=['M1-RUNE']))
            self.assertEqual(self.reg.pending(),before)
            self.assertEqual(self.reg.blocked()[review.name],{self.p.name:'incomplete'})
            for active in (review.name,child):
                other = frontier.autonomous(groups=1,apply=apply,attached=[active])
                self.assertFalse(other['names'])
                self.assertEqual(self.reg.pending(),before)
        plan,_,_,_ = assess(child,self.p.name,self.reg,root=self.root)
        self.reg.put(plan)
        self.assertEqual(frontier.autonomous(groups=1)['names'],[review.name])
        sample_flow = Flow(self.reg.db,child,self.p.revision,self.p.base,{'read':Action(lambda _:Result({}))})
        sample_flow.add([Spec('read','read')])
        sample_flow.pause()
        self.assertFalse(frontier.autonomous(groups=1)['names'])
        sample_flow.resume()
        sample_flow.run()
        self.assertFalse(frontier.autonomous(groups=1)['names'])
        self.assertEqual(self.reg.blocked()[review.name],{self.p.name:'incomplete'})

    def test_auto_never_recovers_a_changed_sample_or_invalid_observation(self):
        review = self.prepare_interrupted_sample()
        child = review.name+'-local'
        plan,_,_,_ = assess(child,self.p.name,self.reg,root=self.root)
        self.reg.put(replace(plan,contract='f'*64))
        with self.assertRaises(Halt):
            frontier.autonomous(groups=1)
        (self.root/'logs'/self.p.name/'summary').write_text('changed')
        self.assertFalse(frontier.autonomous(groups=1)['names'])

    def test_audit_must_end_with_a_successful_or_review_only_code(self):
        folder=self.root/'plan'
        folder.mkdir()
        (folder/'work-sha').write_text(self.p.revision)
        plan='plan '+self.p.base+' -> worktree  0.2s\n'+json.dumps(dict.fromkeys(
            ('direct','consumers','components','contracts','features','tasks'),[]))
        (folder/'plan').write_text(plan)
        header='工作树 '+self.p.revision+' 基线 '+self.p.base+' 0.1 s\n'
        for line,accepted in [('incomplete',False),('本次检查退出码 3',False),('本次检查退出码 2',True),
                              ('本次检查退出码 0',True),('isolation incomplete not ok 1\n本次检查退出码 2',False)]:
            (folder/'audit').write_text(header+line)
            durations = {}
            self.assertEqual(complete(folder,self.p,report_seconds=durations),accepted)
            self.assertEqual(durations, {'plan': .2, 'audit': .1} if accepted else {})
        for line in ['本次检查退出码 0\ninterrupted','本次检查退出码 0\n本次检查退出码 2','本次检查退出码 20']:
            (folder/'audit').write_text(header+line)
            self.assertFalse(complete(folder,self.p))

        (folder/'audit').write_text(header+'本次检查退出码 2 待人工复核')
        self.assertTrue(complete(folder,self.p))
        for field in ['','unknown','inf','3e10', '7s extra', '-1s','0.2s\n9s']:
            (folder/'plan').write_text(plan.replace('0.2s',field))
            durations = {}
            self.assertTrue(complete(folder,self.p,report_seconds=durations))
            expected = {'audit': .1}
            if field == '0.2s\n9s':
                expected['plan'] = .2
            self.assertEqual(durations, expected)
        (folder/'plan').write_text(plan[:-1])
        self.assertFalse(complete(folder,self.p))

    def test_interrupted_review_retries_in_a_clean_folder_and_keeps_the_first_attempt(self):
        key = 'check-master'
        folder = self.root/'plans'/key
        folder.mkdir(parents=True)
        def git(_repo, operation, *_args):
            return self.p.revision if operation == 'rev-parse' else ''
        def stop(args, **kwargs):
            self.assertEqual(args[:2], [self.root/'prep',key])
            self.assertEqual(kwargs['env']['BASE'],self.p.base)
            self.assertGreater(kwargs['timeout'], 600)
            self.assertFalse(folder.exists())
            folder.mkdir()
            (folder/'work-sha').write_text(self.p.revision)
            (folder/'audit').write_text('interrupted')
            return 124
        (folder/'work-sha').write_text(self.p.revision)
        (folder/'plan').write_text('plan '+self.p.base)
        (folder/'audit').write_text('partial '+self.p.base)
        with patch('field_intake.git',side_effect=git), patch('assessment_gate.I',self.root), \
             patch('field_intake.I',self.root), patch('matrix.run_logged',side_effect=stop) as run:
            for _ in range(2):
                with self.assertRaises(subprocess.TimeoutExpired):
                    preflight('check',self.root,self.p.revision,self.p.base,{'sample.py'})
            self.assertEqual(run.call_count,2)
        old=self.root/'logs'/'preflight-retries'/key
        self.assertEqual((old/'1'/'audit').read_text(),'partial '+self.p.base)
        self.assertEqual((old/'2'/'audit').read_text(),'interrupted')
        self.assertFalse(complete(folder,self.p))

    def test_restart_recovers_existing_child_and_detects_conflict(self):
        p=replace(self.p,name='local',topics=(),mode='delivery',contract='b'*64)
        self.reg.put(p)
        f=Flow(self.reg.db,p.name,p.revision,p.base,{'handoff':Action(lambda _:Result(dict(local='c'*40,merge=False)))})
        f.add([Spec('publish','handoff')])
        f.run()
        child=Plan('local-verify','c'*40,topics=['M1-RUNE'],after=('local',),base=p.base)
        self.reg.put(child)
        with patch('station.DB',self.reg.db),patch('recipes.registered',return_value={'local':object()}),\
             patch('recipes.resolve'),patch('recipes.successor',return_value=child) as successor:
            seen=set()
            self.assertEqual(followups(self.reg,['local'],checked=seen),['local-verify'])
            self.assertEqual(followups(self.reg,['local'],checked=seen),[])
            self.assertEqual(successor.call_count,1)
            successor.return_value=replace(child,topics=['M1-SAVE'])
            self.assertRaises(Halt,followups,self.reg,['local'])
            errors={}
            self.assertEqual(followups(self.reg,['local'],errors=errors),[])
            self.assertEqual(errors,{'local-verify':'Halt'})
