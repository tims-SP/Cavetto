"""Verify conservative retention and the read-only completed field path."""
from pathlib import Path
import sqlite3,json,unittest,tempfile,os
from types import SimpleNamespace as Item
from unittest.mock import patch,Mock
from graph import Halt
from station import replayable
from dependency_cache import FOLDERS,stamp,eligible,Foreground

class CacheTests(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name).resolve()
        for k in FOLDERS:
            folder=self.root/k
            folder.mkdir(parents=True)
            (folder/'.package-lock.json').write_text('{}')
        self.db=self.root/'queue'
        self.p=Item(name='field',mode='test',revision='c'*40,base='a'*40)
        self.p.record=lambda:'sealed'
        self.parent=Mock()
        self.reg=Mock(db=self.db)
        self.reg.load.return_value=self.p
        self.owner=Foreground(self.parent)
        self.owner.owned['field']=(self.p,'stamp')
        self.c=c=sqlite3.connect(self.db,isolation_level=None)
        self.addCleanup(c.close)
        c.executescript("""
        CREATE TABLE flow_plan(name,spec);
        CREATE TABLE flow_run(name,revision,base,state);
        CREATE TABLE flow_edge(source,child);
        CREATE TABLE flow_node(run,id);
        CREATE TABLE job(id,role,state,result);
        INSERT INTO flow_node VALUES('field',1),('field',2),('assess',3);
        INSERT INTO job VALUES(1,'measure','done','{}'),(2,'aggregate','done','{"failed":[],"skipped":[]}'),(3,'assess','done','{}');
        INSERT INTO flow_edge VALUES('field','assess');
        INSERT INTO flow_plan VALUES('field','{"mode":"test"}'),('assess','{"mode":"assess"}');
        """)
        c.executemany("INSERT INTO flow_run VALUES(?,?,?,'open')",[(name,self.p.revision,self.p.base) for name in ('field','assess')])
    def test_external_link_is_not_followed(self):
        extra=self.root/'outside'
        extra.write_text('test')
        link=self.root/FOLDERS[0]/'dep'
        link.symlink_to(extra)
        original=stamp(self.root)
        extra.write_text('unrelated')
        self.assertEqual(stamp(self.root),original)
        link.unlink()
        self.assertNotEqual(stamp(self.root),original)
    def test_file_change_or_addition_is_kept(self):
        path=self.root/FOLDERS[1]/'entry'
        marker=stamp(self.root)
        path.write_text('local')
        self.assertNotEqual(marker,stamp(self.root))
        marker=stamp(self.root)
        alt=path.with_name('draft')
        alt.write_text('other')
        os.replace(alt,path)
        self.assertNotEqual(marker,stamp(self.root))
        path.unlink()
        path.symlink_to(self.root)
        self.assertNotEqual(stamp(self.root),marker)
    def test_swapped_lock_or_root_is_kept(self):
        lock=self.root/FOLDERS[0]/'.package-lock.json'
        lock.unlink()
        lock.symlink_to(self.root/'queue')
        with self.assertRaises(Halt):stamp(self.root)
    def test_internal_alias_and_replacement(self):
        path=self.root/FOLDERS[0]/'cli'
        path.write_text('bin')
        (path.parent/'platform').mkdir()
        alias=path.parent/'platform'/'bin'
        os.link(path,alias)
        original=stamp(self.root)
        self.assertEqual(original,stamp(self.root))
        alias.unlink()
        alias.write_text('bin')
        self.assertNotEqual(original,stamp(self.root))
    def test_external_alias_even_if_internal_pair_is_present(self):
        path=self.root/FOLDERS[0]/'cli'
        path.write_text('bin')
        os.link(path,path.with_name('bin'))
        os.link(path,self.root/'outside')
        with self.assertRaisesRegex(Halt,'outside installation'):stamp(self.root)
    def test_alias_between_two_installs_is_not_eligible(self):
        path=self.root/FOLDERS[0]/'cli'
        path.write_text('bin')
        os.link(path,self.root/FOLDERS[1]/'alias')
        with self.assertRaisesRegex(Halt,'outside installation'):stamp(self.root)
    def test_unusual_record_is_not_eligible(self):
        os.mkfifo(self.root/FOLDERS[0]/'pipe')
        with self.assertRaises(Halt):stamp(self.root)
    def test_failed_or_paused_case_never_retires(self):
        self.assertTrue(eligible(self.c,self.p))
        self.c.execute("UPDATE flow_run SET state='paused' WHERE name='assess'")
        self.assertFalse(eligible(self.c,self.p))
        self.c.execute("UPDATE flow_run SET state='open'")
        self.c.execute("UPDATE job SET result=? WHERE id=2",(json.dumps(dict(failed=['linux'],skipped=[])),))
        self.assertFalse(eligible(self.c,self.p))
    def test_unattached_or_incomplete_consumer(self):
        self.c.execute("INSERT INTO flow_plan VALUES('routes','{\"mode\":\"routes\",\"observation\":\"field\"}')")
        self.assertFalse(eligible(self.c,self.p))
        self.c.execute("DELETE FROM flow_plan WHERE name='routes'")
        self.c.execute("UPDATE job SET state='running' WHERE id=3")
        self.assertFalse(eligible(self.c,self.p))
        self.c.execute('DELETE FROM flow_edge')
        self.assertFalse(eligible(self.c,self.p))
    def test_bad_receipt_never_retires(self):
        with patch('station.audit_proofs',return_value={'passed':False}),patch('reclaim.reclaim') as retire:
            self.owner.sweep(self.reg,['field'])
            retire.assert_not_called()
            self.assertEqual(self.owner.results['field'],'kept-Halt')
    def test_session_only_attempts_its_own_completed_checkouts_once(self):
        with patch('station.audit_proofs',return_value={'passed':True}),patch('reclaim.reclaim') as retire:
            self.owner.sweep(self.reg,['other'])
            retire.assert_not_called()
            self.owner.sweep(self.reg,['field'])
            self.owner.sweep(self.reg,['field'])
            retire.assert_called_once_with('field',delivered=False,expected_stamp='stamp')
    def test_failed_recheck_keeps_cache_and_independent_work(self):
        self.parent.run.return_value=(('other',),{})
        with patch('station.audit_proofs',return_value={'passed':True}),patch('reclaim.reclaim',side_effect=Halt('changed')):
            self.assertEqual(self.owner.run(self.reg,['field'],{},discover=False,local_only=False),(('other',),{}))
            self.assertEqual(self.owner.results['field'],'kept-Halt')
    def test_replay_only_for_settled_matching_cases(self):
        self.assertTrue(replayable(self.p,self.db))
        for edit in ["state='ready'","state='blocked'","result=NULL"]:
            self.c.execute("UPDATE job SET "+edit+" WHERE id=1")
            self.assertFalse(replayable(self.p,self.db))
            self.c.execute("UPDATE job SET state='done',result='{}' WHERE id=1")
        self.c.execute("UPDATE flow_run SET revision='other'")
        self.assertFalse(replayable(self.p,self.db))
