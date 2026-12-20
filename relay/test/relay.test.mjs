// Runs the Worker under `wrangler dev` and checks it against PROTOCOL.md over real WebSockets.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { open } from "./socket.mjs";

const port = 18787 + Math.floor(Math.random() * 1000);
const base = `ws://127.0.0.1:${port}`;
let wrangler;

before(async () => {
  const assets = mkdtempSync(join(tmpdir(), "relay-assets-"));
  writeFileSync(join(assets, "index.html"), "<!DOCTYPE html><title>test</title>");
  wrangler = spawn("npx", ["wrangler", "dev", "--port", String(port), "--ip", "127.0.0.1", "--assets", assets], {
    cwd: new URL("..", import.meta.url).pathname,
    stdio: ["ignore", "pipe", "pipe"],
    detached: true,
  });
  let log = "";
  wrangler.stdout.on("data", (d) => (log += d));
  wrangler.stderr.on("data", (d) => (log += d));
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/`);
      if (response.ok) return;
    } catch {}
    await sleep(250);
  }
  throw new Error(`wrangler dev did not start:\n${log}`);
});

after(() => {
  if (wrangler) process.kill(-wrangler.pid, "SIGTERM");
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/// A socket that records what it receives, so a test can wait for the next message or the close.
function connect(path) {
  const peer = { inbox: [], closed: null, waiters: [], opened: false };
  const wake = () => peer.waiters.splice(0).forEach((w) => w());
  const wait = () => new Promise((r) => (peer.waiters.push(r), setTimeout(r, 100)));
  const socket = open(base + path, {
    open: () => ((peer.opened = true), wake()),
    message: (text) => (peer.inbox.push(text), wake()),
    close: (closed) => ((peer.closed = closed), wake()),
  });
  peer.send = socket.sendText;
  peer.sendBinary = socket.sendBinary;
  peer.hangUp = socket.close;
  peer.next = async (what = "a message") => {
    const deadline = Date.now() + 5_000;
    while (peer.inbox.length === 0) {
      if (peer.closed) throw new Error(`closed ${peer.closed.code} before ${what}`);
      if (Date.now() > deadline) throw new Error(`no ${what} within 5 s`);
      await wait();
    }
    return peer.inbox.shift();
  };
  peer.json = async (what) => JSON.parse(await peer.next(what));
  peer.close = async (ms = 5_000) => {
    const deadline = Date.now() + ms;
    while (!peer.closed) {
      if (Date.now() > deadline) throw new Error("socket stayed open");
      await wait();
    }
    return peer.closed;
  };
  peer.open = async () => {
    while (!peer.opened) {
      if (peer.closed) throw new Error("socket closed before opening");
      await wait();
    }
  };
  return peer;
}

async function hostRoom() {
  const host = connect("/host");
  const { room } = await host.json("the room code");
  return { host, room };
}

test("the host gets a four-letter room code without I or O", async () => {
  const { host, room } = await hostRoom();
  assert.match(room, /^[A-HJ-NP-Z]{4}$/);
  host.hangUp();
});

test("lines pass between a friend and the host, wrapped only on the host's side", async () => {
  const { host, room } = await hostRoom();
  const friend = connect(`/join/${room.toLowerCase()}`);
  assert.deepEqual(await host.json("joined"), { joined: 1 });
  await friend.open();

  friend.send('{"Hello":{"version":"0.1.0","name":"Sam"}}');
  assert.deepEqual(await host.json("from"), { from: 1, line: '{"Hello":{"version":"0.1.0","name":"Sam"}}' });

  host.send(JSON.stringify({ to: 1, line: '{"Table":{}}' }));
  assert.equal(await friend.next("the table line"), '{"Table":{}}');

  host.send(JSON.stringify({ to: 99, line: "nobody" }));
  for (const junk of ["null", "7", '"text"', "{not json"]) host.send(junk);
  friend.send("ping");
  assert.equal(await friend.next("pong"), "pong");
  host.send("ping");
  assert.equal(await host.next("pong"), "pong");
  host.hangUp();
});

test("joining a code with no table closes with 4004 and says so", async () => {
  const friend = connect("/join/ZZZZ");
  assert.deepEqual(await friend.close(), { code: 4004, reason: "No table has the code ZZZZ." });
});

test("the host hears when a friend leaves, and numbers never repeat", async () => {
  const { host, room } = await hostRoom();
  const first = connect(`/join/${room}`);
  assert.deepEqual(await host.json(), { joined: 1 });
  await first.open();
  first.hangUp(1000, "bye");
  assert.deepEqual(await host.json("left"), { left: 1 });
  const second = connect(`/join/${room}`);
  assert.deepEqual(await host.json(), { joined: 2 });
  host.hangUp();
  await second.close();
});

test("a host close hangs up on that friend with 4001 and sends no left", async () => {
  const { host, room } = await hostRoom();
  const friend = connect(`/join/${room}`);
  assert.deepEqual(await host.json(), { joined: 1 });
  host.send(JSON.stringify({ close: 1 }));
  assert.deepEqual(await friend.close(), { code: 4001, reason: "The host closed the connection." });
  host.send("ping");
  assert.equal(await host.next("pong, not left"), "pong");
  host.hangUp();
});

test("every friend is closed with 4000 when the host leaves", async () => {
  const { host, room } = await hostRoom();
  const a = connect(`/join/${room}`);
  const b = connect(`/join/${room}`);
  await host.json();
  await host.json();
  host.hangUp(1000, "done");
  assert.deepEqual(await a.close(), { code: 4000, reason: "The host left the table." });
  assert.deepEqual(await b.close(), { code: 4000, reason: "The host left the table." });
  const late = connect(`/join/${room}`);
  assert.equal((await late.close()).code, 4004);
});

test("a message over 256 KiB closes the sender with 1009", async () => {
  const { host, room } = await hostRoom();
  const friend = connect(`/join/${room}`);
  await host.json();
  await friend.open();
  friend.send("x".repeat(256 * 1024 + 1));
  assert.equal((await friend.close()).code, 1009);
  assert.deepEqual(await host.json("left"), { left: 1 });
  host.hangUp();
});

test("the host may send wrapped lines up to 1 MiB", async () => {
  const { host, room } = await hostRoom();
  const friend = connect(`/join/${room}`);
  await host.json();
  await friend.open();
  const line = '"'.repeat(200 * 1024);
  host.send(JSON.stringify({ to: 1, line }));
  assert.equal(await friend.next("the escaped line"), line);
  host.send("x".repeat(1024 * 1024 + 1));
  assert.equal((await host.close()).code, 1009);
  assert.equal((await friend.close()).code, 4000);
});

test("a binary message closes the sender with 1003", async () => {
  const { host, room } = await hostRoom();
  const friend = connect(`/join/${room}`);
  await host.json();
  await friend.open();
  friend.sendBinary([1, 2, 3]);
  assert.equal((await friend.close()).code, 1003);
  host.hangUp();
});

test("a friend who stops pinging is closed with 4008 and the host hears it", { timeout: 40_000 }, async () => {
  const { host, room } = await hostRoom();
  const ticker = setInterval(() => host.send("ping"), 2_000);
  const friend = connect(`/join/${room}`);
  assert.deepEqual(await host.json(), { joined: 1 });
  assert.deepEqual(await friend.close(30_000), { code: 4008, reason: "Timed out." });
  let message;
  do message = await host.next("left"); while (message === "pong");
  assert.deepEqual(JSON.parse(message), { left: 1 });
  clearInterval(ticker);
  host.hangUp();
});
