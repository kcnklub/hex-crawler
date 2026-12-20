// A small WebSocket client for the tests. Node's built-in one reports a close only once the
// connection ends, which `wrangler dev` delays. Browsers give up waiting after 2 s, and the
// game's native client reports the close frame at once. This one does the same as the game.

import { connect as tcp } from "node:net";
import { randomBytes } from "node:crypto";

export function open(url, events) {
  const { hostname, port, pathname } = new URL(url);
  const socket = tcp(Number(port), hostname);
  let buffer = Buffer.alloc(0);
  let upgraded = false;
  let fragments = [];
  const state = { open: false, closed: false };

  socket.on("connect", () => {
    socket.write(
      `GET ${pathname} HTTP/1.1\r\nHost: ${hostname}:${port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n` +
        `Sec-WebSocket-Key: ${randomBytes(16).toString("base64")}\r\nSec-WebSocket-Version: 13\r\n\r\n`,
    );
  });
  socket.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    if (!upgraded) {
      const end = buffer.indexOf("\r\n\r\n");
      if (end < 0) return;
      const status = buffer.subarray(0, end).toString().split(" ")[1];
      buffer = buffer.subarray(end + 4);
      if (status !== "101") return finish(1006, `HTTP ${status}`);
      upgraded = true;
      state.open = true;
      events.open();
    }
    for (let frame; (frame = take()); ) handle(frame);
  });
  socket.on("close", () => finish(1006, ""));
  socket.on("error", () => finish(1006, ""));

  function take() {
    if (buffer.length < 2) return null;
    const opcode = buffer[0] & 0x0f;
    const fin = (buffer[0] & 0x80) !== 0;
    let length = buffer[1] & 0x7f;
    let at = 2;
    if (length === 126) {
      if (buffer.length < 4) return null;
      length = buffer.readUInt16BE(2);
      at = 4;
    } else if (length === 127) {
      if (buffer.length < 10) return null;
      length = Number(buffer.readBigUInt64BE(2));
      at = 10;
    }
    if (buffer.length < at + length) return null;
    const payload = buffer.subarray(at, at + length);
    buffer = buffer.subarray(at + length);
    return { opcode, fin, payload };
  }

  function handle({ opcode, fin, payload }) {
    if (opcode === 8) {
      const code = payload.length >= 2 ? payload.readUInt16BE(0) : 1005;
      write(8, payload);
      finish(code, payload.subarray(2).toString());
      socket.end();
    } else if (opcode === 9) {
      write(10, payload);
    } else if (opcode === 1 || opcode === 0) {
      fragments.push(payload);
      if (fin) {
        events.message(Buffer.concat(fragments).toString());
        fragments = [];
      }
    }
  }

  function finish(code, reason) {
    if (state.closed) return;
    state.closed = true;
    state.open = false;
    events.close({ code, reason });
  }

  function write(opcode, payload) {
    if (socket.destroyed) return;
    const mask = randomBytes(4);
    const n = payload.length;
    const head = n < 126 ? Buffer.from([0x80 | opcode, 0x80 | n]) : n < 65536 ? Buffer.alloc(4) : Buffer.alloc(10);
    if (n >= 126 && n < 65536) {
      head[0] = 0x80 | opcode;
      head[1] = 0x80 | 126;
      head.writeUInt16BE(n, 2);
    } else if (n >= 65536) {
      head[0] = 0x80 | opcode;
      head[1] = 0x80 | 127;
      head.writeBigUInt64BE(BigInt(n), 2);
    }
    const body = Buffer.from(payload);
    for (let i = 0; i < n; i++) body[i] ^= mask[i % 4];
    socket.write(Buffer.concat([head, mask, body]));
  }

  return {
    state,
    sendText: (text) => write(1, Buffer.from(text)),
    sendBinary: (bytes) => write(2, Buffer.from(bytes)),
    close: (code = 1000, reason = "") => {
      const payload = Buffer.alloc(2 + Buffer.byteLength(reason));
      payload.writeUInt16BE(code, 0);
      payload.write(reason, 2);
      write(8, payload);
    },
  };
}
