#!/usr/bin/env node
// Plays the browser build in headless Chromium: takes the steps given, saves screenshots, then
// prints what the page logged. Exits 1 if the game crashes or stops drawing. Needs only Node 22.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";

const USAGE = `usage: play-test.mjs [--size WxH[@SCALE]] [--touch] [--url URL] [--out DIR] step ...
  --size   page size, 1280x800 unless given; @SCALE is screen pixels per page pixel
  --touch  a phone or tablet: the steps use fingers instead of the mouse
  --url    play this address instead of building this checkout
  --out    where screenshots go, target/play-test unless given
steps, in page pixels from the top left:
  click:X,Y           click or tap
  click:#ID           click or tap the middle of a page element, such as #name-box
  pan:X1,Y1,X2,Y2     slide the board: middle-drag, or drag one finger
  turn:X1,Y1,X2,Y2    turn the camera: right-drag, or drag two fingers
  pinch:X,Y,FROM,TO   two fingers around X,Y, from FROM to TO pixels apart (--touch only)
  type:TEXT           press letter and digit keys, in a text box or as shortcuts
  wait:MS             let the game run
  expect:JS           fail unless this is true in the page within 30 seconds
  shot:NAME           save NAME.png`;
const NUMBERS = { click: 2, pan: 4, turn: 4, pinch: 4, wait: 1 };

function fail(why, code = 1) {
  console.error(why);
  process.exit(code);
}

function readArgs() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      size: { type: "string", default: "1280x800" },
      touch: { type: "boolean", default: false },
      url: { type: "string" },
      out: { type: "string", default: "target/play-test" },
    },
  });
  const size = values.size.match(/^(\d+)x(\d+)(?:@([\d.]+))?$/);
  if (!size) throw new Error("--size takes WxH or WxH@SCALE");
  if (!positionals.length) throw new Error("give at least one step");
  const steps = positionals.map((step) => {
    const [, name, value] = step.match(/^(\w+):(.+)$/) ?? [];
    const numbers = value?.split(",").map(Number);
    const ok = name === "expect" || (name === "click" && /^#[\w-]+$/.test(value))
      ? true
      : name in NUMBERS
      ? numbers.length === NUMBERS[name] && numbers.every(Number.isFinite)
      : (name === "type" && /^[a-z\d]+$/i.test(value)) || (name === "shot" && /^[\w-]+$/.test(value));
    if (!ok || (name === "pinch" && !values.touch)) throw new Error(`cannot take the step "${step}"`);
    return { step, name, value, numbers };
  });
  const [width, height, scale] = [size[1], size[2], size[3] ?? 1].map(Number);
  return { ...values, width, height, scale, steps };
}

let args;
try {
  args = readArgs();
} catch (error) {
  fail(`${error.message}\n\n${USAGE}`, 2);
}

/** Builds this checkout and serves it, because a page opened from a file cannot load wasm. */
async function serveCheckout() {
  execFileSync("scripts/web.sh", { stdio: ["ignore", "ignore", "inherit"] });
  const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
  const server = createServer(async (request, response) => {
    const path = request.url === "/" ? "/index.html" : request.url;
    const body = await readFile(join("target/web", path)).catch(() => null);
    response.writeHead(body ? 200 : 404, { "content-type": types[extname(path)] ?? "text/plain" });
    response.end(body);
  });
  await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
  return `http://127.0.0.1:${server.address().port}/`;
}

/** Starts Chromium, stopped again when this script ends, and returns its DevTools address. */
function startChromium() {
  const profile = mkdtempSync(join(tmpdir(), "play-test-"));
  const chromium = spawn(process.env.CHROMIUM ?? "chromium", [
    "--headless=new", "--remote-debugging-port=0", "--no-first-run", `--user-data-dir=${profile}`,
    // Draws WebGL on the CPU, so it works with no graphics card.
    "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "about:blank",
  ], { detached: true, stdio: ["ignore", "ignore", "pipe"] });
  process.on("exit", () => {
    // The minus sign stops Chromium's helper processes too, which keep writing to the profile.
    try { process.kill(-chromium.pid, "SIGKILL"); } catch {}
    rmSync(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  });
  for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => process.exit(130));
  return new Promise((found) => {
    let printed = "";
    chromium.on("error", () => fail("could not start Chromium; set CHROMIUM to its path"));
    chromium.on("exit", () => fail("Chromium stopped"));
    chromium.stderr.on("data", (data) => {
      printed += data;
      const address = printed.match(/DevTools listening on (ws:\S+)/);
      if (address) found(address[1]);
    });
  });
}

const messages = new Map();
let crashed = false;

/** Messages that differ only in their numbers count as the same one. */
function log(text) {
  const key = text.replace(/\d+/g, "#");
  messages.set(key, { text, count: (messages.get(key)?.count ?? 0) + 1 });
}

function readEvent({ method, params }) {
  if (method === "Runtime.consoleAPICalled") {
    log(`console ${params.type}: ${params.args.map((a) => a.value ?? a.description).join(" ")}`);
  } else if (method === "Runtime.exceptionThrown") {
    crashed = true;
    log(`crash: ${params.exceptionDetails.exception?.description ?? params.exceptionDetails.text}`);
  } else if (method === "Log.entryAdded" && !params.entry.url?.endsWith("/favicon.ico")) {
    log(`browser ${params.entry.level}: ${params.entry.text} ${params.entry.url ?? ""}`);
  }
}

