"""Lease replay uses a private queue, without a provider or live project state."""
import json,sqlite3,tempfile,unittest
from pathlib import Path
from unittest.mock import patch

import ledger
from capacity import ProviderPaused,ProviderWindow
from dashboard import public
from graph import Action,Flow,Result,Spec
from model_session import provider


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
