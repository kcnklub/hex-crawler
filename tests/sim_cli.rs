//! The definition of done, run against the real binary.

use std::process::{Command, Output};

fn sim(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sim")).args(args).output().expect("sim runs")
}

#[test]
fn same_command_twice_prints_identical_bytes() {
    let first = sim(&["--games", "50"]);
    let second = sim(&["--games", "50"]);
    let single = sim(&["--games", "50", "--threads", "1"]);
    for run in [&first, &second, &single] {
        assert_eq!(run.status.code(), Some(0), "{}", String::from_utf8_lossy(&run.stderr));
    }
    assert!(first.stdout.starts_with(b"hex-crawler sim  seeds 0..50  policies random,greedy,idle,chaos"));
    assert_eq!(first.stdout, second.stdout, "two processes, two sets of hash keys, one report");
    assert_eq!(first.stdout, single.stdout, "thread count must not reach the report");
}

#[test]
fn printed_replay_reproduces_its_finding() {
    let csv = format!("{}/printed_replay.csv", env!("CARGO_TARGET_TMPDIR"));
    let batch = sim(&["--games", "300", "--policy", "random", "--max-rounds", "5", "--csv", &csv]);
    assert_eq!(batch.status.code(), Some(0));
    let report = String::from_utf8(batch.stdout).unwrap();
    let line = report.lines().find(|l| l.contains("cargo run --release --bin sim -- --replay")).expect("a round cap finding");
    let (_, flags) = line.split_once(" -- ").unwrap();
    let flags: Vec<&str> = flags.split_whitespace().collect();
    assert!(flags.contains(&"--max-rounds"), "non-default limits travel with the command: {line}");
    let seed = flags[1];

    let replay = sim(&flags);
    let trace = String::from_utf8(replay.stdout).unwrap();
    let outcome = trace.lines().last().unwrap();
    let rows = std::fs::read_to_string(&csv).unwrap();
    let row: Vec<&str> = rows.lines().find(|r| r.starts_with(&format!("random,{seed},"))).unwrap().split(',').collect();
    let (class, fingerprint) = (row[2], row[8]);
    assert_eq!(class, "round cap");
    assert!(outcome.starts_with(&format!("outcome {class}: ")), "{outcome}");
    assert!(outcome.ends_with(&format!("fingerprint {fingerprint}")), "{outcome} vs csv {fingerprint}");
}

#[test]
fn bad_arguments_exit_with_status_two() {
    let out = sim(&["--policy", "nosuch"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown policy \"nosuch\""));
}
