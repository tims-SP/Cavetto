"""Lease replay uses a private queue, without a provider or live project state."""
import json,sqlite3,tempfile,unittest
from pathlib import Path
from unittest.mock import patch

import ledger
from capacity import ProviderPaused,ProviderWindow
from dashboard import page,public
from graph import Action,Flow,Result,Spec
from model_session import provider
from ready import Job,Pool


class LeaseHistoryTest(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        self.db=self.root/'queue'
        self.window=ProviderWindow(self.root)

    def flow(self,name,count=1):
        actions={'local':Action(lambda ctx:Result({}))}
        flow=Flow(self.db,name,'a'*40,'b'*40,actions,window=self.window,lease=10)
        flow.add([Spec('task'+str(i),'local') for i in range(count)])
        return flow

    def report(self,run=None):
        with patch.multiple(ledger,I=self.root,WINDOW=self.window),patch.object(ledger,'git',return_value='a'*40):
            return ledger.report(self.db,run,include_catalog=False)

    def test_ordinary_pool_can_report_without_a_flow_or_an_admission_table(self):
        pool=Pool(self.db,[Job('private-person/name','private-role',str)],limit=1)
        with pool.transaction() as c:
            c.execute('DROP TABLE flow_admission')
        before=self.db.read_bytes()
        data=self.report()
        self.assertEqual(self.db.read_bytes(),before)
        self.assertEqual(data['dispatch']['unobserved'],1)
        self.assertFalse(data['dispatch']['idle'])
        self.assertNotIn('private-',json.dumps(data['ordinary']))
        view=public(dict(data,catalog=[]))
        self.assertEqual(view['ordinary_summary'],dict(total=1,waiting=1,done=0,blocked=0,
            running=0,expired=0,unconfirmed=0,other=0,last_claim=None,claimed_hour=None))
        self.assertEqual(view['counts'],{})
        self.assertNotIn('ordinary',view)
        with self.assertRaisesRegex(ValueError,'unknown run'):
            self.report('absent')

    def test_ordinary_panel_counts_tasks_once_and_omits_identifiers(self):
        Pool(self.db,[])
        data=dict(self.report(),catalog=[],now=5000)
        sample=dict(reason='claimed',vote='hold',attempt=1,active=1,target=2,models=1,model_cap=2,
                    first_at=1400,at=1400,batch='private-batch')
        data['ordinary']=[
            dict(state='done',slot='private-slot',admission_history=[sample,dict(sample,at=4980)]),
            dict(state='blocked',admission=dict(sample,at=1399,first_at=1399)),
            dict(state='ready',admission=sample),dict(state='waiting',admission=dict(sample,at=5001)),
            dict(state='running',until_time=5000),
            dict(state='running'),dict(state='running',until_time=5001),dict(state='private-kind')]
        view=public(data)
        self.assertEqual(view['ordinary_summary'],dict(total=8,waiting=2,done=1,blocked=1,
            running=1,expired=1,unconfirmed=1,other=1,last_claim=4980,claimed_hour=2))
        self.assertNotIn('private-',page(data))
        del data['ordinary']
        self.assertIsNone(public(data)['ordinary_summary'])

    def test_new_ordinary_roster_cannot_inherit_an_existing_jobs_wait(self):
        import admission_log
        jobs=[Job(key,'review',str) for key in ('one','two')]
        pool=Pool(self.db,jobs,limit=1)
        self.assertIsNotNone(pool.claim())
        self.assertIsNone(pool.claim())
        self.assertEqual(self.report()['dispatch']['waits'],{'width':1})
        Pool(self.db,jobs[1:])
        data=self.report()
        self.assertEqual(data['dispatch']['unobserved'],1)
        item=next(row for row in data['ordinary'] if row['slot']==admission_log.digest('two')[:16])
        self.assertNotIn('admission',item)
        self.assertEqual(item['admission_history'][0]['reason'],'width')

    def test_status_distinguishes_current_and_explicitly_selected_older_work(self):
        self.flow('previous')
        with patch.multiple(ledger,I=self.root,WINDOW=self.window),patch.object(ledger,'git',return_value='f'*40):
            current=ledger.report(self.db,include_catalog=False)
            selected=ledger.report(self.db,'previous',include_catalog=False)
        self.assertTrue(current['dispatch']['idle'])
        self.assertEqual(selected['dispatch']['unobserved'],1)
        self.assertFalse(selected['dispatch']['no_pending'])

    def test_live_wait_is_not_a_permanent_decision_or_a_lease(self):
        from decisions import inbox
        from capacity import TTL
        p=self.flow('observed',2)
        with patch('ready.time.time',return_value=1000):
            first,=p.claim_many(1)
            data=dict(self.report(),catalog=[])
            self.assertTrue(p.finish(first,Result({})))
        self.assertEqual(data['dispatch']['waits'],{'width':1})
        self.assertEqual(data['active'],1)
        todo,=inbox(data)
        self.assertEqual((todo['batch'],todo['stage']),('observed','pending'))
        with patch('ready.time.time',return_value=1000+TTL):
            stale=self.report()
        self.assertFalse(inbox(stale))
        self.assertEqual(stale['dispatch']['unobserved'],1)
        second,=p.claim_many(1)
        self.assertEqual(second[1],1)
        fresh=dict(self.report(),catalog=[])
        self.assertFalse(inbox(fresh))
        self.assertTrue(fresh['dispatch']['no_pending'])
        self.assertFalse(fresh['dispatch']['idle'])
        item=next(n for n in fresh['groups'][0]['nodes'] if n['id']==second[0].key)
        self.assertEqual([s['reason'] for s in item['admission_history']],['width','claimed'])
        item['admission']['extra']='private-path'
        item['admission_history'][0]['vote']='private-vote'
        view=public(fresh)
        self.assertNotIn('private-',json.dumps(view))
        self.assertEqual(len(next(n for n in view['groups'][0]['nodes']
                                  if n['id']==second[0].key)['admission_history']),1)

    def test_dashboard_rechecks_receipts_on_each_export(self):
        self.flow('proofs',2)
        data=dict(self.report(),catalog=[])
        receipt='logs/one'
        for item in data['groups'][0]['nodes']:
            item['proofs']=[receipt,None,[],42]
        path=self.root/receipt
        path.parent.mkdir()
        path.write_text('first')
        with patch.object(ledger,'I',self.root):
            with patch.object(ledger,'_allowed_path',wraps=ledger._allowed_path) as check:
                rows=public(data)['groups'][0]['nodes']
                self.assertEqual([r['proofs'] for r in rows],[[receipt],[receipt]])
                self.assertEqual(check.call_count,1)
            path.unlink()
            path.symlink_to(self.db)
            rows=public(data)['groups'][0]['nodes']
            self.assertEqual([r['proofs'] for r in rows],[[],[]])
            self.assertEqual(ledger.check_links([{'path':receipt,'sha256':'0'*64}]),
                             {'(invalid path)':'invalid'})

    def test_role_counts_include_shared_leases_but_never_expired_or_queued_work(self):
        with patch('ready.time.time',return_value=1000):
            roles=('develop','candidate','measure','linux','assess','refute','challenge','assign','aggregate')
            actions={r:Action(lambda ctx:Result({}),remote=r in ('develop','assess','refute','challenge','assign'))
                     for r in roles}
            flow=Flow(self.db,'mixed','a'*40,'b'*40,actions,window=self.window,lease=10)
            flow.add([Spec(r,r,timeout=5 if r=='develop' else 15) for r in roles])
            claims=flow.claim_many(len(roles))
            self.assertEqual(len(claims),len(roles))
            flow.pause()
            self.flow('queued')
            pool=Pool(self.db,[Job('private-task','unknown-role',None)])
            self.assertIsNotNone(pool.claim())
            old=self.report()
        with patch('ready.time.time',return_value=1005):
            before=self.db.read_bytes()
            current=self.report()
            scoped=self.report('queued')
            self.assertEqual(before,self.db.read_bytes())
        expected=dict(development=1,verification=2,review=3,other=3)
        for report in (current,scoped):
            self.assertEqual(report['active_by_role'],expected)
            self.assertEqual((report['active'],report['provider']['leases'],report['expired']),
                             (sum(expected.values()),4,1))
            self.assertEqual(report['lease_peak'],10)
        self.assertEqual(scoped['counts'],{'ready':1})
        self.assertEqual(old['active_by_role']['development'],2)
        self.assertEqual(current['counts']['running'],9)
        view=public(dict(current,catalog=[]))
        self.assertEqual(view['active_by_role'],expected)
        self.assertEqual(view['counts'],dict(running=8,expired=1,ready=1))
        batch=next(g for g in view['groups'] if g['name']=='mixed')
        self.assertEqual(batch['counts'],dict(running=8,expired=1))
        self.assertEqual([n['role'] for n in batch['nodes'] if n['state']=='expired'],['develop'])
        self.assertEqual(public(dict(old,catalog=[]))['counts']['running'],9)
        self.assertEqual(current['counts']['running'],9)
        self.assertEqual(view['ordinary_summary']['running'],1)
        self.assertIsNone(public(dict(scoped,catalog=[]))['ordinary_summary'])
        for private in ('private-task','unknown-role','until_time',claims[0][-1]):
            self.assertNotIn(private,json.dumps(view))

    def test_only_valid_capacity_bounds_reach_the_public_dashboard(self):
        self.flow('limits')
        data=dict(self.report(),catalog=[])
        view=public(data)
        self.assertEqual(view['base_limit'],data['base_limit'])
        self.assertEqual(view['adaptive_max'],data['adaptive_max'])
        self.assertEqual(public(dict(data,adaptive_max=97))['adaptive_max'],97)
        self.assertEqual(public(dict(data,adaptive_max='auto'))['adaptive_max'],'auto')
        for bad in (True, 'private', 0, data['base_limit']-1, 55.0):
            self.assertNotIn('adaptive_max',public(dict(data,adaptive_max=bad)))
        del data['adaptive_max']
        del data['base_limit']
        self.assertNotIn('base_limit',public(data))

    def test_concurrent_drafting_and_review_are_distinct_from_verification(self):
        roles=('develop','review','measure')
        actions={role:Action(lambda ctx:Result({}),remote=role!='measure') for role in roles}
        flow=Flow(self.db,'drafts','a'*40,'b'*40,actions,window=self.window)
        flow.add([Spec('part'+str(i),role) for i,role in enumerate(roles)])
        claims=flow.claim_many(3)
        data=self.report()
        self.assertEqual(data['active_by_role'],dict(development=1,verification=1,review=1,other=0))
        self.assertEqual((data['active'],data['provider']['leases']),(3,2))
        for claim in claims:self.assertTrue(flow.finish(claim,Result({'raw':'PRIVATE_REPLY'})))
        settled=dict(self.report(),catalog=[dict(id='unresolved',ready='ready')])
        self.assertEqual(settled['counts'],{'done':3})
        self.assertEqual(settled['active_by_role'],dict(development=0,verification=0,review=0,other=0))
        self.assertEqual(len(public(settled)['catalog']),1)
        self.assertNotIn('PRIVATE_REPLY',page(settled))

    def test_invalid_deadlines_and_legacy_snapshots_do_not_guess_active_roles(self):
        flow=self.flow('mixed',4)
        self.assertEqual(len(flow.claim_many(4)),4)
        with flow.transaction() as c:
            c.executemany('UPDATE job SET until_time=? WHERE id=?',
                          [(None,'mixed:task0'),('invalid','mixed:task1'),(float('inf'),'mixed:task2')])
        data=dict(self.report(),catalog=[])
        self.assertEqual(data['active'],1)
        json.dumps(data,allow_nan=False)
        self.assertEqual(data['active_by_role'],dict(development=0,verification=0,review=0,other=1))
        self.assertEqual(public(data)['counts'],dict(running=1,unconfirmed=3))
        data['active_by_role']['private']='PRIVATE_REPLY'
        self.assertNotIn('PRIVATE_REPLY',page(data))
        for invalid in (None,{},dict(data['active_by_role'],review=1),dict(data['active_by_role'],other=True)):
            self.assertIsNone(public(dict(data,active_by_role=invalid)).get('active_by_role'))
        del data['active_by_role']
        for node in data['groups'][0]['nodes']:del node['until_time']
        legacy=public(data)
        self.assertIsNone(legacy.get('active_by_role'))
        self.assertEqual(legacy['counts'],dict(unconfirmed=4))

    def test_recorded_call_peak_excludes_incomplete_and_out_of_window_records(self):
        flow=self.flow('queued')
        with flow.transaction() as c:
            c.execute("INSERT INTO event VALUES(10,'flowintake-first',0,'ready','')")
        valid=dict(model=provider.MODEL,slot=0,begin=10,end=11,task='private-path',outcome='PRIVATE_LOG')
        rows=[valid,dict(valid,slot=1,begin=11,end=11.2),dict(valid,slot=2,model='other'),
              dict(valid,begin=9),dict(valid,end=13),dict(valid,end=10.01),dict(valid,slot=[]),
              dict(valid,outcome=[]),dict(valid,end=float('inf')),{'begin':10,'end':11},None]
        (self.root/'usage.jsonl').write_bytes('\n'.join(map(json.dumps,rows)).encode()+b'\n{\xff')
        with patch('ready.time.time',return_value=12):data=self.report()
        self.assertEqual((data['timing']['calls'],data['timing']['peak']),(3,2))
        self.assertEqual((data['provider']['timing']['calls'],data['provider']['timing']['peak']),(2,1))
        board=page(dict(data,catalog=[]))
        self.assertNotIn('PRIVATE_LOG',board)
        self.assertNotIn('private-path',board)

    def test_pause_keeps_existing_leases_and_scoped_report_keeps_global_peak(self):
        a,b,c=self.flow('first'),self.flow('second',2),self.flow('later')
        claim=a.claim()
        a.pause()
        batch=b.claim_many(2)
        self.assertEqual(self.report()['active'],3)
        a.finish(claim,Result({}))
        for item in batch:b.finish(item,Result({}))
        c.finish(c.claim(),Result({}))
        self.flow('queued')
        before=self.db.read_bytes()
        data=self.report()
        self.assertEqual((data['active'],data['lease_peak'],data['timing']['peak']),(0,3,0))
        self.assertEqual({g['name']:g['lease_peak'] for g in data['groups']},
                         {'first':1,'second':2,'later':1,'queued':0})
        scoped=self.report('second')
        self.assertEqual((scoped['lease_peak'],scoped['groups'][0]['lease_peak']),(3,2))
        self.assertEqual(before,self.db.read_bytes())

    def test_deferred_reclaim_and_expired_paused_job_do_not_overlap(self):
        with patch('ready.time.time',return_value=1000):
            a,b=self.flow('first'),self.flow('second')
            first=a.claim()
            self.assertTrue(a.defer(first,ProviderPaused(1000,shared=True)))
            second=a.claim()
            self.assertEqual(first[1],second[1])
            a.pause()
        with patch('ready.time.time',return_value=1011):
            data=self.report()
            self.assertEqual((data['active'],data['expired'],data['lease_peak']),(0,1,1))
            b.finish(b.claim(),Result({}))
            a.resume()
            self.assertFalse(a.finish(second,Result({})))
            a.finish(a.claim(),Result({}))
        self.assertEqual(self.report()['lease_peak'],1)

    def test_replay_one_pass_handles_duplicate_events_splits_and_shared_queue(self):
        db=sqlite3.connect(':memory:')
        self.addCleanup(db.close)
        db.execute('CREATE TABLE flow_node(id TEXT PRIMARY KEY, run TEXT)')
        db.executemany('INSERT INTO flow_node VALUES (?,?)',[('a','batch'),('b','batch')])
        db.execute('CREATE TABLE event(at REAL,id TEXT,attempt INTEGER,state TEXT,note TEXT)')
        db.executemany("INSERT INTO event VALUES (1,?,?,?,'')",[
            ('a',1,'running'),('a',1,'running'),('a',1,'waiting'),
            ('b',1,'running'),('b',1,'ready'),('b',2,'running'),('b',1,'ready'),
            ('standalone',1,'running'),('b',2,'blocked'),('b',2,'blocked'),
            ('a',1,'done'),('standalone',1,'done')])
        queries=[]
        db.set_trace_callback(queries.append)
        self.assertEqual(ledger.lease_history(db),(2,{'batch':1}))
        self.assertEqual(len(queries),1)

    def test_tagged_replay_is_one_query_and_does_not_read_notes(self):
        work=self.flow('batch',6)
        for ticket in work.claim_many(6):work.finish(ticket,Result({}))
        queries=[]
        intervals=[]
        with ledger.snapshot(self.db) as db:
            db.set_trace_callback(queries.append)
            def count(key,attempt,state,at,held,models):
                intervals.append((held,models))
            self.assertEqual(ledger.lease_history(db,observe=count,tagged=True),(6,{'batch':6}))
        self.assertEqual(max(intervals),(6,0))
        self.assertEqual(len(queries),1)
        self.assertNotIn('note',queries[0])

    def test_marker_failure_rolls_back_the_entire_claim(self):
        group=Flow(self.db,'batch','a'*40,'b'*40,{'task':Action(lambda _:Result({}),remote=True)},
                   window=self.window)
        group.add([Spec('one','task')])
        with group.transaction() as db:
            db.execute("""CREATE TRIGGER stop BEFORE INSERT ON flow_lease_kind
                          BEGIN SELECT RAISE(ABORT,'marker write failed'); END""")
        with self.assertRaises(sqlite3.IntegrityError):group.claim()
        with ledger.snapshot(self.db) as db:
            self.assertEqual(tuple(db.execute('SELECT state,attempt FROM job').fetchone()),('ready',0))
            for table in ('flow_remote','flow_lease_kind','flow_deadline'):
                self.assertIsNone(db.execute('SELECT 1 FROM '+table).fetchone())
            self.assertIsNone(db.execute("SELECT 1 FROM event WHERE state='running'").fetchone())

    def test_public_snapshot_separates_model_intervals_and_accepts_old_reports(self):
        self.flow('queued')
        rows=[dict(model=m,begin=1,end=2,slot=i) for i,m in enumerate([provider.MODEL,'elsewhere'])]
        (self.root/'usage.jsonl').write_text('\n'.join(map(json.dumps,rows)))
        data=dict(self.report(),catalog=[])
        view=public(data)
        self.assertEqual((view['lease_peak'],view['groups'][0]['lease_peak']),(0,0))
        self.assertEqual((view['timing']['peak'],view['provider']['timing']['peak']),(2,1))
        self.assertNotIn('lease_peak',view['groups'][0]['nodes'][0])
        del data['lease_peak'],data['groups'][0]['lease_peak']
        legacy=public(data)
        self.assertIsNone(legacy.get('lease_peak'))
        self.assertIsNone(legacy['groups'][0].get('lease_peak'))

    def test_call_windows_share_half_open_events_and_accumulate_separate_peaks(self):
        self.flow('queued')
        model=provider.MODEL
        rows=[dict(begin=a,end=b,model=m,slot=i,outcome=outcome)
              for i,(a,b,m,outcome) in enumerate([
                  (9,10,model,'error'),(0,1,'elsewhere','json'),
                  (2,6,model,'json'),(3,4,model,'error'),
                  (4,5,model,'json'),(8,11,model,'json'),
                  (12,14,'elsewhere','json'),(3,4,'elsewhere','json'),
                  (15,15.1,model,'error')])]
        (self.root/'usage.jsonl').write_text('\n'.join(map(json.dumps,rows)))
        data=dict(self.report(),catalog=[])
        view=public(data)
        for raw,projected,calls,peak,window,busy,mean,at_peak in (
                (data,view,8,3,14,10,1,1),
                (data['provider'],view['provider'],5,2,9,7,10/9,3)):
            stats=raw['timing']
            self.assertEqual((stats['calls'],stats['peak'],stats['slots']),(calls,peak,calls))
            self.assertEqual(stats['outcomes']['error'],2)
            self.assertEqual(stats['window_seconds'],window)
            self.assertEqual(stats['busy_seconds'],busy)
            self.assertEqual(stats['idle_seconds'],window-busy)
            self.assertEqual(stats['longest_gap_seconds'],2)
            self.assertAlmostEqual(stats['busy_percent'],100*busy/window)
            self.assertAlmostEqual(stats['mean_active'],mean)
            self.assertEqual(stats['peak_seconds'],at_peak)
            self.assertEqual(projected['timing'],{key:stats[key] for key in (
                'calls','peak','slots','p50','p95','window_seconds','busy_seconds',
                'idle_seconds','longest_gap_seconds','busy_percent','mean_active','peak_seconds')})
        self.assertEqual((data['timing']['p50'],data['timing']['p95'],data['timing']['longest']),(1,4,4))
        self.assertEqual(data['provider']['timing']['p50'],1)

    def test_other_model_can_fill_a_gap_without_inflating_the_peak(self):
        calls=[(6,7,0,'error','m',None),(1,3,0,'json','m',None),(3,6,1,'json','other',None)]
        for model,gap,percent in ((None,0,100),('m',3,50)):
            stats=ledger.call_stats(calls,model)
            self.assertEqual(stats['peak'],1)
            self.assertEqual(stats['idle_seconds'],gap)
            self.assertEqual(stats['longest_gap_seconds'],gap)
            self.assertEqual(stats['busy_percent'],percent)

    def test_cli_distinguishes_no_gap_from_missing_legacy_metrics(self):
        from cli import print_timing
        from contextlib import redirect_stdout
        from io import StringIO
        with redirect_stdout(StringIO()) as output:
            print_timing('old',{'calls':1})
            print_timing('current',ledger.call_stats([(1,2,0,'json','m',None)]))
        self.assertIn('累计空档 — 最长空档 — 忙碌占比 —',output.getvalue())
        self.assertIn('累计空档 0 秒 最长空档 0 秒 忙碌占比 100%',output.getvalue())

    def test_empty_call_windows_and_legacy_projection_do_not_imply_zero(self):
        self.flow('queued')
        data=dict(self.report(),catalog=[])
        fields=('window_seconds','busy_seconds','idle_seconds','longest_gap_seconds',
                'busy_percent','mean_active','peak_seconds')
        view=public(data)
        for raw,projected in ((data,view),(data['provider'],view['provider'])):
            stats=raw['timing']
            self.assertEqual((stats['calls'],stats['peak']),(0,0))
            for key in fields:
                self.assertIsNone(stats[key])
                self.assertIsNone(projected['timing'][key])
                del stats[key]
            stats.update(calls=1,peak=1,private='PRIVATE_REPLY')
        legacy=public(data)
        for source in (legacy,legacy['provider']):
            self.assertEqual(source['timing']['peak'],1)
            self.assertTrue(set(fields).isdisjoint(source['timing']))
            self.assertNotIn('private',source['timing'])
        self.assertNotIn('PRIVATE_REPLY',page(data))

    def test_short_token_usage_and_observation_keep_their_original_scope(self):
        counts=dict(input_tokens=3,output_tokens=2)
        calls=[(1,1.1,0,'json','m',counts),(2,2.2,1,'error','m',{}),
               (3,5,2,'json','m',None),(6,7,3,'json','other',counts)]
        observed=[]
        stats=ledger.call_stats(iter(calls),'m',codex_only=True,observe=observed.append)
        self.assertEqual(observed,[(2,2.2-2)])
        self.assertEqual((stats['calls'],stats['peak'],stats['outcomes']),(1,1,{'error':1}))
        self.assertEqual(stats['codex_tokens'],dict(measured=1,missing=1,
            totals=dict(input_tokens=3,output_tokens=2,total_tokens=5)))
        for key in ('window_seconds','busy_seconds','peak_seconds'):
            self.assertAlmostEqual(stats[key],.2)
        self.assertEqual(stats['mean_active'],1)
        short=ledger.call_stats(calls[:1])
        self.assertEqual(short['codex_tokens']['measured'],1)
        self.assertEqual(short['calls'],0)
        for key in ('window_seconds','busy_seconds','idle_seconds','longest_gap_seconds',
                    'busy_percent','mean_active','peak_seconds'):
            self.assertIsNone(short[key])
