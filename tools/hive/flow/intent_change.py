"""Scripted edits to the three existing Reader composition modules and their boundary tests."""
from delivery import replace,Halt
from intent_lab import F,R,U,T,D
import textwrap

def cut(text,begin,end):
    if text.count(begin)!=1:raise Halt('unexpected match count')
    pos=text.index(begin)
    return text[pos:text.index(end,pos)]

RESOURCE='''/// A registered resource has a single operation. A cancellation always
/// carries the request that was visible when the native event arrived.
#[derive(Clone, Eq, PartialEq)]
pub(super) struct Request {
    target: Target,
    source: String,
    operation: Operation,
}

#[derive(Clone, Eq, PartialEq)]
enum Operation {
    Read,
    Site(bool),
    Cancel(String),
}

impl std::fmt::Debug for Request {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Keep source and request IDs out of FeedRequest diagnostics.
        formatter.write_str("ResourceRequest")
    }
}

impl Request {
    pub(super) fn cancels_read(&self) -> bool {
        matches!(self.operation, Operation::Cancel(_))
    }
}

impl FeedRequest {
    fn resource(&self) -> Option<&Request> {
        match &self.intent {
            Intent::Resource(request) => Some(request),
            _ => None,
        }
    }

    /// Requested change to display in the native site's own confirmation UI.
    pub fn site_change(&self) -> Option<bool> {
        match self.resource()?.operation {
            Operation::Site(allow) => Some(allow),
            _ => None,
        }
    }

    /// The currently displayed read to cancel. Cannot approve a read.
    pub fn cancel_read(&self) -> Option<&str> {
        match &self.resource()?.operation {
            Operation::Cancel(id) => Some(id.as_str()),
            _ => None,
        }
    }

    pub(crate) fn http_review(&self) -> Option<(Target, &Subject, u64, &str)> {
        let request = self.resource()?;
        Some((request.target, &self.caller, self.revision, &request.source))
    }
}

impl Workspace {
    pub(super) fn resource_request(
        &self,
        owner: usize,
        event: &HostEvent,
        action: &Action,
    ) -> Result<Option<(Request, String)>, String> {
'''
def resources(f,r):
    # Preserve the registered-source lookup, native-role checks and fixed error classes.
    inputs=cut(f,'        let online = match action {','        let resource_button;')
    inputs=replace(inputs,'        let online = match action {','        let (source_id, operation_id) = match action {')
    for pair in ('source_id, None','source_id, Some(review_id)','source_id, Some(request_id)'):
        inputs=replace(inputs,'Some(('+pair+'))','('+pair+')')
    inputs=replace(inputs,'            _ => None,','            _ => return Ok(None),')
    safe=cut(f,'            if owner != READER\n','            let (intent, suffix)')
    safe=textwrap.indent(textwrap.dedent(safe),'        ')
    suffix='''        let (operation, suffix) = match action {
            Action::ReviewSubscriptionSite { allow, .. } if self.directory_resource(source_id) => {
                let site = self.core.gateway(&reader.subject)?
                    .review_http_site(reader.subject.generation(), registered.exact_url())
                    .map_err(|_| ONLINE_UNAVAILABLE)?;
                if site.allowed() == *allow {
                    return Err(DENIED.into());
                }
                (Operation::Site(*allow), "site")
            }
            Action::CancelSubscriptionRefresh { request_id, .. }
                if self.feed.transfer.reading(source_id, request_id) =>
            {
                (Operation::Cancel(request_id.clone()), "cancel")
            }
            Action::ReviewSubscription { .. } => {
                // Check the current grant without starting a read. The desktop
                // still obtains separate native confirmation before delivery.
                drop(self.core.review_http_read(&reader.subject, registered.exact_url())
                    .map_err(|_| ONLINE_UNAVAILABLE)?);
                (Operation::Read, "review")
            }
            _ => return Err(ONLINE_UNAVAILABLE.into()),
        };
        let request = Request {
            target: reader.target,
            source: source_id.clone(),
            operation,
        };
        Ok(Some((request, format!("reader-online-{source_id}-{suffix}"))))
    }

'''
    r=replace(r,'use super::{Runtime, Source, Workspace, READER};',
      '''use super::{
    Action, EventPhase, FeedRequest, HostEvent, Intent, Runtime, Source, Subject, Target, Workspace,
    DENIED, ONLINE_UNAVAILABLE, READER,
};''')
    r=replace(r,'impl Workspace {\n',RESOURCE+inputs+safe+suffix)
    r=replace(r,'pub(super) use delivery::Transfer;',STATE)
    api=cut(availability(f),'    /// Advertise an independent','    fn can_update_resources')
    r=replace(r,'    pub(crate) fn feed_has_registrations',api+'    pub(crate) fn feed_has_registrations')
    r=r.replace('self.feed.native_review','self.feed.resources.native_review')
    r=r.replace('self.feed.transfer','self.feed.resources.transfer')
    r=r.replace('self.feed.registrations','self.feed.resources.registrations')
    r=replace(r,'                .feed\n                .registrations','                .feed\n                .resources\n                .registrations')
    return r