/** Connects to a new page and returns a function that sends it DevTools commands. */
async function connect(address) {
  const port = new URL(address).port;
  const page = await (await fetch(`http://127.0.0.1:${port}/json/new`, { method: "PUT" })).json();
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((open) => (socket.onopen = open));
  const waiting = new Map();
  let lastId = 0;
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (!message.id) return readEvent(message);
    waiting.get(message.id)(message);
    waiting.delete(message.id);
  };
  return async (method, params = {}) => {
    const id = ++lastId;
    const reply = new Promise((done) => waiting.set(id, done));
    socket.send(JSON.stringify({ id, method, params }));
    const stuck = sleep(30_000, { error: { message: "no answer, so the page is stuck" } }, { ref: false });
    const { result, error } = await Promise.race([reply, stuck]);
    if (error) throw new Error(`${method}: ${error.message}`);
    return result;
  };
}

process.chdir(join(import.meta.dirname, "../../.."));
const url = args.url ?? (await serveCheckout());
const send = await connect(await startChromium());

const mouse = (type, [x, y], button) =>
  send("Input.dispatchMouseEvent", { type, x, y, button, clickCount: 1 });
const fingers = (type, points) =>
  send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });

/** Waits `ms` and then for the game to draw, so a slow computer never misses a short press. */
async function drawn(ms) {
  const before = await frames();
  await sleep(ms);
  for (let tries = 0; (await frames()) < before + 2; tries++) {
    if (tries === 600) throw new Error("the game stopped drawing");
    await sleep(50);
  }
}

/** Presses, moves in small steps and lets go. `at` gives each finger's place, from t = 0 to 1. */
async function drag(at, button = "left") {
  if (args.touch) await fingers("touchStart", at(0));
  else {
    await mouse("mouseMoved", at(0)[0], "none");
    await drawn(50);
    await mouse("mousePressed", at(0)[0], button);
  }
  for (let t = 1; t <= 10; t++) {
    await drawn(40);
    if (args.touch) await fingers("touchMove", at(t / 10));
    else await mouse("mouseMoved", at(t / 10)[0], button);
  }
  await drawn(60);
  if (args.touch) await fingers("touchEnd", []);
  else await mouse("mouseReleased", at(1)[0], button);
  await drawn(400);
}

const line = ([x1, y1, x2, y2]) => (t) => [x1 + (x2 - x1) * t, y1 + (y2 - y1) * t];
const actions = {
  click: async ([x, y], target) => {
    if (target.startsWith("#")) {
      const middle = `(() => { const r = document.querySelector("${target}").getBoundingClientRect();
        return [r.x + r.width / 2, r.y + r.height / 2]; })()`;
      [x, y] = await evaluate(middle);
    }
    await drag(() => [[x, y]]);
  },
  expect: async (_, condition) => {
    for (let tries = 0; !(await evaluate(condition)); tries++) {
      if (tries === 300) throw new Error("it stayed false");
      await sleep(100);
    }
  },
  pan: (numbers) => drag((t) => [line(numbers)(t)], "middle"),
  turn: (numbers) => drag((t) => {
    const [x, y] = line(numbers)(t);
    return args.touch ? [[x - 40, y], [x + 40, y]] : [[x, y]];
  }, "right"),
  pinch: ([x, y, from, to]) => drag((t) => {
    const half = (from + (to - from) * t) / 2;
    return [[x - half, y], [x + half, y]];
  }),
  wait: ([ms]) => sleep(ms),
  type: async (_, text) => {
    for (const c of text) {
      const code = /\d/.test(c) ? `Digit${c}` : `Key${c.toUpperCase()}`;
      await send("Input.dispatchKeyEvent", { type: "keyDown", key: c, code, text: c });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key: c, code });
      await sleep(60);
    }
  },
  shot: async (_, name) => {
    const { data } = await send("Page.captureScreenshot", { format: "png" });
    const path = join(args.out, `${name}.png`);
    writeFileSync(path, data, "base64");
    console.log(path);
  },
};

async function evaluate(expression) {
  const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}

const frames = async () => (await evaluate("window.gameFrames")) ?? 0;

async function play() {
  mkdirSync(args.out, { recursive: true });
  for (const domain of ["Page", "Runtime", "Log"]) await send(`${domain}.enable`);
  const { width, height, scale, touch } = args;
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: touch });
  if (touch) await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  // Counts the frames the game asks for, so a stopped game can be told from a running one.
  await send("Page.addScriptToEvaluateOnNewDocument", {
    source: `window.gameFrames = 0;
      const request = window.requestAnimationFrame.bind(window);
      window.requestAnimationFrame = (draw) => request((now) => { window.gameFrames++; draw(now); });`,
  });
  const { errorText } = await send("Page.navigate", { url });
  if (errorText) throw new Error(`could not open ${url}: ${errorText}`);
  for (let tries = 0; (await frames()) < 10; tries++) {
    if (crashed || tries === 300) throw new Error("the game did not start drawing");
    await sleep(200);
  }
  for (const { step, name, value, numbers } of args.steps) {
    await actions[name](numbers, value).catch((error) => {
      throw new Error(`${step} failed: ${error.message}`);
    });
  }
  await drawn(1000);
}

let problem = null;
await play().catch((error) => (problem = error.message));
for (const { text, count } of messages.values()) console.log(`${count}x ${text}`);
if (problem) fail(problem);
process.exit(crashed ? 1 : 0);
