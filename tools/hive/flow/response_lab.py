"""Change only a local test fixture and probe both guard clauses in throwaway copies."""
from graph import I,Halt
from delivery import proof,replace,git,digest
from host_checks import run
import subprocess as sp
REV='ab7581fe6c13684101023c128afe14444c771286'
DIR='crates/cavetto-foundation-host/src/feed/resources/'
TEST=DIR+'tests.rs'
APP=DIR+'delivery.rs'
PATHS=(TEST,)
FUNC='release_resource_delivery_keeps_verified_pages_and_reopens_without_a_network_grant'
def revised(original):
    text=original[TEST]
    start=text.index('    let cache = app.resource_path(url,')
    end=text.index('    begin(&mut app, &mut rt, "blocked")?;',start)
    block=text[start:end]
    if 'let atom = fixture(' not in block or len(block)>600:raise Halt('unexpected fixture')
    text=replace(text,block,'')
    text=replace(text,'    let mut partial = fixture("missing");\n    partial.truncated = true;',block+'''    // The same Atom document succeeds below. Vary one transport field at a time.
    let mut partial = atom.clone();
    partial.truncated = true;
    let mut mismatch = atom.clone();
    mismatch.bytes_read -= 1;''')
    text=replace(text,'        ("partial", partial),','''        ("partial", partial),
        ("mismatch", mismatch),''')
    text=replace(text,'''        app.resource_event(&mut rt, target, &id, Finish(token, Some(&bad)))?;''',
'''        app.resource_event(&mut rt, target, &id, Finish(token, Some(&bad)))?;
        assert_eq!(std::fs::read(&cache).unwrap(), saved, "{token}");''')
    return {TEST:text}
RUN=r'''
export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
node tools/build.mjs --all --profile=release
src=CRATEFILE
cp "$src" "$work/original.rs"
for step in original truncated mismatch; do
 cp "$work/original.rs" "$src"
 case "$step" in
   truncated) sed -i '/^            || response\.truncated$/d' "$src";;
   mismatch) sed -i '/^            || response\.bytes_read != response\.body\.len()$/d' "$src";;
 esac
 echo "START CASE $step"
 sha256sum "$src"
 code=0
 cargo test --offline --locked -p cavetto-foundation-host --lib TESTNAME -- --ignored --nocapture >"$work/$step.log" 2>&1 || code=$?
 cat "$work/$step.log"
 echo "END CASE $step $code"
done
'''.replace('CRATEFILE',APP).replace('TESTNAME',FUNC)

def variants(text,edited=False):
    cases={}
    for name,guard in [('original',''),('truncated','response.truncated'),('mismatch','response.bytes_read != response.body.len()')]:
        expected=101 if edited and guard else 0
        begin='START CASE '+name+'\n';end='END CASE '+name+' '+str(expected)+'\n'
        if text.count(begin)!=1 or text.count(end)!=1:raise Halt('wrong exit for '+name)
        part=text.split(begin)[1].split(end)[0]
        if 'running 1 test' not in part:raise Halt('missing resource fixture')
        if expected:
            token='partial' if name=='truncated' else 'mismatch'
            if 'assertion \x60left == right\x60 failed: '+token not in part or '0 passed; 1 failed;' not in part:
                raise Halt('wrong counterexample '+name)
        elif FUNC+' ... ok' not in part or '1 passed; 0 failed; 0 ignored;' not in part:raise Halt('no positive control')
        cases[name]=part.split()[0]
    if len(set(cases.values()))!=3:raise Halt('guards not independently exercised')
    return cases

def study():
    repo=I/'verified/response-q1'
    if git(repo,'rev-parse','HEAD')!=REV or git(repo,'status','--porcelain'):raise Halt('not a clean snapshot')
    for key in ('master','worker'):
        if (I/'plans'/('response-q1-'+key)/'work-sha').read_text().strip()!=REV:raise Halt('missing preflight')
    path=I/'logs'/'response-ab75-original.log'
    with path.open('xb') as out:
        with sp.Popen(['git','archive',REV],cwd=repo,stdout=sp.PIPE) as pack:
            prefix='''set -euo pipefail
work=$(mktemp -d /tmp/local-delivery.XXXXXXXX)
trap 'rm -rf "$work"' EXIT
cd "$work"
tar --no-same-owner -xf -
export CARGO_NET_OFFLINE=true CARGO_TARGET_DIR=/next/target
cmp package-lock.json /next/package-lock.json
ln -s /next/node_modules node_modules
echo "pinned-source=$1"
'''
            sp.run([I/'run','dx','bash','-ec',prefix+RUN,'--',REV],stdin=pack.stdout,stdout=out,stderr=sp.STDOUT,check=True,timeout=710)
        if pack.returncode:raise Halt('archive failed')
    print(variants(path.read_text()))
if __name__=='__main__':study()
