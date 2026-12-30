"""Build, unpack and test a development kit. Use only the isolated copy and a throwaway user home."""
from pathlib import Path
import json,re,subprocess as sp
from agents import git,digest
from delivery import I,Halt,proof
from graph import label
from host_checks import run
from project_lab import REV,PATHS,MODULES
BASE='6f38e25267839f244475edbec4153ed20a0b9b2f'
SCRIPT=r'''
test "$(cat /tmp/attachment-6f38-a/revision)" = "BASE_REV"
chmod 755 "$work"
(
 cd /tmp/attachment-6f38-a
 printf '%s\n' '62e5c2c25eaf266c0e704e316e27bcc09c1b4985dab17f7b2ac3fe450c1cc64c  build.sha256' '8aa2697014c96a0689749e219b0f23fcc57a276fe99d221f30490dec719da8cf  preview.sha256' | sha256sum -c -
 sha256sum --quiet -c build.sha256
 sha256sum --quiet -c preview.sha256
)
test -L node_modules
test "$(readlink node_modules)" = /next/node_modules
unlink node_modules
cp -a /next/node_modules .
cp -R /tmp/attachment-6f38-a/pkg .
mkdir target
cp -R /tmp/attachment-6f38-a/target/release target/debug
export SOURCE_DATE_EPOCH=SOURCE_EPOCH CAVETTO_MEDIA_OFFLINE=1 npm_config_offline=true CARGO_TARGET_DIR="$work/target"
python3 -B tools/package_core.py linux --dev-kit --out "$work/kit"
(cd kit && sha256sum -c SHA256SUMS && tar -xzf Cavetto-DevKit-linux-*.tar.gz)
kit=$work/kit/cavetto-dev
(cd "$kit";sha256sum --quiet -c SHA256SUMS;sha256sum SHA256SUMS cavetto-sdk-*.tgz platforms/web/cavetto-board-item-intake.js platforms/web/cavetto-builtin-access.js)
for item in cavetto-board-item-intake.js cavetto-builtin-access.js;do
 cmp "platforms/web/$item" "$kit/platforms/web/$item"
done
state="$work/test-home"
mkdir -m700 -p "$state/.npm"
cp -a /root/.npm/_cacache "$state/.npm/_cacache"
chmod 700 "$state"
chown -R nobody:nogroup "$state"
out=/tmp/OBSERVE
mkdir -m700 "$out"
chown nobody:nogroup "$out"
setpriv --reuid=nobody --regid=nogroup --clear-groups env -i HOME="$state" XDG_RUNTIME_DIR="$state" \
 PATH=/opt/test/bin:/usr/local/bin:/usr/bin:/bin LC_ALL=C.UTF-8 PYTHONDONTWRITEBYTECODE=1 \
 timeout -k 8s 770s python3 -Bu tools/e2e/run-web-project.py --dev-home "$kit" --sdk "$kit"/cavetto-sdk-*.tgz \
 --out "$out/report" --executable /opt/test-browser/chromium --offline
(cd "$kit";sha256sum -c --quiet SHA256SUMS)
echo VERIFIED_PROJECT
'''
def validate(log,folder,repo):
    output=folder/'report'
    report=output/'summary.json'
    summary=json.loads(report.read_text())
    events=summary['events']
    text=log.read_text()
    if (not text.endswith('VERIFIED_PROJECT\n') or not events or summary['target']!='web'
        or events[-1]['event']!='passed' or any(x.get('target')!='web' for x in events)):raise Halt('incomplete SDK run')
    for module in MODULES:
        path='platforms/web/'+module
        sha=summary['versions'][path]
        if sha!=digest((repo/path).read_bytes()) or sha+'  '+path not in text:raise Halt('wrong runtime asset')
    for tag in ('created','preflight-rejections','same-source','reload-rejected','passed'):
        if sum(x['event']==tag for x in events)!=1:raise Halt('missing or duplicate '+tag)
    entry=next(x for x in events if x['event']=='preflight-rejections')
    if (entry.get('missing_and_empty_modules')!=list(MODULES) or
        not all(entry.get(k) is True for k in ('decoder_abi','runtime_abi','js_init','blank_relink'))):
        raise Halt('incomplete installed preflight')
    if [json.loads(line) for line in text.splitlines() if line.startswith('{"event"')]!=events:raise Halt('report mismatch')
    files=[proof(f) for f in sorted(output.glob('*.png'))]
    return dict(passed=True,evidence=[proof(log),proof(report),*files],summary=dict(
        offline=True,installed=True,chromium=True,events=len(events),pictures=len(files),preflight=entry,host_revision=BASE))

def kit(repo,tag):
    name=label('project-96bc-'+tag)
    out=I/'logs'/name
    log=I/'logs'/(name+'.log')
    if out.exists() or log.exists():raise Halt('use fresh SDK evidence')
    if set(git(repo,'diff','--name-only',BASE,REV).splitlines())!={'apps/settings-solid/App.tsx','packages/ui-kit/solid/data_content.tsx','tools/tests/test_settings_solid.mjs'}:
        raise Halt('host inputs changed')
    epoch=git(repo,'show','-s','--format=%ct',REV)
    if not epoch.isdigit():raise Halt('missing commit time')
    script=SCRIPT.replace('BASE_REV',BASE).replace('SOURCE_EPOCH',epoch).replace('OBSERVE',name)
    try:run(repo,log,'sdk',revision=REV,allowed=PATHS,script=script)
    finally:sp.run([I/'run','docker','cp','cavetto-p0:/tmp/'+name,str(out)],capture_output=True,timeout=90)
    return validate(log,out,repo)
