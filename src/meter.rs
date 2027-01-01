//! Count camera bytes once, even though verification reads the destination again.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(5);
const WARMUP: Duration = Duration::from_secs(3);

pub struct Meter {
    start: Instant,
    finish: Option<Instant>,
    total: u64,
    transferred: u64,
    unread_errors: u64,
    recent: VecDeque<(Instant, u64)>,
}

pub struct Stats {
    pub elapsed: Duration,
    pub transferred: u64,
    pub remaining: u64,
    pub fraction: f32,
    pub mb_per_sec: f64,
    pub eta_seconds: Option<u64>,
}

impl Meter {
    pub(crate) fn new(total: u64, start: Instant) -> Self {
        Self {
            start,
            finish: None,
            total,
            transferred: 0,
            unread_errors: 0,
            recent: VecDeque::new(),
        }
    }

    pub(crate) fn record(&mut self, bytes: u64, now: Instant) {
        self.transferred += bytes;
        while self
            .recent
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) >= WINDOW)
        {
            self.recent.pop_front();
        }
        self.recent.push_back((now, bytes));
    }

    pub(crate) fn skip_unread(&mut self, bytes: u64) {
        self.unread_errors += bytes;
    }

    pub(crate) fn finish(&mut self, now: Instant) {
        self.finish = Some(now);
        self.recent.clear();
    }

    pub fn stats(&self) -> Stats {
        self.at(Instant::now())
    }

    fn at(&self, now: Instant) -> Stats {
        let elapsed = self.finish.unwrap_or(now).duration_since(self.start);
        let seconds = elapsed.as_secs_f64().max(0.001);
        let remaining = self
            .total
            .saturating_sub(self.transferred + self.unread_errors);
        let recent: u64 = self
            .recent
            .iter()
            .rev()
            .take_while(|(t, _)| now.duration_since(*t) < WINDOW)
            .map(|(_, n)| *n)
            .sum();
        // Use the whole batch for ETA. Time spent verifying, syncing and committing
        // files contributes to the average even when the camera is temporarily idle.
        let average = self.transferred as f64 / seconds;
        let speed = if self.finish.is_some() {
            average
        } else {
            recent as f64 / seconds.min(WINDOW.as_secs_f64())
        };
        let eta_seconds =
            (self.finish.is_none() && elapsed >= WARMUP && recent > 0 && remaining > 0)
                .then(|| (remaining as f64 / average).ceil() as u64);
        let fraction = self.transferred as f32 / self.total.max(1) as f32;
        Stats {
            elapsed,
            transferred: self.transferred,
            remaining,
            fraction: fraction.min(if self.finish.is_some() { 1.0 } else { 0.99 }),
            mb_per_sec: speed / 1_000_000.,
            eta_seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_rate_and_eta_include_parallel_transfers_and_idle_time() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut meter = Meter::new(100_000_000, start);
        meter.record(10_000_000, at(1));
        assert_eq!(meter.at(at(2)).eta_seconds, None);
        meter.record(20_000_000, at(3));
        meter.record(10_000_000, at(3));
        let stats = meter.at(at(4));
        assert_eq!(stats.mb_per_sec, 10.);
        assert_eq!(stats.fraction, 0.4);
        assert_eq!(stats.eta_seconds, Some(6));
        // First sample has expired. The full elapsed time still counts for ETA.
        let stats = meter.at(at(6));
        assert_eq!(stats.mb_per_sec, 6.);
        assert_eq!(stats.eta_seconds, Some(9));
        assert_eq!(meter.at(at(9)).mb_per_sec, 0.);
        assert_eq!(meter.at(at(9)).eta_seconds, None);
        meter.record(60_000_000, at(10));
        assert!(meter.at(at(11)).fraction < 1.);
        assert_eq!(meter.at(at(11)).remaining, 0);
        meter.finish(at(20));
        let complete = meter.at(at(100));
        assert_eq!(complete.elapsed, Duration::from_secs(20));
        assert_eq!(complete.mb_per_sec, 5.);
        assert_eq!(complete.fraction, 1.);
        assert_eq!(complete.eta_seconds, None);
    }

    #[test]
    fn failed_reads_do_not_inflate_speed_or_remaining_work() {
        let now = Instant::now();
        let mut meter = Meter::new(10_000_000, now);
        meter.record(2_000_000, now);
        meter.skip_unread(3_000_000);
        let stats = meter.at(now + Duration::from_secs(4));
        assert_eq!(stats.remaining, 5_000_000);
        assert_eq!(stats.eta_seconds, Some(10));
        assert_eq!(stats.mb_per_sec, 0.5);
        assert_eq!(stats.fraction, 0.2);
    }
}
