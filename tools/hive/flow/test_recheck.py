import unittest, json, tempfile
from unittest.mock import patch
from pathlib import Path
import graph
from agents import Invalid,digest,valid_review
from graph import Halt
import recheck as r
import ruling_ids as ids

def opinion(keys, repair=False):
    return dict(reason='check '+str(list(keys)),verdict='repair' if repair else 'pass',
                blocking=['a real defect'] if repair else [],limits=['platform'],
                rulings={k:'reviewed '+k for k in keys})
class RecheckTests(unittest.TestCase):
    def setUp(self):
        self.keys=['review ASSERT path/test.rs:'+str(i) for i in range(28)]
        self.maps=ids.sections(self.keys)
    def test_partition_and_real_blocker(self):
        self.assertEqual([len(d) for d in self.maps],[5,5,5,5,5,3])
        result=ids.merge(self.keys,[(table,opinion(table,i==2)) for i,table in enumerate(self.maps)])
        self.assertEqual((result['verdict'],result['blocking']),('repair',['a real defect']))
        self.assertTrue(valid_review(result,self.keys))
        self.assertEqual(result['rulings'][self.keys[-1]],'reviewed R028')
    def test_mapping_and_coverage(self):
        allparts=[(t,opinion(t)) for t in self.maps]
        self.assertRaises(Invalid,ids.merge,self.keys,allparts[:-1])
        self.assertRaises(Invalid,ids.merge,self.keys,allparts+allparts[:1])
        self.assertRaises(Invalid,ids.merge,self.keys[::-1],allparts)
        self.assertRaises(Invalid,ids.expand,opinion(['R001','R003']),self.maps[0])
        self.assertRaises(Invalid,ids.expand,opinion([*self.maps[0],'R006']),self.maps[0])
        self.assertRaises(Halt,ids.sections,self.keys+self.keys[:1])
        self.assertRaises(ValueError,ids.sections,self.keys,True)
        self.assertRaises(Invalid,json.loads,'{"rulings":{"R001":"A","R001":"B"}}',object_pairs_hook=r.unique_object)
    def test_complete_context_survives_slicing(self):
        template=ids.ruling_template(self.keys)
        prompt='all evidence\n'+template+'\ncomplete diff'
        changed=ids.ask_for(prompt,self.keys,self.maps[2])
        self.assertTrue(changed.startswith('all evidence\n') and changed.endswith('\ncomplete diff'))
        self.assertIn(self.keys[10],changed);self.assertNotIn(self.keys[-1],changed)
        self.assertRaises(Halt,ids.ask_for,template+template,self.keys,self.maps[2])
        self.assertRaises(Halt,ids.ask_for,'no template',self.keys,self.maps[2])
        self.assertEqual(ids.ask_for('no findings',[],{}),'no findings')
        self.assertTrue(valid_review(ids.merge([], [({},opinion([]))])))
    def test_resume_only_retryable_unsolved(self):
        tracks=[('one',['path'],b'abc',self.keys),('two',['other'],b'ab',[])]
        prior={'one':(r.inputs(*tracks[0]),'blocked',dict(reason='Invalid')),
               'two':(r.inputs(*tracks[1]),'done',dict(verdict='repair'))}
        self.assertEqual(len(r.schedule(tracks,prior)),6)
        self.assertEqual(len(r.schedule(tracks,None)),7)
        self.assertRaises(Halt,r.schedule,tracks[1:],prior)
        for cause in ('Halt','AccessDenied','unknown'):
            prior['one'][2]['reason']=cause
            self.assertRaises(Halt,r.schedule,tracks,prior)
        prior['one'][2]['reason']='TimeoutExpired'
        prior['one'][0]['delta']='forged'
        self.assertRaises(Halt,r.schedule,tracks,prior)
    def test_validate_custody_and_matching_prompt(self):
        with tempfile.TemporaryDirectory() as name,patch.object(r,'check_file',lambda p:p):
            folder=Path(name)
            path=folder/('independent-alpha-'+'1'*32+'.json')
            metadata=path.with_suffix('.meta.json')
            data=dict(role='review',exit=0,model=r.provider.MODEL,provider=r.provider.PROVIDER,
                      prompt_sha256=digest(b'prompt'))
            metadata.write_text(json.dumps(data))
            answer=opinion(self.keys,True)
            path.write_text(json.dumps(answer))
            row=dict(group='alpha',delta='delta',issues=len(self.keys),response=path,metadata=metadata,verdict='repair')
            args=(row,folder,'alpha','delta','prompt',self.keys)
            self.assertEqual(r.inspect_receipt(*args),answer)
            self.assertRaises(Halt,r.inspect_receipt,row,folder,'alpha','delta','other',self.keys)
            for field,value in [('role','develop'),('exit',1),('provider','different')]:
                metadata.write_text(json.dumps({**data,field:value}))
                self.assertRaises(Halt,r.inspect_receipt,*args)
            metadata.write_text(json.dumps(data))
            row.update(verdict='pass')
            self.assertRaises(Halt,r.inspect_receipt,*args)

if __name__=='__main__':unittest.main()
