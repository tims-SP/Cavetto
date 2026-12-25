"""Explicit request ownership and fresh per-installation Reader state."""
from delivery import replace,Halt
import subprocess as sp,re
ROOT='crates/cavetto-foundation-host/src/'
F,U,T=PATHS=(ROOT+'feed.rs',ROOT+'feed/upgrade.rs',ROOT+'feed/tests.rs')
R,S=CREATES=(ROOT+'feed/request.rs',ROOT+'feed/session.rs')
R_TEST='opml_intent_diagnostics_omit_the_selection_and_export_name'
S_TEST='replacement_reader_starts_without_an_open_picker_or_a_pending_title'

def fmt(data):
    return sp.check_output(['rustfmt','--edition','2021','--emit','stdout'],input=data.encode(),timeout=12).decode()
def section(s,a,b):
    i=s.index(a);return s[i:s.index(b,i)]
def session(block):
    head,body=block.split('impl Feed {')
    # Feed stays crate-internal. All individual fields retain their former
    # visibility (feed and descendants, except the pub(crate) pending_title).
    head=replace(head,'pub(super) struct Feed','pub(crate) struct Feed')
    head=replace(head,'pub(super) pending_title:','pub(crate) pending_title:')
    head=re.sub(r'(?m)^    ([a-z_]+): ',r'    pub(super) \1: ',head)
    body=body.replace('pub(super) fn','pub(crate) fn')
    return fmt('''//! One installed Reader's local selections, reviews and read progress.
//! Replacing the installation starts a fresh session before restoring the
//! selected articles from the new owner's storage.
use super::{opml, resources, InstallReview, Selection, Source, Status};
#[cfg(any(target_os = "ios",test))]
use super::ReaderPicker;

'''+head+'impl Feed {'+body+'''    // Native review availability describes the host. A pending gesture,
    // picker, read, or directory registration belongs to the old instance.
    pub(super) fn for_next_generation(&self) -> Self {
        Self {
            resources: self.resources.for_next_generation(),
            ..Self::new(true)
        }
    }
}
''')

def requests(declarations,operations):
    declarations=replace(declarations,'#[derive(Clone, Debug, Eq, PartialEq)]\nenum Intent {',
                         '#[derive(Clone, Eq, PartialEq)]\npub(super) enum Intent {')
    for name in ('intent','caller','revision'):
        declarations=replace(declarations,'    '+name+': ','    pub(super) '+name+': ')
    declarations=replace(declarations,'    payload: Value,\n','')
    declarations=replace(declarations,'    ConfirmOpml,','    ConfirmOpml { token: String, catalog: Value },')
    declarations=replace(declarations,'    ExportOpml,','    ExportOpml { name: String },')
    declarations=replace(declarations,'/// A one-use intent','''// A selection can contain a private document. Keep the same diagnostic
// names as the data-free variants without printing the associated values.
impl std::fmt::Debug for Intent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Install(gesture) => f.debug_tuple("Install").field(gesture).finish(),
            Self::Resource(request) => f.debug_tuple("Resource").field(request).finish(),
            Self::Open => f.write_str("Open"),
            Self::OpenOpml => f.write_str("OpenOpml"),
            Self::ConfirmOpml { .. } => f.write_str("ConfirmOpml"),
            Self::CancelOpml => f.write_str("CancelOpml"),
            Self::ExportOpml { .. } => f.write_str("ExportOpml"),
        }
    }
}

/// A one-use intent''')
    operations=replace(operations,'    fn accepts_feed_intent(','    pub(super) fn accepts_feed_intent(')
    operations=replace(operations,'    pub(super) fn reader_request(','    pub(crate) fn reader_request(')
    operations=replace(operations,'Intent::ConfirmOpml | Intent::CancelOpml | Intent::ExportOpml =>',
        'Intent::ConfirmOpml { .. } | Intent::CancelOpml | Intent::ExportOpml { .. } =>')
    operations=replace(operations,'Action::ConfirmOpml { .. } => (Intent::ConfirmOpml, "reader-confirm-opml"),',
        '''Action::ConfirmOpml {token,catalog} => (
            Intent::ConfirmOpml { token: token.clone(), catalog: catalog.clone() },
            "reader-confirm-opml",
        ),''')
    operations=replace(operations,'Action::ExportOpml { .. } => (Intent::ExportOpml, "reader-export-opml"),',
        'Action::ExportOpml { name } => (Intent::ExportOpml { name:name.clone() }, "reader-export-opml"),')
    operations=replace(operations,section(operations,'            payload:match action {','            intent,\n'),'')
    operations=replace(operations,section(operations,'            Intent::ConfirmOpml => {','            Intent::Install(gesture) => self.apply_upgrade'),'''            Intent::ConfirmOpml { token, catalog } => {
                let dir = self.core.data_dir(&request.caller)?;
                if let Err(error) = self.feed.opml.confirm(&dir, &token, catalog) {
                    self.feed.opml.fail(error);
                }
            }
            Intent::CancelOpml => self.feed.opml.cancel(),
            Intent::ExportOpml { name } => {
                let dir = self.core.data_dir(&request.caller)?;
                if let Err(error) = self.feed.opml.export(&dir, &self.core, &name) {
                    self.feed.opml.fail(error);
                }
            }
''')
    return fmt('''//! Turn the current painted Reader action into one typed request.
//! Repeat admission checks when the native dispatcher consumes it. The
//! dedicated installation and resource adapters retain their own decisions.
use super::{
    resources, upgrade, Action, EventPhase, HostEvent, LibraryError, Runtime,
    Selection, Status, Subject, Value, Workspace, DENIED, READER,
};
use cavetto_core::file_import::{feed_limit, opml_limit, LibraryAction};

'''+declarations+'impl Workspace {\n'+operations+'}\n')

