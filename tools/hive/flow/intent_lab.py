"""Pinned Reader host experiments. Only temporary Linux copies execute in the workspace."""
from graph import I,Halt
from delivery import proof,replace,git,digest
from host_checks import ENTRY
from workshop import exclusive
import subprocess as sp
from pathlib import Path
import re
REV='8baa0518f07e22e36fcaa3d5c14c4efeb8f3f116'
ROOT='crates/cavetto-foundation-host/src/'
F=ROOT+'feed.rs';R=ROOT+'feed/resources.rs';U=ROOT+'feed/upgrade.rs';T=ROOT+'feed/tests.rs'
D=ROOT+'feed/resources/delivery.rs'
PATHS=(F,R,U,T,D)
CMD=r'''export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
node tools/build.mjs --all --profile=release
node tools/build.mjs --all --profile=debug
export CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist"
sha256sum dist/staging-board.debug.js{,.manifest.json}
for t in reader-subscriptions reader-online-subscriptions;do
 npm_lifecycle_event=test:ts node tools/run-ts.mjs "tests/ts/run-$t.ts"
 echo "CHECKED $t"
done
export CAVETTO_TEST_ISOLATED_XVFB=1
xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --lib -- feed:: resource_dialog::tests --include-ignored --test-threads=1
'''
EXPECTED=['bundled_desktop_requires_separate_site_and_read_gestures',
          'only_exact_legacy_reader_uses_two_distinct_confirmed_gestures_to_upgrade',
          'android_legacy_reader_keeps_data_and_requires_separate_connection_reviews',
          'optional_subscription_upgrade_keeps_local_data_but_never_grants_a_read',
          'native_reader_routes_only_registered_review_gestures',
          'release_resource_delivery_keeps_verified_pages_and_reopens_without_a_network_grant',
          'ios_reader_cancel_error_retry_and_retirement']
def inspect(log):
    raw=log.read_text().split('MUTANT ',1)[0]
    counts=re.findall(r'(?m)^test result: ok\. (\d+) passed; 0 failed; 0 ignored;',raw)
    if (not all(name+' ... ok' in raw for name in EXPECTED) or len(counts)!=2 or min(map(int,counts))<1 or
        any('CHECKED '+n+'\n' not in raw for n in ('reader-subscriptions','reader-online-subscriptions'))):
        raise Halt('missing Reader test controls')
    return sum(map(int,counts))

def baseline():
    repo=I/'verified/intent-q1'
    if git(repo,'rev-parse','HEAD')!=REV or git(repo,'status','--porcelain'):raise Halt('unexpected snapshot')
    for key in ('master','worker'):
        if (I/'plans'/('intent-q1-'+key)/'work-sha').read_text().strip()!=REV:raise Halt('missing preflight')
    log=I/'logs/reader-intents-bundled.log'
    with exclusive('linux-cargo-check'),log.open('xb') as out,sp.Popen(['git','archive',REV],cwd=repo,stdout=sp.PIPE) as pack:
        sp.run([I/'run','dx','bash','-ec',ENTRY+CMD,'--',REV,*PATHS],stdin=pack.stdout,stdout=out,stderr=sp.STDOUT,timeout=1200,check=True)
        if pack.wait():raise Halt('archive error')
    print('Reader baseline',inspect(log))
if __name__=='__main__':baseline()


def trial(tag,script=CMD):
    import io,tarfile,tempfile
    from intent_change import changed
    repo=I/'verified/intent-q1'
    if git(repo,'rev-parse','HEAD')!=REV or git(repo,'status','--porcelain'):raise Halt('unexpected snapshot')
    new=changed({p:(repo/p).read_text() for p in PATHS})
    log=I/'logs'/tag
    with exclusive('linux-cargo-check'),tempfile.TemporaryFile() as pack:
        sp.run(['git','archive','--format=tar',REV],cwd=repo,stdout=pack,check=True)
        pack.seek(0)
        with tarfile.open(mode='a',fileobj=pack) as archive:
            for k,v in new.items():
                raw=v.encode()
                entry=tarfile.TarInfo(k)
                entry.size=len(raw)
                archive.addfile(entry,io.BytesIO(raw))
        pack.seek(0)
        with log.open('xb') as output:
            sp.run([I/'run','dx','bash','-ec',ENTRY+script,'--',REV,*PATHS],stdin=pack,stdout=output,stderr=sp.STDOUT,timeout=1200,check=True)
    print('trial count',inspect(log))


NEGATIVE=r'''
script=crates/cavetto-foundation-host/src/feed/upgrade.rs
cp "$script" "$work/unmodified.rs"
for role in ConfirmResources ConfirmFiles;do
  python3 -B - "$role" "$script" <<'NEG'
import sys
from pathlib import Path
s=Path('unmodified.rs').read_text()
start=s.index('            Gesture::'+sys.argv[1]+' => {')
end=s.index('\n            }',start)+len('\n            }')
assert 'review.is_some_and' in s[start:end] and 'status().version' in s[start:end]
Path(sys.argv[2]).write_text(s[:start]+'            Gesture::'+sys.argv[1]+' => review.is_some(),'+s[end:])
NEG
  printf "MUTANT %s\n" "$role"
  sha256sum "$script"
  if [ "$role" = ConfirmResources ]; then name=only_exact_legacy_reader_uses_two_distinct_confirmed_gestures_to_upgrade; else name=optional_subscription_upgrade_keeps_local_data_but_never_grants_a_read; fi
  rc=0
  xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --lib -- "$name" --test-threads=1 || rc=$?
  echo MUTANT_EXIT "$rc"
  test "$rc" = 101
done
cp "$work/unmodified.rs" "$script"
'''
def controls(path):
    sections=path.read_text().split('MUTANT ')
    if len(sections)!=3:raise Halt('missing mutation controls')
    for idx,(role,test) in enumerate([('ConfirmResources',EXPECTED[1]),('ConfirmFiles',EXPECTED[3])],1):
        tag=sections[idx]
        if (not tag.startswith(role+'\n') or 'MUTANT_EXIT 101' not in tag or
            not re.search('test feed::tests::'+test+r' \.\.\. FAILED',tag) or
            '0 passed; 1 failed;' not in tag or 'feed/tests.rs:' not in tag):
            raise Halt('unrelated failure in '+role)
    return ['v1 review with v2 confirmation','v2 review with v1 confirmation']
