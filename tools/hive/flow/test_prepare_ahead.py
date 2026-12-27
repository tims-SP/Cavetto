"""Warming may stage preflight files, never register runnable downstream jobs or evidence."""
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch,Mock
import json,unittest
from graph import Action,Flow,Spec,Halt,Result,rank
from station import Plan,Registry
from field_intake import make
from ledger import snapshot
import prepare_ahead as ahead
import route_context as route

class Ahead(unittest.TestCase):
    def setUp(self):
        tmp=TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        self.reg=Registry(self.root/'db')
        self.parent=Plan('field','e'*40,topics=('M1-RUNE',),base='a'*40)
        self.child=make('assess',self.parent)
        for item in (self.parent,self.child):self.reg.put(item)
        self.actions={'aggregate':Action(lambda ctx:Result(dict(skipped=[],failed=[])))}
        self.f=Flow(self.reg.db,'field',self.parent.revision,self.parent.base,self.actions)
        self.f.add([Spec('summary','aggregate')])
    def pick(self,requested=('assess',),attached=('field',),attempted=(),discover=False,blocked=None):
        return ahead.select(self.reg,requested,attached,self.reg.blocked() if blocked is None else blocked,
                            attempted,discover)
    def test_warm_never_grants_credit_or_spends_slot(self):
        self.assertEqual(self.pick(),[('assess','field')])
        self.assertFalse(self.pick(requested=()))
        self.assertTrue(self.pick(requested=(),discover=True))
        self.assertFalse(self.pick(attached=()))
        self.assertFalse(self.pick(attempted=('assess',)))
        for status in ('incomplete','stale','paused','blocked','review'):
            self.assertFalse(self.pick(blocked={'assess':{'field':status}}))
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            outcome=ahead.prepare(self.reg,'assess','field')
            self.assertIn('prepared_at',outcome)
            preflight.assert_called_once()
            self.assertEqual([p.record() for p in preflight.call_args.args],
                             [self.child.record(),self.parent.record()])
        with snapshot(self.reg.db) as c:
            self.assertEqual(c.execute('SELECT count(*) FROM flow_run').fetchone()[0],1)
            self.assertEqual(c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0],0)
        self.assertEqual(self.reg.blocked(),{'assess':{'field':'pending'}})
        self.f.run()
        self.assertFalse(self.pick())
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_pause_invalidates_previously_selected_work(self):
        old=self.reg.blocked()
        self.f.pause()
        self.assertFalse(self.pick(blocked=old))
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_blocked_sibling_invalidates_stale_offer(self):
        pending=self.reg.blocked()
        self.f.add([Spec('other','aggregate')])
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE job SET state='blocked' WHERE id='field:other'")
        self.assertFalse(self.pick(blocked=pending))
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_invalid_manifest_never_warms(self):
        with self.reg.pool.transaction() as c:
            c.execute("UPDATE flow_plan SET stamp='bad' WHERE name='assess'")
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            self.assertRaises(Halt,ahead.prepare,self.reg,'assess','field')
            preflight.assert_not_called()

    def test_terminal_gaps_stop_warmup_while_a_platform_retry_is_still_eligible(self):
        barriers = self.reg.blocked()
        self.f.add([Spec('detail','aggregate')])
        with patch('assessment_gate.prepare') as preflight,patch('prepare_ahead.exclusive'):
            for role in ('linux','device','outcome'):
                with self.subTest(role=role):
                    with self.reg.pool.transaction() as c:
                        c.execute("UPDATE job SET role=?,state='done' WHERE id='field:detail'", (role,))
                    if role=='linux':
                        self.assertEqual(self.pick(blocked=barriers),[('assess','field')])
                    else:
                        self.assertEqual(self.pick(blocked=barriers),[])
                        self.assertEqual(ahead.prepare(self.reg,'assess','field'),'deferred')
            preflight.assert_not_called()
    def test_occupied_child_and_multiple_parents_are_excluded(self):
        self.assertFalse(self.pick(blocked={'assess':{'field':'pending','other':'pending'}}))
        Flow(self.reg.db,'assess',self.parent.revision,self.parent.base,self.actions)
        self.assertFalse(self.pick())
    def test_only_the_actual_join_earns_its_closing_priority(self):
        rows={k:dict(state='ready',risk=1,created=10,ordinal=i,role='aggregate')
              for i,k in enumerate(('one','two','empty','summary','important'))}
        rows['one'].update(state='done');rows['two'].update(state='running')
        rows['important'].update(role='work',risk=5)
        edges={k:[] for k in rows};edges['summary']=['one','two']
        score=rank(rows,edges,list(rows),11)
        self.assertLess(score('important'),score('summary'))
        rows['two'].update(state='done')
        score=rank(rows,edges,list(rows),11)
        self.assertLess(score('summary'),score('important'))
        self.assertLess(score('important'),score('empty'))
        rows['summary'].update(state='waiting')
        self.assertLess(rank(rows,edges,list(rows),11)('important'),rank(rows,edges,list(rows),11)('summary'))
    def test_frozen_context_rejects_changed_certificates(self):
        (self.root/'plans').mkdir()
        reg=Mock();reg.load.return_value=self.parent
        plan=Mock(name='scope',revision=self.parent.revision,base=self.parent.base,topics=self.parent.topics)
        plan.name='case';plan.record.return_value='fixed inputs'
        facts={'suite':dict(task='M1-RUNE',platform='linux',tests=7)}
        with patch('route_context.eligible',return_value=['field']) as available,patch('route_context.evidence',return_value=({'sha256':'a'},facts)) as evidence:
            expected=route.freeze(reg,plan,root=self.root)
            self.assertEqual(expected[1]['M1-RUNE']['suite'],[('field','linux',7)])
            available.return_value=['field','late']
            self.assertEqual(route.freeze(reg,plan,root=self.root),expected)
            reg.load.assert_called_with('field')
            evidence.return_value=({'sha256':'other'},facts)
            self.assertRaises(Halt,route.freeze,reg,plan,root=self.root)
            available.return_value=['late']
            self.assertRaises(Halt,route.freeze,reg,plan,root=self.root)
