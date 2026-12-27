//! One headless Chromium page, driven over the DevTools protocol: opens the game, sends it mouse,
//! touch and key input, saves screenshots, and keeps what the page logs.

use crate::step::{Point, Step};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind};
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

type Result<T> = std::result::Result<T, String>;

const BROWSERS: [&str; 4] = [
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
];
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// Counts the frames the game asks for, so a stopped game can be told from a running one.
const COUNT_FRAMES: &str = "window.gameFrames = 0;
const request = window.requestAnimationFrame.bind(window);
window.requestAnimationFrame = (draw) => request((now) => { window.gameFrames++; draw(now); });";

pub struct Size {
    pub width: u32,
    pub height: u32,
    /// Screen pixels for each page pixel, 2 or 3 on most phones.
    pub scale: f64,
}

/// What the page logged, each different message once with how often it came.
#[derive(Default)]
pub struct Log {
    pub messages: BTreeMap<String, Repeated>,
    pub crashed: bool,
}

pub struct Repeated {
    pub first: String,
    pub count: u32,
}

impl Log {
    /// Messages that differ only in their numbers count as the same one.
    fn add(&mut self, kind: &str, text: &str) {
        let first = format!("{kind}: {text}");
        let mut key = String::new();
        for c in first.chars() {
            match c.is_ascii_digit() {
                true if key.ends_with('#') => {}
                true => key.push('#'),
                false => key.push(c),
            }
        }
        (self.messages.entry(key))
            .and_modify(|m| m.count += 1)
            .or_insert(Repeated { first, count: 1 });
    }

    fn read_event(&mut self, event: &Value) {
        let params = &event["params"];
        match event["method"].as_str() {
            Some("Runtime.consoleAPICalled") => {
                let words: Vec<String> = (params["args"].as_array().into_iter().flatten())
                    .map(|arg| match &arg["value"] {
                        Value::String(s) => s.clone(),
                        Value::Null => arg["description"].as_str().unwrap_or("").to_string(),
                        value => value.to_string(),
                    })
                    .collect();
                let kind = params["type"].as_str().unwrap_or("log");
                self.add(&format!("console {kind}"), &words.join(" "));
            }
            Some("Runtime.exceptionThrown") => {
                let details = &params["exceptionDetails"];
                let text = (details["exception"]["description"].as_str())
                    .or(details["text"].as_str())
                    .unwrap_or("unknown");
                self.add("crash", text);
                self.crashed = true;
            }
            Some("Inspector.targetCrashed") => {
                self.add("crash", "the page's process ended");
                self.crashed = true;
            }
            Some("Log.entryAdded") => {
                let entry = &params["entry"];
                let text = entry["text"].as_str().unwrap_or("");
                let url = entry["url"].as_str().unwrap_or("");
                let level = entry["level"].as_str().unwrap_or("log");
                // Chromium asks for an icon by itself, and the game has none.
                if !url.ends_with("/favicon.ico") {
                    self.add(&format!("browser {level}"), &format!("{text} {url}"));
                }
            }
            _ => {}
        }
    }
}

/// Chromium and its profile folder, both gone when this is dropped.
struct Browser {
    process: Child,
    profile: PathBuf,
}

impl Drop for Browser {
    fn drop(&mut self) {
        // The minus sign stops the whole group: Chromium's helper processes outlive it otherwise,
        // and keep writing to the profile.
        let group = format!("-{}", self.process.id());
        let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
        let _ = self.process.wait();
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.profile).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("could not remove {}", self.profile.display());
    }
}

