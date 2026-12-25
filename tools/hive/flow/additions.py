"""Extend an isolated delivery with explicitly registered new Rust modules.

The before image is absent, never a template from a worker response. Git's
intent-to-add exposes the uncommitted source to the normal checks and audit.
"""
import os,re,subprocess as sp
from delivery import Delivery,regular,accepted_path,Halt,git,receipt,verify
from graph import identity
from pathlib import Path

def validate(files):
    if (type(files) is not tuple or not files
        or not all(accepted_path(p) and re.fullmatch(r'crates/[a-z0-9-]+/src/(?:[a-z0-9_]+/)*[a-z0-9_]+\.rs',p) for p in files)
        or len(set(files))!=len(files)):
        raise Halt('invalid Rust module declaration')
    return files

def creates(recipe):
    files=validate(getattr(recipe,'CREATES',()))
    if set(files).intersection(recipe.PATHS):raise Halt('overlapping module declaration')
    return files

def check_before(root,original,created=()):
    if created:
        validate(created)
        if not set(created)<=set(original):raise Halt('undeclared module')
    for key,prior in original.items():
        path=root/key
        if key in created:
            if (prior!='' or path.resolve()!=path or path.is_symlink() or path.exists() or
                not path.parent.is_dir() or git(root,'ls-files','--',key) or
                sp.run(['git','check-ignore','-q','--',key],cwd=root).returncode!=1):
                raise Halt('new module path not vacant')
        elif regular(path,root)!=prior:raise Halt('local changes')

def scan(stage,revision,files):
    validate(files)
    if (stage.resolve()!=stage or (stage/'.git').is_symlink() or
        not (stage/'.git').is_file() or git(stage,'rev-parse','HEAD')!=revision or
        sp.run(['git','symbolic-ref','-q','HEAD'],cwd=stage,capture_output=True).returncode!=1):
        raise Halt('expected a detached private checkout')
    if git(stage,'ls-tree','-r','--name-only',revision,'--',*files):raise Halt('addition already tracked')
    missing=[]
    for k in files:
        path=stage/k
        if (path.resolve()!=path or not path.parent.is_dir() or path.is_symlink()
            or git(stage,'cat-file','-t',revision+':'+str(Path(k).parent))!='tree'):
            raise Halt('new module needs a real existing parent')
        tracked=git(stage,'ls-files','--',k)
        if path.exists():
            if tracked!=k:raise Halt('unowned file at proposed path')
            regular(path,stage)
        elif tracked:raise Halt('unfinished index entry')
        else:
            if sp.run(['git','check-ignore','-q','--',k],cwd=stage).returncode!=1:
                raise Halt('ignored module')
            missing.append(k)
    return missing

def register(stage,revision,files):
    if git(stage,'diff','--cached','--name-only'):raise Halt('unexpected staged edit')
    missing=scan(stage,revision,files)
    if not missing:return
    if len(missing)!=len(files) or git(stage,'status','--porcelain'):raise Halt('not a fresh checkout')
    owned={}
    try:
        for key in missing:
            target=stage/key
            with target.open('xb') as f:owned[key]=os.fstat(f.fileno()).st_ino
            target.chmod(0o644)
        sp.run(['git','add','--intent-to-add','--',*missing],cwd=stage,check=True,timeout=10)
    except BaseException:
        for key,ino in owned.items():
            p=stage/key
            if (not p.is_symlink() and p.is_file() and p.stat().st_ino==ino and
                p.stat().st_size==0 and not git(stage,'ls-files','--',key)):p.unlink()
        raise
    if scan(stage,revision,files) or git(stage,'diff','--cached','--name-only'):raise Halt('invalid intent')

class ModuleDelivery(Delivery):
    def __init__(self,recipe,*args,**kw):
        self.created=creates(recipe)
        super().__init__(recipe,*args,**kw)
        self.paths.update(self.created)
        self.original.update(dict.fromkeys(self.created,''))

    def assert_scope(self,ctx,expected=None):
        missing=scan(self.stage,self.revision,self.created)
        if not missing:return super().assert_scope(ctx,expected)
        if expected or set(missing)!=set(self.created):raise Halt('incomplete added modules')
        if not ctx.alive() or git(self.stage,'status','--porcelain'):raise Halt('not a fresh candidate')
        for key in self.paths-set(self.created):
            if regular(self.stage/key,self.stage)!=self.original[key]:raise Halt('different tracked input')

    def candidate(self,ctx):
        self.assert_scope(ctx)
        dev=ctx.inputs['develop']
        receipt(dev,'develop')
        content=self.r.transform(self.original,dev['decision'])
        if (identity(content)!=dev['content'] or set(content)!=self.paths or
            not all(type(content[k]) is str and content[k].strip() for k in self.created)):
            raise Halt('unapproved additions')
        register(self.stage,self.revision,self.created)
        return super().candidate(ctx)

    def audit(self,ctx):
        result=super().audit(ctx)
        if hasattr(self.r,'audit_delta'):
            result.data['delta']=self.r.audit_delta(self,verify(result.data['audit']))
        return result
