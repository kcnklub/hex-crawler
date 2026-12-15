#!/usr/bin/env bash
# Keeps an agent from finishing while CI on a branch it pushed is pending or red. See SKILL.md.
#
# Environment:
#   CI_GATE_STATE_DIR     where the tracked-branch lists and the log live (default <git-common-dir>/ci-gate)
#   CI_GATE_WAIT          seconds hook-gate waits for pending CI before blocking (default 480)
#   CI_GATE_FAKE_VERDICT  tests only: report this verdict for every ref that exists on origin
#   CI_GATE_FAKE_CHECKS   tests only: use this JSON list of {name, bucket, link} instead of the checks on GitHub
set -uo pipefail

SETTLE_SECONDS=20
POLL_SECONDS=15
SKILL=".claude/skills/ci-gate/SKILL.md"

usage() {
  cat >&2 <<'EOF'
usage:
  ci-gate.sh check [--wait SECONDS] REF...   REF is a PR number or a branch name
  ci-gate.sh hook-record                      PostToolUse(Bash) hook; reads the hook JSON on stdin
  ci-gate.sh hook-gate                        Stop and SubagentStop hook; reads the hook JSON on stdin
exit codes for check: 0 all green, 1 any red or unpushed, 2 otherwise pending
EOF
  exit 64
}

now() { date +%s; }
age_of() { echo $(( $(now) - $(date -d "$1" +%s 2>/dev/null || echo 0) )); }

state_dir() {
  if [ -n "${CI_GATE_STATE_DIR:-}" ]; then
    echo "$CI_GATE_STATE_DIR"
  else
    local common
    common=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null) || return 1
    echo "$common/ci-gate"
  fi
}

log() {
  printf '%s %s %s %s\n' "$(date -u +%FT%TZ)" "$2" "$3" "$4" >>"$1/log"
}

track() {
  local tmp="$1.tmp.$$"
  { cat "$1" 2>/dev/null; echo "$2"; } | awk 'NF && !seen[$0]++' >"$tmp" && mv "$tmp" "$1"
}

untrack() {
  local tmp="$1.tmp.$$"
  awk -v b="$2" 'NF && $0 != b' "$1" >"$tmp" && mv "$tmp" "$1"
}

emit() { printf '%s\t%s\t%s\n' "$1" "$2" "$3"; }

# Prints a PR's checks as a JSON list of {name, bucket, link}, or [] when GitHub can't be reached.
pr_checks() {
  local out
  out=$(gh pr checks "$1" --json name,bucket,link 2>/dev/null | jq -c 'arrays' 2>/dev/null)
  echo "${out:-[]}"
}

# Prints a commit's check runs and statuses in the same JSON shape as pr_checks.
commit_checks() {
  local runs statuses
  runs=$(gh api "repos/{owner}/{repo}/commits/$1/check-runs?per_page=100" --jq '[.check_runs[] | {
      name, link: .html_url,
      bucket: (if .status != "completed" then "pending"
               elif .conclusion == "success" then "pass"
               elif .conclusion == "skipped" or .conclusion == "neutral" then "skipping"
               elif .conclusion == "cancelled" then "cancel"
               else "fail" end)}]' 2>/dev/null) || { echo '[]'; return; }
  statuses=$(gh api "repos/{owner}/{repo}/commits/$1/status" --jq '[.statuses[] | {
      name: .context, link: .target_url,
      bucket: (if .state == "success" then "pass" elif .state == "pending" then "pending" else "fail" end)}]' 2>/dev/null) || { echo '[]'; return; }
  jq -nc --argjson a "$runs" --argjson b "$statuses" '$a + $b'
}

# Succeeds unless GitHub says the commit has no .github/workflows folder.
has_workflows() {
  local out
  out=$(gh api "repos/{owner}/{repo}/contents/.github/workflows?ref=$1" --silent 2>&1) && return 0
  ! grep -q 'HTTP 404' <<<"$out"
}

