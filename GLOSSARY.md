# Hex Crawler

A hex dungeon crawler in which a party of explorers fights groups of enemies that act from their cards.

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
How dangerous the enemies are right now, a level from 0 to 3 shared by the whole game. Some enemy weapons get stronger as it rises.
_Avoid_: alert level, danger

## Explorers

**Wound**:
One hurt an explorer has taken. An explorer can take as many wounds as they have action dice, and each wound costs one die when they next activate. An enemy hit gives one wound. The Heal abilities remove wounds. An explorer who has taken every wound stays on the board with no dice; the next hit removes them.
_Avoid_: hp, health, damage (for explorers; enemies still have hp)

**Grievous wound**:
The wound an enemy crit gives: one wound, never more. It costs a die like any wound, but the Heal abilities cannot remove it.
_Avoid_: crit damage, critical wound
