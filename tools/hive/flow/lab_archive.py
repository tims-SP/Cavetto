"""Linux-only trials on a checked commit without another full product checkout."""
import io,subprocess as sp,tarfile,tempfile,json
from pathlib import Path
from agents import digest,git,N
from graph import I,Halt,label
from delivery import accepted_path,proof
from workshop import exclusive
from host_checks import ENTRY
from assessment_gate import complete
from types import SimpleNamespace
from investigate import BASE

def originals(revision,paths):
    if (not paths or len(paths)!=len(set(paths)) or any(not accepted_path(path) for path in paths)
        or git(N,'rev-parse','--verify',revision+'^{commit}')!=revision):
        raise Halt('invalid trial source')
    data={}
    for path in paths:
        header=git(N,'ls-tree',revision,'--',path)
        if not header.startswith('100644 blob ') or not header.endswith('\t'+path):raise Halt('unregistered blob')
        data[path]=sp.check_output(['git','show',revision+':'+path],cwd=N).decode()
    return data

def trial(plan,revision,paths,edits,script,name):
    p=SimpleNamespace(base=BASE,revision=revision)
    for kind in ('master','worker'):
        folder=I/'plans'/label(plan+'-'+kind)
        if not complete(folder,p):raise Halt('missing trial preflight '+kind)
        text=(folder/'plan').read_text()
        units=json.loads(text[text.index('{'):])['direct']
        if any(not path.startswith('crates/') or path.split('/')[1] not in units for path in paths):
            raise Halt('unprepared unit')
    source=originals(revision,paths)
    if not edits or set(edits)-set(source) or any(not isinstance(t,str) or not t.strip() for t in edits.values()):
        raise Halt('trial scope')
    source.update(edits)
    evidence=I/'logs'/(label(name)+'-linux.log')
    with exclusive('linux-cargo-check'),tempfile.TemporaryDirectory(prefix='flow-local-') as tmp:
        package=Path(tmp)/'trial.tar'
        sp.run(['git','archive','--format=tar','--output',package,revision],cwd=N,check=True,timeout=140)
        with tarfile.open(package,'a') as archive:
            for path,body in sorted(edits.items()):
                info=tarfile.TarInfo(path)
                raw=body.encode()
                info.size=len(raw)
                archive.addfile(info,io.BytesIO(raw))
        with package.open('rb') as src,evidence.open('xb') as log:
            rc=sp.run([I/'run','dx','bash','-ec',ENTRY+script,'--',revision,*sorted(source)],
                    stdin=src,stdout=log,stderr=sp.STDOUT,timeout=1200).returncode
    prefix='pinned-source='+revision+'\n'+''.join(digest(text.encode())+'  '+path+'\n' for path,text in sorted(source.items()))
    if rc or not evidence.read_text(errors='replace').startswith(prefix):raise Halt('trial failed '+evidence.name)
    return proof(evidence)
