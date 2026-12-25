import unittest, tempfile, json, hashlib
from pathlib import Path
from dataclasses import replace
from graph import Action,Flow,Spec,Result,Halt
from station import Registry, Plan
from rechecks import replacement
from ledger import snapshot

class SameVersion(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        self.db=self.root/'db'
        self.reg=Registry(self.db)
        self.p=Plan('original','e'*40,topics=('M1-PAINT',),base='d'*40)
        self.first=self.run_case(self.p)
        self.next=replace(self.p,name='host',linux=True)

    def run_case(self,p,*,bad=False,case='wayland',path='tools/tests/window.py',num=6):
        self.reg.put(p)
        where=self.root/'logs'/p.name
        where.mkdir(parents=True)
        def save(name,obj):
            target=where/name
            raw=json.dumps(obj).encode()
            target.write_bytes(raw)
            return {'path':str(target.relative_to(self.root)),'sha256':hashlib.sha256(raw).hexdigest()}
        def row(platform,status):
            return dict(case=case,platform=platform,tests=num,verdict=status,task=p.topics[0],path=path,
                        skips=int(status=='skipped'),exit=int(status=='failed'),evidence=save(platform,status))
        rows=[row('local','skipped')]
        if p.linux:rows.append(row('linux','failed' if bad else 'passed'))
        status=rows[-1]['verdict']
        payload=dict(counts={status:1},skipped=[case] if status=='skipped' else [],failed=[case] if bad else [],
            evidence=save('report',dict(revision=p.revision,base=p.base,cases={case:rows},outcomes={case:status})))
        pool=Flow(self.db,p.name,p.revision,p.base,{'aggregate':Action(lambda _:Result(payload))})
        pool.add([Spec('summary','aggregate')])
        pool.run()
        return payload

    def resolver(self):
        with snapshot(self.db) as c:return replacement(c,'original',self.first,self.root)

    def test_later_same_suite_retains_first_observation(self):
        self.assertIsNone(self.resolver())
        self.run_case(self.next)
        self.assertEqual(self.resolver(),'host')
        self.assertEqual(self.first['skipped'],['wayland'])
        (self.root/'logs/host/linux').write_text('corrupt')
        self.assertIsNone(self.resolver())

    def test_no_credit_for_failure_reduced_scope_or_revision_drift(self):
        bad=[dict(bad=True),dict(num=5),dict(case='paint'),dict(path='other.py')]
        for i,params in enumerate(bad):
            self.run_case(replace(self.next,name='s'+str(i)),**params)
            self.assertIsNone(self.resolver())
        for field in [dict(base='f'*40),dict(revision='f'*40),dict(topics=('M1-OTHER',))]:
            self.run_case(replace(self.next,name='diff-'+next(iter(field)),**field))
            self.assertIsNone(self.resolver())

    def test_refuse_missing_or_disabled_evidence(self):
        self.run_case(self.next)
        (self.root/'logs/original/local').unlink()
        self.assertIsNone(self.resolver())
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE flow_run SET state='paused' WHERE name='host'")
        self.assertIsNone(self.resolver())
