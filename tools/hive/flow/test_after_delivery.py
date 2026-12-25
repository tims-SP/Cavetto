import unittest
from types import SimpleNamespace
from unittest.mock import patch,Mock
from routing import AfterDelivery,Routing
from recipes import recheckable
from investigate import check_context
from graph import Halt
from live import main

class PostDeliveryTests(unittest.TestCase):
    def setUp(self):
        self.r=Mock()
        self.r.load.side_effect=lambda n:SimpleNamespace(mode='test',after=[n[:-7]],revision='b'*40)
        self.router=Routing(AfterDelivery(['a','b'],2,width=29,topics=['M1-CI']))
    def route(self,children,local=False):
        with patch('recipes.followups',return_value=children):
            return self.router.run(self.r,('a','b'),{},discover=True,local_only=local)
    def test_pin_finite_and_idempotent(self):
        with patch('frontier.frontier',return_value=dict(batches=[dict(cases=30)],added=['f','r'],remaining=[])) as f:
            self.assertEqual(self.route(['a-verify','unrelated-verify']), (('a-verify','unrelated-verify','f','r'),{}))
            f.assert_called_once_with(revision='b'*40,apply=True,topics=('M1-CI',),width=29,groups=2)
            self.route(['a-verify'])
            self.assertEqual(f.call_count,1)
            self.route(['b-verify'])
            self.assertEqual(f.call_args.kwargs['groups'],1)
            self.assertEqual(self.router.after.groups,0)
    def test_no_handoff_or_offline(self):
        with patch('frontier.frontier') as f:
            self.route([])
            self.route(['a-verify'],True)
            self.route(['other-verify'])
            f.assert_not_called()
    def test_insufficient_space_no_false_claims(self):
        with patch('frontier.frontier',return_value=dict(batches=[],added=[],remaining=['M1-CI'],capacity={'admitted':0})):
            self.assertEqual(self.route(['a-verify']),(('a-verify',),{}))
            self.assertEqual(self.router.after.groups,2)
            self.assertEqual(self.router.after.reports[0]['capacity']['admitted'],0)
    def test_moved_checkout_never_blocks_original_regression(self):
        with patch('frontier.frontier',side_effect=Halt('candidate moved')):
            self.assertEqual(self.route(['a-verify']),(('a-verify',),{'a-verify-frontier':'Halt'}))
    def test_invalid_parent(self):
        self.r.load.side_effect=lambda n:SimpleNamespace(mode='test',after=['other'])
        with patch('frontier.frontier') as f:
            self.assertEqual(self.route(['a-verify'])[1],{'a-verify-frontier':'Halt'})
            f.assert_not_called()
    def test_bad_arguments(self):
        with patch('live.session.unlock') as unlock,patch('sys.stderr'):
            for args in (['--after-delivery','1'],['unknown-name','--after-delivery','1'],['--after-delivery','5']):
                with self.assertRaises(SystemExit):main(args)
            unlock.assert_not_called()

class InputTests(unittest.TestCase):
    def test_byte_limits(self):
        check_context('x'*36000,'develop')
        check_context('中'*21000,'review')
        with self.assertRaises(Halt):check_context('中'*12001,'develop')
        with self.assertRaises(Halt):check_context('x'*65537,'review')
    def test_rechecks_do_not_override_repairs(self):
        s=dict.fromkeys(['brief','develop','candidate','audit','linux','contract'],'done')
        s.update(review='blocked',handoff='blocked')
        why=dict(stop='oversize context')
        checks=('linux','contract')
        self.assertTrue(recheckable(s,checks,why))
        for reason in ['repair request','review not valid','timeout']:
            self.assertFalse(recheckable(s,checks,dict(stop=reason)))
        for field,value in [('audit','blocked'),('handoff','done'),('review','running'),('linux','ready')]:
            self.assertFalse(recheckable(dict(s,**{field:value}),checks,why))
        self.assertTrue(recheckable(dict(s,linux='blocked'),checks,dict(stop='upstream failure')))
