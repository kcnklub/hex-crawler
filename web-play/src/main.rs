//! Plays the browser build in headless Chromium for `scripts/web-play.sh`: takes the steps given
//! on the command line, saves the screenshots they ask for, then prints what the page logged.
//! Fails when a step fails, the game crashes or it stops drawing.

mod page;
mod server;
mod step;

use page::{Page, Size};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use step::{STEPS, Step};

const USAGE: &str =
    "usage: scripts/web-play.sh [--size WxH[@SCALE]] [--touch] [--url URL] [--out DIR] step ...
  --size   the page's size, 1280x800 unless given; @SCALE is screen pixels per page pixel
  --touch  a phone or tablet: click and drag use fingers instead of the mouse
  --url    play this address instead of building this checkout
  --out    where screenshots go, target/web-play unless given
";

struct Args {
    size: Size,
    touch: bool,
    url: Option<String>,
    out: PathBuf,
    steps: Vec<Step>,
}

fn parse_size(s: &str) -> Option<Size> {
    let (size, scale) = s.split_once('@').unwrap_or((s, "1"));
    let (width, height) = size.split_once('x')?;
    Some(Size {
        width: width.parse().ok().filter(|&n| n > 0)?,
        height: height.parse().ok().filter(|&n| n > 0)?,
        scale: scale.parse().ok().filter(|&n: &f64| n > 0.0 && n <= 5.0)?,
    })
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        size: parse_size("1280x800").expect("a valid size"),
        touch: false,
        url: None,
        out: "target/web-play".into(),
        steps: Vec::new(),
    };
    let mut args = args;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--size" => {
                parsed.size = parse_size(&value()?).ok_or("--size takes WxH or WxH@SCALE")?
            }
            "--touch" => parsed.touch = true,
            "--url" => parsed.url = Some(value()?),
            "--out" => parsed.out = value()?.into(),
            step => parsed.steps.push(step.parse()?),
        }
    }
    if parsed.steps.is_empty() {
        return Err("give at least one step".into());
    }
    match (parsed.steps.iter()).find(|step| !step.works_with_touch(parsed.touch)) {
        Some(step) if parsed.touch => Err(format!("{step:?} needs a mouse, so drop --touch")),
        Some(step) => Err(format!("{step:?} needs --touch")),
        None => Ok(parsed),
    }
}

/// Builds this checkout's browser version into target/web.
fn build() -> Result<(), String> {
    let built = Command::new("scripts/web.sh")
        .stdout(Stdio::null())
        .status();
    match built {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("scripts/web.sh failed".into()),
        Err(e) => Err(format!("could not run scripts/web.sh: {e}")),
    }
}

/// `Ok(false)` when every step was taken but the game broke.
fn play(args: &Args) -> Result<bool, String> {
    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let url = match &args.url {
        Some(url) => url.clone(),
        None => {
            build()?;
            server::start("target/web".into()).map_err(|e| e.to_string())?
        }
    };
    let mut page = Page::open(&url, &args.size, args.touch)?;
    let taken = (args.steps.iter()).try_for_each(|step| {
        page.take(step, &args.out)
            .map_err(|why| format!("{step:?} failed: {why}"))
    });
    let drawing = taken.is_ok() && page.still_drawing();
    page.print_log();
    taken?;
    if !drawing {
        println!("the game stopped drawing");
    }
    Ok(drawing && !page.log.crashed)
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(why) => {
            eprintln!("{why}\n\n{USAGE}{STEPS}");
            return ExitCode::from(2);
        }
    };
    match play(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn a_phone_run_reads_its_size_and_steps() {
        let args = parse(&["--size", "390x664@2", "--touch", "click:1,2", "shot:a"]).unwrap();
        assert_eq!((args.size.width, args.size.height), (390, 664));
        assert_eq!(args.size.scale, 2.0);
        assert!(args.touch && args.steps.len() == 2);
    }

    #[test]
    fn bad_command_lines_are_refused() {
        for bad in [
            &[][..],
            &["--size", "390", "shot:a"],
            &["--size", "0x10", "shot:a"],
            &["--url"],
            &["pinch:1,2,3,4"],
            &["--touch", "move:1,2"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
