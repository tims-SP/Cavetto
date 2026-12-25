"""Automatic preparation must respect ownership, a moving product and interrupted setup."""
import json,tempfile,unittest
from pathlib import Path
from unittest.mock import patch,Mock
from types import SimpleNamespace as NS
import delivery_setup as setup
from graph import Halt

class SetupTest(unittest.TestCase):
    def setUp(self):
        t=tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.root=Path(t.name).resolve()
        for d in ('plans','verified','locks'):(self.root/d).mkdir()
        self.p=NS(mode='delivery',revision='1'*40,base='2'*40,name='candidate-one',contract='abc')
        self.e=NS(source=NS(REV=self.p.revision,PATHS=('crates/example/src/lib.rs',),CREATES=('crates/example/src/view.rs',)),
            revision=self.p.revision,origin='',fingerprint=lambda:'abc')
        self.calls=[]
        self.target=self.root/'verified'/self.p.name
        self.stamp=self.root/'plans'/self.p.name/'delivery-input.json'
        def checkout(name,rev):
            self.calls.append('checkout')
            (self.target/'node_modules').mkdir(exist_ok=True,parents=True)
            return self.target
        def prep(p,repo,key,paths):
            self.calls.append(key)
            self.assertEqual(set(paths),set(self.e.source.PATHS+self.e.source.CREATES))
            (self.root/'plans'/key).mkdir(exist_ok=True)
        def git(repo,*args):
            return {'rev-parse':self.p.revision,'status':'','branch':'iterate/20261224-resume'}[args[0]]
        self.install(patch.multiple(setup,I=self.root,N=self.root/'product',checkout=checkout,git=git,
            prepare_one=prep,complete=lambda d,p:d.is_dir()))
        self.install(patch('workshop.I',self.root))
        self.install(patch('delivery_setup.shutil.disk_usage',return_value=NS(free=2**31)))
    def install(self,m):
        self.addCleanup(m.stop)
        return m.start()
    def test_full_lifecycle(self):
        self.assertEqual(setup.prepare(self.p,self.e),self.target)
        self.assertEqual(self.calls,['candidate-one-master','checkout','candidate-one-worker'])
        self.assertEqual(json.loads(self.stamp.read_text())['parent'],self.p.revision)
        self.calls.clear()
        self.assertEqual(setup.prepare(self.p,self.e),self.target)
        self.assertFalse(self.calls)
        self.stamp.write_text('{}')
        with self.assertRaises(Halt):setup.prepare(self.p,self.e)
    def test_recover_if_first_attempt_interrupted(self):
        with patch('delivery_setup.checkout',side_effect=TimeoutError):
            with self.assertRaises(TimeoutError):setup.prepare(self.p,self.e)
        self.assertTrue(self.stamp.is_file())
        self.assertFalse(self.target.exists())
        self.assertEqual(setup.prepare(self.p,self.e),self.target)
    def test_foreign_checkout(self):
        self.target.mkdir()
        with self.assertRaises(Halt):setup.prepare(self.p,self.e)
        self.assertFalse(self.stamp.exists())
    def test_check_revision_again_after_preflight(self):
        with patch('delivery_setup.product',side_effect=[None,None,Halt('moved')]):
            with self.assertRaises(Halt):setup.prepare(self.p,self.e)
        self.assertEqual(self.calls,['candidate-one-master'])
        self.assertFalse(self.target.exists())
    def test_disk_pressure_is_recoverable(self):
        with patch('delivery_setup.shutil.disk_usage',return_value=NS(free=1)):
            with self.assertRaises(Halt):setup.prepare(self.p,self.e)
        self.assertFalse(self.calls)
        self.assertEqual(setup.prepare(self.p,self.e),self.target)
    def test_reject_unregistered_files(self):
        self.e.source.CREATES=('crates/example/src/lib.rs',)
        with self.assertRaises(Halt):setup.prepare(self.p,self.e)
        self.assertFalse(self.stamp.exists())
