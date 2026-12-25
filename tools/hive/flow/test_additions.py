"""Exercise real git boundaries without reading or editing product worktrees."""
import subprocess as sp, tempfile, unittest
from pathlib import Path
from types import SimpleNamespace as NS
from unittest.mock import patch
from additions import ModuleDelivery,register,scan,creates,check_before
from graph import Halt,identity
from agents import git
from reader_checks import legacy
from reader_session import F

ROOT='crates/runner/src/widget/'
OLD=ROOT+'mod.rs'
NEW=(ROOT+'input.rs',ROOT+'view.rs')

class ModuleTest(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.main=Path(temp.name).resolve()/'product'
        self.stage=self.main.parent/'trial'
        self.main.mkdir()
        self.run_git('init','-q')
        self.run_git('config','user.name','Fixture')
        self.run_git('config','user.email','isolated@example.invalid')
        self.run_git('config','core.hooksPath','/dev/null')
        self.run_git('config','commit.gpgsign','false')
        (self.main/ROOT).mkdir(parents=True)
        (self.main/OLD).write_text('// widget\n')
        (self.main/'.gitignore').write_text('ignored.rs\n')
        self.run_git('add','.')
        self.run_git('commit','-qm','start')
        self.rev=git(self.main,'rev-parse','HEAD')
        self.run_git('worktree','add','--quiet','--detach',str(self.stage),self.rev)
        self.original={OLD:'// widget\n',**dict.fromkeys(NEW,'')}
    def run_git(self,*args,data=None):
        return sp.check_output(['git',*args],cwd=self.main,input=data)
    def test_module_lifecycle(self):
        candidate=ModuleDelivery.__new__(ModuleDelivery)
        candidate.stage=self.stage
        candidate.folder=self.main.parent
        candidate.revision=self.rev
        candidate.original=self.original
        candidate.paths=set(self.original)
        candidate.created=NEW
        content={OLD:'mod input;\nmod view;\n',NEW[0]:'// input\n',NEW[1]:'// view\n'}
        candidate.r=NS(transform=lambda *_: content)
        ctx=NS(alive=lambda:True,inputs={'develop':{'decision':{},'content':identity(content)}},token='sample')
        candidate.assert_scope(ctx)
        with patch('additions.receipt',side_effect=Halt('unverified')):
            with self.assertRaises(Halt):candidate.candidate(ctx)
        self.assertFalse((self.stage/NEW[0]).exists())
        with patch('additions.receipt'),patch('delivery.receipt'),patch('delivery.proof',return_value={}):
            candidate.candidate(ctx)
        raw=(candidate.folder/'sample.patch').read_bytes()
        self.assertEqual(raw.count(b'new file mode 100644'),2)
        candidate.assert_scope(ctx,candidate.patch())
        self.assertEqual(git(self.stage,'diff','--cached','--name-only'),'')
        check_before(self.main,self.original,NEW)
        self.run_git('apply','--check','--index','-',data=raw)
        self.run_git('apply','--index','-',data=raw)
        self.assertEqual(raw,self.run_git('diff','--cached','--binary','HEAD'))
        self.run_git('commit','-qm','integrate','--only','--',*sorted(content))
        self.assertEqual(raw,self.run_git('diff','--binary',self.rev,'HEAD'))
        self.assertFalse(git(self.main,'status','--porcelain'))
        with self.assertRaises(Halt):check_before(self.main,self.original,NEW)
    def test_declaration(self):
        for files in [(),(OLD,),NEW*2,('apps/a.rs',),('../x.rs',),(ROOT+'../x.rs',),(ROOT+'file.py',),[NEW[0]],(None,)]:
            with self.subTest(files=files),self.assertRaises(Halt):creates(NS(PATHS=(OLD,),CREATES=files))
        self.assertEqual(creates(NS(PATHS=(OLD,),CREATES=NEW)),NEW)
    def test_refuse_new_path_if_conflict_or_ignored(self):
        for files in [(OLD,),(ROOT+'ignored.rs',),(ROOT+'missing/x.rs',)]:
            with self.assertRaises(Halt):register(self.stage,self.rev,files)
        (self.stage/NEW[1]).write_text('// user pending\n')
        with self.assertRaises(Halt):register(self.stage,self.rev,NEW)
        self.assertFalse((self.stage/NEW[0]).exists())
        self.assertEqual((self.stage/NEW[1]).read_text(),'// user pending\n')
    def test_symbolic_link_and_unexpected_local_change(self):
        (self.main/NEW[0]).symlink_to('absent.rs')
        with self.assertRaises(Halt):check_before(self.main,self.original,NEW)
        (self.stage/NEW[0]).symlink_to('absent.rs')
        with self.assertRaises(Halt):register(self.stage,self.rev,NEW)
        (self.stage/NEW[0]).unlink()
        (self.stage/OLD).write_text('// changed\n')
        with self.assertRaises(Halt):register(self.stage,self.rev,NEW)
        with self.assertRaises(Halt):check_before(self.stage,self.original,NEW)
    def test_interruption_and_staged_edit(self):
        with self.assertRaises(Halt):register(self.main,self.rev,NEW)
        register(self.stage,self.rev,NEW[:1])
        with self.assertRaises(Halt):register(self.stage,self.rev,NEW)
        self.assertFalse((self.stage/NEW[1]).exists())
        sp.check_call(['git','add','--',NEW[0]],cwd=self.stage)
        with self.assertRaises(Halt):register(self.stage,self.rev,NEW[:1])
    def test_only_targeted_reviews_removed(self):
        old=''.join('review REVIEW-LEGACY-Reader '+F+':'+str(i)+' finding\n' for i in [40,41,102])
        other='review REVIEW-LEGACY-Reader crates/other.rs:10 finding\n'
        self.assertEqual(legacy(old+other,other),{'resolved':3,'unchanged':1})
        for unexpected in ['',other*2,old+other,other.replace('10','11')]:
            with self.assertRaises(Halt):legacy(old+other,unexpected)
