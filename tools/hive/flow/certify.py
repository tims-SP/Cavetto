"""Exact revision, trusted baseline, full existing checks and resumable independent rulings."""
from tree_paths import ensure_root
import os, json, re, subprocess as sp, sys, sqlite3
from pathlib import Path
from graph import Action, Spec, Flow, I, Result, identity, label, Halt
from agents import N, git, digest, Invalid, save, valid_review
from investigate import BASE
from delivery import proof, verify as check_file, exclusive
from iteration import verify

class ReviewBatch:
    @staticmethod
    def history(revision,logs):
        from review_inputs import history
        return history(revision,logs)
    def __init__(self,name,repo,rev,base):
        self.name=label(name)
        self.repo=repo
        self.rev=rev
        self.base=base
    def __call__(self,tracks,review,folder,history,sha):
        if sha!=self.rev or git(self.repo,'rev-parse','HEAD')!=self.rev:raise Halt('changed checkout')
        versions={key:(names,digest(data),issues) for key,names,data,issues in tracks}
        version=identity([versions,history,Path(__file__).read_text(),(I/'parts.py').read_text(),(I/'verify.py').read_text(),
                          Path(__file__).with_name('review_inputs.py').read_text()])
        if len(versions)!=len(tracks):raise Halt('duplicate edit group')
        registry={k:segment for segment in tracks for k in [segment[0]]}
        def segment(ctx):
            key=ctx.spec.params['group']
            if ctx.revision!=sha or not ctx.alive():raise Halt('stale selection')
            rec=review(registry[key],lease=ctx.token)
            path=folder/rec['log']
            meta=path.with_suffix('.meta.json')
            if json.loads(path.read_text())!=rec['opinion'] or not valid_review(rec['opinion'],versions[key][2]):
                raise Invalid('unmatched review')
            return Result(dict(group=key,verdict=rec['opinion']['verdict'],issues=len(rec['findings']),
                               delta=rec['sha256'],response=proof(path),metadata=proof(meta)))
        actions={'audit-part':Action(segment,remote=True,version=version)}
        p=Flow(I/'dispatch.db',self.name,sha,self.base,actions,max_nodes=len(tracks))
        p.add([Spec(label(k.lower()),'audit-part',{'group':k,'scope':names,'delta':digest(data),'rulings':len(issues)},
                   risk=5 if issues else 4 if k.startswith(('lifecycle','foundation')) else 3,attempts=3)
               for k,names,data,issues in tracks])
        print('review groups',len(tracks),'findings',sum(len(v[2]) for v in versions.values()),flush=True)
        states=p.run()
        if set(states.values())!={'done'}:
            raise Halt('outstanding rulings '+','.join(k for k,s in states.items() if s!='done'))
        if git(self.repo,'rev-parse','HEAD')!=sha or git(self.repo,'status','--porcelain'):
            raise Halt('candidate changed')
        with p.transaction() as c:
            results={r[0]:json.loads(r[1]) for r in c.execute("SELECT id,result FROM job JOIN flow_node USING(id) WHERE run=?",(self.name,))}
        parts=[]
        for k,names,data,issues in tracks:
            rec=results[p.prefix+k.lower()]
            path=check_file(rec['response'])
            metadata=json.loads(check_file(rec['metadata']).read_text())
            if (path.parent!=folder or rec['group']!=k or rec['delta']!=digest(data) or
                metadata['role']!='review' or metadata['exit']!=0):raise Halt('receipt mismatch')
            obj=json.loads(path.read_text())
            if not valid_review(obj,issues):raise Halt('incomplete rulings')
            parts.append(dict(group=k,files=names,sha256=rec['delta'],findings=issues,opinion=obj,log=path.name))
        return parts

def check_tree(target, revision):
    """Do not adopt another clone, a branch, a changed checkout or its parent."""
    from checkout_cache import detached
    detached(target,revision)
    def common(repo):
        return Path(git(repo,'rev-parse','--path-format=absolute','--git-common-dir')).resolve()
    if Path(git(target,'rev-parse','--show-toplevel')).resolve()!=target or common(target)!=common(N):
        raise Halt('unexpected checkout owner')


def install_fingerprint(target,revision):
    return identity([revision,*[digest((target/p/'package-lock.json').read_bytes()) for p in ('.','tools/node-compat')]])


def checkout(name,revision):
    target=ensure_root(I)/label(name)
    if not re.fullmatch('[0-9a-f]{40}',revision):raise Halt('expected full revision')
    with exclusive('checkout-'+label(name)[:62]):
        if target.is_symlink():raise Halt('unexpected checkout link')
        if not target.exists():
            sp.run(['git','worktree','add','--detach','--quiet',target,revision],cwd=N,check=True,timeout=100)
            from checkout_cache import fresh
            fresh(target,revision)
        check_tree(target,revision)
        marker=I/'plans'/name/'npm-deps'
        marker.parent.mkdir(exist_ok=True)
        fingerprint=install_fingerprint(target,revision)
        if not marker.exists() or marker.read_text()!=fingerprint or not all((target/p/'node_modules').is_dir() for p in ('.','tools/node-compat')):
            with (I/'logs'/(name+'-dependencies.log')).open('ab') as out:
                for sub in (target,target/'tools/node-compat'):
                    sp.run(['npm','ci','--no-fund','--no-audit'],cwd=sub,check=True,timeout=420,stdout=out,stderr=sp.STDOUT)
            marker.write_text(fingerprint)
    return target

def certify(name,revision,logs=()):
    label(name)
    if not git(N,'merge-base',BASE,revision)==BASE:raise Halt('unexpected baseline')
    target=checkout(name,revision)
    items=[]
    for f in logs:
        if not re.fullmatch('[a-z0-9._/-]+',f) or '..' in f or f.startswith('/'):raise Halt('unknown evidence')
        p=I/'logs'/f
        if not p.resolve().is_relative_to((I/'logs').resolve()) or p.is_symlink():raise Halt('unknown evidence')
        items.append(proof(p))
    record=dict(base=BASE,revision=revision,logs=items,branch=git(N,'branch','--show-current'))
    start=I/'plans'/name/'certify.json'
    if start.exists():
        if json.loads(start.read_text())!=record:raise Halt('new inputs require a fresh run')
    else:save(start,record)
    # Continue legacy runs against their original action manifest. Each new
    # candidate uses the bounded dispatcher and exact, short ruling IDs.
    from recheck import BoundedReview
    with sqlite3.connect(I/'dispatch.db',timeout=10) as c:
        legacy=c.execute("""SELECT 1 FROM flow_node WHERE run=?
            AND json_extract(definition,'$.params.mapping') IS NULL LIMIT 1""",(name,)).fetchone()
    batch=ReviewBatch if legacy else BoundedReview
    return verify.verify(target,name,logs,dispatch=batch(name,target,revision,BASE))

if __name__=='__main__':
    raise SystemExit(int(not certify(sys.argv[1],sys.argv[2],sys.argv[3:])))
