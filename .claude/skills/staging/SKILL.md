---
name: staging
description: "Put a branch on its own Cloudflare address for the owner to try before merging. Use when asked for a staging, staged, preview or test deployment, or to update or delete one."
---

# Staging

Each branch gets its own Worker, `hex-crawler-<branch>`, with its own page, relay and tables, at
`https://hex-crawler-<branch>.kylemiller.workers.dev`. Naming it after the branch keeps two agents
from deploying over each other. Production is the Worker named `hex-crawler`.

## Deploy

Work in the branch's worktree with everything committed. For a stack, use the top branch.

1. Name the Worker, then write its config: production's, renamed and without the
   `hex.kylemiller.io` route. Git ignores the file.
   ```sh
   cd "$(git rev-parse --show-toplevel)"
   branch=$(git branch --show-current)
   name=hex-crawler-$(tr 'A-Z' 'a-z' <<<"${branch#*/}" | tr -c 'a-z0-9\n' '-')
   sed -e "s/^name = \"hex-crawler\"\$/name = \"$name\"\nworkers_dev = true/" -e '/^routes = /d' \
     relay-worker/wrangler.toml > relay-worker/wrangler.staging.toml
   grep -n '^name\|^workers_dev\|hex\.kylemiller\.io' relay-worker/wrangler.staging.toml
   ```
   Continue when that prints the new name, `workers_dev = true` and `name = "TABLES"`, and no
   `hex.kylemiller.io`.
2. Build the game and deploy it. The message records which commit is up.
   ```sh
   scripts/web.sh
   (cd relay-worker && npx --yes wrangler@4 deploy -c wrangler.staging.toml \
     --message "$branch $(git rev-parse --short HEAD)")
   ```
   If Wrangler is not signed in, ask the owner to run `! cd relay-worker && npx wrangler@4 login`.
3. Send the owner the link now, before any check, so they can try it while you work. Write it as
   text before your next tool call: the full `https://` address, the commit it runs, and that your
   checks are still running.
4. Check the address serves this build and its relay works:
   ```sh
   url=$name.kylemiller.workers.dev
   curl -s "https://$url/hex-crawler.wasm" | cmp - target/web/hex-crawler.wasm && echo same build
   HEX_CRAWLER_RELAY=wss://$url cargo test --locked -p hex-crawler-relay --test protocol
   ```
   A new address can take a minute to answer.
5. Play it with the `play-test` skill, using `--url https://$url`: start a solo game and use what
   the branch changed.

Done when the build matches, the relay tests pass and you have seen the change working at that
address. Then tell the owner what the checks found and anything you did not try. The link is
public, and later commits show up only after another deploy.

## Delete

Delete a branch's Worker when its PR has merged or closed, or when the owner is finished with it.
Check the name is the staging one first:

```sh
yes | npx --yes wrangler@4 delete --name hex-crawler-<branch>
```

Done when its address returns 404 and https://hex.kylemiller.io still returns 200.
