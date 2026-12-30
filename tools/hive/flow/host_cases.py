"""Immutable local host recipes. Reviews cannot add flags or choose commands."""
from graph import I,Halt,label,identity
from delivery import proof,verify
from pathlib import Path
from agents import digest
import json,re,subprocess as sp
from dataclasses import dataclass

@dataclass(frozen=True)
class Case:
    system:str
    scenario:str
    flags:tuple=()
    reports:int=1
    stores:tuple=()
    @property
    def script(self):return f'tools/e2e/run-{self.system}-{self.scenario}.py'
    @property
    def risk(self):
        return 5 if re.search('receipt|recovery|restore|connections|retry|product|workspace',self.scenario) else 4

LINUX='save-receipt activity-recovery connections board-references board-restore board-recovery reader-progress files-retry books-reading books-excerpt-retry books-removal foundation-retrieve home-reset reading workspace'.split()
BOTH='article-receipt save-recovery board-recovery books-recovery books-epub-site image-copy'.split()
STORES=('OPFS','IndexedDB')
CASES={'linux-'+k:Case('linux',k) for k in LINUX}
CASES['linux-workspace-cjk']=Case('linux','workspace',('--feed','tests/fixtures/foundation.xml','--scale','1.25'))
for k in BOTH:CASES['web-'+k]=Case('web',k,(),6 if k=='article-receipt' else 2,STORES)
CASES['web-board-identity']=Case('web','board-recovery',('--identity-only',),2,STORES)
for k in ('reader-progress','reader-error-feedback'):CASES['web-'+k]=Case('web',k)
for k in ('board-pages','books','product'):
    for name in STORES:CASES['web-'+k+'-'+name.lower()]=Case('web',k,('--storage',name),1,(name,))

def checks(case,folder):
    identity_case='--identity-only' in case.flags
    reports=sorted(folder.rglob('identity-report.json' if identity_case else 'result.json' if case.scenario=='home-reset' else 'report.json'))
    images=sorted(folder.rglob('*.png'))
    if len(reports)!=case.reports:raise Halt('report count')
    summary=[];stores=[];modes=[]
    for path in reports:
        data=json.loads(path.read_text())
        if not isinstance(data,dict) or not data or data.get('passed') is False or any(data.get(k) for k in ('errors','failures','unexpectedRequests')):
            raise Halt('reported failure')
        if case.system=='linux':
            if data.get('bundleProfile')!='release' or not data.get('clicks') or not images:raise Halt('no window evidence')
        if case.stores:stores.append(data.get('backend' if case.scenario=='board-recovery' else 'storage'))
        if case.scenario=='article-receipt':modes.append((data.get('storage'),data.get('change')))
        summary.append(dict(clicks=len(data.get('clicks',[])),steps=len(data.get('steps',[]))))
    if case.stores and set(stores)!=set(case.stores):raise Halt('incorrect storage')
    if identity_case:
        for f in reports:
            checks=json.loads(f.read_text())['checks']
            if not {'beforeRestart','afterRestartRemove'}<=checks.keys():raise Halt('missing board identity checks')
    if modes and set(modes)!={(store,change) for store in STORES for change in ('unchanged','replace','delete')}:
        raise Halt('receipt coverage')
    for f in images:
        if not f.is_file() or f.is_symlink() or f.stat().st_size<16:raise Halt('image not readable')
        with f.open('rb') as image:
            if image.read(8)!=b'\x89PNG\r\n\x1a\n':raise Halt('invalid image format')
    return dict(reports=len(reports),screens=len(images),stores=sorted(set(stores)),
        clicks=sum(x['clicks'] for x in summary),steps=sum(x['steps'] for x in summary)),[proof(f) for f in reports+images]

