---
name: release
description: "Cut a release: tag main and let the Release workflow publish the Windows and Linux downloads. Use when asked to release, ship a version, or tag vX.Y.Z, or when a release is missing its downloads."
---

# Release

A pushed `v*` tag is the whole trigger. `.github/workflows/release.yml` builds both archives and
creates the GitHub release itself, with notes generated from the merged PRs. A release made first
on GitHub's Releases page, or with `gh release create`, makes the workflow's publish job fail with
`a release with the same tag name already exists`, leaving the release without downloads.

1. Get the version. Use the one the user named. Otherwise read the latest tag
   (`git fetch --tags && git tag --sort=-v:refname | head -1`), propose the next minor, and ask.
2. Tag the tip of `origin/main` and push the tag:
   ```sh
   git fetch origin
   git tag vX.Y.Z origin/main
   git push origin vX.Y.Z
   ```
3. Watch the run: `gh run list --workflow=release.yml --branch vX.Y.Z --limit 1` gives its id,
   then `gh run watch <id> --exit-status`.

Done when `gh release view vX.Y.Z --json assets --jq '.assets[].name'` lists both
`hex-crawler-windows-x86_64.zip` and `hex-crawler-linux-x86_64.tar.gz`.

## A release with no downloads

When the builds passed and only `publish` failed on "already exists", the archives are still on the
run. Delete the empty release (the tag stays) and re-run the failed job:

```sh
gh release delete vX.Y.Z --yes
gh run rerun <id> --failed
```

Then check the done condition above. When a build failed, fix it on `main` and release a new
version rather than moving the tag.
