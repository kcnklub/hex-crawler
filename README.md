# Hex Crawler

A hex dungeon crawler for up to a few friends, inspired by Warhammer Quest: Blackstone
Fortress. One player hosts the table and everyone else joins over the network.

For the basics of starting the game, see [PLAYING.md](PLAYING.md). It also ships inside every
download.

## Play with friends

The host's game connects to a relay, a small Cloudflare Worker written in Rust, which passes
messages between the players at a table. Its rules are in `relay/` and the Worker in
`relay-worker/`. Nobody opens a port or installs anything else.

1. The host clicks **Host**. The lobby shows a 4-letter room code.
2. Friends click **Join a Table**, type the code and click **Connect**.
3. When everyone is listed in the lobby, the host clicks **Start**.

Everyone needs the same version. The downloads connect to the relay they were built with (the
`HEX_CRAWLER_RELAY` address); set `HEX_CRAWLER_RELAY` when starting the game to use another.

To try hosting and joining on one computer without the Worker, run the stand-in relay and
point two windows at it:

```
cargo run -p hex-crawler-relay 8790
HEX_CRAWLER_RELAY=ws://127.0.0.1:8790 cargo run
```

### The browser version

`scripts/web.sh` builds it into `target/web`; `scripts/web.sh --serve` also serves it at
http://127.0.0.1:8000 for solo play. Deployed, the Worker serves the page and the relay from
one address, so the page finds the relay on its own.

## Set up the relay (once, for the maintainer)

The relay and the browser game run as one Cloudflare Worker on the free plan. The Worker is
Rust built to WebAssembly. Wrangler, Cloudflare's command-line tool, runs it locally and
deploys it; `npx` fetches Wrangler on first use, so it needs Node but nothing installed in
this repo.

1. Install the tools: `rustup target add wasm32-unknown-unknown` and
   `cargo install worker-build --version 0.9.0 --locked`.
2. Make a Cloudflare account, then sign in: `cd relay-worker && npx wrangler@4 login`.
3. Add `kylemiller.io` to the same Cloudflare account and point its nameservers at
   Cloudflare. The Worker answers at `hex.kylemiller.io`, set by `routes` in
   `relay-worker/wrangler.toml`, and Cloudflare makes that DNS record and its certificate on
   the first deploy. Add no record for `hex` by hand, because one already there blocks it.
4. Build the browser game and deploy it: `scripts/web.sh && cd relay-worker && npx wrangler@4 deploy`.
   Wrangler builds the Worker with worker-build. Friends open https://hex.kylemiller.io to
   play in the browser.
5. So that release tags deploy on their own, add these in the GitHub repository settings:
   - Secret `CLOUDFLARE_API_TOKEN`: an API token from the "Edit Cloudflare Workers" template,
     for the account and the `kylemiller.io` zone.
   - Secret `CLOUDFLARE_ACCOUNT_ID`: shown on the Workers overview page.
   - Variable `RELAY_URL`: `wss://hex.kylemiller.io`. The downloads are built to connect to it.

`relay/PROTOCOL.md` describes what the relay and the game send each other, and
`docs/adr/0001-play-through-a-cloudflare-relay.md` why it works this way. To run the Worker on
this computer, run `scripts/web.sh`, then `npx wrangler@4 dev` in `relay-worker/`. The game is
then at http://127.0.0.1:8787, and `HEX_CRAWLER_RELAY=ws://127.0.0.1:8787` points a desktop
build at it. `scripts/relay-test.sh` checks the Worker against the protocol the same way CI
does.

## Command-line start

```
hex-crawler [host | join <room code>] [--name <name>]
```

`hex-crawler host` opens a lobby straight away. `hex-crawler join KXPM --name Sam` joins one.

## Work on the code

Turn on the commit check once per clone. It stops a commit whose Rust code is not formatted, which
CI would fail:

```
git config core.hooksPath .githooks
```
