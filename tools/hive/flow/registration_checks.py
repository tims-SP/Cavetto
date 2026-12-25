from registration_change import SCRIPT,green
from private_trial import trial
from graph import I,Halt
import registration_change as module,sys
RELEASE=r'''export RUNE_CPU_FIRST=only VK_DRIVER_FILES=/dev/null PYTHONDONTWRITEBYTECODE=1
cargo test --offline --locked --release -p cavetto-dev-host --features bundled-desktop --test registered_save -- --include-ignored --test-threads=1 --nocapture
'''
FULL=SCRIPT+RELEASE
def checked(log):
    data=green(log)
    text=log.read_text()
    for case in ('signed_check_never_opens_a_profile','owned_crash_rechecks_the_original_signed_save',
                 'owned_crash_does_not_attest_a_changed_file','ordinary_exit_does_not_auto_relaunch_or_prove_recovery'):
        if case not in text:raise Halt('missing '+case)
    if '4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;' not in text or 'test result: FAILED' in text:raise Halt('missing desktop controls')
    return dict(data,registered_save=4)
if __name__=='__main__':
    trial(module,'registration-lab',sys.argv[1],FULL,checked)
