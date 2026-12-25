"""Verify an isolated test revision against the exact local static build."""
import json,subprocess as sp
from delivery import proof, I, Halt, label
from agents import digest,git

def browser(flow,ctx,script,backend,index,*,site='flow-r2-site',args=(),filename='report.json'):
    if backend not in ('OPFS','IndexedDB') or script not in flow.paths:
        raise Halt('unknown browser recipe')
    label(site)
    source=(I/'logs'/(site+'.source')).read_text().strip()
    if source!=flow.revision:
        delta=git(flow.stage,'diff','--name-only',source,flow.revision)
        if not delta or not all(s.startswith('tools/e2e/') for s in delta.splitlines()):
            raise Halt('rebuild static site for candidate')
    assets={str(p.relative_to(I/site)):digest(p.read_bytes()) for p in (I/site).rglob('*') if p.is_file()}
    tag='check-'+ctx.token+'-'+str(index)
    command='''set -euo pipefail
test ! -e "/tmp/$1"
test "$(cat /tmp/next-revision)" = "$2"
test -s "/tmp/$3/index.html"
timeout -k 8s 200s python3 -B -u -c 'import sys;from pathlib import Path;__file__=str(Path(sys.argv.pop(1)).resolve());sys.path.insert(0,str(Path(__file__).parent));exec(compile(sys.stdin.read(),__file__,"exec"))' "$4" --site "/tmp/$3" --out "/tmp/$1" --storage "$5" "${@:6}"'''
    revision=sp.check_output([I/'run','dx','cat','/tmp/next-revision'],text=True).strip()
    if revision!=flow.revision:
        raise Halt('Linux source is stale')
    log=flow.folder/(tag+'.log')
    with log.open('xb') as f:
        proc=sp.run([I/'run','dx','bash','-ec',command,'--',tag,flow.revision,site,script,backend,*args],
                    input=(flow.stage/script).read_bytes(),timeout=225,stdout=f,stderr=sp.STDOUT)
    copy=sp.run([I/'run','docker','cp','cavetto-p0:/tmp/'+tag,I/tag],timeout=45,capture_output=True)
    if proc.returncode or copy.returncode:raise Halt('browser failed '+log.name)
    path=I/tag/filename
    d=json.loads(path.read_text())
    if not d or d.get('passed') is False or d.get('errors') or d.get('failures'):
        raise Halt('reported failure '+tag)
    if d.get('storage',backend)!=backend:raise Halt('unexpected browser backend')
    actual=d.get('assets',{})
    for k,v in actual.items():
        if assets.get(k)!=v:raise Halt('mismatched assets '+tag)
    return d,dict(report=proof(path),log=proof(log),source=source,site=digest(json.dumps(assets,sort_keys=True).encode()))
