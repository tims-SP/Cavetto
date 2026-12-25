"""Public-crate consumer and revision-pinned Reader controls, run inside disposable Linux sources."""
from collections import Counter
from intent_lab import CMD,NEGATIVE,inspect,controls
from graph import Halt
from reader_session import F,R_TEST,S_TEST

PUBLIC=r'''
client=crates/cavetto-foundation-host/tests/flow_consumer.rs
test ! -e "$client"
cat >"$client" <<'RS'
use cavetto_foundation_host::{FeedRequest, ResourceEvent, Workspace};
use cavetto_spidermonkey::Runtime;

#[test]
fn reader_public_consumer() {
    fn check<T: Clone + Eq + std::fmt::Debug>() {}
    check::<FeedRequest>();
    let _: fn(&FeedRequest) -> Option<bool> = FeedRequest::site_change;
    let _: fn(&FeedRequest) -> Option<&str> = FeedRequest::cancel_read;
    let _: fn(&mut Workspace, &mut Runtime, FeedRequest) -> Result<(), String> =
        Workspace::apply_feed_request;
    let _: Option<ResourceEvent<'static>> = None;
}
RS
cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --test flow_consumer >client.log
grep -Fx 'test reader_public_consumer ... ok' client.log
grep -Fq 'test result: ok. 1 passed; 0 failed; 0 ignored;' client.log
rm "$client"
'''
SCRIPT=CMD+PUBLIC+NEGATIVE
def result(log):
    tests=inspect(log)
    clean=log.read_text().split('MUTANT ',1)[0]
    if (tests<31 or any(n+' ... ok' not in clean for n in
            (R_TEST,S_TEST,'test reader_public_consumer'))):
        raise Halt('missing Reader session or consumer checks')
    return dict(host=tests,consumer=1,subscriptions=2,controls=controls(log))
def legacy(before,after):
    def records(raw):
        return Counter(line for line in raw.splitlines() if line.startswith('review REVIEW-LEGACY-Reader '))
    old,new=records(before),records(after)
    removed=Counter({k:v for k,v in old.items() if k.startswith('review REVIEW-LEGACY-Reader '+F+':')})
    if sum(removed.values())!=3 or old-removed!=new:raise Halt('unexpected Reader boundary review change')
    return dict(resolved=sum(removed.values()),unchanged=sum(new.values()))
