use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::ops::Range;

use super::{Class, GameResult, Limits, Outcome, replay_command};

const SEEDS_PER_FINDING: usize = 3;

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

/// A rate with its Wilson 95% interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proportion {
    pub hits: usize,
    pub n: usize,
    pub lo: f64,
    pub hi: f64,
}

impl Proportion {
    /// None when `n` is 0.
    pub fn wilson(hits: usize, n: usize) -> Option<Proportion> {
        if n == 0 {
            return None;
        }
        let (z, nf, p) = (1.959_964, n as f64, hits as f64 / n as f64);
        let d = 1.0 + z * z / nf;
        let centre = (p + z * z / (2.0 * nf)) / d;
        let half = z * (p * (1.0 - p) / nf + z * z / (4.0 * nf * nf)).sqrt() / d;
        let lo = if hits == 0 { 0.0 } else { (centre - half).max(0.0) };
        let hi = if hits == n { 1.0 } else { (centre + half).min(1.0) };
        Some(Proportion { hits, n, lo, hi })
    }

    pub fn rate(&self) -> f64 {
        self.hits as f64 / self.n as f64
    }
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

    /// One row per game: policy,seed,class,rounds,steps,explorers_left,explorer_hp,rejected,
    /// fingerprint,detail. `detail` is the Display of the outcome, quoted.
    pub fn write_csv(&self, out: &mut dyn io::Write) -> io::Result<()> {
        writeln!(out, "policy,seed,class,rounds,steps,explorers_left,explorer_hp,rejected,fingerprint,detail")?;
        for run in &self.runs {
            for g in &run.games {
                writeln!(
                    out,
                    "{},{},{},{},{},{},{},{},{:016x},\"{}\"",
                    run.policy,
                    g.seed.0,
                    g.outcome.class().label(),
                    g.rounds,
                    g.steps,
                    g.explorers_left,
                    g.explorer_hp,
                    g.rejected,
                    g.fingerprint,
                    g.outcome.to_string().replace('"', "\"\"")
                )?;
            }
        }
        Ok(())
    }
}

impl PolicyRun {
    pub fn count(&self, class: Class) -> usize {
        self.games.iter().filter(|g| g.outcome.class() == class).count()
    }

    /// Victories over every game this policy played.
    pub fn win_rate(&self) -> Option<Proportion> {
        Proportion::wilson(self.count(Class::Victory), self.games.len())
    }

    /// Victories over decided games (victory + defeat) only.
    pub fn decided_win_rate(&self) -> Option<Proportion> {
        Proportion::wilson(self.count(Class::Victory), self.count(Class::Victory) + self.count(Class::Defeat))
    }

    fn clusters(&self) -> BTreeMap<(Class, String), Vec<&GameResult>> {
        let mut out: BTreeMap<(Class, String), Vec<&GameResult>> = BTreeMap::new();
        for g in &self.games {
            if !matches!(g.outcome, Outcome::Victory | Outcome::Defeat) {
                out.entry((g.outcome.class(), g.outcome.signature())).or_default().push(g);
            }
        }
        out
    }
}

/// A sorted, non-empty sample.
struct Sample<T>(Vec<T>);

impl<T: Ord + Copy> Sample<T> {
    /// None when `xs` is empty.
    fn new(mut xs: Vec<T>) -> Option<Sample<T>> {
        xs.sort();
        (!xs.is_empty()).then_some(Sample(xs))
    }

    /// Nearest rank: the smallest value with at least `q` of the sample at or below it.
    fn percentile(&self, q: f64) -> T {
        let rank = ((q * self.0.len() as f64).ceil() as usize).clamp(1, self.0.len());
        self.0[rank - 1]
    }
}

fn pct(hits: usize, n: usize) -> f64 {
    if n == 0 { 0.0 } else { 100.0 * hits as f64 / n as f64 }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.runs.iter().map(|r| r.policy).collect();
        writeln!(
            f,
            "hex-crawler sim  seeds {}..{}  policies {}  max-rounds {}  stall-rounds {}",
            self.seeds.start,
            self.seeds.end,
            names.join(","),
            self.limits.max_rounds,
            self.limits.stall_rounds
        )?;
        for run in &self.runs {
            self.fmt_run(f, run)?;
        }
        Ok(())
    }
}

