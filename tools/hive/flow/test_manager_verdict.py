"""Reject incomplete or mixed captures before giving a manager run credit."""
import tempfile,json,unittest,hashlib
from pathlib import Path
from unittest.mock import patch
from graph import Halt
from manager_verdict import check_titles,captured,consistent

class ProofTests(unittest.TestCase):
    def setUp(self):
        d=tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.root=Path(d.name).resolve()
        self.trust='e'*64

    def titles(self):
        rows=[dict(event='provisioned',publisher=self.trust)]
        for title,v in [('1-download',1),('2-update',3),('4-reinstall',3),('5-reinstall',3)]:
            base=dict(target='registry-manager')
            for step in ('first','last'):
                rows.append(dict(base,event='frame',image='recipient-'+title+'-title-'+step+'.png'))
            rows.append(dict(base,event='title-rendering',version=v,frames=190,first_gap_ms=4,max_gap_ms=23,
                span_ms=4012,invalid_at_ms=None,changed_ms=[],first_widths=[15,17],last_widths=[15,17]))
            rows.append(dict(base,event='trusted-fingerprint',version=v,sha256=self.trust))
        return rows
    def test_windows_and_samples(self):
        self.assertEqual(check_titles(self.titles()),dict(observations=760,windows=4,first_lag_ms=4,max_gap_ms=23))
    def test_missing_out_of_order_or_duplicate(self):
        rows=self.titles()
        for broken in [rows[:-1],rows[:4]+rows[5:],rows+rows[-4:],rows[:3]+rows[4:5]+rows[3:4]+rows[5:],rows[:1]+rows]:
            self.assertRaises(Halt,check_titles,broken)
    def test_wrong_subject_version_or_glyph(self):
        for i,name,value in [(3,'version',True),(7,'version',1),(11,'version',2),(15,'frames',1),
                             (3,'first_gap_ms',-1),(3,'span_ms',1000),(3,'max_gap_ms',4200),
                             (7,'invalid_at_ms',0),(11,'changed_ms',[301]),(7,'first_widths',[14]),
                             (3,'last_widths',[15,3]),(1,'target','other'),(4,'sha256','c'*64)]:
            with self.subTest(name=name,value=value):
                rows=self.titles()
                rows[i][name]=value
                self.assertRaises(Halt,check_titles,rows)
    def test_repair_companion_events_are_exact(self):
        log=self.root/'stdout'
        events=[dict(event='step',target='linux-manager-repair',order=k) for k in range(7)]
        other=[dict(event='created',target='linux-manager-neighbor')]
        other.extend(dict(event='signed',target='linux-manager-neighbor',version=n,sha256=str(n)*64) for n in (1,2))
        def write(items):
            log.write_text('\n'.join(map(json.dumps,events[:4]+items+events[4:])))
        write(other)
        consistent(log,events,repair=True)
        self.assertRaises(Halt,consistent,log,events)
        for invalid in (other[:1],other+other[2:],other[:2]+[dict(other[2],sha256='1'*64)],
                        other[:2]+[dict(other[2],target='linux-manager-repair')]):
            write(invalid)
            self.assertRaises(Halt,consistent,log,events,repair=True)
    def test_capture_ownership(self):
        data=b'\x89PNG\r\n\x1a\n'+b'synthetic index only'
        sha=hashlib.sha256(data).hexdigest()
        captures=dict.fromkeys(('linux','linux-saved','linux-reopened','web-build-failed','web-validation','web-restored'),sha)
        rows=[dict(event='frame',image='screen.png',sha256=sha),dict(event='summary',developer_captures=captures)]
        report=self.root/'report'
        for k in ['screen',*captures]:(self.root/(k+'.png')).write_bytes(data)
        with patch('delivery.I',self.root),patch('workshop.I',self.root):
            self.assertEqual(len(captured(report,rows)),7)
            extra=self.root/'unknown.png'
            extra.write_bytes(data)
            self.assertRaises(Halt,captured,report,rows)
            extra.unlink()
            (self.root/'screen.png').write_bytes(data+b'altered')
            self.assertRaises(Halt,captured,report,rows)
            (self.root/'screen.png').unlink()
            self.assertRaises(Halt,captured,report,rows)
