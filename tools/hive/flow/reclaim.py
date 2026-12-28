"""Recover only disposable npm ci caches in finished, clean isolated test worktrees."""
from tree_paths import checkout_root
from ledger import snapshot,DB
from graph import label,Halt,I,identity
from agents import git,digest
from collections import Counter

def settled_review(c,name,recovery):
    """Include recovered source checkouts only after a complete review exists."""
    rows=list(c.execute("""SELECT n.run,r.revision,j.role,j.state FROM flow_node n JOIN job j USING(id)
        JOIN flow_run r ON r.name=n.run WHERE n.run IN (?,?)""",(name,recovery)))
    revisions={row[1] for row in rows}
    sources=Counter(row[3] for row in rows if row[0]==name)
    fixed=Counter(row[3] for row in rows if row[0]==recovery)
    if (len(revisions)!=1 or any(row[2]!='audit-part' for row in rows)
        or set(sources)!={'done','blocked'} or set(fixed)!={'done'}):
        raise Halt('review still active')
    revision=revisions.pop()
    folder=I/'logs'/(recovery+'-'+revision[:10])
    report=json.loads((folder/'review.json').read_text())
    parts=json.loads((folder/'review-parts.json').read_text())
    if (parts['sha']!=revision or report['sha']!=revision or report['sha256']!=parts['sha256']
        or report['sha256']!=digest((folder/'candidate.patch').read_bytes())
        or len(parts['parts'])!=sum(sources.values()) or len(set(x['group'] for x in parts['parts']))!=len(parts['parts'])):
        raise Halt('incomplete recovery')
    return dict(name=name,revision=revision)
from workshop import exclusive
from pathlib import Path
import json,sys,shutil,subprocess as sp

def finished_patch(c,name):
    row=c.execute("""SELECT p.spec,p.stamp FROM flow_plan p JOIN flow_run r USING(name)
       WHERE p.name=? AND r.state='open' AND json_extract(p.spec,'$.mode')='delivery'
       AND NOT EXISTS(SELECT 1 FROM flow_plan other WHERE other.name!=p.name
             AND json_extract(other.spec,'$.observation')=p.name)""",(name,)).fetchone()
    if not row or identity(row[0])!=row[1]:raise Halt('unknown private stage')
    plan=json.loads(row[0])
    rows=list(c.execute("""SELECT j.role,j.state,j.result FROM flow_node n JOIN job j USING(id)
                            WHERE n.run=?""",(name,)))
    if (not rows or any(row[1] not in ('done','blocked') for row in rows)
        or sum(r[0]=='handoff' for r in rows)!=1):raise Halt('delivery not settled')
    records=[json.loads(r[2]) for r in rows if r[0]=='candidate' and r[1]=='done']
    if len(records)!=1:raise Halt('missing candidate')
    return plan,records[0]

def match_patch(target,spec,record):
    from ledger import allowed_path
    stamp=I/'plans'/spec['name']/'delivery-input.json'
    if stamp.resolve()!=stamp or not stamp.is_file():raise Halt('no automatic delivery stamp')
    data=json.loads(stamp.read_text())
    files=record['files']
    if (data!={'base':spec['base'],'parent':spec['revision'],'contract':spec['contract'],'files':files}
        or any(Path(path).name in ('package-lock.json','package.json') for path in files)
        or git(target,'diff','--cached','--name-only')
        or git(target,'ls-files','--others','--exclude-standard')
        or sorted(git(target,'diff','--name-only','HEAD').splitlines())!=files):
        raise Halt('private source changed')
    path=allowed_path(record['candidate']['path'])
    raw=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD','--',*files],cwd=target)
    if (not path or path.parent!=I/'logs'/spec['name'] or path.resolve()!=path or path.read_bytes()!=raw
        or digest(raw)!=record['patch'] or record['patch']!=record['candidate']['sha256']):
        raise Halt('different candidate bytes')

def consumed_lab(c,name,target):
    # This archived SDK trial predates its delivery by two unrelated commits.
    # Compare every changed byte with the actually accepted candidate.
    if name!='sdk-init-lab':raise Halt('unregistered trial')
    source,patch=finished_patch(c,'sdk-init-q1')
    if not c.execute("SELECT 1 FROM job WHERE id='sdk-init-q1:handoff' AND state='done'").fetchone():
        raise Halt('missing handoff')
    from sdk_init_lab import REV,PATHS
    if (git(target,'rev-parse','HEAD')!=REV or git(target,'merge-base',source['revision'],REV)!=REV
        or sorted(git(target,'diff','--name-only','HEAD').splitlines())!=sorted(PATHS)
        or git(target,'ls-files','--others','--exclude-standard') or git(target,'diff','--cached','--name-only')):
        raise Halt('different SDK trial')
    raw=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD','--',*sorted(PATHS)],cwd=target)
    from delivery import verify
    if digest(raw)!=patch['patch'] or verify(patch['candidate']).read_bytes()!=raw:
        raise Halt('trial differs from accepted source')
    return dict(name=name,revision=REV)

