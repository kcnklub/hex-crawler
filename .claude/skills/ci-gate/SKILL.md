---
name: ci-gate
description: Confirm CI is green on a pushed branch or PR before calling work done. Use before saying any work is finished, after every push or PR, or when asked "is CI green?".
---

# CI gate

Work is done when CI is green on the PR's head commit. A pushed branch is not done. A local check is not done either.

## Check

```
.claude/skills/ci-gate/ci-gate.sh check --wait 600 <pr-number-or-branch>
```

It prints one line per ref, `green`, `red`, `pending` or `unpushed`, with the failing or pending checks and their run URLs. It exits 0 when everything is green, 1 when anything is red or unpushed, and 2 when something is still pending.

A cancelled check counts as pending while other checks still run. Force-pushing a stacked branch can start a second run on the same commit, which cancels the first. Once nothing is pending, a cancelled check is red.

A commit with no `.github/workflows` folder, such as a branch that only holds PR screenshots, has no CI to wait for, so it is green.

## Fix red

1. `gh run view <run-id> --log-failed` to read the failure.
2. Fix it, push, and check again.

## Stacked PRs

Every PR in a stack must be green. After a rebase, check the base again too.

To merge a stack, merge the bottom PR, point the next PR at main with `gh pr edit <n> --base main`, then delete the merged branch. Deleting a branch that an open PR uses as its base closes that PR.

## Enforcement

The hooks in `.claude/settings.json` run `ci-gate.sh`:

- `hook-record` runs after every Bash call. It tracks each branch you push or open a PR from, per agent.
- `hook-gate` runs on Stop and SubagentStop. It waits up to 8 minutes for pending CI, then blocks you from finishing while any tracked branch is red, pending or unpushed. It stops tracking a branch once it is green, deleted from origin, or its PR is merged or closed.

Name the branch in every push, as in `git push -u origin <branch>`, so the recorder catches it.

Never edit the state files, the hooks or the script to get past the gate. Only the user may waive it, by deleting `<git-common-dir>/ci-gate/<key>.list`, where key is `main` or the subagent's id.

## Audit

Every decision goes to `<git-common-dir>/ci-gate/log` (`git rev-parse --git-common-dir` prints the directory). After the first push once this merges, confirm the hooks are live: that log should show a `recorded` line for the branch, then a verdict line when the agent stops.

## Tests

`.claude/skills/ci-gate/test-ci-gate.sh` runs the script against live GitHub and throwaway repos. Run it after changing `ci-gate.sh`.
