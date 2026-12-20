// The relay between the players at a table. See PROTOCOL.md.

import { DurableObject } from "cloudflare:workers";

interface Env {
  TABLES: DurableObjectNamespace<Table>;
}

const CODE_LETTERS = "ABCDEFGHJKLMNPQRSTUVWXYZ";
const CODE_LENGTH = 4;
const MAX_FRIEND_MESSAGE_BYTES = 256 * 1024;
const MAX_HOST_MESSAGE_BYTES = 1024 * 1024;
const TIMEOUT_MS = 10_000;

/// Who a socket belongs to. Kept on the socket itself, so it survives hibernation.
interface Seat {
  /// 0 for the host, then 1, 2, 3 for friends in join order.
  id: number;
  opened: number;
  /// Set when the relay closed this socket, so its close event is not handled twice.
  closed?: true;
}

type FromHost = { to: number; line: string } | { close: number };

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const path = new URL(request.url).pathname;
    if (request.headers.get("Upgrade") !== "websocket") {
      return new Response("Not found", { status: 404 });
    }
    if (path === "/host") {
      for (let attempt = 0; attempt < 8; attempt++) {
        const code = newCode();
        const response = await table(env, code).fetch(forward(request, "host", code));
        if (response.status !== 409) return response;
      }
      return new Response("No free room code", { status: 503 });
    }
    const join = path.match(/^\/join\/([A-Za-z]{1,8})$/);
    if (join) {
      const code = join[1].toUpperCase();
      return table(env, code).fetch(forward(request, "join", code));
    }
    return new Response("Not found", { status: 404 });
  },
};

function newCode(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(CODE_LENGTH));
  return Array.from(bytes, (b) => CODE_LETTERS[b % CODE_LETTERS.length]).join("");
}

function table(env: Env, code: string): DurableObjectStub<Table> {
  return env.TABLES.get(env.TABLES.idFromName(code));
}

function forward(request: Request, role: string, code: string): Request {
  const url = new URL(request.url);
  url.searchParams.set("role", role);
  url.searchParams.set("code", code);
  return new Request(url, request);
}

/// One table: the host's socket and every friend's.
export class Table extends DurableObject<Env> {
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  async fetch(request: Request): Promise<Response> {
    const params = new URL(request.url).searchParams;
    const code = params.get("code") ?? "";
    const [client, server] = Object.values(new WebSocketPair());

    if (params.get("role") === "host") {
      if (this.host()) return new Response("Room taken", { status: 409 });
      this.ctx.storage.kv.put("next", 1);
      this.open(server, 0, ["host"]);
      server.send(JSON.stringify({ room: code }));
    } else if (!this.host()) {
      // Accepted only to deliver the reason; a refused upgrade reaches a browser as no reason at all.
      server.accept();
      server.close(4004, `No table has the code ${code}.`);
    } else {
      const id = this.ctx.storage.kv.get<number>("next") ?? 1;
      this.ctx.storage.kv.put("next", id + 1);
      this.open(server, id, ["guest", `g${id}`]);
      this.toHost({ joined: id });
    }
    return new Response(null, { status: 101, webSocket: client });
  }

  webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): void {
    const seat = seatOf(ws);
    if (typeof message !== "string") return this.drop(ws, 1003, "Text messages only.");
    const limit = seat.id === 0 ? MAX_HOST_MESSAGE_BYTES : MAX_FRIEND_MESSAGE_BYTES;
    if (message.length > limit / 4 && new TextEncoder().encode(message).length > limit) {
      return this.drop(ws, 1009, "Message too big.");
    }
    if (seat.id !== 0) return this.toHost({ from: seat.id, line: message });

    let command: FromHost;
    try {
      command = JSON.parse(message);
    } catch {
      return;
    }
    if (typeof command !== "object" || command === null) return;
    if ("close" in command) {
      const guest = this.guest(command.close);
      if (guest) this.drop(guest, 4001, "The host closed the connection.", false);
    } else if (typeof command.to === "number" && typeof command.line === "string") {
      this.guest(command.to)?.send(command.line);
    }
  }

  webSocketClose(ws: WebSocket, code: number, reason: string): void {
    this.left(ws);
    try {
      ws.close(code, reason);
    } catch {}
  }

  webSocketError(ws: WebSocket): void {
    this.left(ws);
  }

  async alarm(): Promise<void> {
    const now = Date.now();
    for (const ws of this.ctx.getWebSockets()) {
      const pinged = this.ctx.getWebSocketAutoResponseTimestamp(ws)?.getTime() ?? seatOf(ws).opened;
      if (now - pinged > TIMEOUT_MS) this.drop(ws, 4008, "Timed out.");
    }
    if (this.ctx.getWebSockets().length > 0) await this.ctx.storage.setAlarm(Date.now() + TIMEOUT_MS);
  }

  private open(ws: WebSocket, id: number, tags: string[]): void {
    this.ctx.acceptWebSocket(ws, tags);
    ws.serializeAttachment({ id, opened: Date.now() } satisfies Seat);
    void this.ctx.storage.setAlarm(Date.now() + TIMEOUT_MS);
  }

  /// Closes `ws` from the relay's side and tells the others, unless `tell` is false.
  private drop(ws: WebSocket, code: number, reason: string, tell = true): void {
    if (tell) this.left(ws);
    else ws.serializeAttachment({ ...seatOf(ws), closed: true } satisfies Seat);
    try {
      ws.close(code, reason);
    } catch {}
  }

  /// What a socket closing means for the others: the table ends with its host, and the host
  /// hears when a friend goes.
  private left(ws: WebSocket): void {
    const seat = seatOf(ws);
    if (seat.closed) return;
    ws.serializeAttachment({ ...seat, closed: true } satisfies Seat);
    if (seat.id === 0) {
      for (const guest of this.ctx.getWebSockets("guest")) this.drop(guest, 4000, "The host left the table.", false);
    } else {
      this.toHost({ left: seat.id });
    }
  }

  private host(): WebSocket | undefined {
    return this.ctx.getWebSockets("host").find((ws) => !seatOf(ws).closed);
  }

  private guest(id: number): WebSocket | undefined {
    return this.ctx.getWebSockets(`g${id}`).find((ws) => !seatOf(ws).closed);
  }

  private toHost(message: object): void {
    this.host()?.send(JSON.stringify(message));
  }
}

function seatOf(ws: WebSocket): Seat {
  return ws.deserializeAttachment() as Seat;
}
