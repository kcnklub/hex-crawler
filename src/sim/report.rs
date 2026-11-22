//! Raw results in, text out. Every number is derived from `games`, which are in seed order, so
//! nothing about how the batch ran can reach the bytes.

use std::ops::Range;

use super::{Class, GameResult, Limits};

#[derive(Debug, PartialEq)]
pub struct Report {
    seeds: Range<u64>,
    limits: Limits,
    runs: Vec<PolicyRun>,
}

/// Every game one policy played, in seed order.
#[derive(Debug, PartialEq)]
pub struct PolicyRun {
    pub policy: &'static str,
    pub games: Vec<GameResult>,
}

impl Report {
    pub(super) fn new(seeds: Range<u64>, limits: Limits, runs: Vec<PolicyRun>) -> Report {
        Report { seeds, limits, runs }
    }

    pub fn runs(&self) -> &[PolicyRun] {
        &self.runs
    }

    /// Every bug-class game, by policy then seed.
    pub fn failures(&self) -> impl Iterator<Item = (&'static str, &GameResult)> + '_ {
        self.runs
            .iter()
            .flat_map(|r| r.games.iter().filter(|g| g.outcome.class().is_failure()).map(move |g| (r.policy, g)))
    }

    pub fn has_failures(&self) -> bool {
        self.failures().next().is_some()
    }
}

impl PolicyRun {
    pub fn count(&self, class: Class) -> usize {
        self.games.iter().filter(|g| g.outcome.class() == class).count()
    }
}
