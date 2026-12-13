# Rollback Runbook

A desktop app has no server to roll back. Once a build is installed it stays installed, and the
updater only ever moves a user to a **higher** version. Reversibility therefore depends on how
far the change has travelled.

## Stage 1 — merged to main, not released

Cheapest. Revert the commit, push.

```sh
git revert <sha> && git push
```

Nothing has shipped. `main` is only read by the Monday beta job and by a tag you cut yourself.

## Stage 2 — in a published beta

Beta installs have it. Still cheap, because the beta channel is where T2 changes are meant to
be found.

1. Revert on `main` and push.
2. Cut the next beta right away rather than waiting for Monday: run `weekly-beta.yml` with
   `force: true`. `promote-beta-manifest.yml` moves the `channel-beta` manifest forward on
   publish, and every beta install is offered the fix on its next check.

Do **not** delete the bad beta release or edit its assets. Installed copies cannot be pulled
back, and a deleted release leaves the `channel-beta` manifest pointing at assets that 404.

## Stage 3 — in a stable release

Not revertible. Patch forward.

1. Revert or fix on `main`.
2. Bump the patch version (`npm run version:set`), tag, push, publish the draft. The updater
   compares versions, so a lower version is never offered; only a higher one moves users.
3. The Homebrew tap polls hourly and `bump-scoop.yml` runs on publish, so both package
   managers follow the new tag on their own.

Do **not** delete the stable release or its assets: `releases/latest` would fall back to the
previous release, but installed copies keep the bad build, Homebrew and Scoop keep the recorded
checksum, and the `.sig` files that the updater verified are gone.

If the regression corrupts a persisted file (settings, stores, stats), the patch release must
read the broken shape as well as the good one. Users have no other copy unless they exported a
backup.

## Updater signing key

Rotating `TAURI_SIGNING_PRIVATE_KEY` breaks the updater for every installed copy, which then
needs a manual reinstall. Treat the key as unrecoverable and never rotate it as a "fix".

## After any rollback

Write the case into the review eval corpus (`review-eval`). Every incident is a test the
reviewers should have passed, and the point of recording it is that they pass it next time.