impl Report {
    fn fmt_run(&self, f: &mut fmt::Formatter<'_>, run: &PolicyRun) -> fmt::Result {
        let n = run.games.len();
        writeln!(f)?;
        writeln!(f, "policy {}  {n} games", run.policy)?;
        for class in Class::ALL {
            let c = run.count(class);
            writeln!(f, "  {:<18}{c:>7}  {:>5.1}%", class.label(), pct(c, n))?;
        }
        let rate = |p: Option<Proportion>| match p {
            Some(p) => format!("{:>5.1}%  95% CI [{:.1}%, {:.1}%]", 100.0 * p.rate(), 100.0 * p.lo, 100.0 * p.hi),
            None => "  n/a".to_string(),
        };
        writeln!(f, "  {:<18}{}  over all {n} games", "win rate", rate(run.win_rate()))?;
        let decided = run.count(Class::Victory) + run.count(Class::Defeat);
        writeln!(f, "  {:<18}{}  over {decided} decided games only", "decided win rate", rate(run.decided_win_rate()))?;

        let rounds = run.games.iter().filter(|g| matches!(g.outcome, Outcome::Victory | Outcome::Defeat)).map(|g| g.rounds);
        match Sample::new(rounds.collect()) {
            None => writeln!(f, "  {:<18}no decided games", "rounds")?,
            Some(rounds) => {
                let mean = rounds.0.iter().map(|&r| r as f64).sum::<f64>() / rounds.0.len() as f64;
                writeln!(
                    f,
                    "  {:<18}min {}  p10 {}  p50 {}  p90 {}  max {}  mean {mean:.1}  (decided games)",
                    "rounds",
                    rounds.percentile(0.0),
                    rounds.percentile(0.1),
                    rounds.percentile(0.5),
                    rounds.percentile(0.9),
                    rounds.percentile(1.0)
                )?;
            }
        }

        let wins: Vec<&GameResult> = run.games.iter().filter(|g| g.outcome == Outcome::Victory).collect();
        match Sample::new(wins.iter().map(|g| g.explorer_hp).collect()) {
            None => writeln!(f, "  {:<18}no victories", "explorer hp")?,
            Some(hp) => {
                let survivors: Vec<String> = (1..=4u8)
                    .map(|k| format!("{k}:{:.0}%", pct(wins.iter().filter(|g| g.explorers_left == k).count(), wins.len())))
                    .collect();
                writeln!(
                    f,
                    "  {:<18}at victory: p10 {}  p50 {}  p90 {}   survivors {}",
                    "explorer hp",
                    hp.percentile(0.1),
                    hp.percentile(0.5),
                    hp.percentile(0.9),
                    survivors.join(" ")
                )?;
            }
        }

        let rejected: u64 = run.games.iter().map(|g| u64::from(g.rejected)).sum();
        if rejected > 0 {
            writeln!(f, "  {:<18}{rejected} decisions (fuzz policy, expected)", "rejected")?;
        }

        let clusters = run.clusters();
        if clusters.is_empty() {
            return writeln!(f, "  findings          none");
        }
        writeln!(f, "  findings")?;
        for ((class, signature), games) in clusters {
            let sig = if signature.is_empty() { String::new() } else { format!("  {signature}") };
            let count = games.len();
            writeln!(f, "    {}{sig}  ({count} {})  first: {}", class.label(), if count == 1 { "game" } else { "games" }, games[0].outcome)?;
            for g in games.iter().take(SEEDS_PER_FINDING) {
                writeln!(f, "      seed {:<6} {}", g.seed.0, replay_command(g.seed, run.policy, self.limits))?;
            }
            if count > SEEDS_PER_FINDING {
                writeln!(f, "      ... {} more (all seeds: --csv)", count - SEEDS_PER_FINDING)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::ActionError;
    use crate::sim::{Decision, Seed, Stall, Violation};

    fn game(seed: u64, outcome: Outcome, rounds: u32, explorers_left: u8, explorer_hp: i32) -> GameResult {
        GameResult { seed: Seed(seed), outcome, rounds, steps: 10 * rounds, explorers_left, explorer_hp, rejected: 0, fingerprint: seed }
    }

    #[test]
    fn wilson_matches_known_intervals() {
        assert_eq!(Proportion::wilson(3, 0), None);
        let none = Proportion::wilson(0, 10).unwrap();
        assert_eq!(none.lo, 0.0);
        assert!((none.hi - 0.2775).abs() < 1e-3, "{none:?}");
        let half = Proportion::wilson(50, 100).unwrap();
        assert!((half.lo - 0.4038).abs() < 1e-3 && (half.hi - 0.5962).abs() < 1e-3, "{half:?}");
        assert_eq!(Proportion::wilson(10, 10).unwrap().hi, 1.0);
    }

    #[test]
    fn sample_sorts_its_input_and_refuses_an_empty_one() {
        assert!(Sample::<u32>::new(vec![]).is_none());
        let s = Sample::new(vec![30, 10, 20, 40]).unwrap();
        assert_eq!([0.0, 0.25, 0.5, 0.9, 1.0].map(|q| s.percentile(q)), [10, 10, 20, 40, 40]);
    }

    #[test]
    fn display_is_the_documented_report() {
        let stacked = Violation::Stacked { a: 1, b: 2, at: crate::hex::Hex::new(3, -1) };
        let illegal = Outcome::Illegal { decision: Decision::Move { die: 9, to: crate::hex::Hex::new(1, 0) }, error: ActionError::NoDieSelected };
        let games = vec![
            game(0, Outcome::Victory, 8, 4, 14),
            game(1, Outcome::Victory, 12, 3, 9),
            game(2, Outcome::Defeat, 20, 0, 0),
            game(3, Outcome::Stalled(Stall::Quiet { rounds: 30 }), 47, 4, 16),
            game(4, Outcome::Invariant(stacked.clone()), 2, 4, 16),
            game(5, Outcome::Invariant(Violation::Stacked { a: 6, b: 7, at: crate::hex::Hex::new(0, 0) }), 3, 4, 16),
            game(6, Outcome::Invariant(stacked.clone()), 4, 4, 16),
            game(7, Outcome::Invariant(stacked), 5, 4, 16),
            game(8, illegal, 1, 4, 16),
            game(9, Outcome::RoundCap, 201, 2, 5),
        ];
        let report = Report::new(0..10, Limits::default(), vec![PolicyRun { policy: "greedy", games }]);
        let expected = "\
hex-crawler sim  seeds 0..10  policies greedy  max-rounds 200  stall-rounds 30

policy greedy  10 games
  victory                 2   20.0%
  defeat                  1   10.0%
  round cap               1   10.0%
  stalled                 1   10.0%
  panic                   0    0.0%
  invariant               4   40.0%
  illegal command         1   10.0%
  win rate           20.0%  95% CI [5.7%, 51.0%]  over all 10 games
  decided win rate   66.7%  95% CI [20.8%, 93.9%]  over 3 decided games only
  rounds            min 8  p10 8  p50 12  p90 20  max 20  mean 13.3  (decided games)
  explorer hp       at victory: p10 9  p50 9  p90 14   survivors 1:0% 2:0% 3:50% 4:50%
  findings
    round cap  (1 game)  first: still running past the round cap
      seed 9      cargo run --release --bin sim -- --replay 9 --policy greedy
    stalled  no hp lost  (1 game)  first: no hp lost for 30 rounds
      seed 3      cargo run --release --bin sim -- --replay 3 --policy greedy
    invariant  Stacked  (4 games)  first: Stacked: units 1 and 2 share (3,-1)
      seed 4      cargo run --release --bin sim -- --replay 4 --policy greedy
      seed 5      cargo run --release --bin sim -- --replay 5 --policy greedy
      seed 6      cargo run --release --bin sim -- --replay 6 --policy greedy
      ... 1 more (all seeds: --csv)
    illegal command  move NoDieSelected  (1 game)  first: move die 9 -> (1,0) rejected: NoDieSelected
      seed 8      cargo run --release --bin sim -- --replay 8 --policy greedy
";
        assert_eq!(report.to_string(), expected);
    }

    #[test]
    fn csv_has_one_row_per_game_with_quoted_detail() {
        let games = vec![game(4, Outcome::Panic { message: "said \"no\"".into(), location: Some("src/game.rs:1:2".into()) }, 3, 4, 16)];
        let report = Report::new(4..5, Limits::default(), vec![PolicyRun { policy: "random", games }]);
        let mut out = Vec::new();
        report.write_csv(&mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "policy,seed,class,rounds,steps,explorers_left,explorer_hp,rejected,fingerprint,detail\n\
             random,4,panic,3,30,4,16,0,0000000000000004,\"said \"\"no\"\" at src/game.rs:1:2\"\n"
        );
    }
}
