# Playing Hex Crawler

## Start the game

1. Download `hex-crawler-windows-x86_64.zip` (Windows) or `hex-crawler-linux-x86_64.tar.gz`
   (Linux) from the Releases page.
2. Unzip it anywhere. Everything the game needs is inside the one program file.
3. Run `hex-crawler.exe` (Windows) or `./hex-crawler` (Linux).

On Windows, SmartScreen may say it protected your PC, because the game is not signed. Click
**More info**, then **Run anyway**.

## Play with friends

One player hosts and everyone else joins, through the relay the game connects to. Everyone
needs the same version of the game.

1. The host clicks **Host**. The lobby shows a room code, such as `Room KXPM`.
2. Each friend clicks **Join a Table**, types that code and clicks **Connect**.
3. Once everyone is listed, the host clicks **Start**. Explorers are dealt to the players in
   the order they joined. On someone else's turn you watch; on yours you play.

The host picks where the party goes: on the banner after an encounter, and at Precipice. Esc
leaves the table. If the host leaves, the table ends for everyone.

Someone who joins mid-expedition watches until the next one begins.

If a friend's connection drops, which can take 20 seconds to notice, the game waits when it is
their turn. They can join again under the same name and carry on. If they aren't coming back, the
host clicks **Take Over** and plays their explorers until they join again.

A copy of the game built without a relay address can only play alone; Host and Join say so.

## On a phone or tablet

Open https://hex.kylemiller.io in the browser. Adding it to the home screen opens it full
screen.

- Tap to do anything you would click: a die, a card, a hex, a button.
- Drag one finger to slide the board.
- Pinch two fingers to zoom, and move two fingers together to turn the camera.
- To put back an ability card you chose, tap it again.
- When an encounter ends, tap a button on the banner to go on.

To change your name, tap the name box and the keyboard opens. Tapping **Join a Table** opens it for
the room code. Tap anywhere else to close it.

A phone has its own layout, upright or sideways. The line over the board says what to tap next.

- Tap an ability card to read it and choose it. Tap a lit hex or enemy, then tap the die that
  pays.
- Or tap a die first, then a lit hex or enemy. With both a die and a card chosen, in either
  order, the target is the last tap.
- Tap one-use gear over the board to read it. Gear that is used up at once waits for a second tap,
  or for the die that pays. Gear for your next attack is readied by the first tap.
- Rest a finger on a lit enemy to see the odds. Slide away before lifting it to not attack.
- Tap an enemy's card in the top bar to read it. Drag to scroll it, and tap it to close it.
- Tap **Log** to open the log, and drag to scroll it.

## Close-ups

When a unit attacks, the view moves in on its target while the dice roll, shows whether the blow
was dodged, blocked, saved or a wound, and moves back to where you had it. To skip it, click or tap
the board or move the camera. That also skips the close-ups of any attacks still waiting to play;
their dice still roll. You can click your dice, cards and buttons during a close-up as usual.

## Expeditions

Each fight is an encounter, and you play them one after another as an expedition. How many
encounters can your party clear?

When you win an encounter, every explorer still standing finds archeotech. Each rolls a d6: 1
to 4 finds archeotech worth 1, a 5 finds 2 and a 6 finds 3. Then choose:

- **Press on** (R). Every explorer still standing makes a vitality roll: one d6, and a 4 or
  more heals one normal wound. Then the party goes into a new encounter on a new board, keeping
  the wounds it has left. An explorer removed during an encounter stays out.
- **Go to Precipice** (P). The expedition ends and the party goes home.

If every explorer falls in an encounter, the campaign is lost. Click **New campaign** or press N
to start over: everything the party carried is gone and everyone can be played again.

## Precipice

Precipice is the station your party returns to between expeditions. Going there is not a full
heal. Everyone alive makes one vitality roll, just as when you press on: a 4 or more heals one
normal wound. Grievous wounds never heal. Wounds left go on the next expedition, and so does the
archeotech each explorer found.

An explorer removed during the expedition makes a recovery roll first: a d20. If it shows more
than their number of grievous wounds, they live, with the wounds they had, and make their
vitality roll. Otherwise they die and everything they carried is lost.

