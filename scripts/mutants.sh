#!/usr/bin/env bash
# Plants one rule bug at a time in src/game.rs, plays the sim on the mutant, and expects a
# failing exit. Restores src/game.rs after every mutant, including on Ctrl-C.
set -euo pipefail
cd "$(dirname "$0")/.."
git diff --quiet -- src/game.rs || { echo "src/game.rs has local changes; refusing to mutate" >&2; exit 2; }
trap 'git checkout -q -- src/game.rs' EXIT

GAMES=${GAMES:-1000}
survivors=0

mutant() {
	local name=$1 from=$2 to=$3
	grep -qF -- "$from" src/game.rs || { echo "$name: pattern not found, update this script" >&2; exit 2; }
	FROM=$from TO=$to perl -0pi -e 's/\Q$ENV{FROM}\E/$ENV{TO}/' src/game.rs
	cargo build --release --quiet --bin sim
	local out status=0
	out=$(target/release/sim --games "$GAMES" 2>/dev/null) || status=$?
	git checkout -q -- src/game.rs
	if [ "$status" -eq 1 ]; then
		echo "killed   $name"
		grep -E '^    (panic|invariant|illegal)' <<<"$out" | sed 's/^/           /'
	else
		echo "SURVIVED $name (exit $status)"
		survivors=$((survivors + 1))
	fi
}

mutant "move one hex past the legal range" \
	'if !self.move_targets_with(die).contains(&dest) {' \
	'if self.unit(id).unwrap().pos.distance(dest) > stats(Kind::Explorer).move_hexes + 1 {'
mutant "destroyed units stay on the board" \
	'if unit.hp <= 0 {' \
	'if unit.hp < -99 {'
mutant "a spent die can pay again" \
	'if d.spent {' \
	'if false && d.spent {'
mutant "drone hits deal 2" \
	'self.damage(victim, 1)' \
	'self.damage(victim, 2)'

cargo build --release --quiet --bin sim
[ "$survivors" -eq 0 ] && echo "all mutants killed" || { echo "$survivors mutant(s) survived"; exit 1; }
