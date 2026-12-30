"""A later complete run may supply missing platform evidence, never cover a failure."""
import json, hashlib
from functools import lru_cache
from graph import I, identity, label

@lru_cache(maxsize=1024)
def _read(path,sha,stamp,summary):
    value=path.read_bytes()
    if hashlib.sha256(value).hexdigest()!=sha:raise ValueError('changed artifact')
    return json.loads(value) if summary else True

def _proof(root,name,p,*,summary=False):
    from pathlib import Path
    path=Path(root)/p['path']
    base=Path(root).resolve()/'logs'/label(name)
    if path.is_symlink() or path.resolve().parent!=base or not path.is_file():
        raise ValueError('invalid evidence location')
    s=path.stat()
    return _read(path,p['sha256'],(s.st_ino,s.st_size,s.st_ctime_ns,s.st_mtime_ns),summary)

def details(root,name,plan,summary):
    report=_proof(root,name,summary['evidence'],summary=True)
    if (report['revision'],report['base'])!=(plan['revision'],plan['base']):raise ValueError('moved report')
    cases=report['cases']
    if not cases or set(cases)!=set(report['outcomes']):raise ValueError('case coverage')
    scope={}
    counts={}
    for key,rows in cases.items():
        if not rows or rows[0]['platform']!='local' or len(rows)>2:raise ValueError('missing primary')
        if len(rows)==2 and (rows[0]['verdict']!='skipped' or rows[1]['platform']!='linux'):raise ValueError('bad retest')
        for row in rows:
            if row['case']!=key or row['verdict'] not in ('passed','skipped'):raise ValueError('failed test')
            if row['verdict']=='passed' and (row['exit'] or row['skips'] or row['tests']<1):raise ValueError('empty test')
            item=(row['path'],row['task'])
            if scope.setdefault(key,item)!=item:raise ValueError('case mismatch')
            for p in [row['evidence'],*row.get('extra',[])]:_proof(root,name,p)
        last=rows[-1]
        if report['outcomes'][key]!=last['verdict']:raise ValueError('result mismatch')
        counts[last['verdict']]=counts.get(last['verdict'],0)+1
    skipped=sorted(k for k,v in report['outcomes'].items() if v=='skipped')
    if summary['counts']!=counts or summary['failed'] or sorted(summary['skipped'])!=skipped:
        raise ValueError('aggregate mismatch')
    return scope,cases

def replacement(c,source,payload,root=I):
    if payload.get('failed') or not payload.get('skipped') or 'evidence' not in payload:return None
    if not c.execute("SELECT 1 FROM sqlite_master WHERE type='table' AND name='flow_plan'").fetchone():return None
    # Restrict comparison to a later Linux-enabled re-run of the identical declared suite.
    sql="""SELECT p.name,p.spec,p.stamp,p.created,r.revision,r.base,j.result
      FROM flow_plan p JOIN flow_run r USING(name) JOIN flow_node n ON n.run=p.name
      JOIN job j ON n.id=j.id WHERE r.state='open' AND j.role='aggregate' AND j.state='done'
      AND NOT EXISTS (SELECT 1 FROM flow_node a JOIN job b ON a.id=b.id WHERE a.run=p.name AND b.state!='done')"""
    try:
        row=c.execute(sql+" AND p.name=?",(source,)).fetchone()
        if not row or identity(row[1])!=row[2] or json.loads(row[6])!=payload:return None
        p=json.loads(row[1])
        if p['name']!=source or p['mode']!='test' or p['linux'] or (p['revision'],p['base'])!=(row[4],row[5]):return None
        siblings=c.execute(sql+" AND p.created>? AND r.revision=? AND r.base=? ORDER BY p.created DESC",(row[3],row[4],row[5]))
        before=None
        for name,data,stamp,_,_,_,result in siblings:
            if identity(data)!=stamp or json.loads(data)!=dict(p,name=name,linux=True):continue
            if any({r[0] for r in c.execute('SELECT source FROM flow_edge WHERE child=?',(n,))}!=set(p.get('after',[])) for n in (source,name)):
                continue
            other=json.loads(result)
            if other.get('failed') or other.get('skipped'):continue
            if before is None:before=details(root,source,p,payload)
            scope,cases=details(root,name,p,other)
            if scope!=before[0]:continue
            if all(cases[key][-1]['platform']=='linux' and cases[key][-1]['verdict']=='passed'
                   and cases[key][-1]['tests']>=before[1][key][-1]['tests'] for key in payload['skipped']):
                return name
    except (KeyError,TypeError,ValueError,IndexError,OSError):return None
    return None
