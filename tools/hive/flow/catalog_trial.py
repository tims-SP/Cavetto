"""Replay the real deadline assignments with a virtual clock before preparing the host patch."""
from pathlib import Path
from graph import I,Halt
from delivery import replace,proof,updated,regular
from agents import git
import re,subprocess as sp
TARGET='crates/cavetto-dev-host/src/sm_host/desktop.rs'
STAGE=I/'verified/catalog-try'
ORIGIN='da38ef8f1a431c3840844f469716630847e6bfe9'

TESTS=r'''#[cfg(test)]
mod scan_schedule_tests {
    use super::*;

    #[test]
    fn requests_during_a_scan_trigger_one_follow_up() {
        let now = Instant::now();
        let mut schedule = ScanSchedule::new(now);
        assert!(schedule.start_if_due(now));
        schedule.request(now + Duration::from_millis(100));
        schedule.request(now + Duration::from_millis(150));
        let finished = now + Duration::from_millis(200);
        schedule.finished(finished);
        assert!(schedule.start_if_due(finished));
        schedule.finished(finished);
        assert_eq!(schedule.wait(finished), Some(INDEX_INTERVAL));
        assert!(!schedule.start_if_due(finished));
    }

    #[test]
    fn a_slow_scan_respects_the_full_interval_after_completion() {
        let now = Instant::now();
        let mut schedule = ScanSchedule::new(now);
        assert!(schedule.start_if_due(now));
        let finished = now + INDEX_INTERVAL * 3;
        schedule.finished(finished);
        assert_eq!(schedule.wait(finished), Some(INDEX_INTERVAL));
        assert!(!schedule.start_if_due(finished + INDEX_INTERVAL / 2));
        assert!(schedule.start_if_due(finished + INDEX_INTERVAL));
    }

    #[test]
    fn immediate_failure_backs_off_until_a_new_request() {
        let now = Instant::now();
        let mut schedule = ScanSchedule::new(now);
        assert!(schedule.start_if_due(now));
        schedule.finished(now);
        assert!(!schedule.start_if_due(now));
        schedule.request(now);
        assert!(schedule.start_if_due(now));
    }
}
'''

SCHEDULE=r'''// A worker consumes the deadline when it starts. While it runs, another
// request may set a new deadline, which completion must leave intact.
struct ScanSchedule {
    next: Option<Instant>,
}

impl ScanSchedule {
    fn new(now: Instant) -> Self {
        Self { next: Some(now) }
    }

    fn request(&mut self, now: Instant) {
        self.next = Some(now);
    }

    fn start_if_due(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|due| now >= due) {
            self.next = None;
            true
        } else {
            false
        }
    }

    fn finished(&mut self, now: Instant) {
        self.next.get_or_insert(now + INDEX_INTERVAL);
    }

    fn wait(&self, now: Instant) -> Option<Duration> {
        self.next.map(|due| due.saturating_duration_since(now))
    }
}

'''
def patch(text):
    text=replace(text,'pub(super) struct Desktop {',SCHEDULE+'pub(super) struct Desktop {')
    for old,new in (
        ('next_scan: Instant,','scan_schedule: ScanSchedule,'),
        ('next_scan: Instant::now(),','scan_schedule: ScanSchedule::new(Instant::now()),'),
        ('self.next_scan = Instant::now();','self.scan_schedule.request(Instant::now());'),
        ('let worker = self.scanning.take().expect("checked scanning task");\n            self.next_scan = now + INDEX_INTERVAL;',
         'let worker = self.scanning.take().expect("checked scanning task");\n            self.scan_schedule.finished(now);'),
        ('self.scanning.is_none() && now >= self.next_scan','self.scanning.is_none() && self.scan_schedule.start_if_due(now)'),
        ('                self.next_scan = now + INDEX_INTERVAL;\n',''),
        ('Err(error) => {\n                        self.catalog = Arc::default();','Err(error) => {\n                        self.scan_schedule.finished(now);\n                        self.catalog = Arc::default();'),
        ('            let scan = self.next_scan.saturating_duration_since(now);\n            wait = Some(wait.map_or(scan, |other| other.min(scan)));',
         '            if let Some(scan) = self.scan_schedule.wait(now) {\n                wait = Some(wait.map_or(scan, |other| other.min(scan)));\n            }')):
        text=replace(text,old,new)
    if text.count('self.next_scan = now;')!=2:raise Halt('unexpected request points')
    out=text.replace('self.next_scan = now;','self.scan_schedule.request(now);')
    if 'next_scan' in out:raise Halt('old assignments left')
    return out+'\n'+TESTS

def reproduce():
    if git(STAGE,'rev-parse','HEAD')!=ORIGIN or git(STAGE,'status','--porcelain'):raise Halt('trial moved')
    text=regular(STAGE/TARGET,STAGE)
    # Isolate the old tick's data-independent assignments. Keep exactly the same tests and time points.
    declarations=re.findall(r'(?m)^const INDEX_INTERVAL:.*$',text)
    writes=re.findall(r'self.next_scan = [^;]+;',text)
    if len(declarations)!=1 or writes!=['self.next_scan = Instant::now();','self.next_scan = now;','self.next_scan = now + INDEX_INTERVAL;','self.next_scan = now + INDEX_INTERVAL;','self.next_scan = now;']:
        raise Halt('deadline logic moved')
    before='''struct ScanSchedule {next_scan:Instant}
impl ScanSchedule {
    fn new(now:Instant) -> Self {Self{next_scan:now}}
    fn request(&mut self,now:Instant){REQUEST}
    fn start_if_due(&mut self,now:Instant)->bool{
        if now >= self.next_scan {START true} else {false}
    }
    fn finished(&mut self,now:Instant){FINISH}
    fn wait(&self,now:Instant)->Option<Duration>{Some(self.next_scan.saturating_duration_since(now))}
}
'''.replace('REQUEST',writes[1]).replace('START',writes[3]).replace('FINISH',writes[2])
    for label,body,expected in [('prior',before,101),('fixed',SCHEDULE,0)]:
        folder=I/'logs'/('flow-scan-'+label)
        folder.mkdir()
        code='use std::time::{Duration,Instant};\n'+declarations[0]+'\n'+body+TESTS
        (folder/'case.rs').write_text(code)
        sp.run(['rustc','--edition=2021','--test','case.rs','-o','clock'],check=True,cwd=folder)
        with (folder/'run.log').open('xb') as log:
            rc=sp.run(['./clock'],cwd=folder,stdout=log,stderr=sp.STDOUT).returncode
        print(label,rc)
        if rc!=expected:raise Halt('unexpected comparison')
    updated(STAGE/TARGET,patch(text))

if __name__=='__main__':reproduce()
