"""Run a fixed local transform in an explicitly prepared private worktree."""
from tree_paths import checkout_root
import os,subprocess as sp,sys
from types import SimpleNamespace
from graph import I,label,Halt
from delivery import regular,updated,git
from additions import creates,register
from assessment_gate import complete
from workshop import exclusive
from host_checks import run

def trial(recipe,name,tag,script,check):
    label(name)
    label(tag)
    repo=checkout_root(I)/name
    rev=recipe.REV
    with exclusive('checkout-'+name):
        if git(repo,'rev-parse','HEAD')!=rev or git(repo,'status','--porcelain'):raise Halt('invalid trial source')
        for side in ('master','worker'):
            if not complete(I/'plans'/(name+'-'+side),SimpleNamespace(revision=rev,base=os.environ['BASE'])):
                raise Halt('unfinished preflight')
        original={p:regular(repo/p,repo) for p in recipe.PATHS}
        new=creates(recipe) if hasattr(recipe,'CREATES') else ()
        original.update(dict.fromkeys(new,''))
        data=recipe.change(dict(original))
        if set(data)!=set(original) or not all(v and original[k]!=v for k,v in data.items()):raise Halt('trial drift')
        if new:register(repo,rev,new)
        try:
            for k,v in data.items():updated(repo/k,v)
            git(repo,'diff','--check')
            diff=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD'],cwd=repo)
            print('trial',tag,rev,len(diff),len(data),flush=True)
            with (I/'logs'/(tag+'.patch')).open('xb') as f:f.write(diff)
            audit=I/'logs'/(tag+'-audit.log')
            log=I/'logs'/(tag+'-linux.log')
            with audit.open('xb') as out:
                proc=sp.Popen([sys.executable,'-B','tools/architecture_check.py','audit','--base',os.environ['BASE']],cwd=repo,stdout=out,stderr=sp.STDOUT)
                try:
                    run(repo,log,'experiment',revision=rev,allowed=tuple(data),script=script)
                    print('checked',check(log),flush=True)
                finally:rc=proc.wait(timeout=520)
            text=audit.read_text()
            print('audit',rc,text.count('\nreview '),flush=True)
            if rc not in (0,2) or '\nerror ' in text.lower():raise Halt('audit failure')
        finally:
            for k in recipe.PATHS:
                if regular(repo/k,repo)==data[k]:updated(repo/k,original[k])
            for k in new:
                if regular(repo/k,repo) in ('',data[k]) and not git(repo,'diff','--cached','--name-only','--',k):
                    sp.run(['git','restore','--staged','--',k],cwd=repo,check=True)
                    (repo/k).unlink()
        if git(repo,'status','--porcelain'):raise Halt('private files need review')
