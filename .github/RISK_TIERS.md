# Risk Tiers

Risk is a property of the diff, not of how confident the author feels. Classify by what the
change touches, then apply the matching gate. Every PR names its tier on a `Tier:` line under
`## Risk`; the `risk` job in `audit.yml` fails without one.

## T0 — merge on green CI

Documentation, comments, tests only, typo fixes, internal refactors with no behaviour change,
dev-dependency bumps, GitHub Actions version bumps that do not change a workflow's logic.

**Gate:** CI green. One correctness reviewer. No deliberate re-read needed.

## T1 — green CI plus a deliberate read

A new setting with a safe default, new overlay or Settings behaviour that is additive, a new
tray item, internal logic changes inside the scheduler that keep the cascade order, new tests
for existing behaviour, workflow edits that do not remove or weaken a check.

**Gate:** CI green, full `pre-merge-review` fan-out, and you read the diff yourself once with
the PR description closed. If you cannot say what it does from the diff alone, it needs better
naming or a comment before it merges.

## T2 — green CI, deliberate read, and a beta soak

Anything that changes what an existing install already has or trusts:

- A persisted format: `Settings` fields and their defaults, pause state, the stores, stats
  JSONL, the backup export and import
- The IPC contract between Rust and TypeScript, or a `capabilities/` file
- Signature, licence or manifest verification in plugins, supporter or the updater
- Runtime dependencies in `src-tauri/Cargo.toml` or `package.json` `dependencies`, and any
  `deny.toml` ignore
- `tauri.conf.json`, the release, beta and packaging workflows, version bumps
- Removing or weakening a CI check, or raising a budget a gate enforces

**Gate:** everything in T1, plus:

- A written revert path in the PR, following `ROLLBACK.md`
- For a persisted format: a test that loads a file written by the previous version
- Merged to `main` and **left there until the next Monday beta has shipped** before any
  stable tag is cut. The beta channel is the staged rollout; a stable release is the
  irreversible one

## Always T2 regardless of size

`src-tauri/Cargo.toml`, `src-tauri/deny.toml`, `src-tauri/tauri.conf.json`,
`src-tauri/capabilities/`, `src-tauri/src/scheduler/settings.rs`, `src-tauri/src/config.rs`,
`src-tauri/src/*_store.rs`, `src-tauri/src/plugins/signature.rs`, `src-tauri/src/supporter*`,
`src-tauri/src/updater.rs`, `.github/workflows/release.yml`, `weekly-beta.yml`,
`promote-beta-manifest.yml`, `bump-scoop.yml`, and `package.json` `dependencies`.

## Solo-maintainer note

With no second human, the T1/T2 "deliberate read" is the only human layer there is. Protect it:
it is worth more than another agent pass. Read the diff cold, not immediately after writing it,
so you are reading code rather than remembering intentions.
