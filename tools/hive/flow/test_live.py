import unittest
from unittest.mock import patch
from types import SimpleNamespace
from live import admission,main

class AdmissionTests(unittest.TestCase):
    def args(self,**changes):
        a=dict(names=['old','old'],frontier=None,width=None,topic=[])
        a.update(changes)
        return SimpleNamespace(**a)
    def test_never_widen_an_explicit_request(self):
        with patch('frontier.frontier') as plan:
            self.assertEqual(admission(self.args()),(['old'],None))
            with self.assertRaises(ValueError):admission(self.args(topic=['M1-SAVE']))
            plan.assert_not_called()
    def test_finite_and_pinned(self):
        answer=dict(revision='a'*40,added=['field-a','assess-a'],batches=[{'cases':30}],
                    held={'blocked':'dependencies'},remaining=['next'],unregistered=[],reserved={'suite':['old']})
        with patch('frontier.frontier',return_value=answer) as plan:
            names,brief=admission(self.args(frontier=1,topic=['M1-SAVE']))
            plan.assert_called_once_with(apply=True,topics=('M1-SAVE',),width=25,groups=1)
            self.assertEqual(names,['old','field-a','assess-a'])
            self.assertEqual([brief[k] for k in ['cases','remaining','reserved','held']],[30,1,1,1])
    def test_empty_frontier_no_discovery(self):
        with patch('live.session.unlock'),patch('live.session.close') as close,patch('live.Station') as station, \
                patch('live.admission',return_value=([],{'added':[]})),patch('builtins.print'):
            self.assertEqual(main(['--frontier','2']),0)
            station.assert_not_called()
            close.assert_called_once()
    def test_invalid_arguments_never_reserve(self):
        with patch('live.session.unlock') as session,patch('sys.stderr'):
            for argv in [['--topic','M1-CI'],['--frontier','5'],['--frontier','1','--seconds','0'],
                         ['--frontier','1','--width','0']]:
                with self.assertRaises(SystemExit):main(argv)
            session.assert_not_called()
