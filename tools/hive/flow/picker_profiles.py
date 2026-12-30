"""Exercise the same picker test on the original tree in two Linux build profiles."""
import tempfile,subprocess as sp
from graph import I,Halt
from agents import N,git
from workshop import exclusive
from host_checks import ENTRY
from feed_stream import REV
COMPARE=r'''export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3 CAVETTO_TEST_ISOLATED_XVFB=1
node tools/build.mjs --all --profile=release
node tools/build.mjs --all --profile=debug
export CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist"
testcase=feed::tests::native_feed_selection_does_not_require_provider_management_ui
for kind in minimal desktop; do
  set -- -p cavetto-foundation-host
  if [[ $kind == desktop ]]; then
    set -- "$@" -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop
  fi
  echo "PROFILE $kind"
  cargo tree --locked --offline "$@" -e features -i cavetto-capability-gateway > "features-$kind"
  grep 'cavetto-capability-gateway feature' "features-$kind" || true
  rc=0
  xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- cargo test --locked --offline "$@" --lib -- "$testcase" --exact --test-threads=1 >"result-$kind" 2>&1 || rc=$?
  cat "result-$kind"
  echo "RESULT $kind $rc"
  if [[ $kind == minimal ]]; then
    test "$rc" -eq 101
    grep -F "assertion failed: app.core.library_support" "result-$kind"
    ! grep -Fq 'cavetto-capability-gateway feature "linux-file-portal"' "features-$kind"
  else
    test "$rc" -eq 0
    grep -F "$testcase ... ok" "result-$kind"
    grep -F 'cavetto-capability-gateway feature "linux-file-portal"' "features-$kind"
  fi
done
'''
def baseline():
    if git(N,'rev-parse','HEAD')!=REV or git(N,'status','--porcelain'):raise Halt('different source')
    with exclusive('linux-cargo-check'),tempfile.TemporaryDirectory(prefix='picker-modes-') as tmp:
        package=tmp+'/source.tar'
        sp.run(['git','archive','--format=tar','--output',package,REV],cwd=N,check=True,timeout=140)
        with open(package,'rb') as src:
            sp.run([I/'run','dx','bash','-ec',ENTRY+COMPARE,'--',REV,'crates/cavetto-foundation-host/src/feed/tests.rs'],stdin=src,check=True,timeout=850)
if __name__=='__main__':baseline()
