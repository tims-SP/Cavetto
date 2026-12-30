"""Restore reproducible prerequisites for checked field snapshots before resuming."""
from tree_paths import checkout_root
import json,os,re,subprocess as sp
from pathlib import Path
from types import SimpleNamespace
from dataclasses import replace
from graph import I,identity,Halt,label
from workshop import exclusive
from agents import git,digest
from certify import checkout
from field_suite import architecture_base,select
import matrix

# A full plan + audit can take ten minutes alongside cold builds. The
# process group must stop writing before a retry archives the same directory.
PREFLIGHT_SECONDS = 1200

HEADER_SECONDS = re.compile(r'[ \t]*([0-9]{1,6}(?:\.[0-9]{1,6})?)[ \t]*s[ \t]*\r?(?:\n|\Z)')

def complete(folder,p,*,report_seconds=None):
    """Only accept a complete report from the pinned tree and expected baseline."""
    items=[folder/k for k in ('work-sha','plan','audit')]
    if folder.is_symlink() or any(f.is_symlink() or not f.is_file() for f in items):return False
    try:
        if items[0].read_text().strip()!=p.revision:return False
        plan_bytes, audit_bytes = (item.read_bytes() for item in items[1:])
        paths=getattr(p,'preflight_paths',None)
        if paths is not None:
            marker=folder/'scope'
            if marker.is_symlink() or not marker.is_file():return False
            reports=dict(plan=digest(plan_bytes),audit=digest(audit_bytes))
            if json.loads(marker.read_text())!=dict(seat=folder.name,paths=paths,reports=reports):return False
        plan=plan_bytes.decode()
        plan_start = 'plan '+p.base+' -> worktree '
        if not plan.startswith(plan_start):return False
        body=json.loads(plan[plan.index('{'):])
        if not isinstance(body,dict) or not all(isinstance(body.get(k),list)
            for k in ('direct','consumers','components','contracts','features','tasks')):return False
        audit=audit_bytes.decode()
    except (ValueError,OSError,RecursionError):return False
    audit_start = '工作树 '+p.revision+' 基线 '+p.base+' '
    if not audit.startswith(audit_start):return False
    if re.search(r'(?m)^(?:FAIL|ERROR|isolation incomplete|not ok)(?:\s|$)',audit):return False
    if len(re.findall(r'(?m)^本次检查退出码 ',audit))!=1:return False
    if not re.fullmatch(r'本次检查退出码 [02](?: .*)?',audit.rstrip().splitlines()[-1]):return False
    # Read only the checked bytes. Missing timings in older reports are fine.
    if report_seconds is not None:
        for name, text, prefix in (('plan',plan,plan_start),('audit',audit,audit_start)):
            if match := HEADER_SECONDS.match(text, len(prefix)):
                report_seconds[name] = float(match[1])
    return True

def check_folder(folder,p):
    if folder.is_symlink() or not folder.is_dir():raise Halt('unexpected previous preflight')
    for k in ('work-sha','plan','audit','scope'):
        if (folder/k).is_symlink():raise Halt('unexpected preflight link')
    marker=folder/'work-sha'
    if marker.exists() and marker.read_text().strip()!=p.revision:raise Halt('foreign preflight')

def prepare_one(p,repo,key,paths,*,out=None,report_seconds=None):
    """Caller holds the source lock. Preserve the first attempt even if retry fails."""
    folder=I/'plans'/label(key)
    if complete(folder,p,report_seconds=report_seconds):return 'reused'
    if folder.exists() or folder.is_symlink():
        check_folder(folder,p)
        old=I/'logs'/'preflight-retries'/key
        old.mkdir(exist_ok=True,parents=True)
        index=1
        while (old/str(index)).exists() or (old/str(index)).is_symlink():index+=1
        folder.rename(old/str(index))
    cmd = [I/'prep',key,*paths]
    rc = matrix.run_logged(cmd, cwd=repo, out=out, timeout=PREFLIGHT_SECONDS,
                           env=dict(os.environ,N=str(repo),BASE=p.base))
    if rc == 124:
        raise sp.TimeoutExpired(cmd,PREFLIGHT_SECONDS)
    if rc:
        raise sp.CalledProcessError(rc,cmd)
    if not complete(folder,p,report_seconds=report_seconds):raise Halt('unfinished preflight')
    return 'generated'

def prepare_focus(source,revision,base,worker,paths):
    """Only restore a registered read-only checkout when its preparation is incomplete."""
    p=SimpleNamespace(revision=revision,base=base)
    label(source)
    if not label(worker).endswith('-worker'):raise Halt('invalid worker plan')
    keys=(worker[:-7]+'-master',worker)
    with exclusive('definition-'+source):
        repo=checkout_root(I)/source
        if repo.is_symlink() or not repo.is_dir() or git(repo,'rev-parse','HEAD')!=revision or git(repo,'status','--porcelain'):
            raise Halt('focus requires an existing clean snapshot')
        missing=[]
        for key in keys:
            folder=I/'plans'/label(key)
            if complete(folder,p):continue
            if folder.exists() or folder.is_symlink():check_folder(folder,p)
            missing.append(key)
        if missing:
            if checkout(source,revision)!=repo:raise Halt('different source checkout')
            for key in missing:prepare_one(p,repo,key,paths)
        return repo

def prepare(p,parent):
    p=replace(p,base=architecture_base(p.revision,p.base))
    paths=sorted({row[2] for row in select(p.topics).values()})
    with exclusive('definition-'+parent.name):
        repo=checkout(parent.name,p.revision)
        for kind in ('master','worker'):
            prepare_one(p,repo,p.name+'-'+kind,[*paths,'docs/product/catalog.json'])


def restore_field(p):
    """Restore missing prerequisites from a checkpoint, never rerun completed cases.

    The caller holds the definition lock and has verified the original receipts.
    A complete local copy needs no npm installation, including after cache retirement.
    """
    from certify import check_tree
    p=replace(p,base=architecture_base(p.revision,p.base))
    key = label(p.name) + '-field'
    folder = I / 'plans' / key
    marker = folder / 'ready'
    paths = [path for _, _, path in select(p.topics).values()]
    expected = identity([p.revision, paths, p.base])
    if folder.exists() or folder.is_symlink():
        check_folder(folder, p)
    if marker.is_symlink() or (marker.exists() and marker.read_text() != expected):
        raise Halt('field scope changed')
    repo = checkout_root(I) / p.name
    if repo.is_symlink():
        raise Halt('unexpected field checkout link')
    if repo.exists() and marker.is_file() and complete(folder, p):
        check_tree(repo, p.revision)
        return
    repo = checkout(p.name, p.revision)
    prepare_one(p, repo, key, ['tools/build.mjs', *paths])
    if not marker.exists():
        with marker.open('x') as output:
            output.write(expected)