# Prints REF, its verdict (green, red, pending or unpushed) and details, tab separated.
evaluate() {
  local ref=$1 branch sha pr="" created="" err rc
  if [[ $ref =~ ^[0-9]+$ ]]; then
    local view
    if ! view=$(gh pr view "$ref" --json headRefName,headRefOid,createdAt 2>&1); then
      if grep -q 'Could not resolve' <<<"$view"; then emit "$ref" red "no PR #$ref"; else emit "$ref" pending "could not reach GitHub: $view"; fi
      return
    fi
    pr=$ref
    branch=$(jq -r .headRefName <<<"$view")
    sha=$(jq -r .headRefOid <<<"$view")
    created=$(jq -r .createdAt <<<"$view")
  else
    branch=$ref
    sha=$(git ls-remote --exit-code origin "refs/heads/$branch" 2>/dev/null | cut -f1)
    rc=${PIPESTATUS[0]}
    if [ "$rc" = 2 ]; then emit "$ref" red "no branch $branch on origin"; return; fi
    if [ "$rc" != 0 ] || [ -z "$sha" ]; then emit "$ref" pending "could not reach origin"; return; fi
    read -r pr created < <(gh pr list --head "$branch" --state open --json number,createdAt \
      --jq '.[0] // empty | "\(.number) \(.createdAt)"' 2>/dev/null)
  fi

  if [ -n "${CI_GATE_FAKE_VERDICT:-}" ]; then emit "$ref" "$CI_GATE_FAKE_VERDICT" "faked by CI_GATE_FAKE_VERDICT"; return; fi

  local local_sha
  local_sha=$(git rev-parse -q --verify "refs/heads/$branch^{commit}" 2>/dev/null)
  if [ -n "$local_sha" ] && [ "$local_sha" != "$sha" ] && ! git merge-base --is-ancestor "$local_sha" "$sha" 2>/dev/null; then
    emit "$ref" unpushed "local $branch is at ${local_sha:0:9} but origin has ${sha:0:9}"
    return
  fi

  local checks summary
  if [ -n "${CI_GATE_FAKE_CHECKS:-}" ]; then checks=$CI_GATE_FAKE_CHECKS
  elif [ -n "$pr" ]; then checks=$(pr_checks "$pr"); else checks=$(commit_checks "$sha"); fi
  if [ "$checks" = '[]' ] && ! has_workflows "$sha"; then
    emit "$ref" green "no workflows in .github/workflows, so no CI runs"
    return
  fi
  summary=$(jq -r '
    def line: "\(.name) [\(.bucket)] \(.link // "")";
    def waiting: .bucket == "pending" or .bucket == "cancel";
    if any(.[]; .bucket == "fail") then "red\t" + ([.[] | select(.bucket == "fail") | line] | join("; "))
    elif length == 0 then "pending\tno checks registered yet"
    elif any(.[]; .bucket == "pending") then "pending\t" + ([.[] | select(waiting) | line] | join("; "))
    elif any(.[]; .bucket == "cancel") then "red\t" + ([.[] | select(.bucket == "cancel") | line] | join("; "))
    else "green\t\(length) checks passed" end' <<<"$checks")

  if [ "${summary%%$'\t'*}" = green ]; then
    local committed
    committed=$(gh api "repos/{owner}/{repo}/commits/$sha" --jq .commit.committer.date 2>/dev/null)
    if [ "$(age_of "$committed")" -lt "$SETTLE_SECONDS" ] || { [ -n "$created" ] && [ "$(age_of "$created")" -lt "$SETTLE_SECONDS" ]; }; then
      summary=$'pending\tjust pushed; waiting for GitHub to register every check'
    fi
  fi
  printf '%s\t%s\n' "$ref" "$summary"
}

# Prints a verdict row per REF, re-checking pending ones for up to WAIT seconds.
poll() {
  local wait=$1 deadline results left
  shift
  deadline=$(( $(now) + wait ))
  while :; do
    results=$(for r in "$@"; do evaluate "$r"; done)
    awk -F'\t' '$2 == "red" || $2 == "unpushed" { bad = 1 } END { exit !bad }' <<<"$results" && break
    awk -F'\t' '$2 == "pending" { p = 1 } END { exit !p }' <<<"$results" || break
    left=$(( deadline - $(now) ))
    [ "$left" -gt 0 ] || break
    sleep $(( left < POLL_SECONDS ? left : POLL_SECONDS ))
  done
  printf '%s\n' "$results"
}

cmd_check() {
  local wait=0 results
  if [ "${1:-}" = --wait ]; then
    [[ ${2:-} =~ ^[0-9]+$ ]] || usage
    wait=$2
    shift 2
  fi
  [ $# -gt 0 ] || usage
  results=$(poll "$wait" "$@")
  awk -F'\t' '{ printf "%s  %s  %s\n", $1, $2, $3 }' <<<"$results"
  awk -F'\t' '$2 == "red" || $2 == "unpushed" { exit 1 }' <<<"$results" || return 1
  awk -F'\t' '$2 == "pending" { exit 1 }' <<<"$results" || return 2
  return 0
}

resolve_dir() {
  local target=${2/#\~/$HOME}
  (cd "$1" 2>/dev/null && cd "$target" 2>/dev/null && pwd)
}

current_branch() { git -C "$1" branch --show-current 2>/dev/null; }

# Prints the branches a `git push` with these arguments, run from DIR, would send.
push_branches() {
  local dir=$1 remote="" skip=0 whole=0 a spec dst
  local specs=()
  shift
  for a in "$@"; do
    if [ "$skip" = 1 ]; then skip=0; continue; fi
    case $a in
      --delete|-d) return ;;
      --repo|-o|--push-option|--receive-pack|--exec) skip=1 ;;
      --all|--mirror|--tags) whole=1 ;;
      -*) ;;
      *) if [ -z "$remote" ]; then remote=$a; else specs+=("$a"); fi ;;
    esac
  done
  if [ ${#specs[@]} = 0 ]; then
    [ "$whole" = 1 ] || current_branch "$dir"
    return
  fi
  for spec in "${specs[@]}"; do
    [[ $spec == :* ]] && continue
    spec=${spec#+}
    dst=${spec#*:}
    dst=${dst#refs/heads/}
    [[ $dst == refs/* ]] && continue
    if [ "$dst" = HEAD ]; then current_branch "$dir"; else echo "$dst"; fi
  done
}

# Prints the branch `gh pr create` with these arguments opens a PR from, run from DIR.
pr_create_branch() {
  local dir=$1 head="" next=0 a
  shift
  for a in "$@"; do
    if [ "$next" = 1 ]; then head=$a; next=0; continue; fi
    case $a in
      --head|-H) next=1 ;;
      --head=*) head=${a#--head=} ;;
    esac
  done
  if [ -n "$head" ]; then echo "${head#*:}"; else current_branch "$dir"; fi
}

# Prints every branch the shell command in $1, started in directory $2, pushes or opens a PR from.
pushed_branches() {
  local dir=$2 seg i
  local toks=()
  while IFS= read -r seg; do
    seg=${seg//\"/}
    seg=${seg//\'/}
    seg=${seg//[()]/ }
    read -ra toks <<<"$seg"
    while [ ${#toks[@]} -gt 0 ] && [[ ${toks[0]} == *=* || ${toks[0]} == env || ${toks[0]} == command ]]; do toks=("${toks[@]:1}"); done
    [ ${#toks[@]} -gt 0 ] || continue
    case ${toks[0]} in
      cd)
        [ -n "${toks[1]:-}" ] && dir=$(resolve_dir "$dir" "${toks[1]}") ;;
      git)
        local gdir=$dir
        i=1
        while [[ ${toks[i]:-} == -C || ${toks[i]:-} == -c ]]; do
          [ "${toks[i]}" = -C ] && gdir=$(resolve_dir "$gdir" "${toks[i+1]:-}")
          i=$((i + 2))
        done
        [ "${toks[i]:-}" = push ] && [ -n "$gdir" ] && push_branches "$gdir" "${toks[@]:i+1}" ;;
      gh)
        [ "${toks[1]:-}" = pr ] && [ "${toks[2]:-}" = create ] && [ -n "$dir" ] && pr_create_branch "$dir" "${toks[@]:3}" ;;
    esac
  done < <(sed -E 's/\$\([^)]*\)/subst/g; s/[0-9]*&?(>>?|<)&?[[:space:]]*[^[:space:];&|]*//g; s/(&&|\|\||;|\||&)/\n/g' <<<"$1")
}

cmd_hook_record() {
  local input cmd cwd key dir branch
  input=$(cat)
  cmd=$(jq -r '.tool_input.command // empty' <<<"$input" 2>/dev/null)
  cwd=$(jq -r '.cwd // empty' <<<"$input" 2>/dev/null)
  key=$(jq -r '.agent_id // "main"' <<<"$input" 2>/dev/null)
  [ -n "$cmd" ] || exit 0
  cd "${cwd:-.}" 2>/dev/null || exit 0
  dir=$(state_dir) || exit 0
  pushed_branches "$cmd" "$PWD" | awk 'NF && !seen[$0]++' | while read -r branch; do
    mkdir -p "$dir"
    track "$dir/$key.list" "$branch"
    log "$dir" "$key" "$branch" recorded
  done
  exit 0
}

# Prints why and succeeds when BRANCH was deleted from origin or its PR was merged or closed.
gone() {
  local states
  git ls-remote --exit-code origin "refs/heads/$1" >/dev/null 2>&1
  [ $? = 2 ] && { echo "dropped:branch-deleted"; return 0; }
  states=$(gh pr list --head "$1" --state all --json state --jq '[.[].state] | unique | join(",")' 2>/dev/null) || return 1
  if [ -n "$states" ] && [[ $states != *OPEN* ]]; then echo "dropped:pr-${states,,}"; return 0; fi
  return 1
}

run_ids() { grep -oE 'runs/[0-9]+' <<<"$1" | cut -d/ -f2 | awk '!seen[$0]++' | paste -sd' '; }

cmd_hook_gate() {
  local input key cwd dir list branch why results reasons="" ref verdict details ids
  local live=()
  input=$(cat)
  key=$(jq -r '.agent_id // "main"' <<<"$input" 2>/dev/null)
  cwd=$(jq -r '.cwd // empty' <<<"$input" 2>/dev/null)
  cd "${cwd:-${CLAUDE_PROJECT_DIR:-.}}" 2>/dev/null || cd "${CLAUDE_PROJECT_DIR:-.}" 2>/dev/null || exit 0
  dir=$(state_dir) || exit 0
  list="$dir/$key.list"
  [ -s "$list" ] || exit 0

  while read -r branch; do
    [ -n "$branch" ] || continue
    if why=$(gone "$branch"); then
      untrack "$list" "$branch"
      log "$dir" "$key" "$branch" "$why"
    else
      live+=("$branch")
    fi
  done <"$list"
  [ ${#live[@]} -gt 0 ] || exit 0

  results=$(poll "${CI_GATE_WAIT:-480}" "${live[@]}")
  while IFS=$'\t' read -r ref verdict details; do
    log "$dir" "$key" "$ref" "$verdict"
    ids=$(run_ids "$details")
    case $verdict in
      green) untrack "$list" "$ref" ;;
      red) reasons+="- CI is red on $ref: $details. Read each failure with \`gh run view ${ids:-<run-id>} --log-failed\`, fix it, push, and re-check."$'\n' ;;
      unpushed) reasons+="- $ref has commits that are not on origin ($details). Push them with \`git push -u origin $ref\` and wait for CI."$'\n' ;;
      *) reasons+="- CI still running on $ref; wait for it (\`gh run watch ${ids:-<run-id>}\`, or \`.claude/skills/ci-gate/ci-gate.sh check --wait 600 $ref\`) and fix anything red before finishing. ($details)"$'\n' ;;
    esac
  done <<<"$results"

  [ -n "$reasons" ] || exit 0
  jq -nc --arg r "You pushed branches whose CI is not green, so you are not done yet:
${reasons}See $SKILL." '{decision: "block", reason: $r}'
  exit 0
}

case ${1:-} in
  check) shift; cmd_check "$@" ;;
  hook-record) cmd_hook_record ;;
  hook-gate) cmd_hook_gate ;;
  *) usage ;;
esac
