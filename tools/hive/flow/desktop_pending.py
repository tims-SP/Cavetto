"""Pinned, temporary probes against the desktop controls for the two disputed observations."""
from graph import I,Halt
from delivery import git,regular,updated,replace
import subprocess as sp
from reader_session_lab import REPO,REV
from intent_lab import CMD,EXPECTED
from host_checks import run
from workshop import exclusive
from assessment_gate import complete
from types import SimpleNamespace
import os,json

SITE='crates/cavetto-dev-host/src/sm_host/desktop/resource_dialog/tests.rs'
MOUNT='crates/cavetto-dev-host/src/desktop/managed/mounted.rs'
def exercise(key,edit,cmd,name):
    from graph import label
    label(name)
    log=I/'logs'/(name+'.log')
    with exclusive('reader-session-lab'):
        if git(REPO,'rev-parse','HEAD')!=REV or git(REPO,'status','--porcelain'):raise Halt('unprepared')
        for side in ('master','worker'):
            d=I/'plans'/('desktop-pending-'+side)
            if (key not in (SITE,MOUNT) or not complete(d,SimpleNamespace(revision=REV,base=os.environ['BASE']))
                or 'cavetto-dev-host' not in json.loads((d/'plan').read_text().split('\n',2)[2])['direct']):
                raise Halt('missing targeted preflight')
        current=regular(REPO/key,REPO)
        test=edit(current)
        if test==current:raise Halt('unchanged')
        try:
            updated(REPO/key,test)
            git(REPO,'diff','--check')
            run(REPO,log,'probe',revision=REV,allowed=(key,),script=cmd)
        finally:
            if regular(REPO/key,REPO)==test:updated(REPO/key,current)
    return log

def site_change(body):
    old='''    click(&mut desktop, &mut app, &mut rt, &site, true)?;
    answer(&mut desktop, &mut app, &mut rt, true)?;'''
    if body.count(old)!=2:raise Halt('expected grant and revocation')
    helper='''fn pending_site_decision(desktop: &Desktop) -> Option<bool> {
    match desktop.pending.as_ref()?.dialog.as_ref()? {
        (Decision::Site(_, allow), _) => Some(*allow),
        (Decision::Read, _) => None,
    }
}

'''
    body=replace(body,'fn answer(\n',helper+'fn answer(\n')
    left,mid,right=body.split(old)
    grant=old.replace('    answer','    assert_eq!(pending_site_decision(&desktop), Some(true));\n    answer')
    revoke='''    // The same button now asks to remove site access. Declining keeps it.
    assert!(app.core().review_http_read(&owner, URL).is_ok());
    click(&mut desktop, &mut app, &mut rt, &site, true)?;
    assert_eq!(pending_site_decision(&desktop), Some(false));
    answer(&mut desktop, &mut app, &mut rt, false)?;
    assert!(app.core().review_http_read(&owner, URL).is_ok());
    click(&mut desktop, &mut app, &mut rt, &site, true)?;
    assert_eq!(pending_site_decision(&desktop), Some(false));
    answer(&mut desktop, &mut app, &mut rt, true)?;'''
    return left+grant+mid+revoke+right

SITE_RUN=CMD.split('for t in ',1)[0]+'''export CAVETTO_TEST_ISOLATED_XVFB=1
xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --lib -- resource_dialog::tests --include-ignored --test-threads=1
'''
def site_trial(name):
    text=exercise(SITE,site_change,SITE_RUN,name).read_text()
    if EXPECTED[0]+' ... ok' not in text:raise Halt('missing desktop assertion')
    print('passed grant, decline removal, confirm removal',flush=True)
if __name__=='__main__':
    import sys
    site_trial(sys.argv[1])