def reclaim(name,*,delivered=False,expected_stamp=None,expected_runs=None):
    target=checkout_root(I)/label(name)
    with exclusive('definition-'+name),exclusive('checkout-'+name):
        with snapshot() as c:
            row=c.execute("""SELECT p.spec FROM flow_plan p JOIN flow_run r USING(name)
            WHERE r.state='open' AND p.name=? AND EXISTS(SELECT 1 FROM flow_node WHERE run=p.name)
            AND NOT EXISTS (SELECT 1 FROM flow_node n JOIN job j USING(id)
              WHERE n.run=p.name AND j.state!='done')
            AND NOT EXISTS (SELECT 1 FROM flow_edge e LEFT JOIN flow_plan child ON e.child=child.name
              LEFT JOIN flow_node n ON e.child=n.run LEFT JOIN job j USING(id)
              WHERE e.source=p.name AND (j.state IS NULL OR (j.state!='done'
              AND NOT (j.state='blocked' AND coalesce(json_extract(child.spec,'$.mode'),'')='delivery'
              AND EXISTS(SELECT 1 FROM job stop JOIN flow_node tail USING(id)
              WHERE tail.run=e.child AND stop.role='handoff' AND stop.state='blocked')))))""",(name,)).fetchone()
            sessions={'audit-r3':['audit-r3'],'audit-r4':['audit-r4'],'contrast-r7':['contrast-r7'],
                      'audit-6f38':['audit-6f38'],'audit-da38':['audit-da38'],'audit-save-remote':['audit-save-remote'],
                      'audit-d680':['audit-d680','work-r14'],'audit-ab75':['audit-ab75'],
                      'audit-f43b':['audit-f43b'],'audit-002f':['audit-002f'],'audit-89ef':['audit-89ef'],
                      'field-r4':['field-r4','work-r4','work-r5','work-r6','work-r7'],
                      'focus-r8':['work-r8','work-r9']}
            if name=='sdk-init-lab' and not delivered:
                spec=consumed_lab(c,name,target)
            elif delivered:
                spec,patch=finished_patch(c,name)
            elif row is None and name=='audit-7231':
                spec=settled_review(c,name,'audit-7231-r1')
            elif row is None and name in sessions:
                revisions=set()
                for run in sessions[name]:
                    rows=c.execute("""SELECT DISTINCT r.revision,j.state FROM flow_node n JOIN job j USING(id)
                        JOIN flow_run r ON n.run=r.name WHERE r.name=?""",(run,)).fetchall()
                    if not rows or any(state!='done' for rev,state in rows):raise Halt('session remains open')
                    revisions.update(rev for rev,_ in rows)
                if len(revisions)!=1:raise Halt('ambiguous session')
                spec=dict(name=name,revision=revisions.pop())
            elif row is not None:
                spec=json.loads(row[0])
                if spec['mode'] not in ('test','acceptance') or spec['name']!=name:raise Halt('unsupported owner')
            else:raise Halt('no completed checkout')
        if target.is_symlink() or target.resolve().parent!=(checkout_root(I)).resolve():raise Halt('unexpected worktree')
        if git(target,'rev-parse','HEAD')!=spec['revision'] or spec['name']!=name:raise Halt('work in progress')
        if delivered:match_patch(target,spec,patch)
        elif name!='sdk-init-lab' and git(target,'status','--porcelain'):raise Halt('work in progress')
        if not sp.run(['git','symbolic-ref','-q','HEAD'],cwd=target,capture_output=True).returncode:raise Halt('attached branch')
        folders=('.','tools/node-compat')
        expected=identity([spec['revision'],*[digest((target/q/'package-lock.json').read_bytes()) for q in folders]])
        if (I/'plans'/name/'npm-deps').read_text()!=expected:raise Halt('unknown install')
        discard=[]
        for q in folders:
            sub=target/q/'node_modules'
            if not sub.is_dir():continue
            if sub.is_symlink() or sub.resolve()!=sub or git(target,'ls-files','--',str(sub)) or not (sub/'.package-lock.json').is_file():raise Halt('unexpected contents')
            sp.run(['git','check-ignore','-q',str(sub)],cwd=target,check=True)
            discard.append((q,sub))
        if expected_stamp is not None:
            from dependency_cache import eligible,stamp
            from station import Registry,audit_proofs
            if not expected_runs or not all(audit_proofs(run,DB)['passed'] for run in expected_runs):
                raise Halt('unconfirmed job evidence')
            if stamp(target)!=expected_stamp:raise Halt('private dependencies changed')
            # A review or observer can arrive during the receipt checks.
            with snapshot() as c:
                if eligible(c,Registry.registered(c,name))!=expected_runs:raise Halt('consumers changed')
        for q,sub in discard:
            shutil.rmtree(sub)
            print(name,spec['revision'],q,flush=True)
if __name__=='__main__':
    private=sys.argv[1:2]==['--settled-delivery']
    for name in sys.argv[2 if private else 1:]:reclaim(name,delivered=private)
