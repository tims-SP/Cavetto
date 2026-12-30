"""Verify conservative retention and the read-only completed field path."""
from pathlib import Path
from contextlib import nullcontext
import sqlite3,json,unittest,tempfile,os
from unittest.mock import patch,Mock
from graph import Halt,identity
from station import replayable,Plan
from agents import digest
from ledger import snapshot
from field_intake import make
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
        self.p=Plan('field','c'*40,topics=['M1-SAVE'],base='a'*40)
        self.parent=Mock()
        self.reg=Mock(db=self.db)
        self.reg.load.return_value=self.p
        self.owner=Foreground(self.parent)
        self.owner.owned['field']=(self.p,'stamp')
        self.c=c=sqlite3.connect(self.db,isolation_level=None)
        self.addCleanup(c.close)
        c.executescript("""
        CREATE TABLE flow_plan(name,spec,stamp);
        CREATE TABLE flow_run(name,revision,base,state);
        CREATE TABLE flow_edge(source,child);
        CREATE TABLE flow_node(run,id);
        CREATE TABLE job(id,role,state,result);
        INSERT INTO flow_node VALUES('field',1),('field',2),('assess',3);
        INSERT INTO job VALUES(1,'measure','done','{}'),(2,'aggregate','done','{"failed":[],"skipped":[]}'),(3,'assess','done','{}');
        INSERT INTO flow_edge VALUES('field','assess');
        """)
        self.declare(self.p)
        self.declare(make('assess', self.p))
        self.summary=self.proof('field/summary')
        self.result(1,evidence=self.proof('field/measure'))
        self.result(2,failed=[],skipped=[],evidence=self.summary)
        self.result(3,evidence=self.summary,**self.receipt('assess'))
        c.executemany("INSERT INTO flow_run VALUES(?,?,?,'open')",[(name,self.p.revision,self.p.base) for name in ('field','assess')])

    def declare(self,p):
        self.c.execute("INSERT INTO flow_plan VALUES(?,?,?)",(p.name,p.record(),identity(p.record())))

    def proof(self,name):
        path=self.root/'logs'/name
        path.parent.mkdir(parents=True,exist_ok=True)
        path.write_text(name)
        return dict(path=str(path.relative_to(self.root)),sha256=digest(path.read_bytes()))

    def receipt(self,name):
        proof=self.proof('flow-artifacts/'+name+'/'+'f'*32+'.json')
        return dict(receipt=proof['path'],sha256=proof['sha256'])

    def result(self,key,**data):
        self.c.execute('UPDATE job SET result=? WHERE id=?',(json.dumps(data),key))

    def proposal(self):
        self.declare(Plan('draft',self.p.revision,'proposals',base=self.p.base,
                          observation='field',topics=['M1-SAVE'],contract='a'*64))
        self.c.execute("INSERT INTO flow_run VALUES('draft',?,?,'open')",(self.p.revision,self.p.base))
        self.c.execute("INSERT INTO flow_node VALUES('draft',4)")
        self.c.execute("INSERT INTO job VALUES(4,'develop','done',NULL)")
        self.result(4,meta=self.proof('flow-artifacts/draft/'+'f'*32+'.meta.json'),**self.receipt('draft'))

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
        self.declare(Plan('routes',self.p.revision,'routes',base=self.p.base,
                          observation='field',topics=['M1-SAVE'],contract='a'*64))
        self.assertFalse(eligible(self.c,self.p))
        self.c.execute("DELETE FROM flow_plan WHERE name='routes'")
        self.c.execute("UPDATE job SET state='running' WHERE id=3")
        self.assertFalse(eligible(self.c,self.p))
        self.c.execute('DELETE FROM flow_edge')
        self.assertFalse(eligible(self.c,self.p))
    def test_missing_result_or_other_revision_never_retires(self):
        self.proposal()
        for name in ('field','assess','draft'):
            for assignment in ("revision='other'", "base='other'"):
                with self.subTest(name=name,assignment=assignment):
                    self.c.execute('SAVEPOINT old')
                    self.c.execute('UPDATE flow_run SET '+assignment+' WHERE name=?',(name,))
                    allowed=eligible(self.c,self.p)
                    self.c.execute('ROLLBACK TO old')
                    self.assertFalse(allowed)
        for index in (3,4):
            for invalid in (None,'{}','null'):
                with self.subTest(index=index,invalid=invalid):
                    self.c.execute('SAVEPOINT old')
                    self.c.execute('UPDATE job SET result=? WHERE id=?',(invalid,index))
                    allowed=eligible(self.c,self.p)
                    self.c.execute('ROLLBACK TO old')
                    self.assertFalse(allowed)

    def test_review_needs_its_own_receipt_and_the_original_certificate(self):
        for data in [dict(evidence=self.summary),dict(evidence=self.proof('other/summary'),**self.receipt('assess')),
                     dict(evidence=self.summary,**self.receipt('other'))]:
            with self.subTest(fields=tuple(data)):
                self.result(3,**data)
                self.assertFalse(eligible(self.c,self.p))

    def test_proposal_result_needs_its_own_metadata(self):
        self.proposal()
        self.assertTrue(eligible(self.c,self.p))
        self.result(4,**self.receipt('draft'))
        self.assertFalse(eligible(self.c,self.p))
        self.result(4,meta=self.proof('other/answer.meta.json'),**self.receipt('draft'))
        self.assertFalse(eligible(self.c,self.p))

    def test_other_direct_successors_need_results_and_a_matching_declaration(self):
        self.declare(Plan('more',self.p.revision,base=self.p.base,after=['field']))
        self.c.execute("INSERT INTO flow_edge VALUES('field','more')")
        self.c.execute("INSERT INTO flow_run VALUES('more',?,?,'open')",(self.p.revision,self.p.base))
        self.c.execute("INSERT INTO flow_node VALUES('more',4)")
        self.c.execute("INSERT INTO job VALUES(4,'measure','done',NULL)")
        self.assertFalse(eligible(self.c,self.p))
        self.result(4,evidence=self.proof('more/test'))
        self.assertTrue(eligible(self.c,self.p))
        self.c.execute("UPDATE flow_plan SET stamp='changed' WHERE name='more'")
        self.assertRaises(Halt,eligible,self.c,self.p)

    def test_a_sibling_cannot_supply_a_missing_independent_receipt(self):
        self.c.execute("INSERT INTO flow_node VALUES('assess',4)")
        self.c.execute("INSERT INTO job VALUES(4,'refute','done',NULL)")
        self.result(4,evidence=self.summary,**self.receipt('assess'))
        self.assertFalse(eligible(self.c,self.p))

    def disposable(self):
        # Exercise the real foreground and lock-time gates. Nothing is deleted.
        target=self.root/'verified'/'field'
        for sub in (target,target/'tools/node-compat'):
            (sub/'node_modules').mkdir(parents=True)
            (sub/'node_modules'/'.package-lock.json').write_text('{}')
            (sub/'package-lock.json').write_text('{}')
        marker=self.root/'plans'/'field'/'npm-deps'
        marker.parent.mkdir(parents=True)
        marker.write_text(identity([self.p.revision,digest(b'{}'),digest(b'{}')]))
        self.owner.owned['field']=(self.p,stamp(target))
        self.enterContext(patch('reclaim.I',self.root))
        self.enterContext(patch('ledger.I',self.root))
        self.enterContext(patch('reclaim.DB',self.db))
        self.enterContext(patch('reclaim.snapshot',side_effect=lambda:snapshot(self.db)))
        self.enterContext(patch('reclaim.exclusive',side_effect=lambda _:nullcontext()))
        self.enterContext(patch('reclaim.git',side_effect=lambda _,cmd,*args:self.p.revision if cmd=='rev-parse' else ''))
        self.enterContext(patch('reclaim.sp.run',return_value=Mock(returncode=1)))
        self.enterContext(patch('station.nodes'))
        return self.enterContext(patch('reclaim.shutil.rmtree'))

    def test_bad_receipt_never_retires(self):
        retire=self.disposable()
        with patch('station.audit_proofs',return_value={'passed':False}):
            self.owner.sweep(self.reg,['field'])
        retire.assert_not_called()
        self.assertEqual(self.owner.results['field'],'kept-Halt')

    def test_changed_proposal_proof_never_retires(self):
        self.proposal()
        retire=self.disposable()
        (self.root/self.receipt('draft')['receipt']).write_text('changed')
        self.owner.sweep(self.reg,['field'])
        retire.assert_not_called()
        self.assertEqual(self.owner.results['field'],'kept-Halt')

    def test_changed_review_file_keeps_the_install_even_with_a_valid_summary(self):
        retire=self.disposable()
        (self.root/self.receipt('assess')['receipt']).write_text('changed')
        self.owner.sweep(self.reg,['field'])
        retire.assert_not_called()
        self.assertEqual(self.owner.results['field'],'kept-Halt')

    def test_recheck_after_acquiring_locks_keeps_a_late_observer(self):
        retire=self.disposable()
        def lock(name):
            if name=='checkout-field':
                self.proposal()
                self.c.execute("UPDATE job SET state='running',result=NULL WHERE id=4")
            return nullcontext()
        with patch('reclaim.exclusive',side_effect=lock):
            self.owner.sweep(self.reg,['field'])
        retire.assert_not_called()
        self.assertEqual(self.owner.results['field'],'kept-Halt')

    def test_changed_completed_result_during_verification_is_not_the_checked_snapshot(self):
        from station import audit_proofs
        retire=self.disposable()
        def verify(name,db):
            answer=audit_proofs(name,db)
            if name=='assess':
                self.result(3,evidence=self.summary,changed=True,**self.receipt('assess'))
            return answer
        with patch('station.audit_proofs',side_effect=verify):
            self.owner.sweep(self.reg,['field'])
        retire.assert_not_called()
        self.assertEqual(self.owner.results['field'],'kept-Halt')

    def test_all_current_receipts_allow_both_private_installs(self):
        self.proposal()
        self.declare(Plan('routes',self.p.revision,'routes',base=self.p.base,
                          observation='field',topics=['M1-SAVE'],contract='a'*64))
        self.c.execute("INSERT INTO flow_run VALUES('routes',?,?,'open')",(self.p.revision,self.p.base))
        self.c.execute("INSERT INTO flow_node VALUES('routes',5)")
        self.c.execute("INSERT INTO job VALUES(5,'assign','done',NULL)")
        self.result(5,**self.receipt('routes'))
        retire=self.disposable()
        with patch('builtins.print'):
            self.owner.sweep(self.reg,['field'])
        self.assertEqual(self.owner.results['field'],'retired')
        self.assertEqual(retire.call_count,2)
    def test_session_only_attempts_its_own_completed_checkouts_once(self):
        with patch('reclaim.reclaim') as retire:
            self.owner.sweep(self.reg,['other'])
            retire.assert_not_called()
            self.owner.sweep(self.reg,['field'])
            self.owner.sweep(self.reg,['field'])
            retire.assert_called_once_with('field',delivered=False,expected_stamp='stamp',expected_runs=eligible(self.c,self.p))
    def test_failed_recheck_keeps_cache_and_independent_work(self):
        self.parent.run.return_value=(('other',),{})
        with patch('reclaim.reclaim',side_effect=Halt('changed')):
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
