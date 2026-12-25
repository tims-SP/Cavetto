"""Evidence labels and one provider exchange per durable review lease."""
from graph import I,Halt
from agents import Invalid
from unittest.mock import patch
from pathlib import Path
import tempfile,unittest,subprocess as sp
import parts
from review_inputs import labels
from capacity import ProviderPaused

class ReviewBudget(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory()
        self.path=Path(temp.name);self.addCleanup(temp.cleanup)
        self.good=dict(verdict='pass',blocking=[],reason='covered by focused assertion',limits=[])
        self.diff=b'diff --git a/tests/unit.txt b/tests/unit.txt\n+covered\n'
        self.ticket='b'*32
    def dispatch(self,tracks,review,folder,history,sha):
        self.assertEqual(len(tracks),1)
        return [review(tracks[0],lease=self.ticket)]
    def run_case(self):
        with patch.object(parts,'git',return_value='fixture'):
            return parts.review_parts(self.path,self.path,'fixture',self.diff,'',[], 'a'*40,dispatch=self.dispatch)
    def test_network_release_and_invalid_output(self):
        for failure in (sp.TimeoutExpired('worker',420),Invalid('bad output'),ProviderPaused(3,'network',shared=True)):
            with self.subTest(type=type(failure)),patch.object(parts,'ask',side_effect=failure) as request:
                with self.assertRaises(type(failure)):self.run_case()
                self.assertEqual(request.call_count,1)
        with patch.object(parts,'ask',return_value={}) as request:
            with self.assertRaises(Invalid):self.run_case()
            self.assertEqual(request.call_count,1)
    def test_distinct_leases_and_duplicate_guard(self):
        with patch.object(parts,'ask',return_value=self.good) as request:
            self.assertEqual(self.run_case()['verdict'],'pass')
            file=request.call_args.args[2]
            self.assertIn(self.ticket,file.name)
            file.write_text('{}')
            with self.assertRaises(Invalid):self.run_case()
            self.assertEqual(request.call_count,1)
            self.ticket='c'*32
            self.assertEqual(self.run_case()['verdict'],'pass')
            self.assertNotEqual(file,request.call_args.args[2])
    def test_reject_wrong_lease(self):
        self.ticket='../../fixture'
        with patch.object(parts,'ask') as request,self.assertRaises(Invalid):self.run_case()
        request.assert_not_called()
    def test_control_meaning_requires_observation(self):
        q=self.path/'log'
        q.write_text('case failed')
        with self.assertRaises(Halt):labels('reader-q1',[q,q,q])
        with self.assertRaises(Halt):labels('response-q1',[q])
        with self.assertRaises(Halt):labels('unknown',[q])