TESTS='''
#[test]
fn replacement_reader_starts_without_an_open_picker_or_a_pending_title() {
    let mut current = Feed::new(false);
    current.pending_title = Some("Unfinished selection".into());
    current.request = Some(Selection::Reader(Box::new(|_| Ok(None))));
    current.opening_opml = true;
    let next = current.for_next_generation();
    assert!(!next.busy());
    assert!(next.pending_title.is_none());
    assert!(!next.opening_opml);
    assert!(!next.session_only());
    assert!(current.busy());
    assert_eq!(current.pending_title.as_deref(), Some("Unfinished selection"));
}

#[test]
fn opml_intent_diagnostics_omit_the_selection_and_export_name() {
    let confirm = Intent::ConfirmOpml {
        token: "selection".into(),
        catalog: json!({"title": "Private reading list"}),
    };
    let export = Intent::ExportOpml {
        name: "directory.opml".into(),
    };
    assert_eq!(format!("{confirm:?}"), "ConfirmOpml");
    assert_eq!(format!("{export:?}"), "ExportOpml");
}
'''
def change(s):
    if s[R] or s[S]:raise Halt('new workspace modules were not empty')
    f=s[F]
    types=section(f,'#[derive(Clone, Debug, Eq, PartialEq)]\nenum Intent {','enum Status {')
    ops=section(f,'    fn accepts_feed_intent(','    pub(super) fn poll_feed(')
    life=section(f,'pub(super) struct Feed {','    pub(super) fn restore(')
    f=replace(f,types,'')
    f=replace(f,ops,'')
    f=replace(f,life,'impl Feed {\n')
    f=replace(f,'mod resources;\n','''mod request;
mod resources;
mod session;
pub use request::FeedRequest;
use request::Intent;
pub(super) use session::Feed;
''')
    f=replace(f,'file_import::{feed_limit, opml_limit, LibraryAction, LibraryError, LibraryRequest, LibraryResult}',
                'file_import::{LibraryError, LibraryRequest, LibraryResult}')
    u=replace(s[U],'Action, Core, Feed, InstallReview','Action, Core, InstallReview')
    u=replace(u,'        let mut feed = Feed::new(true);\n        feed.resources = self.feed.resources.for_next_generation();',
                '        let mut feed = self.feed.for_next_generation();')
    return {F:f,U:u,T:s[T]+TESTS,R:requests(types,ops),S:session(life)}
