# Issue tracker: Linear

Issues and specs for this repo live in Linear, in the **Hex Crawler** project (`P-DEV-6`) of the **Growth & Development** team (key `DEV`, so issues are `DEV-<n>`). Use the Linear connector tools (`mcp__claude_ai_Linear__*`) for every operation; there is no CLI. Pull requests stay on GitHub.

The DEV team holds the user's other projects too. Always pass `team: "DEV"` **and** `project: "Hex Crawler"` when creating or listing, so nothing lands in or is read from another project.

## Conventions

- **Create an issue**: `save_issue` with `team`, `project`, `title` and `description` (Markdown, literal newlines). Before creating, search with `list_issues` (`team`, `project`, `query`) to avoid duplicates.
- **Read an issue**: `get_issue` with the identifier (e.g. `DEV-42`). It does not include the discussion: also call `list_comments` with `issueId`.
- **List issues**: `list_issues` with `team` and `project`, plus `label`, `state`, `assignee` or `parentId` filters. Results are paged: follow `cursor` while `hasNextPage` is true.
- **Make an issue a sub-issue of a parent**: `save_issue` with `parentId: "DEV-<n>"`, on create or update.
- **Comment on an issue**: `save_comment` with `issueId` and `body`.
- **Apply / remove labels**: `save_issue` with `id` and `addLabels` / `removeLabels`. Never use `labels`: it replaces the whole set.
- **Close**: add a closing comment with `save_comment`, then `save_issue` with `id` and `state: "Done"` (or `"Canceled"` when it will not be actioned).

DEV's statuses are Backlog, Todo, In Progress, Done, Canceled and Duplicate. Labels belong to the team: if a label a skill needs is missing, create it with `save_issue_label` and DEV's `teamId` rather than a workspace label.

## Pull requests as a triage surface

**PRs as a request surface: no.** _(Set to `yes` if this repo treats external PRs as feature requests; `/triage` reads this flag.)_

When set to `yes`, external PRs are read on GitHub (`gh pr view <number> --comments`, `gh pr diff <number>`) and triaged by opening a Linear issue in the Hex Crawler project that links the PR (`save_issue` with `links`).

## When a skill says "publish to the issue tracker"

Create a Linear issue in the Hex Crawler project.

## When a skill says "fetch the relevant ticket"

Read it as in **Read an issue** above.

## Wayfinding operations

Used by `/wayfinder`. The **map** is a single issue with **child** issues as tickets.

- **Map**: a single issue labelled `wayfinder:map`, holding the Notes / Decisions-so-far / Fog body.
- **Child ticket**: a sub-issue of the map (`parentId` set to the map). Labels: `wayfinder:<type>` (`research`/`prototype`/`grilling`/`task`). Once claimed, the ticket is assigned to the driving dev.
- **Blocking**: Linear's native relations. `save_issue` on the child with `blockedBy: ["DEV-<n>"]`. Read them with `get_issue` and `includeRelations: true`. A ticket is unblocked when every blocker is Done or Canceled.
- **Frontier query**: `list_issues` with `parentId` set to the map, open states only; drop any with an open blocker or an assignee; first in map order wins.
- **Claim**: `save_issue` with `id` and `assignee: "me"`, the session's first write.
- **Resolve**: `save_comment` with the answer, then `save_issue` with `state: "Done"`, then append a context pointer (gist + link) to the map's Decisions-so-far with a `patch` on the map's description.