STATE='''use delivery::Transfer;

/// Only the presence of the native control survives a new installation.
/// Directory handles and in-flight reads belong to one mounted generation.
#[derive(Default)]
pub(super) struct State {
    native_review: bool,
    registrations: Option<Vec<RegisteredHttpResource>>,
    transfer: Transfer,
}

impl State {
    pub(super) fn available(&self) -> bool {
        self.native_review
    }

    pub(super) fn for_next_generation(&self) -> Self {
        Self { native_review: self.native_review, ..Self::default() }
    }

    pub(super) fn busy(&self) -> bool {
        self.transfer.busy()
    }

    pub(super) fn dismiss_active(&mut self) -> bool {
        if !self.busy() {
            return false;
        }
        self.transfer.reset();
        true
    }
}'''

GESTURE='''/// The confirmation must name the exact transition reviewed by the user.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Gesture {
    ReviewFiles,
    ConfirmFiles,
    ReviewResources,
    ConfirmResources,
    Cancel,
}

impl Gesture {
    pub(super) fn binding(action: &Action) -> Option<(Self, &'static str)> {
        Some(match action {
            Action::ReviewFeedUpdate {} => (Self::ReviewFiles, "reader-feed-upgrade"),
            Action::ConfirmFeedUpdate {} => (Self::ConfirmFiles, "reader-feed-confirm"),
            Action::ReviewSubscriptionUpdate {} => (Self::ReviewResources, "reader-subscriptions-upgrade"),
            Action::ConfirmSubscriptionUpdate {} => (Self::ConfirmResources, "reader-subscriptions-confirm"),
            Action::CancelFeedUpdate {} => (Self::Cancel, "reader-feed-cancel"),
            _ => return None,
        })
    }
}

impl Workspace {
'''


def availability(f):
    return cut(f,'    /// Advertise an independent, native one-read confirmation control.','    fn can_upgrade_reader(')
def upgrades(f,u):
    methods='    pub(super) fn can_update_resources'+availability(f).split('    fn can_update_resources',1)[1]
    methods=replace(methods,'self.feed.native_review','self.feed.resources.available()')
    u=replace(u,'feed.native_review = self.feed.native_review;', 'feed.resources = self.feed.resources.for_next_generation();')
    route='''    pub(super) fn accepts_upgrade(&self, gesture: Gesture) -> bool {
        let review = self.feed.review.as_ref();
        match gesture {
            Gesture::ReviewFiles => review.is_none() && self.can_upgrade_reader(),
            Gesture::ReviewResources => review.is_none() && self.can_update_resources(),
            Gesture::ConfirmFiles => {
                review.is_some_and(|r| r.status().version == Some(1))
                    && (self.can_upgrade_reader() || self.dashboard.android_connections())
            }
            Gesture::ConfirmResources => {
                review.is_some_and(|r| r.status().version == Some(2)) && self.can_update_resources()
            }
            Gesture::Cancel => review.is_some(),
        }
    }

    pub(super) fn apply_upgrade(&mut self, runtime: &mut Runtime, gesture: Gesture) -> Result<(), String> {
        match gesture {
            Gesture::ReviewFiles | Gesture::ReviewResources => self.review_reader(),
            Gesture::ConfirmFiles if !self.can_upgrade_reader() => {
                self.feed.review = None;
                self.feed.status =
                    Some("File selection is unavailable. Review the update again later.".into());
                self.refresh_reader_appearance(runtime)?;
                self.publish(runtime)?;
                return Err(DENIED.into());
            }
            Gesture::ConfirmFiles | Gesture::ConfirmResources => self.upgrade_reader(runtime)?,
            Gesture::Cancel => self.feed.dismiss(),
        }
        Ok(())
    }

'''
    u=replace(u,'use super::{Core, Feed,','use super::{Action, Core, Feed,')
    u=replace(u,'    pub(super) fn review_reader','    fn review_reader')
    u=replace(u,'    pub(super) fn upgrade_reader','    fn upgrade_reader')
    return replace(u,'impl Workspace {\n',GESTURE+methods+route)

