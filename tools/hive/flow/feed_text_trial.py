from feed_text import *
from graph import I
from additions import register
from agents import git,digest
import subprocess as sp
from host_checks import run
import sys
REPO=I/'verified/feed-text-lab'
def begin():
    if git(REPO,'rev-parse','HEAD')!=REV:raise Halt('different trial')
    old=sp.check_output(['git','show',REV+':'+L],cwd=REPO).decode()
    changed=change({L:old,M:''})
    register(REPO,REV,CREATES)
    for p,s in changed.items():
        f=REPO/p
        if f.is_symlink() or f.read_text() not in (s,old if p==L else ''):raise Halt('edited trial')
        if f.read_text()!=s:f.write_text(s)
        print(digest(s.encode()),p,flush=True)
    sp.run(['git','diff','--check'],cwd=REPO,check=True)
if __name__=='__main__':
    begin()
    if sys.argv[1]=='smoke':
        print(run(REPO,I/'logs/feed-text-smoke-linux.log','feed-projection',revision=REV,
              allowed=(L,M),script='export CARGO_INCREMENTAL=0; cargo test --offline --locked -p cavetto-host-feeds --lib'))
    else:
        from feed_text_checks import execute
        print(execute(REPO,REV,sys.argv[1]))
