"""Run the actual supervised desktop and signed Save fixtures in Linux, with no operator profile."""
from tree_paths import checkout_root
from graph import I,Halt
from agents import git
from workshop import exclusive
from host_checks import ENTRY
import subprocess as sp,sys
REV='8baa0518f07e22e36fcaa3d5c14c4efeb8f3f116'
SOURCE='field-8baa0518f0-14ba259faec3'
RUN=r'''export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3 CARGO_INCREMENTAL=0
node tools/build.mjs --all --profile=release
args=(--offline --locked --release -p cavetto-dev-host --features bundled-desktop)
cargo test "${args[@]}" --lib -- desktop::managed::mounted:: --test-threads=1
export RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null PYTHONDONTWRITEBYTECODE=1
cargo test "${args[@]}" --test registered_save -- --include-ignored --test-threads=1 --nocapture
'''
def verify(log):
    s=log.read_text()
    for case in ('registration_tracks_both_generations_and_retries_an_unsent_pair','drain_before_exit_and_never_reuse_an_earlier_receipt',
                 'signed_check_never_opens_a_profile','owned_crash_rechecks_the_original_signed_save',
                 'owned_crash_does_not_attest_a_changed_file','ordinary_exit_does_not_auto_relaunch_or_prove_recovery'):
        if case not in s:raise Halt('missing '+case)
    if ('4 passed; 0 failed; 0 ignored;' not in s or '2 passed; 0 failed; 1 ignored;' not in s or
        'test result: FAILED' in s):raise Halt('missing registered save controls')
    return 'native manager 2 tests, child helper, registered Save 4 tests'
def main(tag):
    source=checkout_root(I)/SOURCE
    if git(source,'rev-parse','HEAD')!=REV or git(source,'status','--porcelain'):raise Halt('snapshot changed')
    for k in ('master','worker'):
        if (I/'plans'/('mounted-8baa-'+k)/'work-sha').read_text().strip()!=REV:raise Halt('unprepared')
    log=I/'logs'/tag
    with exclusive('linux-cargo-check'),log.open('xb') as out,sp.Popen(['git','archive',REV],cwd=source,stdout=sp.PIPE) as archive:
        sp.run([I/'run','dx','bash','-ec',ENTRY+RUN,'--',REV,'crates/cavetto-dev-host/src/desktop/managed/mounted.rs','tools/e2e/run-linux-registered-save.py'],stdin=archive.stdout,stdout=out,stderr=sp.STDOUT,check=True,timeout=1520)
        if archive.wait():raise Halt('source archive')
    print(verify(log))
if __name__=='__main__':main(sys.argv[1])