def core(f):
    f=replace(f,cut(f,'#[derive(Clone, Copy, Debug, Eq, PartialEq)]\nenum Intent {','/// A one-use intent'),
       '''#[derive(Clone, Debug, Eq, PartialEq)]
enum Intent {
    Install(upgrade::Gesture),
    Resource(resources::Request),
    Open,
    OpenOpml,
    ConfirmOpml,
    CancelOpml,
    ExportOpml,
}

''')
    f=replace(f,cut(f,'impl FeedRequest {','impl std::fmt::Debug for FeedRequest'), '')
    f=replace(f,availability(f),'')
    f=replace(f,cut(f,'    native_review: bool,','    status: Option<Status>,'),'    resources: resources::State,\n')
    f=replace(f,cut(f,'            native_review: false,','            status:'),'            resources: resources::State::default(),\n')
    f=replace(f,'if self.transfer.busy() {\n            self.transfer.reset();','if self.resources.dismiss_active() {')
    f=f.replace('self.transfer.busy()', 'self.resources.busy()').replace('self.feed.transfer.busy()', 'self.feed.resources.busy()')
    f=replace(f,'fn accepts_feed_intent(&self, intent: Intent)','fn accepts_feed_intent(&self, intent: &Intent)')
    f=replace(f,'matches!(intent, Intent::StopRead(_))','matches!(intent, Intent::Resource(r) if r.cancels_read())')
    f=replace(f,cut(f,'                Intent::ReviewHttp(_) | Intent::Site(..) | Intent::StopRead(_) =>\n','            }\n    }\n\n    pub(super) fn reader_request'),
       '''                Intent::Resource(_) => !self.feed.session_only() && self.feed.review.is_none(),
                Intent::OpenOpml | Intent::ConfirmOpml | Intent::CancelOpml | Intent::ExportOpml =>
                    self.feed.review.is_none() && self.can_select_feed(),
                Intent::Install(gesture) => self.accepts_upgrade(*gesture),
''')
    f=replace(f,cut(f,'        let online = match action {','            match action {\n                Action::OpenFeed'),
       '''        let resource_button;
        let (intent, button) = if let Some((request, id)) = self.resource_request(owner, event, action)? {
            resource_button = id;
            (Intent::Resource(request), resource_button.as_str())
        } else if let Some((gesture, button)) = upgrade::Gesture::binding(action) {
            (Intent::Install(gesture), button)
        } else {
''')
    f=replace(f,cut(f,'                Action::ReviewFeedUpdate {} =>','                _ => return Ok(None),'),'')
    f=replace(f,cut(f,'                Action::ReviewSubscription { source_id } | Action::ReviewSubscriptionSite','                _ => Value::Null,'),'')
    f=replace(f,'self.accepts_feed_intent(intent)','self.accepts_feed_intent(&intent)')
    f=replace(f,'self.accepts_feed_intent(request.intent)','self.accepts_feed_intent(&request.intent)')
    f=replace(f,'(request.intent, &self.feed.ios_picker)','(&request.intent, &self.feed.ios_picker)')
    f=replace(f,cut(f,'            Intent::Review | Intent::ReviewUpdate','        }\n        self.refresh_reader_appearance(runtime)?;'),
       '''            Intent::Install(gesture) => self.apply_upgrade(runtime, gesture)?,
            Intent::Resource(_) => return Err(DENIED.into()),
''')
    return f

def tests(t):
    if t.count('app.accepts_feed_intent(Intent::')!=5:raise Halt('unexpected local admission coverage')
    t=t.replace('app.accepts_feed_intent(Intent::','app.accepts_feed_intent(&Intent::')
    for marker,action,version in (
        ('    let cancel = request(\n        &mut app,\n        &mut rt,\n        "reader-feed-cancel",\n        "cancel_feed_update",\n    )?;', 'ConfirmSubscriptionUpdate',1),
        ('    let stale = confirm(&mut app, &mut rt)?;\n    app.feed.opml.preview', 'ConfirmFeedUpdate',2)):
        extra='''    // Keep the caller and painted revision valid, but try the other transition.
    let mut wrong = stale.clone();
    let (gesture, _) = upgrade::Gesture::binding(&Action::ACTION {}).unwrap();
    wrong.intent = Intent::Install(gesture);
    assert!(app.apply_feed_request(&mut rt, wrong).is_err());
    assert_eq!(app.feed.review.as_ref().unwrap().status().version, Some(VERSION));
'''.replace('ACTION',action).replace('VERSION',str(version))
        if version==1:t=replace(t,marker,extra+marker)
        else:t=replace(t,marker,marker.replace('    app.feed.opml.preview',extra+'    app.feed.opml.preview'))
    return t

def changed(original):
    f=original[F]
    delivery=original[D].replace('self.feed.transfer','self.feed.resources.transfer')
    delivery=delivery.replace('.feed\n                .transfer','.feed\n                .resources\n                .transfer')
    delivery=delivery.replace('pub(in crate::feed)', 'pub(super)')
    return {F:core(f),R:resources(f,original[R]),U:upgrades(f,original[U]),T:tests(original[T]),D:delivery}
