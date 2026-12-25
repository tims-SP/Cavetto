"""Compile fixed private Reader edits and compare audited worktree to the full index diff."""
from graph import I,Halt,label
from delivery import git,regular,updated
from additions import creates,register
from reader_session import *
import reader_session,os,sys
from reader_checks import SCRIPT,result,legacy
from host_checks import run

REV='96bc2c4be049d825cbe68ec9698415b7c32a3b8d'
REPO=I/'verified/reader-session-lab'
def lab(tag,do_test=True):
    if git(REPO,'rev-parse','HEAD')!=REV or git(REPO,'status','--porcelain'):raise Halt('different trial checkout')
    paths=(*PATHS,*CREATES)
    name=label('reader-session-'+tag)
    s={k:regular(REPO/k,REPO) for k in PATHS}
    s.update(dict.fromkeys(CREATES,''))
    data=change(s)
    if set(data)!=set(paths):raise Halt('incomplete transform')
    register(REPO,REV,creates(reader_session))
    try:
        for k,v in data.items():updated(REPO/k,v)
        git(REPO,'diff','--check')
        patch=sp.check_output(['git','diff','--no-ext-diff','--no-textconv','--binary','HEAD'],cwd=REPO)
        print('size',len(patch),'paths',len(git(REPO,'diff','--name-only','HEAD').splitlines()),flush=True)
        with (I/'logs'/(name+'.patch')).open('xb') as out:out.write(patch)
        audit=I/'logs'/(name+'-audit.log')
        with audit.open('xb') as out:
            proc=sp.Popen([sys.executable,'-B','tools/architecture_check.py','audit','--base',os.environ['BASE']],cwd=REPO,stdout=out,stderr=sp.STDOUT)
            try:
                if do_test:
                    linux=I/'logs'/(name+'-linux.log')
                    run(REPO,linux,'reader',revision=REV,allowed=paths,script=SCRIPT)
                    print('checked',result(linux),flush=True)
            finally:rc=proc.wait(timeout=400)
        text=audit.read_text()
        print('audit',rc,'review',text.count('\nreview '),'legacy',text.count('REVIEW-LEGACY-Reader'),flush=True)
        if rc not in (0,2):raise Halt('audit failed')
        print('boundary',legacy((I/'plans/reader-session-lab-master/audit').read_text(),text),flush=True)
    finally:
        for k in PATHS:
            if regular(REPO/k,REPO)==data[k]:updated(REPO/k,s[k])
        for k in CREATES:
            if regular(REPO/k,REPO) in ('',data[k]) and not git(REPO,'diff','--cached','--name-only','--',k):
                sp.run(['git','restore','--staged','--',k],cwd=REPO,check=True)
                (REPO/k).unlink()
if __name__=='__main__':lab(sys.argv[1],len(sys.argv)<3)
