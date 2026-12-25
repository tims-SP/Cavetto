"""Create and verify a private checkpoint without recording a live provider session."""
import io, json, os, re, sqlite3, subprocess as sp, tarfile, tempfile
from datetime import datetime, timezone
from pathlib import Path
from graph import I,Halt
from ledger import snapshot,links,allowed_path
from agents import N,git,digest
from investigate import BASE
from workshop import exclusive

POOL=I.parent
ROOT=POOL.parent.parent
SOURCE=POOL/'flow'
ARCHIVES=I/'checkpoints'
PATTERN=re.compile(rb'(?:oc[_]sk[_]|sk[-]proj[-]|Bearer[ \t]+)[A-Za-z0-9_-]{20,}',re.I)
def inspect(raw):
    if PATTERN.search(raw):raise Halt('sensitive material excluded, archive stopped')
    return digest(raw)

def sources():
    # Gather only tracked sources. Never walk runtime or provider data.
    raw=sp.check_output(['git','ls-files','-z','--',POOL.relative_to(ROOT).as_posix()+'/'],cwd=ROOT)
    paths={ROOT/entry for entry in raw.decode().split(chr(0)) if entry}
    if not paths or POOL/'hive' not in paths or any(not p.is_file() for p in paths):
        raise Halt('incomplete tracked source')
    if any(p.resolve()!=p or not p.is_relative_to(POOL) or p.is_relative_to(ARCHIVES) for p in paths):
        raise Halt('unexpected source file')
    return {p:inspect(p.read_bytes()) for p in sorted(paths)}

def evidence(db):
    files={}
    with snapshot(db) as c:
        if c.execute('PRAGMA quick_check').fetchone()[0]!='ok':raise Halt('bad queue')
        count=0
        for result, in c.execute('SELECT result FROM flow_node JOIN job USING(id) WHERE result IS NOT NULL'):
            count+=1
            for ref in links(json.loads(result)):
                path=allowed_path(ref['path'])
                if not path or path.resolve()!=path or not path.is_file():raise Halt('evidence missing')
                if files.setdefault(path,ref['sha256'])!=ref['sha256']:raise Halt('inconsistent proof')
        active=c.execute("SELECT count(*) FROM job WHERE state='running'").fetchone()[0]
    return files,count,active

def archive(folder,tag,records):
    path=folder/(tag+'.tar.gz')
    keys={p.relative_to(ROOT).as_posix():v for p,v in records.items()}
    with tarfile.open(path,'x:gz',compresslevel=3) as out:
        for key in sorted(keys):
            src=ROOT/key
            data=src.read_bytes()
            if inspect(data)!=keys[key]:raise Halt('pinned data changed')
            info=tarfile.TarInfo(key)
            info.mode=0o700 if os.access(src,os.X_OK) else 0o600
            info.size=len(data)
            out.addfile(info,io.BytesIO(data))
    with tarfile.open(path,'r:gz') as check:
        remaining=keys.copy()
        for part in check:
            if not part.isfile() or digest(check.extractfile(part).read())!=remaining.pop(part.name):raise Halt('archive mismatch')
        if remaining:raise Halt('archive incomplete')
    (folder/(tag+'.sha256')).write_text(''.join(keys[k]+'  '+k+'\n' for k in sorted(keys)))

def save():
    now=datetime.now(timezone.utc)
    out=ARCHIVES/now.strftime('%Y%m%d-%H%M%S')
    with exclusive('product-local'),tempfile.TemporaryDirectory(dir=ARCHIVES) as tmp:
        folder=Path(tmp)/'state'
        folder.mkdir(mode=0o700)
        branch=git(N,'branch','--show-current')
        if not branch or git(N,'status','--porcelain'):raise Halt('checkpoint needs a clean named branch')
        ref='refs/heads/'+branch
        revision=git(N,'rev-parse','HEAD')
        if git(N,'merge-base',BASE,revision)!=BASE:raise Halt('invalid parent')
        bundle=folder/'cavetto.bundle'
        sp.run(['git','bundle','create',bundle,ref,'^'+BASE],cwd=N,check=True,capture_output=True)
        sp.run(['git','bundle','verify',bundle],cwd=N,check=True,capture_output=True)
        if git(N,'bundle','list-heads',str(bundle)).split()!=[revision,ref]:raise Halt('unexpected bundle')
        db=folder/'dispatch.db'
        with snapshot(detached=True) as origin,sqlite3.connect(db) as target:
            origin.backup(target)
        target.close()
        inspect(db.read_bytes())
        evidence_files,records,active=evidence(db)
        source_files=sources()
        archive(folder,'swarm-source',source_files)
        archive(folder,'evidence',evidence_files)
        meta=dict(utc=now.isoformat(),branch=branch,revision=revision,base=BASE,committed_only=True,
                  queue_records=records,active_at_snapshot=active,receipts=len(evidence_files),sources=len(source_files),
                  product_bundle_requires=BASE,manual_comparison_files=0)
        (folder/'manifest.json').write_text(json.dumps(meta,indent=2)+'\n')
        (folder/'README.md').write_text('# 本地进度副本\n\n产品包为增量 Git bundle，需已有 manifest.json 的基线。工具和回执按工作区相对路径归档。dispatch.db 为在线只读快照，活动租约不代表完成。恢复前先校验 SHA256SUMS，优先沿用工作目录中的最新队列。不要覆盖运行中的数据库。快照不含供应商授权或生成依赖，工具链、原始工作树和未引用的现场材料仍留在原机。\n')
        checks=''.join(inspect(p.read_bytes())+'  '+p.name+'\n' for p in sorted(folder.iterdir()))
        (folder/'SHA256SUMS').write_text(checks)
        if (git(N,'rev-parse','HEAD')!=revision or git(N,'branch','--show-current')!=branch
                or git(N,'status','--porcelain')):
            raise Halt('candidate changed')
        if out.exists():raise Halt('checkpoint name in use')
        folder.rename(out)
        return out.name,meta

if __name__=='__main__':
    os.umask(0o077)
    print(save())
