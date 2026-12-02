use super::{FUTURE_SLOP_MS, PRODUCER_STALE_MS};
use serde::Deserialize;

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Work {
    pub(super) completed: u64,
    pub(super) total: u64,
    #[serde(default)]
    pub(super) unit: Option<String>,
    #[serde(default)]
    pub(super) label: Option<String>,
}
impl Work {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.completed > self.total {
            return Err("progress completed exceeds total".into());
        }
        for label in [&self.unit, &self.label].into_iter().flatten() {
            if label.len() > 128 || label.trim().is_empty() || label.chars().any(char::is_control) {
                return Err("progress labels require 1..128 bytes without controls".into());
            }
        }
        Ok(())
    }
}
#[derive(Default)]
pub(super) struct Estimate {
    previous: Option<(Work, u64)>,
}
impl Estimate {
    /// elapsed_ms is observer-monotonic; producer_ms is file modification time.
    pub(super) fn sample(
        &mut self,
        work: Work,
        elapsed_ms: u64,
        now_ms: u64,
        producer_ms: Option<u64>,
    ) -> (Option<f64>, &'static str) {
        if work.validate().is_err() {
            self.previous = None;
            return (None, "invalid_units");
        }
        let Some(producer_ms) = producer_ms else {
            self.previous = None;
            return (None, "producer_time_unknown");
        };
        if producer_ms > now_ms.saturating_add(FUTURE_SLOP_MS) {
            self.previous = None;
            return (None, "producer_clock_skew");
        }
        if now_ms.saturating_sub(producer_ms) > PRODUCER_STALE_MS {
            self.previous = None;
            return (None, "producer_data_stale");
        }
        if work.total == 0 {
            self.previous = None;
            return (None, "no_finite_total");
        }
        let Some((previous, when)) = &self.previous else {
            self.previous = Some((work, elapsed_ms));
            return (None, "need_two_advancing_samples");
        };
        if previous.total != work.total
            || previous.unit != work.unit
            || work.completed < previous.completed
            || elapsed_ms < *when
        {
            self.previous = Some((work, elapsed_ms));
            return (None, "counter_or_total_reset");
        }
        if work.completed == previous.completed {
            return (None, "no_advancing_units");
        }
        let delta_ms = elapsed_ms - *when;
        if delta_ms < 1_000 {
            return (None, "samples_less_than_one_second_apart");
        }
        let rate = (work.completed - previous.completed) as f64 / (delta_ms as f64 / 1_000.0);
        let seconds = (work.total - work.completed) as f64 / rate;
        self.previous = Some((work, elapsed_ms));
        if seconds.is_finite() && seconds >= 0.0 {
            (Some(seconds), "child_reported_unit_rate")
        } else {
            (None, "rate_unusable")
        }
    }
}
