"""Contrast ordinary bundled desktop and explicitly live Save confirmations, with unchanged production code."""
from graph import I,Halt
from host_checks import run
from agents import git,digest
import subprocess as sp
REV='91ee0051fa7c056865526eacdf1649aee6b055bb'
A='crates/cavetto-foundation-host/src/provider_access.rs'
PATHS=(A,)
REPO=I/'verified/save-routes-lab'
POSITIVE='bundled_desktop_confirmation_uses_one_ordinary_save_without_mounts'
NEGATIVE='verified_or_incomplete_save_without_mounts_never_uses_ordinary_history'
TEST=r'''    #[test]
    fn bundled_desktop_confirmation_uses_one_ordinary_save_without_mounts() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(temp.path().into(), Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), temp.path().join("home"))?;
        app.set_desktop_context(&mut runtime, DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        })?;
        assert!(app.signed_save.is_none());
        let board = app.apps[&BOARD].subject.clone();
        let files = app.apps[&FILES].subject.clone();
        app.open_section(Section::Apps)?;
        app.publish(&mut runtime)?;
        for action in ["revoke", "allow", "confirm"] {
            let request = press(&mut app, &mut runtime, action)?;
            assert_eq!(request.confirms_save(), action == "confirm");
            app.apply_desktop_provider_access(&mut runtime, request)?;
            assert_eq!(app.provider_allowed(Link::Save), action == "confirm");
        }
        assert_eq!(app.access.requires_save_registration(), Some(false));
        assert!(app.register_pending_save(&runtime, &board, &files)?.is_none());
        assert!(app.core.tasks().history(&files)?.is_empty());
        app.open_section(Section::Home)?;
        let id = app.articles[0].id.clone();
        app.apply(&mut runtime, READER, Action::Collect { id: id.clone() })?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id })?;
        assert!(app.picker.is_some());
        app.apply(&mut runtime, FILES, Action::Documents)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while app.saving() {
            assert!(std::time::Instant::now() < deadline);
            app.poll(&mut runtime)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        let Some(crate::Receipt::Saved { file, .. }) = &app.receipt else {
            return Err("expected a bundled save receipt".into());
        };
        assert!(app.root.join(file).is_file());
        assert_eq!(app.core.tasks().history(&files)?.len(), 1);
        assert!(app.picker.is_none());
        app.close(&mut runtime);
        Ok(())
    }

'''
def change(source):
    marker='    #[test]\n    fn '+NEGATIVE
    if source.count(marker)!=1 or POSITIVE in source:raise Halt('test location changed')
    return source.replace(marker,TEST+marker)

CMD=r'''export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
node tools/build.mjs --all --profile=release
node tools/build.mjs --all --profile=debug
export CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist"
export CAVETTO_TEST_SAVE_MOUNTS_DIST="$work/dist"
sha256sum dist/staging-board.js dist/file-manager.js
export CAVETTO_TEST_ISOLATED_XVFB=1
chmod 755 "$work"
mkdir -m 700 "$work/account"
chown nobody:nogroup "$work/account"
compile_host() {
  cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --lib --no-run --message-format=json-render-diagnostics |
    python3 -c 'import sys,json;[exe]=[o["executable"] for o in map(json.loads,sys.stdin) if o.get("executable") and o["target"]["name"]=="cavetto_foundation_host" and o["profile"]["test"]];print(exe)'
}
nonroot() {
  (cd "$work/crates/cavetto-foundation-host"
  setpriv --reuid=nobody --regid=nogroup --clear-groups env -i \
    HOME="$work/account" XDG_RUNTIME_DIR="$work/account" PATH=/opt/test/bin:/usr/local/bin:/usr/bin:/bin LC_ALL=C.UTF-8 \
    CAVETTO_TEST_ISOLATED_XVFB=1 CAVETTO_TEST_SAVE_MOUNTS_DIST="$work/dist" CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist" \
    timeout -k 5s 220s dbus-run-session -- xvfb-run -a "$exe" "$@" --include-ignored --test-threads=1)
}
exe=$(compile_host)
nonroot live_save_approval_tests save_mounts::tests
'''
CONTROL=r'''python3 -B - <<'PY'
from pathlib import Path
p=Path('crates/cavetto-foundation-host/src/provider_access.rs')
s=p.read_text()
a,b=s.split('pub fn apply_desktop_provider_access(')
line='return self.apply_provider_access(runtime, request);'
assert line in b
p.write_text(a+'pub fn apply_desktop_provider_access('+b.replace(line,'if request.confirms_save() { return Err(DENIED.into()); }\n            '+line,1))
PY
exe=$(compile_host)
rc=0
nonroot bundled_desktop_confirmation_uses_one_ordinary_save_without_mounts > "$work/negative" 2>&1 || rc=$?
cat "$work/negative"
test "$rc" = 101
grep -Fq 'provider access request expired or unavailable' "$work/negative"
grep -Fq '0 passed; 1 failed;' "$work/negative"
echo 'CONTROL refused valid ordinary Save as expected'
'''
if __name__=='__main__':
    import sys
    from graph import label
    if git(REPO,'rev-parse','HEAD')!=REV or (REPO/A).is_symlink():raise Halt('wrong source')
    old=sp.check_output(['git','show',REV+':'+A],cwd=REPO).decode()
    new=change(old)
    if (REPO/A).read_text() not in (old,new):raise Halt('local modifications')
    if (REPO/A).read_text()!=new:(REPO/A).write_text(new)
    git(REPO,'diff','--check')
    print(run(REPO,I/'logs'/(label(sys.argv[1])+'-linux.log'),'desktop-approval',revision=REV,allowed=PATHS,script=CMD+CONTROL))
