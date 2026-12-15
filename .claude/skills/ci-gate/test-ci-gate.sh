#!/usr/bin/env bash
# Tests ci-gate.sh against live GitHub and throwaway git repos; needs network, gh auth, git and jq.
# Assumes merged PR 43 and main are green on origin, feat/multiplayer still exists with its PR merged, and
# pr-assets/enemy-card-hover still holds only screenshots, with no workflows and no PR.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
gate="$here/ci-gate.sh"
repo=$(git -C "$here" rev-parse --show-toplevel)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export CI_GATE_STATE_DIR="$tmp/state"
fails=0

ok() {
  if "${@:2}"; then echo "ok    $1"; else echo "FAIL  $1"; fails=$((fails + 1)); fi
}
listed() { cat "$CI_GATE_STATE_DIR/${1:-main}.list" 2>/dev/null; }
has() { listed "$1" | grep -qxF "$2"; }
lacks() { ! has "$1" "$2"; }
record() {
  jq -nc --arg c "$1" --arg d "$2" --arg a "${3:-}" \
    '{tool_input: {command: $c}, cwd: $d} + (if $a == "" then {} else {agent_id: $a} end)' | "$gate" hook-record
}
run_gate() {
  out=$(jq -nc --arg d "$repo" --arg a "${1:-}" '{cwd: $d} + (if $a == "" then {} else {agent_id: $a} end)' | "$gate" hook-gate)
  code=$?
}
blocks_with() { [ "$code" = 0 ] && [ "$(jq -r .decision <<<"$out")" = block ] && jq -r .reason <<<"$out" | grep -qF "$1"; }
allows() { [ "$code" = 0 ] && [ -z "$out" ]; }

git init -q -b feat/w "$tmp/wt"
git -C "$tmp/wt" -c user.name=t -c user.email=t@t commit -q --allow-empty -m init

echo "== check on live refs"
out=$("$gate" check 43); code=$?
echo "$out"
ok "PR 43 is green with exit 0" [ "$code" = 0 ]
ok "PR 43 line says green" grep -q '^43  green' <<<"$out"
out=$("$gate" check feat/no-such-branch-ci-gate); code=$?
echo "$out"
ok "a missing branch is red with exit 1" [ "$code" = 1 ]
out=$("$gate" check 43 feat/no-such-branch-ci-gate); code=$?
ok "one red ref among green makes exit 1" [ "$code" = 1 ]
out=$(CI_GATE_FAKE_VERDICT=pending "$gate" check 43); code=$?
ok "a pending ref makes exit 2" [ "$code" = 2 ]
fake() { jq -nc --args '[$ARGS.positional[] | {name: ., bucket: ., link: ""}]' "$@"; }
out=$(CI_GATE_FAKE_CHECKS=$(fake pass cancel pending) "$gate" check 43); code=$?
ok "a cancelled check beside a pending one is pending, since a newer run is replacing it" [ "$code" = 2 ]
out=$(CI_GATE_FAKE_CHECKS=$(fake pass cancel) "$gate" check 43); code=$?
ok "a cancelled check with nothing pending is red" [ "$code" = 1 ]
out=$(CI_GATE_FAKE_CHECKS=$(fake fail pending) "$gate" check 43); code=$?
ok "a failed check is red even while others are pending" [ "$code" = 1 ]
echo "$out"

git init -q -b main "$tmp/clone"
git -C "$tmp/clone" remote add origin "$(git -C "$repo" remote get-url origin)"
git -C "$tmp/clone" -c user.name=t -c user.email=t@t commit -q --allow-empty -m local-only
out=$(cd "$tmp/clone" && "$gate" check main); code=$?
echo "$out"
ok "a local branch ahead of origin is unpushed with exit 1" [ "$code" = 1 ]
ok "the line says unpushed" grep -q '^main  unpushed' <<<"$out"
out=$("$gate" check pr-assets/enemy-card-hover); code=$?
echo "$out"
ok "a branch with no workflows has no CI to wait for, so it is green" [ "$code" = 0 ]

echo "== hook-record"
record "git push -u origin feat/x" /
ok "git push -u origin feat/x records feat/x" has main feat/x
record "cd $tmp/wt && git push" /
ok "cd into a worktree then git push records its branch" has main feat/w
record "git -C $tmp/wt push origin HEAD:feat/y" /
ok "git -C dir push origin HEAD:feat/y records feat/y" has main feat/y
record "gh pr create --base a --head feat/z --title t --body b" "$tmp/wt"
ok "gh pr create --head feat/z records feat/z" has main feat/z
record "git push" "$tmp/wt"
record "git push -u origin feat/x" /
ok "repeat pushes are recorded once" [ "$(listed main | wc -l)" = 4 ]
before=$(listed main)
record "git push origin --delete feat/gone" "$tmp/wt"
record "git push -d origin feat/gone" "$tmp/wt"
record "git push origin :feat/gone" "$tmp/wt"
record "git status && echo push" "$tmp/wt"
ok "delete pushes and non-push commands record nothing" [ "$before" = "$(listed main)" ]
rm -f "$CI_GATE_STATE_DIR/main.list"
record "git push -q -u origin feat/r 2>&1 | tail -2" /
record "git push origin feat/s 2>/dev/null >out.txt" /
record "git push \"\$(git -C $tmp/wt remote get-url origin)\" feat/t" /
ok "redirections and a command substitution record only the pushed branches" [ "$(listed main)" = $'feat/r\nfeat/s\nfeat/t' ]
record "git push origin feat/x" / sub1
ok "a subagent's push goes to its own list" has sub1 feat/x
ok "hook-record exits 0 on garbage input" bash -c "echo not-json | '$gate' hook-record"

echo "== hook-gate"
rm -rf "$CI_GATE_STATE_DIR"
run_gate
ok "no list allows" allows
mkdir -p "$CI_GATE_STATE_DIR"
printf 'main\n' >"$CI_GATE_STATE_DIR/main.list"
run_gate
ok "a tracked green branch allows" allows
ok "and is dropped" lacks main main
printf 'feat/no-such-branch-ci-gate\nfeat/multiplayer\n' >"$CI_GATE_STATE_DIR/main.list"
run_gate
ok "missing branches and merged PRs allow" allows
ok "and are dropped" [ -z "$(listed main)" ]
printf 'main\n' >"$CI_GATE_STATE_DIR/main.list"
CI_GATE_FAKE_VERDICT=red run_gate
echo "$out"
ok "a tracked red branch blocks" blocks_with "CI is red on main"
ok "and stays tracked" has main main
CI_GATE_FAKE_VERDICT=pending CI_GATE_WAIT=0 run_gate
echo "$out"
ok "a tracked pending branch blocks" blocks_with "CI still running on main"
CI_GATE_FAKE_VERDICT=unpushed run_gate
ok "a tracked unpushed branch blocks" blocks_with "main has commits that are not on origin"
printf 'main\n' >"$CI_GATE_STATE_DIR/sub1.list"
rm "$CI_GATE_STATE_DIR/main.list"
CI_GATE_FAKE_VERDICT=red run_gate
ok "the main session ignores a subagent's list" allows
CI_GATE_FAKE_VERDICT=red run_gate sub1
ok "the subagent's stop is blocked on its list" blocks_with "CI is red on main"
ok "every gate decision is logged" grep -q ' sub1 main red$' "$CI_GATE_STATE_DIR/log"

echo "== $fails failed"
[ "$fails" = 0 ]
