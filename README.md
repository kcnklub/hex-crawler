# Hex Crawler

A hex dungeon crawler for up to a few friends, inspired by Warhammer Quest: Blackstone
Fortress. One player hosts the table and everyone else joins over the network.

For the basics of starting the game, see [PLAYING.md](PLAYING.md). It also ships inside every
download.

## Host a game for friends on other networks

This guide uses [Tailscale](https://tailscale.com). It puts your computer and your friends'
computers on a small private network, so they can reach your game without you opening any
port on your router. It is free for personal use.

### 1. Everyone gets the game

1. Open the [Releases page](https://github.com/kcnklub/hex-crawler/releases) and download the
   newest `hex-crawler-windows-x86_64.zip` (Windows) or `hex-crawler-linux-x86_64.tar.gz`
   (Linux).
2. Unzip it anywhere.
3. Make sure everyone has the **same version**. A different version will not join.

### 2. The host sets up Tailscale

1. Install Tailscale from [tailscale.com/download](https://tailscale.com/download).
   - Linux: `curl -fsSL https://tailscale.com/install.sh | sh`, then `sudo tailscale up`.
   - Windows: run the installer and sign in from the Tailscale icon in the taskbar.
2. Sign in with any account (Google, GitHub, Microsoft, and so on).
3. Find your Tailscale address. It starts with `100.`:
   - Linux: `tailscale ip -4`
   - Windows: click the Tailscale icon; your address is shown at the top.

### 3. The host shares their computer with each friend

Share only the one computer, rather than inviting friends into your whole Tailscale network.
A shared computer is the only one of your devices they can see.

1. Open the [Tailscale machines page](https://login.tailscale.com/admin/machines).
2. Next to the computer you will host on, click **⋯** → **Share…**.
3. Copy the invite link and send it to your friend. Each link works for one person, so make
   one per friend.

### 4. Each friend joins the share

1. Install Tailscale and sign in with their own account (step 2 above, parts 1 and 2).
2. Open the invite link from the host and click **Accept**.
3. The host's computer now appears in their Tailscale app.

### 5. The host starts the table

1. Run the game and click **Host**.
2. The first time, Windows Firewall asks whether Hex Crawler may use the network. Click
   **Allow access**.
3. The lobby shows a "friends join at" address. **Ignore it for Tailscale friends** — that is
   your home network address. Give them your `100.x.y.z` Tailscale address from step 2
   instead.

### 6. Friends join

1. Run the game.
2. Type the host's Tailscale address in the Join box, for example `100.101.102.103`. The port
   (47474) is added for you.
3. Click **Join**.

When everyone is listed in the lobby, the host clicks **Start**.

### If a friend cannot connect

- **Tailscale is on for both of you.** In the friend's Tailscale app, the host's computer
  should show as connected. On Linux, `tailscale ping <host address>` checks the link.
- **The host is in the lobby.** The friend can only join while the host's game is on the
  lobby screen.
- **The firewall lets the game through.** On Windows, open *Allow an app through Windows
  Firewall* and tick both **Private** and **Public** for Hex Crawler. On Linux, if you run a
  firewall such as `ufw`, allow TCP port 47474 on the `tailscale0` interface:
  `sudo ufw allow in on tailscale0 to any port 47474 proto tcp`.
- **Same version.** Check that everyone downloaded the same release.

### Without Tailscale

Friends on your own home network can join with the address the lobby shows. For friends
elsewhere you can instead forward TCP port 47474 on your router to your computer and give them
your public IP address, but that opens the port to the whole internet, so Tailscale is the
safer choice.

## Command-line start

```
hex-crawler [host | join <address>] [--name <name>]
```

`hex-crawler host` opens a lobby straight away. `hex-crawler join 100.101.102.103 --name Sam`
joins one.