impl Browser {
    /// Starts Chromium and returns it with its DevTools address.
    fn start() -> Result<(Self, String)> {
        let profile = std::env::temp_dir().join(format!("web-play-{}", std::process::id()));
        std::fs::create_dir_all(&profile).map_err(|e| format!("no profile folder: {e}"))?;
        let process = BROWSERS.iter().find_map(|name| {
            Command::new(name)
                .args([
                    "--headless=new",
                    "--remote-debugging-port=0",
                    "--no-first-run",
                    "--hide-scrollbars",
                    // Draws WebGL on the CPU, so it works with no graphics card.
                    "--use-angle=swiftshader",
                    "--enable-unsafe-swiftshader",
                ])
                .arg(format!("--user-data-dir={}", profile.display()))
                .arg("about:blank")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .process_group(0)
                .spawn()
                .ok()
        });
        let Some(process) = process else {
            let _ = std::fs::remove_dir_all(&profile);
            return Err(format!("needs one of {}", BROWSERS.join(", ")));
        };
        let mut browser = Self { process, profile };
        let output = browser.process.stderr.take().expect("stderr is piped");
        let mut lines = BufReader::new(output).lines().map_while(|l| l.ok());
        let address = lines
            .find_map(|l| Some(l.split_once("DevTools listening on ")?.1.to_string()))
            .ok_or("Chromium ended before it opened")?;
        // Chromium stops if nobody reads what it prints.
        std::thread::spawn(move || lines.for_each(drop));
        Ok((browser, address))
    }
}

pub struct Page {
    socket: WebSocket<TcpStream>,
    session: Option<String>,
    last_id: u64,
    touch: bool,
    pub log: Log,
    _browser: Browser,
}

