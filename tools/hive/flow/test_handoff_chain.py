import unittest
from dataclasses import replace
from unittest.mock import patch
from graph import Halt
from station import Plan
from handoff_chain import green
from field_suite import select

class ChainTests(unittest.TestCase):
    def setUp(self):
        self.test=Plan('suite','a'*40,base='b'*40,topics=['M1-CI'],after=['owner'])
        self.replay=replace(self.test,name='suite-r1')
        self.scope={k:(path,topic) for k,(topic,role,path) in select(self.test.topics).items()}
        self.result=dict(counts={'passed':len(self.scope)},failed=[],skipped=[],evidence={'sha256':'digest'})
    def test_explicit_later_complete_suite(self):
        with patch('handoff_chain.details',return_value=(self.scope,None)):
            self.assertEqual(green(self.result,self.replay,self.test),'digest')
    def test_never_substitutes_a_partial_run(self):
        with patch('handoff_chain.details',return_value=(self.scope,None)):
            for trial in (dict(failed=['test']),dict(skipped=['case']),dict(counts={'passed':0})):
                with self.assertRaises(Halt):green(dict(self.result,**trial),self.replay,self.test)
            for trial in (dict(after=['else']),dict(topics=['M1-SAVE']),dict(linux=True),dict(revision='c'*40)):
                with self.assertRaises(Halt):green(self.result,replace(self.replay,**trial),self.test)
    def test_changed_scope_with_an_equal_count(self):
        fake=dict.fromkeys(self.scope,('file','task'))
        with patch('handoff_chain.details',return_value=(fake,None)):
            with self.assertRaises(Halt):green(self.result,self.replay,self.test)
