"""Privately installed npm trees may be retired only by the foreground session that observed them."""
from tree_paths import checkout_root
from pathlib import Path
import hashlib,os,stat,threading,json
from graph import I,Halt,label
from ledger import snapshot

FOLDERS=('node_modules','tools/node-compat/node_modules')

def stamp(root):
    # Compare inode, change time, mode, size and all names. Do not traverse
    # npm's symlinks into workspaces. Any change makes the tree ineligible.
    result=hashlib.sha256()
    for folder in FOLDERS:
        path=root/folder
        lock=path/'.package-lock.json'
        if path.resolve()!=path or lock.resolve()!=lock or not lock.is_file():
            raise Halt('unexpected install root')
        pending=[path]
        links={}
        while pending:
            entry=pending.pop()
            s=entry.lstat()
            if s.st_uid!=os.getuid():raise Halt('unexpected install owner')
            if stat.S_ISDIR(s.st_mode):
                pending.extend(sorted(entry.iterdir()))
            elif stat.S_ISREG(s.st_mode) and s.st_nlink>1:
                # esbuild installs its executable under both the platform
                # package and the wrapper. Account for every name in this
                # installation, never combining roots or following symlinks.
                k=(s.st_dev,s.st_ino)
                total,seen=links.get(k,(s.st_nlink,0))
                if total!=s.st_nlink:raise Halt('changing installation links')
                links[k]=(total,seen+1)
            elif s.st_nlink!=1 or not (stat.S_ISREG(s.st_mode) or stat.S_ISLNK(s.st_mode)):
                raise Halt('unexpected install record')
            result.update(os.fsencode(str(entry))+b'\0')
            result.update(repr((s.st_dev,s.st_ino,s.st_mode,s.st_nlink,s.st_size,s.st_mtime_ns,s.st_ctime_ns)).encode()+b'\0')
        if any(total!=seen for total,seen in links.values()):raise Halt('links outside installation')
    return result.hexdigest()

def eligible(c,p):
    # An unsuccessful primary suite or an unresolved review keeps its original environment.
    rows=list(c.execute("""SELECT j.role,j.state,j.result FROM flow_node n JOIN job j USING(id)
        JOIN flow_run r ON n.run=r.name WHERE r.name=? AND r.revision=? AND r.state='open'""",
        (p.name,p.revision)))
    if not rows or any(row[1]!='done' or not row[2] for row in rows):return False
    if p.mode=='delivery':return sum(row[0]=='handoff' for row in rows)==1
    if p.mode!='test':return False
    proof=[json.loads(r[2]) for r in rows if r[0]=='aggregate']
    if len(proof)!=1 or proof[0].get('failed')!=[] or proof[0].get('skipped')!=[]:return False
    children=list(c.execute("""SELECT json_extract(t.spec,'$.mode'),u.state,j.state
       FROM flow_plan t LEFT JOIN flow_run u ON u.name=t.name LEFT JOIN flow_node n ON n.run=t.name
       LEFT JOIN job j USING(id)
       WHERE t.name IN (SELECT child FROM flow_edge WHERE source=?)
          OR json_extract(t.spec,'$.observation')=?""",(p.name,p.name)))
    return any(row[0]=='assess' for row in children) and all(r[1]=='open' and r[2]=='done' for r in children)

class Foreground:
    def __init__(self,router):
        self.router=router
        self.lock=threading.Lock()
        self.owned={}
        self.results={}
    def fresh(self,p):
        if p.mode not in ('test','delivery'):return False
        folder=checkout_root(I)/label(p.name)
        return not folder.exists() and not folder.is_symlink()
    def register(self,p):
        try:
            item=stamp(checkout_root(I)/label(p.name))
            with self.lock:self.owned[p.name]=(p,item)
        except (Halt,OSError) as exc:
            with self.lock:self.results[p.name]='kept-'+type(exc).__name__
    def stamp(self,registry,names,blocked):
        state=self.router.stamp(registry,names,blocked)
        with self.lock:return (state,tuple(sorted(self.owned))) if state is not None else None
    def sweep(self,registry,names):
        from reclaim import reclaim
        from station import audit_proofs
        with self.lock:pending=dict(self.owned)
        for name,(p,item) in pending.items():
            if name not in names:continue
            try:
                with snapshot(registry.db) as c:
                    if not eligible(c,p):continue
                if registry.load(name).record()!=p.record() or not audit_proofs(name,registry.db)['passed']:
                    raise Halt('unconfirmed job')
                reclaim(name,delivered=p.mode=='delivery',expected_stamp=item)
                outcome='retired'
            except Exception as exc:
                outcome='kept-'+type(exc).__name__
            with self.lock:
                self.owned.pop(name,None)
                self.results[name]=outcome
    def run(self,registry,names,blocked,*,discover,local_only):
        if not local_only:self.sweep(registry,names)
        return self.router.run(registry,names,blocked,discover=discover,local_only=local_only)