impl Page {
    /// Opens `url` and waits until the game is drawing.
    pub fn open(url: &str, size: &Size, touch: bool) -> Result<Self> {
        let (browser, address) = Browser::start()?;
        let host = (address.strip_prefix("ws://"))
            .and_then(|a| a.split('/').next())
            .ok_or("Chromium gave no address")?;
        let stream = TcpStream::connect(host).map_err(|e| e.to_string())?;
        let (socket, _) =
            tungstenite::client(address.as_str(), stream).map_err(|e| e.to_string())?;
        (socket.get_ref())
            .set_read_timeout(Some(Duration::from_millis(20)))
            .map_err(|e| e.to_string())?;
        let mut page = Self {
            socket,
            session: None,
            last_id: 0,
            touch,
            log: Log::default(),
            _browser: browser,
        };
        let target = page.send("Target.createTarget", json!({ "url": "about:blank" }))?;
        let attach = json!({ "targetId": target["targetId"], "flatten": true });
        let session = page.send("Target.attachToTarget", attach)?;
        page.session = session["sessionId"].as_str().map(str::to_string);
        for domain in ["Page", "Runtime", "Log", "Inspector"] {
            page.send(&format!("{domain}.enable"), json!({}))?;
        }
        page.send(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": size.width,
                "height": size.height,
                "deviceScaleFactor": size.scale,
                "mobile": touch,
            }),
        )?;
        if touch {
            let fingers = json!({ "enabled": true, "maxTouchPoints": 5 });
            page.send("Emulation.setTouchEmulationEnabled", fingers)?;
        }
        let count = json!({ "source": COUNT_FRAMES });
        page.send("Page.addScriptToEvaluateOnNewDocument", count)?;
        let opened = page.send("Page.navigate", json!({ "url": url }))?;
        if let Some(why) = opened["errorText"].as_str() {
            return Err(format!("could not open {url}: {why}"));
        }
        page.wait_for_the_game()?;
        Ok(page)
    }

    fn wait_for_the_game(&mut self) -> Result<()> {
        let deadline = Instant::now() + START_TIMEOUT;
        while Instant::now() < deadline && !self.log.crashed {
            if self.frames()? >= 10 {
                return Ok(());
            }
            self.wait(Duration::from_millis(200))?;
        }
        self.print_log();
        Err("the game did not start drawing".into())
    }

    fn frames(&mut self) -> Result<u64> {
        let ask = json!({ "expression": "window.gameFrames" });
        let answer = self.send("Runtime.evaluate", ask)?;
        Ok(answer["result"]["value"].as_u64().unwrap_or(0))
    }

    /// Whether the game still draws: a crash or an endless loop stops it.
    pub fn still_drawing(&mut self) -> bool {
        let Ok(before) = self.frames() else {
            return false;
        };
        self.wait(Duration::from_secs(1)).is_ok() && self.frames().is_ok_and(|now| now > before)
    }

    pub fn print_log(&self) {
        for Repeated { first, count } in self.log.messages.values() {
            println!("{count}x {first}");
        }
    }

    /// The next message from Chromium, or `None` when there is none yet.
    fn receive(&mut self) -> Result<Option<Value>> {
        match self.socket.read() {
            Ok(Message::Text(text)) => {
                let message: Value =
                    serde_json::from_str(text.as_str()).map_err(|e| e.to_string())?;
                self.log.read_event(&message);
                Ok(Some(message))
            }
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(e) => Err(format!("lost Chromium: {e}")),
        }
    }

    fn send(&mut self, method: &str, params: Value) -> Result<Value> {
        self.last_id += 1;
        let id = self.last_id;
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = &self.session {
            message["sessionId"] = json!(session);
        }
        (self.socket.send(Message::text(message.to_string()))).map_err(|e| e.to_string())?;
        let deadline = Instant::now() + REPLY_TIMEOUT;
        while Instant::now() < deadline {
            let Some(mut reply) = self.receive()? else {
                continue;
            };
            if reply["id"] == id {
                return match reply["error"]["message"].as_str() {
                    Some(why) => Err(format!("{method}: {why}")),
                    None => Ok(reply["result"].take()),
                };
            }
        }
        Err(format!("the page did not answer {method}; it may be stuck"))
    }

    fn wait(&mut self, time: Duration) -> Result<()> {
        let deadline = Instant::now() + time;
        while Instant::now() < deadline {
            self.receive()?;
        }
        Ok(())
    }

    fn wait_ms(&mut self, ms: u64) -> Result<()> {
        self.wait(Duration::from_millis(ms))
    }

    pub fn take(&mut self, step: &Step, out: &Path) -> Result<()> {
        match step {
            Step::Click(at) => {
                self.press(&[*at], "left")?;
                self.wait_ms(120)?;
                self.release(*at, "left")?;
                self.wait_ms(500)
            }
            Step::Drag { from, to } => self.drag("left", |t| vec![between(*from, *to, t)]),
            Step::RightDrag { from, to } => self.drag("right", |t| vec![between(*from, *to, t)]),
            Step::Pinch {
                center: (x, y),
                from,
                to,
            } => self.drag("left", |t| {
                let half = (from + (to - from) * t) / 2.0;
                vec![(x - half, *y), (x + half, *y)]
            }),
            Step::Move(at) => {
                self.mouse("mouseMoved", *at, "none")?;
                self.wait_ms(400)
            }
            Step::Type(text) => {
                for c in text.chars() {
                    self.key(
                        &c.to_string(),
                        &letter_code(c),
                        c.to_ascii_uppercase() as u32,
                        c,
                    )?;
                }
                self.wait_ms(200)
            }
            Step::Key(name) => {
                let (key, code, number) = key_code(name).ok_or("no such key")?;
                let text = match name.as_str() {
                    "Enter" => '\r',
                    "Space" => ' ',
                    _ => '\0',
                };
                self.key(key, code, number, text)?;
                self.wait_ms(400)
            }
            Step::Wait(ms) => self.wait_ms(*ms),
            Step::Shot(name) => {
                let shot = self.send("Page.captureScreenshot", json!({ "format": "png" }))?;
                let data = shot["data"].as_str().ok_or("Chromium sent no picture")?;
                let png = base64::decode(data).map_err(|e| e.to_string())?;
                let path = out.join(format!("{name}.png"));
                std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
                println!("{}", path.display());
                Ok(())
            }
        }
    }

    /// Presses at the start, moves in ten small steps and lets go. `at` gives where each finger
    /// is, from 0 at the start to 1 at the end.
    fn drag(&mut self, button: &str, at: impl Fn(f64) -> Vec<Point>) -> Result<()> {
        self.press(&at(0.0), button)?;
        for i in 1..=10 {
            self.wait_ms(40)?;
            let points = at(f64::from(i) / 10.0);
            match self.touch {
                true => self.fingers("touchMove", &points)?,
                false => self.mouse("mouseMoved", points[0], button)?,
            }
        }
        self.wait_ms(60)?;
        self.release(at(1.0)[0], button)?;
        self.wait_ms(300)
    }

    fn press(&mut self, points: &[Point], button: &str) -> Result<()> {
        if self.touch {
            return self.fingers("touchStart", points);
        }
        self.mouse("mouseMoved", points[0], "none")?;
        self.wait_ms(50)?;
        self.mouse("mousePressed", points[0], button)
    }

    fn release(&mut self, at: Point, button: &str) -> Result<()> {
        match self.touch {
            true => self.fingers("touchEnd", &[]),
            false => self.mouse("mouseReleased", at, button),
        }
    }

    fn mouse(&mut self, kind: &str, (x, y): Point, button: &str) -> Result<()> {
        let event = json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": 1 });
        self.send("Input.dispatchMouseEvent", event).map(drop)
    }

    fn fingers(&mut self, kind: &str, points: &[Point]) -> Result<()> {
        let points: Vec<Value> = (points.iter().enumerate())
            .map(|(id, (x, y))| json!({ "x": x, "y": y, "id": id }))
            .collect();
        let event = json!({ "type": kind, "touchPoints": points });
        self.send("Input.dispatchTouchEvent", event).map(drop)
    }

    /// `text` is the character the key types, or `'\0'` for none.
    fn key(&mut self, key: &str, code: &str, number: u32, text: char) -> Result<()> {
        let mut event = json!({
            "type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": number,
        });
        if text != '\0' {
            event["text"] = json!(text.to_string());
        }
        self.send("Input.dispatchKeyEvent", event)?;
        self.wait_ms(60)?;
        let up = json!({
            "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": number,
        });
        self.send("Input.dispatchKeyEvent", up)?;
        self.wait_ms(60)
    }
}

