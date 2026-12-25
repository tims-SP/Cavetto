"""Concurrent coordinators must not create duplicate work or issue partial tickets."""
import tempfile,unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from dataclasses import replace
from frontier import occupied,choose,pairs,reserve,Halt,CASES
from station import Registry,Plan
from ledger import snapshot

class Frontier(unittest.TestCase):
    def setUp(self):
        root=tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.path=Path(root.name)/'jobs'
        self.registry=Registry(self.path)
        self.base='5'*40
        self.rev='6'*40
        self.rows=[dict(id=k,risk=r,unlocks=range(n),critical=p,downstream=3,ready=ready) for k,r,n,p,ready in (
            ('M1-CI',5,0,1,'ready'),('M1-SAVE',5,2,1,'ready'),('M1-SHELL',4,7,1,'ready'),
            ('M0-OTHER',4,0,2,'ready'),('M5-SIGN',5,1,1,'dependencies'))]
    def groups(self):
        return list(pairs(self.rev,self.base,choose(self.rows,{},width=1,groups=3)))
    def admit(self,plans):
        return reserve(self.registry,self.rev,self.base,plans)
    def test_risk_and_real_unlocks(self):
        d=choose(self.rows,{},width=2,groups=2)
        self.assertEqual([g['topics'] for g in d['batches']],[['M1-SAVE'],['M1-CI']])
        self.assertEqual(d['remaining'],['M1-SHELL'])
        self.assertEqual(d['held'],{'M5-SIGN':'dependencies'})
        self.assertEqual(d['unregistered'],['M0-OTHER'])
        self.assertEqual(d['batches'][0]['cases'],sum(t=='M1-SAVE' for t,*_ in CASES.values()))
    def test_invalid_limits_or_unknown_topic(self):
        for kw in ({'groups':5},{'width':True},{'width':0},{'topics':['M8-NO']}):
            with self.subTest(**kw),self.assertRaises(ValueError):choose(self.rows,{},**kw)
    def test_atomic_conflict(self):
        plans=self.groups()
        self.registry.put(Plan(plans[-1][1].name,self.rev,'focus',base=self.base))
        with self.assertRaises(Halt):self.admit(plans)
        with snapshot(self.path) as c:
            self.assertFalse(occupied(c,self.rev,self.base))
            self.assertEqual(c.execute('SELECT count(*) FROM flow_edge').fetchone()[0],0)
    def test_one_success_per_revision(self):
        groups=self.groups()
        def act(_):
            try:return len(self.admit(groups))
            except Halt:return 0
        with ThreadPoolExecutor(4) as pool:self.assertEqual(sorted(pool.map(act,range(4))),[0,0,0,6])
        with snapshot(self.path) as c:
            owners=occupied(c,self.rev,self.base)
            self.assertFalse(occupied(c,'4'*40,self.base))
        self.assertEqual(set(owners),{'M1-CI','M1-SAVE','M1-SHELL'})
        self.assertFalse(choose(self.rows,owners)['batches'])
        self.assertEqual(set(self.registry.pending()),{f.name for f,r in groups})
        for f,r in groups:
            self.assertEqual(self.registry.blocked()[r.name],{f.name:'pending'})
            with self.assertRaises(Halt):self.registry.load(r.name)
    def test_altered_scope_rejected(self):
        f,r=self.groups()[0]
        for fake in (replace(r,topics=('M1-SHELL',)),replace(r,base='8'*40),replace(r,contract='1'*64)):
            with self.assertRaises(Halt):self.admit([(f,fake)])
    def test_all_topics_reserved_no_implied_credit(self):
        self.registry.put(Plan('all-cases',self.rev,base=self.base))
        with snapshot(self.path) as c:d=choose(self.rows,occupied(c,self.rev,self.base))
        self.assertEqual(d['reserved']['M1-CI'],['all-cases'])
        self.assertEqual(d['held']['M5-SIGN'],'dependencies')
        self.assertFalse(d['batches'])
    def test_digest_drift_is_fatal(self):
        self.admit(self.groups())
        with self.registry.pool.transaction() as c:c.execute("UPDATE flow_plan SET stamp='bad'")
        with snapshot(self.path) as c,self.assertRaises(Halt):occupied(c,self.rev,self.base)
    def test_two_processes_cannot_spend_the_same_capacity(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        from frontier import CHECKOUT_MIB,HEADROOM_MIB,MIB
        one=SimpleNamespace(free=(HEADROOM_MIB+CHECKOUT_MIB)*MIB)
        def run(group):
            cap={}
            added=reserve(self.registry,self.rev,self.base,[group],capacity=cap)
            return len(added),cap['reserved'],cap['admitted']
        with patch('tree_paths.shutil.disk_usage',return_value=one),ThreadPoolExecutor(2) as pool:
            self.assertEqual(sorted(pool.map(run,self.groups()[:2])),[(0,1,0),(2,0,1)])
        self.assertEqual(len(self.registry.pending()),1)
        self.assertEqual(len(self.registry.blocked()),1)

    def test_resize_and_retry_without_partial_pairs(self):
        from unittest.mock import patch
        from types import SimpleNamespace
        from frontier import CHECKOUT_MIB,HEADROOM_MIB,MIB
        groups=self.groups()
        def space(n,after=0):
            available=SimpleNamespace(free=(HEADROOM_MIB+n*CHECKOUT_MIB)*MIB-1)
            cap={}
            with patch('tree_paths.shutil.disk_usage',return_value=available):
                result=reserve(self.registry,self.rev,self.base,groups[after:],capacity=cap)
            return cap['admitted'],len(result)
        self.assertEqual(space(1),(0,0))
        self.assertEqual(space(3),(2,4))
        self.assertEqual(space(3,2),(0,0))
        self.assertEqual(space(4,2),(1,2))
        self.assertEqual(len(self.registry.pending()),3)

    def test_linux_follows_registered_cases_for_both_producers(self):
        from platform_choice import linux_needed
        self.assertTrue(linux_needed(('M1-DISPLAY','M1-RUNE','M1-PAINT')))
        self.assertTrue(linux_needed(('M1-INSTALL',)))
        self.assertFalse(linux_needed(('M1-PAINT','M1-RUNE')))
        rows=[dict(self.rows[0],id='M1-DISPLAY')]
        self.assertTrue(choose(rows,{})['batches'][0]['linux'])
        self.assertFalse(choose(rows,{},linux=False)['batches'][0]['linux'])


    def test_external_delivery_and_returned_installation_consume_storage(self):
        from frontier import disk_budget
        root=self.path.parent
        p=Plan('registered-delivery',self.rev,mode='delivery',base=self.base,contract='a'*64)
        self.registry.put(p)
        task=root/'plans'/p.name
        task.mkdir(parents=True)
        (task/'npm-deps').write_text('previous installation')
        folder=root/'verified'/p.name
        with snapshot(self.path) as c:
            self.assertEqual(disk_budget(c,1,root)['reserved'],1)
            (folder/'node_modules').mkdir(parents=True)
            self.assertEqual(disk_budget(c,1,root)['reserved'],1)
            (folder/'tools/node-compat/node_modules').mkdir(parents=True)
            self.assertEqual(disk_budget(c,1,root)['reserved'],0)
