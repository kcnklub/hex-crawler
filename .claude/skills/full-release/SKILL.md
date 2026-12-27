---
name: full-release
description: "Release merged main to production: the live game at hex.kylemiller.io, and a version tag for the Windows and Linux downloads. Use when asked to release, deploy to Cloudflare or production, ship a version or tag vX.Y.Z, or when a release is missing its downloads."
---

# Full release

Production has two parts, both built from `origin/main`: the **site** at https://hex.kylemiller.io
and the **downloads** on a GitHub release. A full release does both. When the owner asks only for
Cloudflare, the site or a manual deploy, do the site and stop there.

A branch that has not merged goes to staging instead: use the `staging` skill.

## Site

1. Check out `origin/main` on its own, so nothing unmerged ships, and wait for its CI:
   ```sh
   git fetch origin
   git worktree add --detach .claude/worktrees/full-release origin/main
   cd .claude/worktrees/full-release
   gh run list --workflow=ci.yml --branch main --commit "$(git rev-parse HEAD)"
   ```
   Continue when that commit's run succeeded.
2. Note the version now live, the last one listed, so you can go back to it:
   ```sh
   (cd relay-worker && npx --yes wrangler@4 deployments list | tail -8)
   ```
3. Build and deploy:
   ```sh
   scripts/web.sh
   (cd relay-worker && npx --yes wrangler@4 deploy --message "main $(git rev-parse --short HEAD)")
   ```
   If Wrangler is not signed in, ask the owner to run `! cd relay-worker && npx wrangler@4 login`.
4. Check the live site serves this build and its relay works:
   ```sh
   curl -s https://hex.kylemiller.io/hex-crawler.wasm | cmp - target/web/hex-crawler.wasm && echo same build
   HEX_CRAWLER_RELAY=wss://hex.kylemiller.io cargo test --locked -p hex-crawler-relay --test protocol
   ```
   Then start a solo game with `scripts/web-play.sh --url https://hex.kylemiller.io step ...` and look
   at the shots. The `screens` skill explains the steps.

Done when the build matches, the relay tests pass and the game starts. If the site is broken, put
the version from step 2 back with `npx wrangler@4 rollback <version-id>` in `relay-worker/`, then
tell the owner. Remove the worktree when the release is finished.

## Downloads

A pushed `v*` tag is the whole trigger. `.github/workflows/release.yml` builds both archives and
creates the GitHub release itself, with notes generated from the merged PRs. A release made first
on GitHub's Releases page, or with `gh release create`, makes the workflow's publish job fail with
`a release with the same tag name already exists`, leaving the release without downloads.

1. Run `gh variable list` and `gh secret list`.
   - Without the variable `RELAY_URL`, the downloads play solo only. Tell the owner before
     tagging, and let them choose whether to set it first.
   - Without the secrets `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`, the run's `deploy`
     job fails and the run ends red. The downloads still publish, and the site is already up from
     the steps above.

   Step 5 of the README's Cloudflare setup says how to add all three.
2. Get the version. Use the one the owner named. Otherwise read the latest tag
   (`git fetch --tags && git tag --list 'v*' --sort=-v:refname | head -1`), propose the next
   minor, and ask.
3. Tag the commit you deployed and push the tag:
   ```sh
   git tag vX.Y.Z <commit>
   git push origin vX.Y.Z
   ```
4. Watch the run: `gh run list --workflow=release.yml --branch vX.Y.Z --limit 1` gives its id,
   then `gh run watch <id>`.

Done when `gh release view vX.Y.Z --json assets --jq '.assets[].name'` lists both
`hex-crawler-windows-x86_64.zip` and `hex-crawler-linux-x86_64.tar.gz`.

### A release with no downloads

When the builds passed and only `publish` failed on "already exists", the archives are still on the
run. Delete the empty release (the tag stays) and re-run the failed job:

```sh
gh release delete vX.Y.Z --yes
gh run rerun <id> --failed
```

Then check the done condition above. When a build failed, fix it on `main` and release a new
version rather than moving the tag.