fn between(from: Point, to: Point, t: f64) -> Point {
    (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t)
}

fn letter_code(c: char) -> String {
    match c.is_ascii_digit() {
        true => format!("Digit{c}"),
        false => format!("Key{}", c.to_ascii_uppercase()),
    }
}

/// The browser's name, code and number for a key.
pub fn key_code(name: &str) -> Option<(&'static str, &'static str, u32)> {
    Some(match name {
        "Enter" => ("Enter", "Enter", 13),
        "Escape" => ("Escape", "Escape", 27),
        "Backspace" => ("Backspace", "Backspace", 8),
        "Tab" => ("Tab", "Tab", 9),
        "Space" => (" ", "Space", 32),
        "Home" => ("Home", "Home", 36),
        "Left" => ("ArrowLeft", "ArrowLeft", 37),
        "Up" => ("ArrowUp", "ArrowUp", 38),
        "Right" => ("ArrowRight", "ArrowRight", 39),
        "Down" => ("ArrowDown", "ArrowDown", 40),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_that_differ_only_in_numbers_are_counted_together() {
        let mut log = Log::default();
        log.add("console error", "deleted texture ID 611!");
        log.add("console error", "deleted texture ID 7!");
        log.add("console error", "out of memory");
        let counts: Vec<u32> = log.messages.values().map(|m| m.count).collect();
        assert_eq!(counts, [2, 1]);
        assert!(!log.crashed);
    }

    #[test]
    fn an_uncaught_exception_counts_as_a_crash() {
        let mut log = Log::default();
        log.read_event(&json!({
            "method": "Runtime.exceptionThrown",
            "params": { "exceptionDetails": { "exception": { "description": "RuntimeError: unreachable" } } },
        }));
        assert!(log.crashed);
    }
}
