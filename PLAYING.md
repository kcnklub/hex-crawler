# Playing Hex Crawler

## Start the game

1. Download `hex-crawler-windows-x86_64.zip` (Windows) or `hex-crawler-linux-x86_64.tar.gz`
   (Linux) from the Releases page.
2. Unzip it anywhere. Everything the game needs is inside the one program file.
3. Run `hex-crawler.exe` (Windows) or `./hex-crawler` (Linux).

On Windows, SmartScreen may say it protected your PC, because the game is not signed. Click
**More info**, then **Run anyway**.

## Play with friends

One player hosts and everyone else joins. Everyone needs the same version of the game.

1. The host clicks **Host**. The game shows the host's address.
2. Each friend types that address in the Join box and clicks **Join**.
3. Once everyone is listed, the host clicks **Start**. Explorers are dealt to the players in
   the order they joined. On someone else's turn you watch; on yours you play.

After a game the host presses **R** for a new one. If a friend's connection drops, the host
plays their explorers until they join again under the same name. Esc leaves the table.

The game talks over TCP port **47474**.

The first time you host, Windows Firewall asks whether to let Hex Crawler use the network.
Click **Allow access**.

### Friends on other networks

On the same home network, the address the game shows just works. For friends elsewhere, pick
one:

- The host forwards TCP port 47474 on their router to their computer. Friends join with the
  host's public IP address (search "what is my IP" on the host's computer).
- Everyone installs [Tailscale](https://tailscale.com) (free) and signs in to the same
  network. Friends join with the host's Tailscale IP, shown in the Tailscale app as `100.x.y.z`.

## If the game closes by itself

Look for `hex-crawler-crash.log` next to the game file and send it to whoever made your copy.
