"""Resume only unreviewed parts after validating every byte of the source receipts."""
from graph import Action, Flow, Spec, I, Result, identity, label, Halt
from pathlib import Path
from agents import ask, git, digest, save, Invalid, valid_review, N
from engine import unique_object
from delivery import proof, verify as check_file, exclusive
import sqlite3, json, re
from certify import ReviewBatch, checkout, BASE
from iteration import verify
import ruling_ids as ids
import opencode_session as provider

def read(p):
    return json.loads(p.read_text(),object_pairs_hook=unique_object)

def inspect_receipt(rec, folder, group, delta, prompt, keys):
    path=check_file(rec['response'])
    meta=check_file(rec['metadata'])
    if (path.parent!=folder or meta!=path.with_suffix('.meta.json') or
        not re.fullmatch('independent-'+re.escape(group)+r'-[a-f0-9]{32}\.json',path.name) or
        rec['group']!=group or rec['delta']!=delta or rec['issues']!=len(keys)):
        raise Halt('receipt identity mismatch '+group)
    info=read(meta)
    if (info['role']!='review' or info['exit']!=0 or info['prompt_sha256']!=digest(prompt.encode())
        or info['provider']!=provider.PROVIDER or info['model']!=provider.MODEL):
        raise Halt('review input mismatch '+group)
    opinion=read(path)
    if not valid_review(opinion,keys) or rec['verdict']!=opinion['verdict']:
        raise Halt('review statement mismatch '+group)
    return opinion

def records(db,run,rev,base):
    with sqlite3.connect(db,timeout=10) as c:
        c.execute('BEGIN')
        if c.execute('SELECT revision,base,state FROM flow_run WHERE name=?',(run,)).fetchone()!=(rev,base,'open'):
            raise Halt('not an open exact-candidate review')
        rows=c.execute('''SELECT id,role,state,definition,result FROM job JOIN flow_node USING(id)
                          WHERE run=?''',(run,)).fetchall()
    result={}
    for name,role,state,definition,value in rows:
        spec=json.loads(definition)
        if (role!='audit-part' or state not in ('done','blocked') or
            name!=run+':'+label(spec['name']) or spec['name'] in result):
            raise Halt('review is not settled')
        result[spec['name']]=(spec['params'],state,json.loads(value))
    if not result:raise Halt('no original review jobs')
    return result

def inputs(group,paths,data,items):
    return {'group':group,'scope':paths,'delta':digest(data),'rulings':len(items)}

def schedule(tracks,prior):
    units={}
    if prior is not None and set(prior)!={t[0].lower() for t in tracks}:raise Halt('changed original group set')
    for group,names,data,items in tracks:
        if prior is not None:
            params,state,value=prior[group.lower()]
            if params!=inputs(group,names,data,items):raise Halt('review scope drift')
            if state=='done':continue
            if state!='blocked' or value.get('reason') not in ('TimeoutExpired','Invalid'):
                raise Halt('unexpected failure requires triage')
        for idx,mapping in enumerate(ids.sections(items),1):
            key=label(group.lower()+'-'+str(idx))
            if key in units:raise Halt('duplicate group')
            units[key]=(group,mapping)
    return units

