//! Charge the entire turn except intervals actually spent waiting for a
//! debugger command. Charge inspector evaluations and the time between pauses.
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct WaitClock {
    parked: Option<Instant>,
    idle: Duration,
}

impl WaitClock {
    pub fn waiting(&self) -> bool {
        self.parked.is_some()
    }

    pub fn park(&mut self, now: Instant) {
        self.parked = Some(now);
    }

    pub fn resume(&mut self, now: Instant) {
        if let Some(t) = self.parked.take() {
            self.idle += now.saturating_duration_since(t);
        }
    }

    pub fn elapsed(&self, start: Instant, now: Instant) -> Duration {
        let waiting = self
            .parked
            .map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        now.saturating_duration_since(start)
            .saturating_sub(self.idle + waiting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_stops_keep_charging_running_code() {
        let mut clock = WaitClock::default();
        let start = Instant::now();
        let at = |n| start + Duration::from_millis(n);
        clock.park(at(60));
        assert_eq!(clock.elapsed(start, at(500)).as_millis(), 60);
        clock.resume(at(600));
        // Inspector evaluation is running for 20 ms before the next wait.
        clock.park(at(620));
        assert_eq!(clock.elapsed(start, at(900)).as_millis(), 80);
        clock.resume(at(950));
        assert_eq!(clock.elapsed(start, at(980)).as_millis(), 110);
    }
}
