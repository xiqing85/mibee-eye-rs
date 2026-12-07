//! Exponential backoff for repeated camera I/O failures.
//!
//! The capture pump used to retry every second forever: a sensor stuck on
//! I2C (OV5647 `-EIO`) burned a full core and flooded the journal. This
//! module keeps the retry cadence but grows the delay and rate-limits the
//! logs, and exposes the consecutive-failure count so the web layer can
//! surface it (see issue #4 and the follow-up issue).

use std::time::Duration;

/// One step of the retry sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryStep {
    /// How long to wait before the next attempt.
    pub delay: Duration,
    /// Consecutive failures so far (1 = first failure).
    pub consecutive: u32,
    /// Whether this failure should be logged (1, 2, 4, 8, … to bound the
    /// journal while a stuck sensor retries forever).
    pub log: bool,
}

/// Exponential backoff with a cap and log throttling.
#[derive(Debug, Clone)]
pub struct RetryBackoff {
    initial: Duration,
    max: Duration,
    multiplier: f64,
    next: Duration,
    consecutive: u32,
}

impl Default for RetryBackoff {
    fn default() -> Self {
        Self::new(Duration::from_secs(1), Duration::from_secs(30), 2.0)
    }
}

impl RetryBackoff {
    /// Create a backoff. Values are clamped to sane ranges so a bad config
    /// cannot turn the retry loop into a busy loop or an unbounded sleep.
    pub fn new(initial: Duration, max: Duration, multiplier: f64) -> Self {
        let initial = initial.clamp(Duration::from_millis(10), Duration::from_secs(60));
        let max = max.max(initial);
        let multiplier = if multiplier.is_finite() && multiplier > 1.0 {
            multiplier
        } else {
            2.0
        };
        Self {
            initial,
            max,
            multiplier,
            next: initial,
            consecutive: 0,
        }
    }

    /// Record a failure and return the delay/log decision for it.
    pub fn on_error(&mut self) -> RetryStep {
        self.consecutive = self.consecutive.saturating_add(1);
        let delay = self.next;
        self.next = self.next.mul_f64(self.multiplier).min(self.max);
        RetryStep {
            delay,
            consecutive: self.consecutive,
            log: self.consecutive == 1 || self.consecutive.is_power_of_two(),
        }
    }

    /// Record a success: the next failure starts from the initial delay.
    pub fn on_success(&mut self) {
        self.consecutive = 0;
        self.next = self.initial;
    }

    /// Consecutive failures since the last success.
    pub fn consecutive(&self) -> u32 {
        self.consecutive
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_grow_exponentially_then_cap() {
        let mut b = RetryBackoff::default();
        let delays: Vec<u64> = (0..8).map(|_| b.on_error().delay.as_secs()).collect();
        assert_eq!(delays, vec![1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn logs_are_throttled_to_powers_of_two() {
        let mut b = RetryBackoff::default();
        let logged: Vec<u32> = (0..10)
            .map(|_| b.on_error())
            .filter(|s| s.log)
            .map(|s| s.consecutive)
            .collect();
        assert_eq!(logged, vec![1, 2, 4, 8]);
    }

    #[test]
    fn success_resets_the_sequence() {
        let mut b = RetryBackoff::default();
        b.on_error();
        b.on_error();
        assert_eq!(b.consecutive(), 2);
        b.on_success();
        assert_eq!(b.consecutive(), 0);
        let step = b.on_error();
        assert_eq!(step.delay, Duration::from_secs(1));
        assert_eq!(step.consecutive, 1);
        assert!(step.log);
    }

    #[test]
    fn absurd_parameters_are_clamped() {
        let mut b = RetryBackoff::new(Duration::ZERO, Duration::ZERO, f64::NAN);
        let first = b.on_error();
        assert!(first.delay >= Duration::from_millis(10));
        let second = b.on_error();
        assert!(second.delay >= first.delay);
    }

    #[test]
    fn counter_saturates_instead_of_wrapping() {
        let mut b = RetryBackoff {
            consecutive: u32::MAX - 1,
            ..RetryBackoff::default()
        };
        assert_eq!(b.on_error().consecutive, u32::MAX);
        assert_eq!(b.on_error().consecutive, u32::MAX);
    }
}
