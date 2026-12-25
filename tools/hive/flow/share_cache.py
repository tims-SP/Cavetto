"""Share identical, generated build files via local copy-on-write. Retain all paths and hashes."""
from tree_paths import checkout_root
import os,ctypes,sys,stat,hashlib,subprocess as sp,tempfile,shutil
from graph import I,Halt,label
from agents import git
from workshop import exclusive
from ledger import snapshot
from pathlib import Path

def plan():
    with snapshot() as c:
        rows=c.execute("""SELECT p.name,u.revision FROM flow_plan p JOIN flow_run u USING(name)
        WHERE u.state='open' AND json_extract(p.spec,'$.mode') IN ('test','acceptance')
        AND EXISTS(SELECT 1 FROM flow_node WHERE run=p.name)
        AND NOT EXISTS(SELECT 1 FROM flow_node n JOIN job j USING(id) WHERE n.run=p.name AND j.state!='done')
        AND NOT EXISTS(SELECT 1 FROM flow_edge e LEFT JOIN flow_node n ON e.child=n.run LEFT JOIN job j USING(id)
             WHERE e.source=p.name AND (j.state IS NULL OR j.state IN ('ready','waiting','running')))
        ORDER BY p.created""").fetchall()
    return [(label(k),rev) for k,rev in rows if k.startswith('field-') or k.endswith('-verify')]

def attributes(path):
    lib=ctypes.CDLL(None,use_errno=True)
    buf=ctypes.create_string_buffer(2048)
    size=lib.listxattr(os.fsencode(path),buf,len(buf),0)
    if size<0:return None
    if not size:return b''
    if buf.raw[:size]!=b'com.apple.provenance\0':return None
    n=lib.getxattr(os.fsencode(path),b'com.apple.provenance',buf,len(buf),0,0)
    return buf.raw[:n] if n>=0 else None

def finger(path):
    st=path.lstat()
    if (not stat.S_ISREG(st.st_mode) or st.st_nlink!=1 or st.st_size<8192 or
        st.st_uid!=os.getuid() or getattr(st,'st_flags',0)):
        return None
    attrs=attributes(path)
    if attrs is None:return None
    return (st.st_mode,st.st_uid,st.st_gid,attrs,st.st_size,hashlib.sha256(path.read_bytes()).hexdigest())

def share(first,second,stamp,clone):
    before=second.stat()
    with tempfile.TemporaryDirectory(prefix='.share-',dir=second.parent) as tmp:
        dest=Path(tmp)/'generated'
        if clone(os.fsencode(first),os.fsencode(dest),0)!=0:
            err=ctypes.get_errno()
            raise OSError(err,os.strerror(err))
        os.utime(dest,ns=(before.st_atime_ns,before.st_mtime_ns))
        if (finger(dest)!=stamp or finger(second)!=stamp or before.st_ino!=second.stat().st_ino or
            before.st_mtime_ns!=dest.stat().st_mtime_ns or dest.stat().st_ino==first.stat().st_ino):
            raise Halt('cache changed while preparing')
        os.replace(dest,second)
        if finger(second)!=stamp:raise Halt('hash changed')

def snapshots(root,rev,references=False,medium=False):
    # Only existing frozen fixtures and reference copies in disposable worktrees.
    # Use Git object identity as well as a byte hash, retaining path and metadata.
    directory='docs/references' if references else 'docs/evidence'
    suffix=b'.md' if references else b'.png'
    files=sp.check_output(['git','ls-tree','-r','-z',rev,'--',directory],cwd=root)
    for row in files.split(b'\0'):
        if not row:continue
        mode,kind,name=row.split(b' ',2)
        object_id,path=name.split(b'\t',1)
        if (mode,kind)!=(b'100644',b'blob') or not path.endswith(suffix):continue
        file=root/os.fsdecode(path)
        if file.resolve()!=file or not file.is_relative_to(root/directory):raise Halt('fixture path drift')
        size=file.stat().st_size
        if size<8192 or (size<65536)!=medium:continue
        data=file.read_bytes()
        if hashlib.sha1(b'blob '+str(len(data)).encode()+b'\0'+data).hexdigest()!=object_id.decode():
            raise Halt('unexpected fixture')
        yield file

def run(apply=False,fixtures=False,references=False,maps=False,medium=False,*,include_completed=False):
    def completed():
        if include_completed:
            from frozen_docs import eligible
            return sorted(set(plan()).union(eligible().items()))
        return plan()
    index={}
    stat_bytes=stat_count=0
    clone=ctypes.CDLL(None,use_errno=True).clonefile if apply else None
    before=shutil.disk_usage(I).free
    for name,revision in completed():
        root=checkout_root(I)/name
        folder=root/'dist'
        if not folder.is_dir() or folder.resolve()!=folder:continue
        with exclusive('definition-'+name),exclusive('checkout-'+name):
            if ((name,revision) not in completed() or git(root,'rev-parse','HEAD')!=revision or git(root,'status','--porcelain')
                or git(root,'ls-files','--','dist') or not (I/'plans'/name/'npm-deps').is_file()
                or not sp.run(['git','symbolic-ref','-q','HEAD'],cwd=root,capture_output=True).returncode):continue
            sp.run(['git','check-ignore','-q','dist/'],cwd=root,check=True)
            kind='medium' if medium else 'references' if references else 'snapshots' if fixtures else 'maps' if maps else 'js'
            memo=I/'plans'/name/('.shared-'+kind)
            if memo.is_symlink():raise Halt('cache marker changed')
            files=(snapshots(root,revision,references,medium) if fixtures or references or medium else
                   [p for p in sorted(folder.glob('*.js.map' if maps else '*.js')) if p.lstat().st_size>=65536])
            stamps=[(p,s) for p in files if (s:=finger(p))]
            signature=hashlib.sha256(repr([revision,[(str(p.relative_to(root)),s) for p,s in stamps]]).encode()).hexdigest()
            unchanged=memo.is_file() and memo.read_text()==signature
            for p,stamp in stamps:
                if stamp in index and not unchanged:
                    if apply:share(index[stamp],p,stamp,clone)
                    stat_bytes+=stamp[-2];stat_count+=1
                else:index.setdefault(stamp,p)
            if git(root,'status','--porcelain'):raise Halt('dirty checkout')
            if apply and not unchanged:
                with tempfile.TemporaryDirectory(dir=memo.parent) as d:
                    temp=Path(d)/'index'
                    temp.write_text(signature)
                    os.replace(temp,memo)
    print('applied',apply,'files',stat_count,'matching bytes',stat_bytes,'free change',shutil.disk_usage(I).free-before)
if __name__=='__main__':
    mode=set(sys.argv[1:])-{'--apply'}
    if len(mode)>1 or not mode<={'--snapshots','--references','--maps','--medium'}:raise ValueError('unsupported arguments')
    run('--apply' in sys.argv,'--snapshots' in mode,'--references' in mode,'--maps' in mode,'--medium' in mode)
