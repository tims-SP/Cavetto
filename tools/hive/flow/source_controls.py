"""Positive controls for legitimate built-in Save and replacement of an active resource."""
from delivery import replace,regular,updated,Halt,I
from agents import git
import sys
P='crates/cavetto-foundation-host/src/provider_access.rs'
R='crates/cavetto-foundation-host/src/feed/resources/tests.rs'
PATHS=[P,R]
SAVE_TEST='desktop_builtin_confirmation_remains_an_ordinary_save'
READ_TEST='release_resource_delivery_keeps_verified_pages_and_reopens_without_a_network_grant'
TEST='''    #[test]
    fn desktop_builtin_confirmation_remains_an_ordinary_save() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(temp.path().into(), Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), temp.path().join("home"))?;
        app.set_desktop_context(&mut runtime, DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        })?;
        assert!(app.signed_save.is_none());
        app.open_section(Section::Apps)?;
        app.publish(&mut runtime)?;
        for action in ["revoke", "allow", "confirm"] {
            let request = press(&mut app, &mut runtime, action)?;
            app.apply_desktop_provider_access(&mut runtime, request)?;
            assert_eq!(app.provider_allowed(Link::Save), action == "confirm");
        }
        assert_eq!(app.access.requires_save_registration(), Some(false));
        let files = app.apps[&FILES].subject.clone();
        app.open_section(Section::Home)?;
        let article = app.articles[0].id.clone();
        app.apply(&mut runtime, READER, Action::Collect { id: article.clone() })?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id: article })?;
        app.apply(&mut runtime, FILES, Action::Documents)?;
        let task = &app.active_task.as_ref().ok_or("missing ordinary save task")?.0;
        app.core.tasks().watch(&files, task)?.wait(Duration::from_secs(10))?;
        assert!(app.poll(&mut runtime)?);
        let Some(crate::Receipt::Saved { file, bytes, .. }) = &app.receipt else {
            return Err("missing built-in save receipt".into());
        };
        let saved = fs::read(app.root.join(file)).unwrap();
        assert!(!saved.is_empty());
        assert_eq!(saved.len(), *bytes);
        assert_eq!(app.core.tasks().history(&files)?.len(), 1);
        app.close(&mut runtime);
        Ok(())
    }

'''
def patch(files):
    pos='    #[test]\n    fn verified_or_incomplete_save_without_mounts_never_uses_ordinary_history()'
    start='    begin(&mut app, &mut rt, "replaced")?;'
    after='    assert_ne!(registrations[0].id().to_string(), id);'
    read=replace(files[R],start,start+'\n    assert!(app.resource_pending(&rt, target, &id, "replaced"));')
    read=replace(read,after,after+'''
    let replacement = registrations[0].id().to_string();
    assert_eq!(registrations[0].exact_url(), other);
    assert_eq!(app.mounted_http_resource(&rt, target, &replacement)?.exact_url(), other);''')
    return {P:replace(files[P],pos,TEST+pos),R:read}
if __name__=='__main__':
    repo=I/'verified/host-evidence-q1'
    if git(repo,'rev-parse','HEAD')!='e951a99ca206f8cd5cf55378622b17343a095164' or git(repo,'status','--porcelain'):
        raise Halt('clean checkout required')
    for p,text in patch({p:regular(repo/p,repo) for p in PATHS}).items():updated(repo/p,text)
    print(git(repo,'diff','--stat'))
    git(repo,'diff','--check')
