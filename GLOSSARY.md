# Hex Crawler

A hex dungeon crawler in which a party of explorers fights groups of enemies that act from their cards.

## Play

**Encounter**:
One fight on one board: the party against the enemy groups dealt onto it, played in rounds until every enemy is destroyed (victory) or every explorer is removed (defeat). `Encounter` in encounter.rs.
_Avoid_: game, session (a `Session` is the host or joiner connection, which plays many encounters)

**Expedition**:
Encounters played one after another by one party, until the players return to Precipice after a win or a defeat loses the campaign. When they press on after a win, each explorer still standing makes a vitality roll, then goes into the next encounter with the wounds left. An explorer removed during an encounter is out until the party is back at Precipice. How many encounters the party clears is the expedition's score. `Expedition` in expedition.rs.
_Avoid_: run, series

**Precipice**:
The station the party returns to between expeditions. An explorer removed during the expedition makes a recovery roll, then everyone alive makes a vitality roll. Players choose who replaces the dead. Then each can buy gear at the market. `Precipice` in precipice.rs.
_Avoid_: hub, base, town, shop

**Recovery roll**:
The d20 rolled at Precipice for each explorer removed during the expedition. They die on a roll of their number of grievous wounds or less, losing everything they carried, and never come back in that campaign. On more they live and keep their wounds.
_Avoid_: death roll, save

**Archeotech**:
What explorers find in the Blackstone Fortress. After a won encounter each explorer still standing rolls a d6 for theirs: 1 to 4 is worth 1, 5 is worth 2 and 6 is worth 3. An explorer keeps their own from one expedition to the next, until they spend it on gear.
_Avoid_: loot, gold, money

**Gear**:
A card an explorer buys at the market with their own archeotech. Lasting gear stays with them until they die: it changes one of their rolls or adds a card to their hand. One-use gear is gone once it is used. `Gear` in gear.rs.
_Avoid_: item, resource, equipment, upgrade

**Free action**:
A move or an attack that one-use gear lets an explorer make without a die. It comes before anything else they do on that turn, unless they skip it. `FreeAction` in gear.rs.
_Avoid_: bonus action, extra action

**Readied**:
Said of one-use gear chosen for its owner's next attack this turn, which uses it up. Until then it can be put back.
_Avoid_: armed, equipped, primed

**Market**:
Where explorers buy gear at Precipice. It sells every piece of gear and never runs out.
_Avoid_: shop, store, ship

**Pack**:
What one explorer carries from one encounter to the next: their archeotech and their gear. `Pack` in encounter.rs.
_Avoid_: inventory, bag

**Vitality roll**:
The roll each explorer still standing makes when the party presses on after a won encounter, and each one alive makes on the return to Precipice: their vitality dice, all d6 for now and one per explorer. Each die showing 4 or more heals one normal wound. It never heals a grievous wound.
_Avoid_: rest

**Campaign**:
Expeditions played one after another by the same party and whoever replaces its dead. It is lost when every explorer in the party falls in one encounter, or when an explorer dies and nobody is left to replace them.

## Enemies

**Enemy card**:
Everything one kind of enemy is: its stats, its weapon, its special rules, its behaviour table and the actions on that table.
_Avoid_: enemy definition, enemy type

**Column**:
One situation on an enemy card's behaviour table, such as Hidden, Engaged or Close. An enemy reads the first column whose situation holds.
_Avoid_: state, mode

**Action**:
A named thing an enemy does on its turn, read from its card's column by a d20 roll, such as Charge, Rush or Recharge. An action more than one card uses is shared; the rest belong to one card.
_Avoid_: behaviour, move (a move is one kind of step)

**Step**:
One piece an action is made of, such as moving toward the closest explorer, attacking, healing or raising threat.
_Avoid_: part, instruction

**Enemy turn**:
One enemy acting: it rolls the d20, finds its column, and does the action it rolled.
_Avoid_: enemy activation, enemy AI

**Threat**:
How dangerous the enemies are right now, a level from 0 to 3 shared by the whole encounter; each new encounter starts it at 0. Some enemy weapons get stronger as it rises.
_Avoid_: alert level, danger

## Wounds

**Wound**:
One hurt a unit has taken. Every unit can take a set number of wounds: an explorer as many as their action dice, an enemy as many as its card's max wounds. An enemy is destroyed when it has taken them all.
For an explorer, each wound costs one die when they next activate, and an enemy hit that gets past their defence roll gives exactly one wound. An explorer who has taken every wound stays on the board with no dice; the next hit removes them. The Heal abilities and the vitality roll remove an explorer's normal wounds.
An explorer's attack gives an enemy as many wounds as its damage.
_Avoid_: hp, health

**Grievous wound**:
The wound an enemy crit gives when the explorer's defence roll fails: one wound, never more. It costs a die like any wound, and nothing heals it: not the Heal abilities, the vitality roll or going to Precipice.
_Avoid_: crit damage, critical wound

**Defence roll**:
The roll an explorer makes when an enemy attack hits or crits them, with their character's defence dice. Each die reads like an attack die: a miss fails, a hit is a success, a crit a crit success. A success cancels a hit and turns a crit into a normal wound; a crit success cancels either. Enemies make no defence roll; some have a wound save on their card instead.
_Avoid_: armour save, block, defense

## Dice

**Strike**:
One attack roll by one unit at another, with every die it brings (a re-roll, a defence roll, a wound save) and how it came out. One attack can make several strikes. The rules settle a strike at once; each window then plays it, and shows nothing it did until its dice land. `Strike` in encounter.rs, played by strike_playback.rs.
_Avoid_: attack (what a weapon or ability does, which makes the strikes), hit (one way a strike can come out)

**Destiny die**:
One die of the pool every explorer shares in a round. At the start of each round the explorers roll 5d6, and every die showing a face that came up more than once is removed; the rest are the Destiny dice. On their own turn an explorer can spend one like their own action die, at most 2 per activation, even with every wound taken. A spent one is gone for everyone, and the next round's roll replaces the pool.
_Avoid_: shared die, bonus die, pool die
