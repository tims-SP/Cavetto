"""Exercise a retry on an invalidated Reader directory, without network access."""
from graph import Halt,I
from lab_archive import trial,originals
REV='530cc50ef62d252b2845bb4c369721f33c2ed53e'
S='crates/cavetto-foundation-host/src/feed/resources.rs'
T='crates/cavetto-foundation-host/src/feed/tests.rs'
PATHS=(S,T)
TARGET='feed::tests::resource_ids_come_only_from_the_current_confirmed_directory'
LAB='clear-resource-lab'
def one(source,old,new):
    if source.count(old)!=1:raise Halt('source changed: '+old[:54])
    return source.replace(old,new)
def assertions(source):
    source=one(source,'''    fs::write(&directory, b"invalid").unwrap();
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.mounted_http_resource(&rt, reader, id).is_err());''','''    fs::write(&directory, b"invalid").unwrap();
    // An unrelated Runtime cannot resolve this mount. Retry on the original
    // one must retire the old handle even while the directory stays invalid.
    let other_home = tempfile::tempdir().unwrap();
    let mut other = Runtime::new(other_home.path().into(), Duration::from_secs(30))?;
    assert!(app.sync_resource_registrations(&other).is_err());
    assert!(app.feed_state()["resourceReview"].is_null());
    assert!(!app.feed_resource_current(id));
    assert_eq!(app.mounted_http_resource(&rt, reader, id)?.exact_url(), url);
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.mounted_http_resource(&rt, reader, id).is_err());''')
    return one(source,'''    assert_ne!(new_id, restored);
    app.set_resource_review_available(&mut rt, false)?;
    assert!(app.mounted_http_resource(&rt, reader, &restored).is_err());''','''    assert_ne!(new_id, restored);
    // If the same directory comes back before the retry, do not reuse its
    // previous handles. Repeating a failed clear must keep the retry pending.
    app.feed.source = Source::Unavailable;
    for _ in 0..2 {
        assert!(app.sync_resource_registrations(&other).is_err());
        assert!(!app.feed_resource_current(&restored));
    }
    app.feed.source = Source::Welcome;
    app.refresh_reader_appearance(&mut rt)?;
    assert!(app.mounted_http_resource(&rt, reader, &restored).is_err());
    let latest = app.feed_state()["resourceReview"]["sources"][0]["sourceId"].as_str().unwrap().to_owned();
    assert_ne!(latest, restored);
    assert_eq!(app.mounted_http_resource(&rt, reader, &latest)?.exact_url(), url);
    assert!(app.set_resource_review_available(&mut other, false).is_err());
    assert!(app.feed_state()["resourceReview"].is_null());
    assert!(!app.feed_resource_current(&latest));
    app.set_resource_review_available(&mut rt, false)?;
    assert!(app.mounted_http_resource(&rt, reader, &latest).is_err());
    assert!(app.mounted_http_resource(&rt, reader, &restored).is_err());''')
PRE=r'''export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3 CAVETTO_TEST_ISOLATED_XVFB=1
node tools/build.mjs --all --profile=release
node tools/build.mjs --all --profile=debug
export CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist"
run_feed(){
 xvfb-run -a dbus-run-session -- cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --lib -- "$@" --include-ignored --test-threads=1
}
'''
RED=PRE+r'''rc=0
run_feed feed::tests::resource_ids_come_only_from_the_current_confirmed_directory --exact > result 2>&1 || rc=$?
cat result
test "$rc" -eq 101
grep -Fq 'assertion failed: app.mounted_http_resource(&rt, reader, id).is_err()' result
echo 'REPRO old registered id survived retry'
'''
def red(name):
    original=originals(REV,PATHS)
    return trial(LAB,REV,PATHS,{T:assertions(original[T])},RED,name)


def fix(source):
    source=one(source,'    registrations: Option<Vec<RegisteredHttpResource>>,','    registrations: Registrations,')
    source=one(source,'impl State {','''#[derive(Default)]
enum Registrations {
    #[default]
    Absent,
    Directory(Vec<RegisteredHttpResource>),
    // The directory is hidden, but Core may still have handles for this mount.
    Clearing,
}

impl State {''')
    source=one(source,'        if self.feed.resources.native_review == available {','''        if self.feed.resources.native_review == available
            && !matches!(self.feed.resources.registrations, Registrations::Clearing)
        {''')
    source=one(source,'        self.feed.resources.registrations.is_some()\n','        !matches!(self.feed.resources.registrations, Registrations::Absent)\n')
    source=one(source,'if !self.uses_directory() && self.feed.resources.registrations.is_none() {','if !self.uses_directory() && !self.feed_has_registrations() {')
    source=one(source,'''        let Some(addresses) = addresses else {
            if self.feed.resources.registrations.is_some() {
                self.feed.resources.registrations = None;
                self.feed.resources.transfer.reset();
                self.replace_mounted_http_resource_registrations(runtime, target, &[])?;
            }
            return Ok(());
        };''','''        // Finish a failed clear before registering even the same addresses.
        // Otherwise Core can reuse a handle from the invalidated directory.
        if matches!(self.feed.resources.registrations, Registrations::Clearing)
            || (addresses.is_none() && self.feed_has_registrations())
        {
            self.feed.resources.registrations = Registrations::Clearing;
            self.feed.resources.transfer.reset();
            self.replace_mounted_http_resource_registrations(runtime, target, &[])?;
            self.feed.resources.registrations = Registrations::Absent;
        }
        let Some(addresses) = addresses else { return Ok(()) };''')
    source=one(source,'            Some(self.replace_mounted_http_resource_registrations(runtime, target, &candidates)?);','            Registrations::Directory(self.replace_mounted_http_resource_registrations(runtime, target, &candidates)?);')
    source=one(source,'            return self.feed.resources.registrations.is_none();','            return !self.feed_has_registrations();')
    source=one(source,'''        self.feed.resources.native_review
            && self.dashboard.provider_management()
            && self
                .feed
                .resources
                .registrations
                .as_ref()
                .is_some_and(|items| items.iter().any(|row| row.id().to_string() == source_id))''','''        let Registrations::Directory(items) = &self.feed.resources.registrations else {
            return false;
        };
        self.feed.resources.native_review
            && self.dashboard.provider_management()
            && items.iter().any(|row| row.id().to_string() == source_id)''')
    return one(source,'let Some(items) = &self.feed.resources.registrations else {','let Registrations::Directory(items) = &self.feed.resources.registrations else {')
def patch(source):
    return {S:fix(source[S]),T:assertions(source[T])}
GREEN=PRE+r'''run_feed feed:: resource_dialog::tests
cargo test --offline --locked -p cavetto-core --lib -- resource_registration::tests --test-threads=1
for name in reader-subscriptions reader-online-subscriptions;do
 npm_lifecycle_event=test:ts node tools/run-ts.mjs "tests/ts/run-$name.ts"
 echo "CHECKED $name"
done
'''
def green(name):
    return trial(LAB,REV,PATHS,patch(originals(REV,PATHS)),GREEN,name)