def seal(tag,revision):
    label(tag)
    if not re.fullmatch('host-[a-z0-9-]{1,35}',tag) or not re.fullmatch('[a-f0-9]{40}',revision):raise Halt('invalid stage')
    build={}
    for actor in ('master','worker'):
        folder=I/'plans'/(tag+'-'+actor)
        if (folder/'work-sha').read_text().strip()!=revision:raise Halt('wrong source plan')
        for key in ('plan','audit'):build[actor+'-'+key]=proof(folder/key)
    for mode,name in [('desktop','build.sha256'),('web','/tmp/'+tag+'-site.sha256')]:
        log=I/'logs'/(tag.removeprefix('host-')+'-'+mode+'-stage.log')
        lines=log.read_text().splitlines()
        if (len(lines)<2 or lines[-1]!='STAGED '+tag+' '+mode+' '+revision or
            not re.fullmatch('[a-f0-9]{64}  '+re.escape(name),lines[-2])):raise Halt('missing host build proof')
        build[mode]=lines[-2].split()[0];build[mode+'-proof']=proof(log)
    build['site']=proof(I/'logs'/(tag+'-site.sha256'))
    if build['site']['sha256']!=build['web']:raise Halt('site mismatch')
    return build

LAUNCH=r'''
set -euo pipefail
umask 022
cd /tmp/"$1"-linux
test "$(cat revision)" = "$2"
printf '%s  build.sha256\n' "$3" | sha256sum -c --quiet -
sha256sum -c --quiet build.sha256
printf '%s  %s\n' "$4" "$5" | sha256sum -c --quiet -
case "$6" in
web)
  (cd /tmp/"$1"-web
   printf '%s  %s\n' "$7" /tmp/"$1"-site.sha256 | sha256sum -c --quiet -
   sha256sum -c --quiet /tmp/"$1"-site.sha256)
  flags=(--site /tmp/"$1"-web)
  if grep -q -- '--executable' "$5";then flags+=(--executable /usr/bin/chromium);fi
  ;;
linux)
  flags=(--host "$PWD/target/release/cavetto-dev-host" --cli "$PWD/target/release/cavetto-dev" --profile release);;
*) exit 70;;
esac
out=$8
script=$5
shift 8
home=$(mktemp -d /tmp/host-home.XXXXXXXX)
trap 'rm -rf "$home"' EXIT
test ! -e "$out" && test ! -L "$out" || exit 72
chown nobody:nogroup "$home"
echo "INPUTS VERIFIED"
setpriv --reuid=nobody --regid=nogroup --clear-groups env -i HOME="$home" PATH=/opt/test-browser:/opt/qa/bin:/opt/test/bin:/usr/bin:/bin LANG=C.UTF-8 RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null PYTHONDONTWRITEBYTECODE=1 timeout -k 10s 660s python3 -Bu "$script" --out "$out" "$@" "${flags[@]}"
echo "SCENARIO PASSED"
'''
def execute(tag,revision,artifacts,key,token,source_digest):
    case=CASES[key];label(token)
    dest=I/'logs'/tag/(key+'-'+token)
    log=dest.with_suffix('.log')
    if dest.exists() or log.exists():raise Halt('existing evidence')
    log.parent.mkdir(exist_ok=True)
    out='/tmp/proof-'+token
    cmd=[I/'run','dx','bash','-ec',LAUNCH,'--',tag,revision,artifacts['desktop'],source_digest,case.script,
        case.system,artifacts['web'],out,*case.flags]
    with log.open('xb') as f:
        try:code=sp.run(cmd,stdout=f,stderr=sp.STDOUT,timeout=730).returncode
        except sp.TimeoutExpired:code=124
    copied=sp.run([I/'run','docker','cp','cavetto-p0:'+out,str(dest)],capture_output=True,timeout=75).returncode
    result=dict(case=key,platform=case.system,exit=code,evidence=[proof(log)],verdict='failed')
    text=log.read_text(errors='replace')
    if code or copied or 'INPUTS VERIFIED' not in text or not text.rstrip().endswith('SCENARIO PASSED'):
        return {**result,'stage':'execution' if code else 'transfer'}
    try:counts,evidence=checks(case,dest)
    except (Halt,json.JSONDecodeError,KeyError,TypeError,OSError) as exc:
        return {**result,'stage':str(exc) if isinstance(exc,Halt) else 'invalid report'}
    result.update(verdict='passed',tests=case.reports,observed=counts,evidence=result['evidence']+evidence)
    return result
