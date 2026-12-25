"""Deduplicate immutable public fixtures in settled non-field, detached disposable checkouts."""
from tree_paths import checkout_root
from pathlib import Path
import re,json,stat,hashlib,sys,os,ctypes,shutil,subprocess as sp
from graph import I,Halt,label
from share_cache import finger,share,plan
from ledger import snapshot
from workshop import exclusive
from agents import git

def eligible():
    # Field suites are already covered by share_cache. Keep rechecks, linked work
    # and all workspaces without a matching run out of this pass.
    with snapshot() as c:
        rows=c.execute("""SELECT r.name,r.revision FROM flow_run r
          WHERE r.state='open' AND EXISTS(SELECT 1 FROM flow_node n WHERE n.run=r.name)
          AND NOT EXISTS(SELECT 1 FROM flow_node n JOIN job j USING(id)
            WHERE n.run=r.name AND j.state!='done')
          AND NOT EXISTS(SELECT 1 FROM flow_edge e LEFT JOIN flow_node n ON n.run=e.child
            LEFT JOIN job j USING(id) WHERE e.source=r.name AND (j.state IS NULL OR j.state!='done'))
          ORDER BY r.name""").fetchall()
    return {label(name):rev for name,rev in rows if not name.startswith('field-') and not name.endswith('-verify')}

def source(name,rev):
    root=checkout_root(I)/label(name)
    if root.resolve()!=root or not (root/'.git').is_file() or (root/'.git').is_symlink():return None
    proof=I/'plans'/name/'npm-deps'
    prepared=I/'plans'/(name+'-worker')/'work-sha'
    if not ((proof.is_file() and not proof.is_symlink()) or
            (prepared.is_file() and not prepared.is_symlink() and prepared.read_text().strip()==rev)):return None
    if git(root,'rev-parse','HEAD')!=rev or git(root,'status','--porcelain'):return None
    if sp.run(['git','symbolic-ref','-q','HEAD'],cwd=root,capture_output=True).returncode!=1:return None
    return root

def listing(root,rev):
    rows=sp.check_output(['git','ls-tree','-rlz',rev,'--','docs/references','docs/evidence'],cwd=root)
    for entry in rows.split(b'\0'):
        if not entry:continue
        head,file=entry.split(b'\t',1)
        mode,kind,oid,n=head.split()
        if mode!=b'100644' or kind!=b'blob' or int(n)<8192:continue
        if not file.endswith((b'.png',b'.md',b'.json')):continue
        path=root/os.fsdecode(file)
        if path.resolve()!=path or not path.is_relative_to(root/'docs'):raise Halt('unexpected path')
        s=finger(path)
        if not s:continue
        if path.stat().st_size!=int(n) or hashlib.sha1(b'blob '+n+b'\0'+path.read_bytes()).hexdigest()!=oid.decode():
            raise Halt('tracked file changed')
        yield path,s

def run(apply):
    before=shutil.disk_usage(I).free
    clone=ctypes.CDLL(None,use_errno=True).clonefile if apply else None
    index={}
    total=count=0
    for name,rev in sorted(eligible().items()):
        memo=I/'plans'/name/'.shared-independent-docs'
        with exclusive('definition-'+name),exclusive('checkout-'+name):
            if eligible().get(name)!=rev or not (root:=source(name,rev)):continue
            if memo.is_symlink():raise Halt('invalid stamp')
            entries=list(listing(root,rev))
            mark=hashlib.sha256(repr([rev,[(str(p.relative_to(root)),s) for p,s in entries]]).encode()).hexdigest()
            if memo.exists() and memo.read_text()!=mark:raise Halt('stamp mismatch')
            known=memo.exists()
            added=0
            for path,s in entries:
                if s not in index:index[s]=path
                elif not known:
                    if apply:share(index[s],path,s,clone)
                    total+=s[-2]
                    added+=1
            if git(root,'status','--porcelain') or git(root,'rev-parse','HEAD')!=rev:raise Halt('changed while checking')
            if apply and not known:
                memo.parent.mkdir(exist_ok=True)
                with memo.open('x') as f:f.write(mark)
            print(name,added,flush=True)
            count+=added
    print('applied',apply,'copies',count,'bytes',total,'free change',shutil.disk_usage(I).free-before)
if __name__=='__main__':run(sys.argv[1:]==['--apply'])
