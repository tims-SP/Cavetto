"""Test the edited Books bundle with native projection fixtures and real Web storage."""
from host_checks import run
from graph import I,Halt,label
from delivery import proof
from pathlib import Path
from books_trial import PATHS,REV
import json,subprocess as sp
SCRIPT=r'''
chmod 755 "$work"
node tools/build.mjs --all --profile=debug
for t in books-export book-search foundation-media;do
 npm_lifecycle_event=test:ts node tools/run-ts.mjs "tests/ts/run-$t.ts"
 echo "CHECKED $t"
done
node tools/build.mjs --all --profile=release
mkdir -p "$work/实际 样例/web" static
cp -R /tmp/flow-r4-site/pkg static/pkg
mv static/pkg/cavetto_web_verify_app.wasm static/web_verify_app.wasm
sha256sum static/pkg/*.wasm
python3 -B -c 'from pathlib import Path;from tools.package_web import stage;stage(Path("static/pkg").resolve(),Path("实际 样例/web").resolve())'
mkdir "$work/account"
chown nobody:nogroup "$work/account"
run_browser() {
 setpriv --reuid=nobody --regid=nogroup --clear-groups env HOME="$work/account" PATH=/opt/test/bin:/usr/bin:/bin "$@"
}
run_browser python3 -B tools/e2e/run-web-books-chapters.py --executable /usr/bin/chromium
for store in OPFS IndexedDB; do
 run_browser python3 -B tools/e2e/run-web-books.py --storage "$store" --site "$work/实际 样例/web" --out "$work/account/$store"
 echo "SCENARIO $store"
 cp -R "$work/account/$store" "BOOKS_OUTPUT/$store"
done
'''
def test(repo,tag):
    log=I/'logs'/(label(tag)+'.log')
    out='/tmp/'+label(tag)
    dest=I/'logs'/tag
    if dest.exists():raise Halt('choose a fresh tag')
    try:
        result=run(repo,log,'books',revision=REV,allowed=PATHS,script='mkdir '+out+'\n'+SCRIPT.replace('BOOKS_OUTPUT',out))
    finally:
        sp.run([I/'run','docker','cp','cavetto-p0:'+out,str(dest)],capture_output=True,timeout=45)
    text=log.read_text()
    if not all(('CHECKED '+k) in text for k in ('books-export','book-search','foundation-media')):raise Halt('missing compiled app')
    if not all(k+' PASS chapters' in text and 'SCENARIO '+k in text for k in ('OPFS','IndexedDB')):raise Halt('missing storage')
    results={k:json.loads((dest/k/'report.json').read_text()) for k in ('OPFS','IndexedDB')}
    if any(x.get('passed') is not True or x['errors'] or x['storage']!=k or not x['steps'] for k,x in results.items()):raise Halt('invalid web record')
    return dict(passed=result['passed'],summary=dict(platform='Linux CPU and Chromium, cached static Wasm, newly built UI',app=['books-export','book-search','foundation-media'],web={k:len(x['steps']) for k,x in results.items()},coverage='chapter boundary and packaged Web search, annotations and excerpt persistence'),evidence=[proof(log),*[proof(p) for p in sorted(dest.rglob('*')) if p.is_file()]])
