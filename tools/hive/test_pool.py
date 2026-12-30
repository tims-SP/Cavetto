import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import pool

class PoolTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.path = self.root / 'demo.tsv'
        self.path.write_text('A tools/test.py 2 3 first\nB tools/test.py 1 2 second\n')
        self.agent = self.root / 'worker'
        self.agent.write_text('#!/bin/sh\ncat >/dev/null\necho \'{"quote":"quoted_line","answer":"ok","test":"example"}\'\n')
        self.agent.chmod(0o700)
        self.enterContext(patch.object(pool, 'HOME', self.root))
        self.enterContext(patch.object(pool, 'AGENT', self.agent))
        self.enterContext(patch.object(pool,'git',side_effect=lambda root,*a: 'a'*40 if a[0]=='rev-parse' else ''))
        self.enterContext(patch.object(pool.sp,'check_output',return_value='start\nquoted_line\nend\n'))
        self.enterContext(patch.object(pool,'peak_kib',return_value=1))

    def dispatch(self,*args):
        with patch.object(pool.sys,'argv',['pool.py','run','--repo',str(self.root),'--file',str(self.path),*args]), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            return pool.main()

    def test_resume_does_not_rerun_cited(self):
        self.assertEqual(self.dispatch('--limit','1'),0)
        self.assertEqual(self.dispatch('--retry'),0)
        self.assertEqual(len(list(self.root.glob('runs/*/0*.json'))),2)
        with patch.object(pool,'worker',side_effect=AssertionError('duplicate')):
            self.assertIsNone(self.dispatch('--retry'))

    def test_failure_stops_and_keeps_old_attempt(self):
        with patch.object(pool,'worker',return_value={'state':'limited','elapsed':0.2}):
            self.assertEqual(self.dispatch('--jobs','1'),2)
        self.assertEqual(len(list(self.root.glob('runs/*/0*.json'))),1)
        self.assertEqual(self.dispatch('--retry'),0)
        self.assertEqual(len(list(self.root.glob('runs/*/old-*'))),1)

    def test_baseline_and_duplicate_guard(self):
        with self.assertRaises(SystemExit):
            self.dispatch('--base','b'*40)
        self.path.write_text(self.path.read_text()*2)
        with self.assertRaises(ValueError):
            self.dispatch()

    def test_unmatched_text_is_not_evidence(self):
        job={'first':8,'lines':['quoted_line']}
        self.assertEqual(pool.parse('not JSON',job)['state'],'format')
        item={'quote':'quoted_linx','answer':'ok','test':'example'}
        self.assertEqual(pool.parse(json.dumps(item),job)['state'],'check')
        item['quote']='quoted_line'
        self.assertEqual(pool.parse(json.dumps(item),job)['matches'],[8])

    def test_outside_source_ignored(self):
        for name in ('tools/../file.py','.env','/tmp/xx.py','tools/app.json'):
            self.path.write_text('A '+name+' 1 2 question')
            with self.assertRaises(ValueError):
                self.dispatch()

if __name__=='__main__': unittest.main()