class BoundedReview(ReviewBatch):
    def __init__(self,*args,source=None,**kwargs):
        super().__init__(*args,**kwargs)
        self.source=label(source) if source else None

    def __call__(self,tracks,review,folder,history,sha):
        db=I/'dispatch.db'
        if (self.rev!=sha or git(self.repo,'rev-parse','HEAD')!=sha or git(self.repo,'status','--porcelain')
            or folder!=I/'logs'/(self.name+'-'+sha[:10]) or self.name==self.source):
            raise Halt('source or target changed')
        reg={t[0]:t for t in tracks}
        if not reg or len(reg)!=len(tracks):raise Halt('ambiguous review selection')
        prompts={k:review(t,request_only=True) for k,t in reg.items()}
        prior=records(db,self.source,sha,self.base) if self.source else None
        units=schedule(tracks,prior)
        def carried(group):
            rec=prior[group.lower()][2]
            _,_,data,issues=reg[group]
            path=I/'logs'/(self.source+'-'+sha[:10])
            return inspect_receipt(rec,path,group,digest(data),prompts[group],issues)
        if prior:
            for key in reg:
                if prior[key.lower()][1]=='done':carried(key)
        print('checked',len(reg),'groups, reused',sum(s[1]=='done' for s in (prior or {}).values()),
              'dispatch',len(units),'bounded reviews',flush=True)
        if not units:raise Halt('no outstanding work')
        questions={node:ids.ask_for(prompts[group],reg[group][3],table) for node,(group,table) in units.items()}
        version=identity([self.source,prior,{k:digest(v.encode()) for k,v in prompts.items()},
                          units,Path(__file__).read_text(),Path(ids.__file__).read_text()])
        def perform(ctx):
            node=ctx.spec.name
            group,table=units[node]
            if not ctx.alive() or ctx.revision!=sha or not re.fullmatch('[a-f0-9]{32}',ctx.token):
                raise Halt('stale selection')
            path=folder/('independent-'+node+'-'+ctx.token+'.json')
            meta=path.with_suffix('.meta.json')
            if path.exists() or meta.exists():raise Halt('lease collision')
            obj=ask(self.repo,questions[node],path,'review')
            ids.expand(obj,table)
            receipt=dict(group=node,delta=digest(reg[group][2]),issues=len(table),
                         verdict=obj['verdict'],response=proof(path),metadata=proof(meta),
                         original=group,mapping=identity(table))
            if inspect_receipt(receipt,folder,node,receipt['delta'],questions[node],table)!=obj:
                raise Invalid('response changed during review')
            print(node,len(table),obj['verdict'],flush=True)
            return Result(receipt)
        flow=Flow(db,self.name,sha,self.base,{'audit-part':Action(perform,True,version=version)},max_nodes=len(units))
        flow.add([Spec(node,'audit-part',dict(inputs(*reg[group]),mapping=identity(mapping)),
                  risk=5 if mapping else 4,attempts=3) for node,(group,mapping) in units.items()])
        states=flow.run()
        if not states or set(states.values())!={'done'}:raise Halt('pending independent rulings')
        if prior and records(db,self.source,sha,self.base)!=prior:raise Halt('original review changed')
        new=records(db,self.name,sha,self.base)
        if set(new)!=set(units):raise Halt('incomplete selection')
        parts=[]
        for group,names,data,items in tracks:
            evidence=[]
            if prior and prior[group.lower()][1]=='done':
                obj=carried(group)
                evidence.append(dict(run=self.source,record=prior[group.lower()][2]))
            else:
                pieces=[]
                for node,(actual,table) in units.items():
                    if group!=actual:continue
                    params,status,rec=new[node]
                    if (params!=dict(inputs(*reg[group]),mapping=identity(table)) or status!='done' or
                        rec['original']!=group or rec['mapping']!=identity(table)):raise Halt('mapping changed')
                    partial=inspect_receipt(rec,folder,node,digest(data),questions[node],table)
                    evidence.append(dict(run=self.name,table=table,record=rec))
                    pieces.append((table,partial))
                obj=ids.merge(items,pieces)
            path=folder/('assembled-'+group+'.json')
            if path.exists() and read(path)!=obj:raise Halt('prior assembly differs')
            if not path.exists():save(path,obj)
            parts.append(dict(group=group,files=names,sha256=digest(data),findings=items,
                              opinion=obj,log=path.name,evidence=evidence,assembly=proof(path)))
        return parts


def resume(source,name):
    label(name);label(source)
    if name==source:raise Halt('recovery requires a separate run')
    original=I/'plans'/source/'certify.json'
    witness=proof(original)
    record=read(check_file(witness))
    revision=record['revision']
    if (record['base']!=BASE or git(N,'merge-base',BASE,revision)!=BASE
        or git(N,'branch','--show-current')!=record['branch']):raise Halt('unexpected lineage')
    logs=[str(check_file(p).relative_to(I/'logs')) for p in record['logs']]
    with exclusive('recheck-'+name[:62]):
        target=checkout(source,revision)
        start=I/'plans'/name/'certify.json'
        start.parent.mkdir(exist_ok=True)
        new=dict(record,resume=witness)
        if start.exists():
            if read(start)!=new:raise Halt('input history changed')
        else:save(start,new)
        result=verify.verify(target,name,logs,dispatch=BoundedReview(name,target,revision,BASE,source=source))
        check_file(witness)
        for item in record['logs']:check_file(item)
        return result

if __name__=='__main__':
    import sys,contextlib,traceback
    source,name=map(label,sys.argv[1:])
    provider.unlock()
    try:
        with (I/'logs'/(name+'-dispatch.log')).open('a') as output,contextlib.redirect_stdout(output),contextlib.redirect_stderr(output):
            try:ok=resume(source,name)
            except Exception:
                traceback.print_exc(limit=7)
                sys.exit(2)
        print(name,'reviewed',bool(ok))
        sys.exit(int(not ok))
    finally:provider.close()
