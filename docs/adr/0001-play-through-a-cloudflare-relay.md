# Play through a Cloudflare relay, in the browser and on desktop

Status: accepted, December 2026.

## Context

Friends had to download a release, match versions and set up Tailscale before they could join
a table, because the host's game listened on a TCP port. We want them to open a link instead.
Macroquad already builds for the browser over WebGL, so the renderer stays. A browser cannot
open or accept TCP connections, so the network layer has to change.

## Decision

One Cloudflare Worker serves the browser build and relays every table. Each table is one
Durable Object, found by its four-letter room code. The relay only passes text lines between the
host and friends. The host's game still runs the rules, rolls the dice and sends the whole
table, as it did over TCP. `relay/PROTOCOL.md` is the contract between the Worker and
`src/net.rs`.

The desktop build joins through the same relay. There is one way to connect, and a desktop
player and a browser player can share a table.

## Consequences

- Multiplayer needs the Worker deployed and, for desktop builds, `HEX_CRAWLER_RELAY` set when
  they are built. Solo play needs neither.
- Direct TCP play, LAN play without internet and the Tailscale guide are gone.
- If Cloudflare is down, multiplayer is down.
- The free plan covers this: incoming socket messages bill at 20 to 1 against 100,000 requests a
  day, and the relay answers heartbeats without waking the table.

## Rejected

- **WebGPU.** Macroquad has no WebGPU backend, and WebGL already runs everywhere WebGPU does.
- **WebRTC between browsers.** It still needs a server to introduce the players, and some home
  networks block the direct connection, which then needs a relay anyway.
- **Keeping TCP for desktop.** Two transports to maintain, and desktop and browser players
  could not meet.
