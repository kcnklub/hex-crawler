//! Headless playtests. `cargo run --release --bin sim -- --help`

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::process::ExitCode;
use std::time::Instant;

use hex_crawler::sim::{self, Batch, Limits, POLICIES, Seed, policy};

/// Parsed command line. `--replay` switches mode; everything else configures a batch.
#[derive(Debug, PartialEq)]
enum Cli {
    Batch {
        games: u64,
        start: u64,
        policies: Vec<&'static str>,
        limits: Limits,
        threads: Option<NonZeroUsize>,
        csv: Option<String>,
    },
    Replay {
        seed: u64,
        policy: &'static str,
        limits: Limits,
    },
    Help,
}

fn usage() -> String {
    let names: Vec<&str> = POLICIES.iter().map(|p| p.name()).collect();
    let d = Limits::default();
    format!(
        "usage: sim [--games N] [--seed START] [--policy NAME,..] [--max-rounds N] [--stall-rounds N]
           [--threads N] [--csv PATH]
       sim --replay SEED --policy NAME [--max-rounds N] [--stall-rounds N]

Plays seeds START..START+N (default 0..1000) under each policy and prints a report.
  --policy        comma-separated, from: {} (default: all)
  --max-rounds    a game still running after this round is a round cap (default {})
  --stall-rounds  this many rounds with no hp lost is a stall (default {})
  --threads       worker threads (default: one per core); changes wall time only
  --csv           also write one row per game to PATH
  --replay        print one game's full trace
Exit status: 0 clean, 1 on any panic, invariant violation or illegal command, 2 on bad arguments.",
        names.join(", "),
        d.max_rounds,
        d.stall_rounds
    )
}

fn parse(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    fn number<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T, String> {
        let value = value.ok_or(format!("{flag} needs a value"))?;
        value.parse().map_err(|_| format!("{flag}: bad value {value:?}"))
    }

    let (mut games, mut start, mut limits) = (1000u64, 0u64, Limits::default());
    let (mut policies, mut threads, mut csv, mut replay) = (None, None, None, None);
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--games" => games = number::<NonZeroU64>(&flag, args.next())?.get(),
            "--seed" => start = number(&flag, args.next())?,
            "--max-rounds" => limits.max_rounds = number::<NonZeroU32>(&flag, args.next())?.get(),
            "--stall-rounds" => limits.stall_rounds = number::<NonZeroU32>(&flag, args.next())?.get(),
            "--threads" => threads = Some(number(&flag, args.next())?),
            "--csv" => csv = Some(args.next().ok_or("--csv needs a path")?),
            "--replay" => replay = Some(number::<u64>(&flag, args.next())?),
            "--policy" => {
                let list = args.next().ok_or("--policy needs a name")?;
                let found: Result<Vec<&'static str>, String> = list
                    .split(',')
                    .map(|name| policy::by_name(name).map(|p| p.name()).ok_or(format!("unknown policy {name:?}")))
                    .collect();
                policies = Some(found?);
            }
            "--help" | "-h" => return Ok(Cli::Help),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    start.checked_add(games).ok_or("--seed + --games overflows")?;

    match replay {
        Some(seed) => {
            let Some(&[policy]) = policies.as_deref() else {
                return Err("--replay needs exactly one --policy".into());
            };
            if threads.is_some() || csv.is_some() {
                return Err("--threads and --csv do not apply to --replay".into());
            }
            Ok(Cli::Replay { seed, policy, limits })
        }
        None => Ok(Cli::Batch {
            games,
            start,
            policies: policies.unwrap_or_else(|| POLICIES.iter().map(|p| p.name()).collect()),
            limits,
            threads,
            csv,
        }),
    }
}

fn main() -> ExitCode {
    let cli = match parse(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(problem) => {
            eprintln!("{problem}\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    sim::record_panics();
    match cli {
        Cli::Help => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        Cli::Replay { seed, policy, limits } => {
            let policy = policy::by_name(policy).expect("parse checked the name");
            let result = sim::replay(Seed(seed), policy, limits, &mut io::stdout().lock());
            ExitCode::from(u8::from(result.outcome.class().is_failure()))
        }
        Cli::Batch { games, start, policies, limits, threads, csv } => {
            let policies: Vec<_> = policies.into_iter().map(|n| policy::by_name(n).expect("parse checked the name")).collect();
            let defaults = Batch::new(start..start + games);
            let batch = Batch { policies: &policies, limits, threads: threads.unwrap_or(defaults.threads), ..defaults };
            let started = Instant::now();
            let report = sim::run(&batch);
            let elapsed = started.elapsed();
            let _ = write!(io::stdout().lock(), "{report}");
            if let Some(path) = csv {
                let written = File::create(&path).and_then(|f| {
                    let mut out = BufWriter::new(f);
                    report.write_csv(&mut out)?;
                    out.flush()
                });
                if let Err(e) = written {
                    eprintln!("cannot write {path}: {e}");
                    return ExitCode::from(2);
                }
            }
            let threads = batch.threads.get();
            eprintln!("{} games in {elapsed:.1?} on {threads} thread{}", games as usize * policies.len(), if threads == 1 { "" } else { "s" });
            ExitCode::from(u8::from(report.has_failures()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn replay_command_round_trips() {
        let limits = [Limits::default(), Limits { max_rounds: 5, stall_rounds: 30 }, Limits { max_rounds: 7, stall_rounds: 2 }];
        for seed in [0, 112, u64::MAX] {
            for p in POLICIES {
                for limits in limits {
                    let line = sim::replay_command(Seed(seed), p.name(), limits);
                    let (_, flags) = line.split_once(" -- ").expect("cargo separator");
                    assert_eq!(parse(args(flags)), Ok(Cli::Replay { seed, policy: p.name(), limits }), "{line}");
                }
            }
        }
    }

    #[test]
    fn defaults_cover_every_policy_and_a_thousand_seeds() {
        let all: Vec<&str> = POLICIES.iter().map(|p| p.name()).collect();
        assert_eq!(
            parse(args("")),
            Ok(Cli::Batch { games: 1000, start: 0, policies: all, limits: Limits::default(), threads: None, csv: None })
        );
    }

    #[test]
    fn bad_arguments_are_rejected() {
        for bad in [
            "--games x",
            "--games 0",
            "--policy nosuch",
            "--policy greedy,nosuch",
            "--max-rounds 0",
            "--stall-rounds -1",
            "--threads 0",
            "--frobnicate",
            "--games",
            "--replay 3",
            "--replay 3 --policy greedy,idle",
            "--replay 3 --policy greedy --csv x.csv",
            "--seed 18446744073709551615 --games 2",
        ] {
            assert!(parse(args(bad)).is_err(), "{bad:?}");
        }
    }
}
