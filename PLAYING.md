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

## How Spindle Drones fight

Each time a drone acts it rolls a d20 and looks up its situation, checked in this order. The
first that fits picks the column.

- **Hidden**: no explorer is in its line of sight.
- **Engaged**: it is next to an explorer.
- **In cover**: it is in cover from every explorer it can see.
- **Close**: the closest explorer it can see is 2 or 3 hexes away.
- **Other**: anything else.

| Roll | Hidden | Engaged | In cover | Close | Other |
|---|---|---|---|---|---|
| 1-3 | Hold | Fall back | Aim | Fall back | Fall back |
| 4-6 | Sneak | Fall back | Aim | Aim | Aim |
| 7-9 | Sneak | Onslaught | Onslaught | Aim | Aim |
| 10-12 | Sneak | Onslaught | Onslaught | Onslaught | Onslaught |
| 13-15 | Advance | Onslaught | Onslaught | Onslaught | Onslaught |
| 16-19 | Advance | Onslaught | Onslaught | Onslaught | Advance |
| 20 | Alert | Alert | Alert | Alert | Alert |

- **Hold**: does nothing.
- **Sneak**: moves up to 2 hexes closer to an explorer, only through hexes no explorer can see.
- **Advance**: moves up to 2 hexes toward the closest explorer, then shoots the closest one.
- **Fall back**: moves up to 4 hexes to a hex no explorer can see. If there is none, it shoots
  the closest explorer instead.
- **Aim**: shoots the furthest explorer it can.
- **Onslaught**: shoots the closest explorer, then shoots again.
- **Alert**: raises the threat level, then makes an Onslaught. At threat 3 the Onslaught
  re-rolls each miss instead.

A drone shoots an explorer it can see up to 6 hexes away. A hit deals 1 damage and a crit 2.

All drones share one threat level, from 0 to 3. It rises by 1 on each Alert and each time a
drone is destroyed. Their shots roll a d6 at threat 0, a d8 at threat 1, and a d12 at threats 2
and 3. The side panel shows the current threat level and die.

## If the game closes by itself

Look for `hex-crawler-crash.log` next to the game file and send it to whoever made your copy.
