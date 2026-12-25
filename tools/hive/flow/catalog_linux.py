"""Real Linux, disposable SDK projects and an X11 session per attempt."""
import json,os,re,subprocess as sp
from pathlib import Path
from graph import Halt,I,label
from delivery import proof
import host_checks
from catalog_trial import TARGET
BUILD=r'''
node tools/build.mjs --all --profile=release
test -f dist/file-manager.js
exe=$(cargo test --locked --offline -p cavetto-dev-host --features bundled-desktop --lib --no-run --message-format=json-render-diagnostics |
 python3 -c 'import sys,json;[exe]=[o["executable"] for o in map(json.loads,sys.stdin) if o.get("executable") and o["target"]["name"]=="cavetto_dev_host"];print(exe)')
chmod 755 "$work"
printf '%s\n' "$exe"
run=$(mktemp -d /tmp/test-compact.XXXXXXXX)
trap 'rm -rf "$work" "$run"' EXIT
chown nobody:nogroup "$run"
as_user(){
    setpriv --reuid=nobody --regid=nogroup --clear-groups env -i \
       HOME="$run" XDG_RUNTIME_DIR="$run" PATH=/opt/test/bin:/usr/local/bin:/usr/bin:/bin LC_ALL=C.UTF-8 \
       RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null PYTHONDONTWRITEBYTECODE=1 "$@"
}
as_user timeout -k 5s 125s dbus-run-session -- xvfb-run -a env CAVETTO_TEST_ISOLATED_XVFB=1 "$exe" sm_host::desktop:: --include-ignored --test-threads=1
cargo build --locked --offline -p cavetto-dev-host --features bundled-desktop --bin cavetto
cp "$CARGO_TARGET_DIR/debug/cavetto" "$work/desktop"
chmod 755 "$work/desktop"
sha256sum "$work/desktop"
'''
SESSION=r'''
kit=/tmp/flow-kit-e951/cavetto-dev
( cd "$kit" && sha256sum -c SHA256SUMS > /dev/null )
mkdir "$run/.npm"
cp -a /root/.npm/_cacache "$run/.npm/_cacache"
chown -R nobody:nogroup "$run/.npm"
out=/tmp/@@LABEL@@
test ! -e "$out"
mkdir "$out"
chown nobody:nogroup "$out"
as_user timeout -k 8s 575s python3 -B -u tools/e2e/run-linux-shell-apps.py \
  --desktop "$work/desktop" --dev-home "$kit" --sdk "$kit"/cavetto-sdk-*.tgz --out "$out/report" --offline
echo PASSED-shell-apps
'''

def attempt(repo,revision,tag):
    label(tag)
    outfile=I/'logs'/(tag+'.log')
    directory=I/'logs'/tag
    script=BUILD+SESSION.replace('@@LABEL@@',tag)
    try:
        host_checks.run(repo,outfile,'catalog',revision=revision,allowed=[TARGET],script=script)
    finally:
        if not directory.exists():
            sp.run([I/'run','docker','cp','cavetto-p0:/tmp/'+tag+'/report',directory],timeout=100)
    text=outfile.read_text()
    if '8 passed; 0 failed; 0 ignored;' not in text or 'PASSED-shell-apps' not in text:raise Halt('host incomplete')
    report=directory/'summary.json'
    data=json.loads(report.read_text())
    if data['desktop_sha256'] not in text or data['display']!='Linux Xvfb':raise Halt('host mismatch')
    return data,proof(outfile),proof(report)
if __name__=='__main__':
    from catalog_trial import STAGE,ORIGIN
    import sys
    data,*_=attempt(STAGE,ORIGIN,sys.argv[1])
    print('checked',len(data['events']))
