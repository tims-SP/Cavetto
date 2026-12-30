import ctypes,hashlib,os,shutil,subprocess as sp,sys,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
from checkout_cache import compact,copy_pair,profile
from graph import Halt

class PrivateCopies(unittest.TestCase):
    def setUp(self):
        t=tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.root=Path(t.name).resolve()
        self.first,self.second,self.tmp=(self.root/n for n in ('sample','target','tmp'))
        self.raw=b'preview fixture\n'*1000
        for p in (self.first,self.second):
            p.write_bytes(self.raw)
            p.chmod(0o644)
        self.record=(hashlib.sha1(b'blob '+str(len(self.raw)).encode()+b'\0'+self.raw).hexdigest().encode(),len(self.raw))
        if sys.platform=='darwin':self.clone=ctypes.CDLL(None,use_errno=True).clonefile
        else:
            m=patch('checkout_cache.attributes',return_value=b'')
            m.start()
            self.addCleanup(m.stop)
            def clone(a,b,_):shutil.copy2(a,b);return 0
            self.clone=clone
    def once(self):
        return copy_pair(self.first,self.second,self.record,self.tmp,self.clone)
    def test_independent_writes_and_exact_metadata(self):
        os.utime(self.second,ns=(1700000000000000001,1700000000000000002))
        stamp=self.second.stat()
        self.assertTrue(self.once())
        self.assertEqual(self.second.stat().st_mtime_ns,stamp.st_mtime_ns)
        self.assertEqual(self.second.stat().st_mode,stamp.st_mode)
        self.assertNotEqual(self.second.stat().st_ino,self.first.stat().st_ino)
        self.assertEqual(self.second.read_bytes(),self.raw)
        self.second.write_bytes(b'only this worker')
        self.assertEqual(self.first.read_bytes(),self.raw)
    def test_changed_file_links_and_modes_are_left_alone(self):
        self.second.write_bytes(b'X'+self.raw[1:])
        self.assertFalse(self.once())
        self.second.unlink()
        self.second.symlink_to(self.first)
        self.assertFalse(self.once())
        self.second.unlink()
        os.link(self.first,self.second)
        self.assertFalse(self.once())
        self.second.unlink()
        self.second.write_bytes(self.raw)
        self.second.chmod(0o755)
        self.assertFalse(self.once())
    def test_concurrent_edit_preserved(self):
        def race(a,b,c):
            status=self.clone(a,b,c)
            self.second.write_bytes(b'local edit')
            return status
        with self.assertRaises(Halt):copy_pair(self.first,self.second,self.record,self.tmp,race)
        self.assertFalse(self.tmp.exists())
        self.assertEqual(self.second.read_bytes(),b'local edit')
    def test_real_checkout_uses_only_unchanged_tracked_paths(self):
        main,a,b=(self.root/x for x in ('main','a','b'))
        (main/'docs').mkdir(parents=True)
        def git(*args):
            return sp.check_output(['git','-c','core.hooksPath=/dev/null','-c','commit.gpgsign=false','-c','user.name=Fixture',
                '-c','user.email=fixture@example.invalid',*args],cwd=main).decode().strip()
        git('init','-q')
        for f in ['keep.md','evolving.md']:(main/'docs'/f).write_bytes(self.raw)
        (main/'.gitignore').write_text('generated\n')
        git('add','.')
        git('commit','-qm','before')
        v=git('rev-parse','HEAD')
        git('worktree','add','--quiet','--detach',str(a),v)
        (main/'docs/evolving.md').write_bytes(b'B'+self.raw[1:])
        git('commit','-qam','after')
        w=git('rev-parse','HEAD')
        git('worktree','add','--quiet','--detach',str(b),w)
        (b/'docs/generated').write_bytes(b'important')
        self.assertEqual(compact(a,v,b,w,clone=self.clone),(1,len(self.raw)))
        self.assertEqual((b/'docs/generated').read_bytes(),b'important')
        self.assertEqual((b/'docs/evolving.md').read_bytes(),b'B'+self.raw[1:])
        with self.assertRaises(Halt):compact(a,v,main,w,clone=self.clone)
        (b/'uncommitted').write_text('note')
        with self.assertRaises(Halt):compact(a,v,b,w,clone=self.clone)
