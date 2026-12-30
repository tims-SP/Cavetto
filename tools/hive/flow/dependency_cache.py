"""Privately installed npm trees may be retired only by the foreground session that observed them."""
from tree_paths import checkout_root
from pathlib import Path
import hashlib,os,stat,threading,json
from graph import I,Halt,label,identity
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

def completed(c,p):
    rows=list(c.execute("""SELECT n.id,j.role,j.state,j.result FROM flow_run r JOIN flow_node n ON n.run=r.name
        LEFT JOIN job j USING(id) WHERE r.name=? AND r.revision=? AND r.base=? AND r.state='open'
        ORDER BY n.id""",(p.name,p.revision,p.base)))
    if not rows or any(state!='done' or not raw for _,_,state,raw in rows):return ()
    results=[(node,role,json.loads(raw)) for node,role,_,raw in rows]
    return results if all(isinstance(data,dict) and data for _,_,data in results) else ()

def eligible(c,p):
    """Fingerprint the completed owner and direct consumers for the lock-time recheck."""
    from station import Registry,OBSERVERS
    rows=completed(c,p)
    if not rows:return
    runs={p.name:identity([p.record(),rows])}
    # A delivery's successor verifies a different commit in a separate tree.
    if p.mode=='delivery':return runs if sum(role=='handoff' for _,role,_ in rows)==1 else None
    if p.mode!='test':return
    proof=[data for _,role,data in rows if role=='aggregate']
    if len(proof)!=1 or proof[0].get('failed')!=[] or proof[0].get('skipped')!=[]:return
    certificate=proof[0].get('evidence')
    if (not isinstance(certificate,dict) or set(certificate)!={'path','sha256'} or not isinstance(certificate['path'],str)
            or Path(certificate['path']).parent!=Path('logs')/p.name):return
    reviewed=False
    for name, in c.execute("""SELECT child FROM flow_edge WHERE source=?
             UNION SELECT name FROM flow_plan WHERE json_extract(spec,'$.observation')=?""",(p.name,p.name)):
        child=Registry.registered(c,name)
        if (child.revision,child.base)!=(p.revision,p.base):return
        results=completed(c,child)
        if not results:return
        if child.mode=='assess':
            if set(child.topics)!=set(p.topics) or any(data.get('evidence')!=certificate for _,_,data in results):return
            reviewed=True
        if child.mode in ('assess',*OBSERVERS):
            seen=set()
            for _,_,data in results:
                if not isinstance(data.get('receipt'),str):return
                path=Path(data['receipt'])
                if (path.parent!=Path('logs/flow-artifacts')/name or path.suffix!='.json'
                        or path in seen or not data.get('sha256')):return
                seen.add(path)
                if child.mode=='proposals':
                    meta=data.get('meta')
                    if (not isinstance(meta,dict) or set(meta)!={'path','sha256'}
                            or meta['path']!=str(path.with_suffix('.meta.json'))):return
        runs[name]=identity([child.record(),results])
    if reviewed:return runs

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
        with self.lock:pending=dict(self.owned)
        for name,(p,item) in pending.items():
            if name not in names:continue
            try:
                with snapshot(registry.db) as c:
                    runs=eligible(c,p)
                if not runs:continue
                if registry.load(name).record()!=p.record():raise Halt('unconfirmed job')
                reclaim(name,delivered=p.mode=='delivery',expected_stamp=item,expected_runs=runs)
                outcome='retired'
            except Exception as exc:
                outcome='kept-'+type(exc).__name__
            with self.lock:
                self.owned.pop(name,None)
                self.results[name]=outcome
    def run(self,registry,names,blocked,*,discover,local_only):
        if not local_only:self.sweep(registry,names)
        return self.router.run(registry,names,blocked,discover=discover,local_only=local_only)