A dead explorer never comes back in this campaign. Click their card to choose who replaces them,
from the explorers who are neither dead nor in the party. There are seven explorers and an
expedition needs four, so the fourth death loses the campaign.

Then spend archeotech at the market. Each explorer spends only their own. Yours is outlined in
gold; click another of your explorers to buy for them. What you do not spend, they keep.

Lasting gear is the explorer's until they die:

| Gear | Cost | What it does |
|---|---|---|
| Auto-Response Reflex Enhancer | 7 | Each turn, the explorer re-rolls every 1 in their action dice, once. |
| Shuriken Discs | 3 | A new attack card, once a round, for any die. It reaches 2 or 3 hexes and rolls a d8. A hit does 3 damage, the same as a crit. |

One-use gear is gone once used. You can buy more than one of each:

| Gear | Cost | Takes | What it does |
|---|---|---|---|
| Focusing Iris | 4 | no die | Your next attack also gives every other enemy in the target's hex the wounds it gives the target. |
| Incantation: Resolve | 2 | any die | Heals 1 normal wound, then you move for free. |
| Incantation: Wrath | 2 | a 4 or more | You move for free, then attack for free. |
| Condemnor Round | 2 | no die | If your next attack wounds its target, it gives 1 more wound. |
| Hyskian Syn Injector | 1 | no die | You move for free. |

In an encounter, one-use gear shows as tiles down the left edge on its owner's turn. Click a tile
to use it. If it takes a die, the selected one pays, or you pick one from the banner. The Iris
and the Round turn gold: your next attack this turn uses them up, even if it misses. Click one
again to put it back.

A free move or attack takes no die and comes before anything else you do. Click where to move or
whom to attack, or click the gold tile to skip it. A free move uses the explorer's Move card, so
it is never UR-025's Rush. A free attack with a weapon that does more on higher dice counts as
the lowest die that pays for it.

Click **Begin expedition** or press Enter to set out again. Your party and what it carries last
as long as the table is open: leaving the table starts you over.

## Destiny dice

A banner announces each new round, which starts by shuffling the turn order and rolling the
Destiny dice.

At the start of each round the explorers roll five dice. Every die showing a number that came
up more than once is removed, so 2, 2, 4, 5, 6 leaves 4, 5 and 6. The dice left are the
Destiny dice, shown in gold beside the End Activation button and shared by every explorer.

On your turn you can spend a Destiny die just like one of your own dice, but at most 2 per
turn. Click it or press 5 to 9. Once spent it is gone for everyone. An explorer who has taken
every wound can still spend them. Leftovers do not carry over: the next round rolls a new set.

## How enemies act

Each enemy group is all Spindle Drones, all Ur-Ghuls or all Negavolt Cultists. Each time an
enemy acts it rolls a d20 and looks up its situation on its card, checked in this order. The
first that fits picks the column.

- **Hidden**: no explorer is in its line of sight.
- **Engaged**: it is next to an explorer.
- **In cover**: it is in cover from every explorer it can see. Only drones have this column.
- **Close**: the closest explorer it can see is 2 or 3 hexes away.
- **Other**: anything else.

These actions work the same for every enemy. Its move is 2 hexes for a drone and 3 for an
Ur-Ghul or a Negavolt Cultist.

- **Hold**: does nothing.
- **Sneak**: moves up to its move closer to an explorer, only through hexes no explorer can see.
- **Charge**: moves up to its move toward the closest explorer. If it is then next to an
  explorer it can see, it attacks the closest one. If not, it moves toward the closest explorer
  again.
- **Fall back**: moves up to twice its move to a hex no explorer can see. If there is none, it
  attacks the closest explorer instead.
- **Onslaught**: attacks the closest explorer, then attacks again.

## How Spindle Drones fight

