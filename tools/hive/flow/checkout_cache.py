"""Cost control for generated detached test trees on macOS.

Only clone regular, tracked, byte-identical pairs. Distinct inodes keep writes
private. Unknown files, symlinks, custom xattrs and unverified plans are skipped.
The checkout is complete before this optional pass, and works on non-APFS too.
"""
from tree_paths import checkout_root, workspace_space
from pathlib import Path
import sys,hashlib,os,stat,subprocess as sp,ctypes,tempfile
from graph import Halt,I,label
from agents import git
from workshop import exclusive
from share_cache import plan,attributes
from frozen_docs import eligible,source
DIRECTORIES=('docs','crates','apps','tools','tests','platforms','packages','benchmarks')

def owners():
    return {**eligible(),**dict(plan())}

def detached(root,revision):
    if (root.resolve()!=root or not (root/'.git').is_file() or (root/'.git').is_symlink()
        or git(root,'rev-parse','HEAD')!=revision
        or sp.run(['git','symbolic-ref','-q','HEAD'],cwd=root,capture_output=True).returncode!=1
        or git(root,'status','--porcelain')):
        raise Halt('cache requires a clean detached worktree')

def rows(root,rev):
    raw=sp.check_output(['git','ls-tree','-rlz',rev,'--',*DIRECTORIES],cwd=root)
    for row in raw.split(b'\0'):
        if not row:continue
        info,name=row.split(b'\t',1)
        mode,kind,blob,size=info.split()
        if mode!=b'100644' or kind!=b'blob' or int(size)<256:continue
        rel=Path(os.fsdecode(name))
        if rel.parts[0] not in DIRECTORIES or '..' in rel.parts or '.git' in rel.parts:raise Halt('unexpected source')
        yield rel,(blob,int(size))

def profile(path,record):
    blob,size=record
    if path.resolve()!=path:return
    st=path.lstat()
    if (st.st_nlink!=1 or not stat.S_ISREG(st.st_mode) or stat.S_IMODE(st.st_mode)!=0o644 or
        st.st_uid!=os.getuid() or getattr(st,'st_flags',0) or st.st_size!=size):return
    attr=attributes(path)
    if attr is None:return
    data=path.read_bytes()
    if hashlib.sha1(b'blob '+str(size).encode()+b'\0'+data).hexdigest().encode()!=blob:return
    return (st.st_uid,st.st_gid,attr,hashlib.sha256(data).digest())

def copy_pair(first,second,record,temp,clone):
    before=second.lstat()
    ref=profile(first,record)
    if not ref or ref!=profile(second,record):return False
    if clone(os.fsencode(first),os.fsencode(temp),0)!=0:
        code=ctypes.get_errno()
        raise OSError(code,os.strerror(code))
    try:
        os.utime(temp,ns=(before.st_atime_ns,before.st_mtime_ns))
        if (temp.stat().st_mtime_ns!=before.st_mtime_ns or first.stat().st_ino==temp.stat().st_ino or
            profile(temp,record)!=ref or profile(second,record)!=ref or
            (before.st_ino,before.st_ctime_ns)!=(second.lstat().st_ino,second.lstat().st_ctime_ns)):
            raise Halt('checkout changed while preparing')
        os.replace(temp,second)
        return True
    finally:
        temp.unlink(missing_ok=True)

def pairs(master,rev,target,head,supplement=False):
    reference=dict(rows(master,rev))
    for rel,record in rows(target,head):
        if record!=reference.get(rel):continue
        if supplement and record[1]>=8192 and rel.parts[:2] in (('docs','evidence'),('docs','references')):continue
        yield rel,record

def compact(master,rev,target,head,*,supplement=False,clone=None):
    if master==target:raise Halt('cannot use the checkout as its own source')
    detached(master,rev)
    detached(target,head)
    count=total=0
    with tempfile.TemporaryDirectory(dir=target,prefix='.private-copy-') as temp:
        tmp=Path(temp)/'clone'
        for rel,record in pairs(master,rev,target,head,supplement):
            if clone and not copy_pair(master/rel,target/rel,record,tmp,clone):continue
            count+=1
            total+=record[1]
    detached(target,head)
    return count,total

def anchor(exclude):
    for name,rev in sorted(owners().items(),key=lambda item:(not item[0].startswith('offline-'),item[0])):
        if name==exclude:continue
        root=source(name,rev)
        if root:return root,rev

def fresh(target,revision):
    if sys.platform!='darwin':return
    if target.parent!=checkout_root(I) or target.resolve()!=target:raise Halt('not a disposable checkout')
    pair=anchor(label(target.name))
    if not pair:return
    clone=getattr(ctypes.CDLL(None,use_errno=True),'clonefile',None)
    if not clone:return
    try:
        return compact(*pair,target,revision,clone=clone)
    except OSError as exc:
        import errno
        if exc.errno not in (errno.ENOTSUP,errno.EXDEV,errno.ENOSYS):raise
        detached(target,revision)

def existing(apply=False,limit=None):
    before=workspace_space(I)
    if sys.platform!='darwin':return
    clone=ctypes.CDLL(None,use_errno=True).clonefile if apply else None
    root,head=anchor('')
    n=count=total=0
    for name,rev in sorted(owners().items()):
        memo=I/'plans'/name/'.shared-supplement-v1'
        if name==root.name or memo.is_file():continue
        with exclusive('definition-'+name),exclusive('checkout-'+name):
            if owners().get(name)!=rev or not (target:=source(name,rev)):continue
            if memo.parent.resolve()!=memo.parent or memo.is_symlink():raise Halt('invalid cache stamp')
            k,size=compact(root,head,target,rev,supplement=True,clone=clone)
            if apply:
                memo.parent.mkdir(exist_ok=True)
                with memo.open('x') as f:f.write(rev+'\n')
            n+=1
            total+=size
            count+=k
            print(name,k,size,'free',workspace_space(I)//1048576,flush=True)
            if limit and n>=limit:break
    print('copies',n,count,total,'delta',workspace_space(I)-before,flush=True)
if __name__=='__main__':existing('--apply' in sys.argv,1 if '--one' in sys.argv else None)
