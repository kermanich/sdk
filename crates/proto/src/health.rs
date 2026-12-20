//! One question for rollouts, promotion, upgrades and alerts: is this version all right?
//!
//! There is no way to read an empty answer as a number. See `telemetry.md`, section 6.
use kermanich_model::Id;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Measure {
    /// Copies that are not ready or started again within the window, in millionths of all copies.
    Copies,
    /// Failed requests, in millionths of all requests. The requests themselves are the witness.
    Errors,
    /// Time within which 95 of 100 requests were answered, in milliseconds.
    Time,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub object: Id,
    pub version: String,
    /// How many should report: nodes that carry its traffic, or copies.
    pub reporters: u32,
    pub measure: Measure,
    pub window_ms: u64,
    pub max_age_ms: u64,
    /// Fewer events say nothing about a share.
    pub min_events: u64,
}

/// Tested in this order: the first that fits is the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// No usable answer.
    Failed,
    /// Answered, and the witness is empty or has fewer than `min_events`.
    NoData,
    /// The newest sample is older than `max_age_ms`.
    Stale,
    /// Fresh, but fewer reported than expected.
    Partial,
    /// Fresh and complete.
    Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub state: State,
    /// Only with `Value` and `Partial`.
    pub value: Option<u64>,
    pub events: u64,
    /// How many reported.
    pub seen: u32,
    /// Time of the newest sample, 0 if there is none.
    pub newest: u64,
    /// `live` or `store`.
    pub source: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Judgement {
    Good,
    Bad,
    /// Never counts as good, and never as bad.
    Unknown,
}

impl Answer {
    pub fn none(state: State, reason: impl Into<String>) -> Answer {
        let (value, source) = (None, "live".into());
        Answer { state, value, events: 0, seen: 0, newest: 0, source, reason: reason.into() }
    }
    /// Only a fresh and complete value passes. A partial one can fail a version, and never pass it.
    pub fn judge(&self, limit: u64) -> Judgement {
        match (self.state, self.value) {
            (State::Value | State::Partial, Some(v)) if v > limit => Judgement::Bad,
            (State::Value, Some(_)) => Judgement::Good,
            _ => Judgement::Unknown,
        }
    }
    /// Everything reports, and there were only too few events to judge a share.
    pub fn is_quiet(&self, q: &Question) -> bool {
        self.state == State::NoData
            && self.seen >= q.reporters
            && self.newest > 0
            && self.events < q.min_events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_complete_value_passes() {
        let a = |state, value| Answer { value, ..Answer::none(state, "") };
        for (s, v, want) in [
            (State::Value, Some(10), Judgement::Good),
            (State::Value, Some(11), Judgement::Bad),
            (State::Value, None, Judgement::Unknown),
            (State::Partial, Some(10), Judgement::Unknown),
            (State::Partial, Some(11), Judgement::Bad),
            (State::Failed, Some(0), Judgement::Unknown),
            (State::NoData, None, Judgement::Unknown),
            (State::NoData, Some(0), Judgement::Unknown),
            (State::Stale, Some(0), Judgement::Unknown),
            (State::Stale, Some(99), Judgement::Unknown),
        ] {
            assert_eq!(a(s, v).judge(10), want, "{s:?} {v:?}");
        }
    }
}