| Roll | Hidden | Engaged | In cover | Close | Other |
|---|---|---|---|---|---|
| 1-3 | Hold | Fall back | Aim | Fall back | Fall back |
| 4-6 | Sneak | Fall back | Aim | Aim | Aim |
| 7-9 | Sneak | Onslaught | Onslaught | Aim | Aim |
| 10-12 | Sneak | Onslaught | Onslaught | Onslaught | Onslaught |
| 13-15 | Advance | Onslaught | Onslaught | Onslaught | Onslaught |
| 16-19 | Advance | Onslaught | Onslaught | Onslaught | Advance |
| 20 | Alert | Alert | Alert | Alert | Alert |

- **Advance**: moves up to 2 hexes toward the closest explorer, then shoots the closest one.
- **Aim**: shoots the furthest explorer it can.
- **Alert**: raises the threat level, then makes an Onslaught. At threat 3 the Onslaught
  re-rolls each miss instead.

A drone shoots an explorer it can see up to 6 hexes away. A hit deals 1 damage and a crit 2.

All drones share one threat level, from 0 to 3. It rises by 1 on each Alert and each time a
drone is destroyed. Their shots roll a d6 at threat 0, a d8 at threat 1, and a d12 at threats 2
and 3. The side panel shows the current threat level and die.

## How Ur-Ghuls fight

| Roll | Hidden | Engaged | Close | Other |
|---|---|---|---|---|
| 1-3 | Hold | Fall back | Fall back | Fall back |
| 4-6 | Sneak | Fall back | Fall back | Fall back |
| 7-9 | Sneak | Onslaught | Charge | Fall back |
| 10-12 | Charge | Onslaught | Charge | Rush |
| 13-15 | Charge | Onslaught | Charge | Rush |
| 16-19 | Charge | Onslaught | Charge | Rush |
| 20 | Rush | Pounce | Pounce | Rush |

- **Rush**: moves up to 3 hexes toward the closest explorer, then makes a Charge.
- **Pounce**: if it is next to an explorer it can see, it makes an Onslaught. If not, it makes a
  Charge. Either way it re-rolls each attack roll that misses.
- **Frenzied**: each time an Ur-Ghul attacks, it rolls three times. Each roll goes to the
  closest explorer next to it that it can see, picked again before every roll. After a kill the
  rest go to another explorer next to it, or are not made.

An Ur-Ghul claws an explorer it can see next to it, one d6 per roll. A hit deals 1 damage and a
crit 2. No source gives the card's weapon, so the claws are a house rule. Destroying an Ur-Ghul
does not raise the threat level.

## How Negavolt Cultists fight

| Roll | Hidden | Engaged | Other |
|---|---|---|---|
| 1-3 | Recharge | Recharge | Recharge |
| 4-6 | Hold | Onslaught | Charge |
| 7-9 | Charge | Onslaught | Charge |
| 10-12 | Charge | Onslaught | Charge |
| 13-15 | Charge | Onslaught | Charge |
| 16-19 | Charge | Onslaught | Charge |
| 20 | Rush | Fury | Rush |

- **Recharge**: if it is wounded, it heals 1 hp. If not, it moves up to 3 hexes toward the
  closest explorer, then attacks the closest one.
- **Rush**: moves up to 3 hexes toward the closest explorer, then makes a Charge.
- **Fury**: makes an Onslaught that re-rolls each attack roll that misses.
- **Voltagheist Field**: each time a hit or crit would damage a Negavolt Cultist, it rolls a
  d20 and adds 2 for each other Negavolt Cultist next to it. On 20 or more, the hit or crit
  deals no damage. A miss needs no roll.

A Negavolt Cultist jabs an explorer it can see next to it with its Electro-Goad, one d8 per
attack. A hit deals 1 damage and a crit 2. It is large, so a hex holds only one. Destroying a
Negavolt Cultist does not raise the threat level.

## Your stats

When an encounter ends, the host's copy saves its stats in the `hex-crawler-stats` folder next
to the game file, one file per encounter, named by the time it ended, the encounter's number at
that table and whether it was a victory or a defeat. `summary.total` near the top counts what
each explorer and enemy kind did over the whole encounter; `summary.rounds` counts the same
round by round.

## If the game closes by itself

Look for `hex-crawler-crash.log` next to the game file and send it to whoever made your copy.
