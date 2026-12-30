"""Automatic preparation for a registered delivery, under Station's definition lock."""
from tree_paths import checkout_root, workspace_space
from graph import Halt,label,I,identity,encode
from agents import N,git
from delivery import accepted_path
from assessment_gate import complete,prepare_one
from certify import checkout
from workshop import exclusive
from additions import creates
import json

def scope(recipe):
    paths=tuple(recipe.PATHS)
    if hasattr(recipe,'CREATES'):paths+=creates(recipe)
    if not paths or not all(map(accepted_path,paths)) or len(set(paths))!=len(paths):
        raise Halt('invalid delivery files')
    return sorted(paths)

def product(revision):
    if (git(N,'branch','--show-current')!='iterate/20261224-resume' or
        git(N,'rev-parse','HEAD')!=revision or git(N,'status','--porcelain')):
        raise Halt('await a clean pinned candidate')

def prepare(p,entry):
    if entry.origin or p.mode!='delivery' or p.revision!=entry.revision or p.contract!=entry.fingerprint():
        raise Halt('invalid automatic delivery')
    name=label(p.name)
    paths=scope(entry.source)
    root=I/'plans'/name
    target=checkout_root(I)/name
    stamp=root/'delivery-input.json'
    folders=[I/'plans'/(name+'-'+side) for side in ('master','worker')]
    spec={'contract':p.contract,'parent':p.revision,'base':p.base,'files':paths}
    if any(t.resolve()!=t or t.is_symlink() for t in (root,stamp,target,*folders)):
        raise Halt('unexpected delivery path')
    if stamp.is_file():
        if json.loads(stamp.read_text())!=spec:raise Halt('delivery setup drift')
        if all(complete(d,p) for d in folders) and target.is_dir():
            if git(target,'rev-parse','HEAD')!=p.revision:raise Halt('changed delivery checkout')
            if git(target,'status','--porcelain') or (target/'node_modules').is_dir():
                return target
    else:
        if target.exists() or any(d.exists() for d in folders) or root.exists():
            raise Halt('refusing to adopt an unregistered checkout')
        product(p.revision)
        root.mkdir()
        with stamp.open('x') as f:f.write(encode(spec))
    from frontier import MIB,CHECKOUT_MIB,HEADROOM_MIB
    if workspace_space(I)//MIB < HEADROOM_MIB+CHECKOUT_MIB:
        raise Halt('insufficient delivery workspace')
    with exclusive('product-local'):
        product(p.revision)
        prepare_one(p,N,folders[0].name,paths)
        product(p.revision)
    repo=checkout(name,p.revision)
    if repo!=target:raise Halt('different delivery checkout')
    prepare_one(p,repo,folders[1].name,paths)
    if not all(complete(d,p) for d in folders):raise Halt('delivery preflight missing')
    return repo
