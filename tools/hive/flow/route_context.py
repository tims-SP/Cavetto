"""Freeze references to exact-revision field certificates when planning a batch."""
import json
from graph import I,Halt,label,encode
from ledger import snapshot
from field_intake import evidence

def eligible(registry,p):
    with snapshot(registry.db) as c:
        if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_run'").fetchone():
            return []
        return [x[0] for x in c.execute("""SELECT f.name FROM flow_run f JOIN flow_plan p USING(name)
             JOIN flow_node n ON n.run=f.name JOIN job j USING(id)
             WHERE f.revision=? AND f.base=? AND f.state='open' AND json_extract(p.spec,'$.mode')='test'
             AND j.role='aggregate' AND j.state='done'
             AND json_array_length(j.result,'$.skipped')=0 AND json_array_length(j.result,'$.failed')=0
             AND NOT EXISTS(SELECT 1 FROM flow_node a JOIN job b USING(id) WHERE a.run=f.name AND b.state!='done')
             ORDER BY f.name""",(p.revision,p.base))]

def freeze(registry,p,*,root=I):
    folder=root/'plans'/label(p.name)
    folder.mkdir(exist_ok=True)
    if folder.is_symlink() or folder.resolve()!=folder:raise Halt('unexpected plan path')
    file=folder/'field-sources.json'
    if file.is_symlink():raise Halt('unsafe source list')
    names=eligible(registry,p)
    prior=json.loads(file.read_text()) if file.exists() else None
    if prior is not None:
        if prior['plan']!=p.record() or not set(prior['fields']).issubset(names):raise Halt('planning inputs invalidated')
        names=sorted(prior['fields'])
    known={}
    fields={}
    for k in names:
        parent=registry.load(k)
        if parent.mode!='test' or (parent.revision,parent.base)!=(p.revision,p.base):raise Halt('mixed evidence')
        if parent.topics and not set(p.topics).intersection(parent.topics):continue
        receipt,facts=evidence(parent,registry)
        fields[k]=receipt
        for key,row in facts.items():
            topic=row['task']
            if topic not in p.topics:continue
            if row['platform'] not in ('local','linux') or type(row['tests'])!=int or row['tests']<1:raise Halt('invalid result')
            known.setdefault(topic,{}).setdefault(key,[]).append((k,row['platform'],row['tests']))
    source=dict(plan=p.record(),fields=fields)
    if prior is None:
        with file.open('x') as out:out.write(encode(source))
    elif prior!=source:raise Halt('certificate changed')
    return fields,known
