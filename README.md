# Hex Crawler

A hex dungeon crawler for up to a few friends, inspired by Warhammer Quest: Blackstone
Fortress. One player hosts the table and everyone else joins over the network.

For the basics of starting the game, see [PLAYING.md](PLAYING.md). It also ships inside every
download.

## Play with friends

The host's game connects to a relay, a small Cloudflare Worker in `relay/`, which passes
messages between the players at a table. Nobody opens a port or installs anything else.

1. The host clicks **Host**. The lobby shows a 4-letter room code.
2. Friends click **Join a Table**, type the code and click **Connect**.
3. When everyone is listed in the lobby, the host clicks **Start**.

Everyone needs the same version. The downloads connect to the relay they were built with (the
`HEX_CRAWLER_RELAY` address); set `HEX_CRAWLER_RELAY` when starting the game to use another.

To try hosting and joining on one computer without the Worker, run the stand-in relay and
point two windows at it:

```
cargo run --example local_relay 8790
HEX_CRAWLER_RELAY=ws://127.0.0.1:8790 cargo run
```

### The browser version

`scripts/web.sh` builds it into `target/web`; `scripts/web.sh --serve` also serves it at
http://127.0.0.1:8000 for solo play. Deployed, the Worker serves the page and the relay from
one address, so the page finds the relay on its own.

## Command-line start

```
hex-crawler [host | join <room code>] [--name <name>]
```

`hex-crawler host` opens a lobby straight away. `hex-crawler join KXPM --name Sam` joins one.
