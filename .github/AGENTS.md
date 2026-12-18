# Entracte — agent guide

Cross-platform break reminder app named after the theatre interval between acts. macOS, Windows, and Linux are all first-class targets — every feature is expected to work on all three, with platform-specific implementations behind a unified interface. Gaps (e.g. Linux DnD) are flagged in "Known gaps," not designed in.

## Stack

- **Frontend**: React 19 + TypeScript + Vite, lives in [src](../src/).
- **Backend**: Rust + Tauri 2 + Tokio, lives in [src-tauri](../src-tauri/).
- **Notable deps**: `jiff` (timestamps and local time; replaced the unmaintained `chrono`, RUSTSEC-2026-0543), `user-idle` (cross-platform idle), `tauri-plugin-notification`, `tauri-plugin-opener`. Windows-only: `winreg`, `windows-sys`.
- **License**: Apache-2.0.
- **Bundle id**: `io.drmowinckels.entracte`. Lib crate: `entracte_lib`. (History: `dev.mowinckel.entracte` → `app.entracte` → `io.drmowinckels.entracte`, the last rename happened pre-v0.0.1 in preparation for Homebrew submission. Pre-rename dev installs keep their data dir under the old id until the user migrates it manually.)

## Layout

```
src-tauri/src/
  lib.rs        Tauri builder, plugin registration, invoke handlers, Accessory activation policy
  main.rs       calls entracte_lib::run()
  scheduler.rs  Tokio loop, Settings struct, PauseState, fire_break/end_break, break commands
  camera.rs     Per-OS camera-in-use detection (macOS log stream, Windows registry, Linux /proc)
  dnd.rs        Per-OS Do Not Disturb detection (macOS assertions JSON, Windows WNF state)
  video.rs      Per-OS video-playback detection via display-sleep inhibitors
  tray.rs       Menu bar icon, Pause-for submenu, Resume item, listens to pause:changed
  config.rs     Atomic load/save of Settings JSON in app_config_dir
  screen_time_store.rs  Atomic JSON store for the daily active-screen-time counter (date, seconds, last_reminder)
  stats.rs      JSONL event logger + digest (by hour, 84-day heatmap, suppression counts) + CSV export
  updater.rs    Manual update check against GitHub releases (not auto-installing)
  diagnostics.rs  File-log dir resolution, tail reader, diagnostics report bundle for issue triage
  cli.rs        Argv parser + local commands (help, log) + IPC client wrapper + `--profile=` / `--colour=` flag dispatch
  ipc.rs        Local TCP server (127.0.0.1, port in `app_data_dir/ipc-port`) for status / profile / settings queries from the CLI
src/
  App.tsx                Window router (main vs overlay) via ?window= query
  main.tsx               React root
  error-boundary.tsx     Last-resort crash UI shared by both windows
  lib/                   Pure helpers (a11y, sounds, platform, time, color, ipc, …)
  views/
    break-overlay.tsx    The break window — countdown ring, hints, postpone/skip
    break-overlay.css
    break-overlay/       Hooks + types split out of the overlay component
      hooks/             use-break-state, use-countdown, use-focus-trap, …
      types.ts           BreakKind, BreakEvent, OverlaySettings, postpone state
      visual.ts          rgbFor, progressColor, prefers-* feature detection
    settings/            The preferences window
      index.tsx          Tab switcher + cross-cutting hooks
      types.ts           SchedulerSettings type (mirrors Rust Settings)
      constants.ts       TABS, OVERLAY_THEMES, SOUND_MODES, HOOK_EVENTS
      hooks/             One use* hook per IPC domain
      components/        InfoTip, Advanced, SoundControls, Rows, …
      tabs/              One component per tab (about/breaks/insights/…)
```

## Core concepts

**Scheduler tick** (1Hz) runs through a priority cascade in this order — first match wins, all others reset their timers:

1. **Pause state** — `PauseState::Running` vs `PausedUntil(Option<Instant>)` (`None` = indefinite). Auto-resumes when deadline expires and emits `pause:changed`.
2. **Bedtime window** — if active and current local time is inside, fires `BreakKind::Sleep` every `bedtime_interval_secs` (always enforceable, dedicated hint pool). An occurrence entered before the app launched, or in which the machine slept for an hour or more, stays quiet until the window is exited (`BreakTimers::bedtime_entered_away`, #61): waking at 07:00 inside a 22:00–09:00 window is the start of a session, not working late.
3. **Active hours** — if `work_window_enabled` and current local time is outside, skip.
4. **Do Not Disturb** — `dnd::is_active()` (macOS + Windows).
5. **Camera in use** — `camera_active` atomic, updated by a background monitor thread (all 3 OSes).
6. **Video playing** — `video_active` atomic, gated by `pause_during_video` (off by default). Proxies via display-sleep inhibitors: any media that asks the OS to keep the screen awake counts.
7. **Idle reset** — if user has been idle longer than `idle_reset_secs`, skip and reset.
8. **Micro / Long breaks** — fire when their interval elapses, if their per-type `*_enabled` flag is on. Pre-break notification fires `prebreak_notification_seconds` before each break (once per cycle, gated by `prebreak_notification_enabled`), with Postpone / Skip buttons wired through `scheduler::prebreak_actions` (action ids `postpone:micro` etc.; clicks run the same `*_impl` cores as the hotkeys).

**Break kinds**: `Micro` (eye/posture, ~20s), `Long` (multi-minute, undismissable by default), `Sleep` (bedtime, persistent).

**Pause from tray**: `Pause for…` submenu with seven options (15m/30m/1h/2h/4h/Until tomorrow 6am/Indefinitely). When paused, `Resume` enables and the submenu disables; reverse on resume. `pause:changed` event keeps preferences window in sync.

**Multi-monitor overlay**: routine step images show on the primary monitor's window only (`BreakEvent::image_window`, read by `showsStepImage`); the other overlays render the step text. `fire_break` enumerates monitors (or just primary if `cover_all_monitors` is off) and ensures one borderless `overlay-N` window per monitor, sized to that monitor's bounds. **Never use native fullscreen** on macOS — it forces a new Space per overlay and breaks multi-display coverage. Windows are reused across breaks; first creation gets a 200ms grace before emitting `break:start` so the React listener can register.

**Activation policy**: macOS uses `ActivationPolicy::Accessory` — no Dock icon, no app menu in the menu bar. Tray is the only entry point.

## Settings

All settings live in `scheduler::Settings`, exposed via `get_settings` / `update_settings` Tauri commands. Persisted via [config.rs](../src-tauri/src/config.rs) to `app_config_dir/settings.json` on every update (atomic write through a `.tmp` rename). Unknown / missing fields fall back to `Settings::default()` via `#[serde(default)]`, so adding fields is forward-compatible.

Pause state is persisted via [pause_store.rs](../src-tauri/src/pause_store.rs) so a "Pause indefinitely" survives an app restart. The snapshot stores a timed deadline as epoch seconds, and the run loop re-reads it on the first tick after a suspend (`pause::resync_after_suspend`): `Instant` does not advance while macOS sleeps, so the in-memory deadline would otherwise end late by the length of the sleep.

Helper components in [src/views/settings/components/rows.tsx](../src/views/settings/components/rows.tsx):

- `NumberRow`, `CheckboxRow`, `TimeRow` — labeled-row React components. Use them for every settings input so the form layout, disabled-state styling, and InfoTip wiring stay consistent.
- `CheckboxRow` accepts `onlyOn?: Platform[]` for OS-gated settings (e.g. `["macos", "windows"]`). When the current platform isn't in the list, the row is disabled and the label gets a `(macOS only)` / `(macOS/Windows only)` suffix — **don't hide the row**, the suffix is the discoverability cue.
- Platform comes from the [`usePlatform`](../src/lib/platform.ts) hook: synchronous UA-based guess on first render, upgrades to the Rust-resolved value once `get_platform` lands. Single shared cache across consumers.

## Per-OS detection

| Feature                     | macOS                                                                                          | Windows                                                 | Linux                                                                                   |
| --------------------------- | ---------------------------------------------------------------------------------------------- | ------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| DnD                         | `~/Library/DoNotDisturb/DB/Assertions.json` poll                                               | WNF `NtQueryWnfStateData` (state `0xA3BC1875_A3BC0875`) | GNOME `gsettings … show-banners` (inverted), else KDE `Inhibited` DBus prop via `gdbus` |
| Camera                      | `log stream` event-driven                                                                      | `HKCU\…\ConsentStore\webcam` poll (2s)                  | walk `/proc/<pid>/fd/*` for `/dev/video*` (2s)                                          |
| Idle                        | `user-idle` crate (CGEventSourceSeconds…)                                                      | `user-idle` (GetLastInputInfo)                          | `user-idle` X11; Wayland is unreliable                                                  |
| Video                       | `pmset -g assertions` `PreventUserIdleDisplaySleep` poll (2s)                                  | `powercfg /requests` DISPLAY section poll (2s)          | `systemd-inhibit --list` poll (2s), match WHAT == `idle`                                |
| Media pause (during breaks) | blind Play/Pause media key, gated on a display-wake assertion so it can't _start_ paused media | blind Play/Pause media key, same assertion gate         | MPRIS over `gdbus`: pause only players reporting `Playing`, resume exactly those        |

The Windows WNF state name is the part most likely to need empirical verification — if Focus Assist toggling doesn't pause breaks on a Windows build, that constant is the first thing to check.

**Parsers are cross-tested on every OS.** The pure string parsers behind each detector (`dnd::parse_assertions_active`, `camera::{classify_camera_line, app_is_active}`, `video::parse_{display_sleep_blocked,display_request,idle_inhibitor,active_window_id,net_wm_state_fullscreen}`) live at module level — outside the `#[cfg(target_os)]` blocks — with a `#[cfg_attr(not(target_os = "…"), allow(dead_code))]` on each. So the macOS dev machine compiles and unit-tests the Windows/Linux parsers too, not just its own. When adding a new per-OS signal, extract the parse step the same way and put its tests in the un-gated `mod tests`; keep only the genuinely OS-bound bits (the FFI/registry/`/proc`/command call and the absolute-path `*_BIN` consts) inside the gated modules.

## Conventions

- **No code comments** unless explaining a non-obvious workaround. Self-explanatory names instead.
- **No unused code**: deleted files don't leave behind re-exports or stub comments. Remove cleanly.
- **Logging**: use `log::{info, warn, error}` not `eprintln!` — the file logger is configured in `lib.rs`.
- **Concise responses**. Match the size of the answer to the size of the question.
- **R conventions** in the global CLAUDE.md don't apply here (this is Rust/TS), but the "minimal comments" rule does.
- **All three OSes are first-class.** New features must ship with a working implementation on macOS, Windows, **and** Linux — not "macOS now, Windows / Linux later". If a platform genuinely can't support a feature (e.g. tray text on Windows), the feature is opt-in everywhere AND the settings row is visibly disabled on the unsupported platform with a `(<platforms> only)` suffix. Document the gap in [Per-OS detection](#per-os-detection) and "Known gaps."
- **Per-OS detection lives in dedicated modules** (`camera.rs`, `dnd.rs`, `video.rs`) behind a single `is_active()` / `*_active` boolean. Scheduler logic must consume the unified surface, never branch on `cfg!(target_os = "…")` itself.
- **OS-only settings**: use the platform-array variant of `CheckboxRow`. Don't hide the row — disable it so users on other OSes know the feature exists.
- **Asset files in `src-tauri/icons/`**: the tray uses `trayIconTemplate.png` as a macOS template image (auto-tinted by AppKit). Don't replace it with a colored icon.
- **Branding**: theatre theme. The product name "Entracte" means the interval between acts. Tray uses a stage-arch glyph. **Brand accent** is the logo teal `#2e545c` ([logo.svg](../docs/img/logo.svg)). Light mode uses it directly for accents; dark mode keeps `#2e545c` for filled buttons but uses a lightened sibling `#7ab0bc` for tab underlines / focus borders / range thumbs where the deep teal would disappear. Hover variant: `#3d6a73`. Countdown ring starts at `#7ab0bc` and morphs to warning orange `#f7693a` as time runs out.
- **Light/dark mode**: Settings window respects `prefers-color-scheme` via CSS variables on `:root` (dark default, light override). `color-scheme: light dark` is set so native controls (spinners, time picker, scrollbars) follow suit. The break overlay is deliberately always dark — its colour is the user-chosen Appearance theme, independent of system mode.
- **Accessibility is a first-class surface, not a supporter feature.** Every interactive widget needs a keyboard path and a screen-reader path; new tabs / nav / dialogs follow the W3C APG patterns (the Settings shell uses [`useRovingTabList`](../src/views/settings/hooks/use-roving-tab-list.ts) for the Tabs pattern). The renderer's AT contract lives in [`docs/developer/architecture-internals.md`](../docs/developer/architecture-internals.md) under "Accessibility contract" — touch the contract there in the same PR that changes the implementation. `npm run audit:a11y` runs axe against every Settings tab × scheme and the break overlay, and is hard-fail in CI.
- **In-app keyboard shortcuts get `aria-keyshortcuts`; global-hotkey defaults avoid the VoiceOver modifier.** Surface any in-app shortcut on the control it activates via `aria-keyshortcuts` (e.g. the overlay's Skip carries `aria-keyshortcuts="Escape"`). The System-tab global hotkeys are OS-level and off by default — Entracte ships no pre-bound chord. If you ever add a default or example accelerator, **don't use `Ctrl+Option`**: that's VoiceOver's default modifier ("VO keys") on macOS and the chord would be swallowed before it reached the app. The example placeholder `CmdOrCtrl+Alt+P` resolves to `Cmd+Option` on macOS and is safe.

## Build / dev

```sh
npm run tauri dev    # full app, hot reload on TS + Rust changes
npm run build        # TS + Vite frontend build
cargo check --manifest-path src-tauri/Cargo.toml   # Rust-only sanity check
```

The Rust dev profile rebuilds in ~5–15s incrementally; a clean build takes ~2 minutes. Don't `cargo clean` casually.

## Testing

```sh
npm test                                                     # vitest, frontend
npm run coverage                                             # vitest with v8 coverage (writes coverage/lcov.info)
npm run audit:a11y                                           # axe-core + console-error gate, every tab × light/dark + overlay
cargo test --manifest-path src-tauri/Cargo.toml --lib        # Rust unit tests
cargo fmt --manifest-path src-tauri/Cargo.toml --check       # formatting gate
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

**Frontend test scope:**

- Pure helpers and hooks live in [src/lib/](../src/lib/); test them here.
- Component tests via `@testing-library/react` are encouraged when they catch a real regression (IPC commands dispatching, accessible-tree exposure, keyboard handling, platform gating). Snapshot tests that lock the current value rather than the contract are not.
- `src/test-setup.ts` runs `cleanup()` after every test; happy-dom is the default environment.

**Rust test conventions:** `#[cfg(test)] mod tests` at the bottom of the module it tests. Keep tests on pure functions (`in_window`, `seconds_until_tomorrow_morning`, default sanity). Anything that needs a real `AppHandle` belongs in an integration test (none yet), not a unit test.

**The hint-rotate-clamp shape of bug:** if a field uses `0` as a sentinel meaning "disabled," `normalize()` / `clamp()` must use `.min(N)` not `.clamp(1, N)`. The latter bumps 0 → 1 and silently re-enables the feature for users who turned it off. See `clamp_keeps_zero_*_as_disabled` tests in [settings.rs](../src-tauri/src/scheduler/settings.rs).

## Branch / PR workflow

- Branch off `main` for every change. PRs land via **Squash & merge**.
- **Branch naming** uses one of these prefixes (any further `/`-separated segments are free-form):
  - `feat/...` — new user-visible behaviour or settings
  - `fix/...` — bug fixes
  - `refactor/...` — code restructuring with no behaviour change
  - `docs/...` — docs / AGENTS.md / CONTRIBUTING.md / docstrings only
  - `chore/...` — CI, tooling, dependency bumps, repo housekeeping
- **Tests ship with the code, in the same PR — no exceptions for "follow-up coverage."** Coverage has slipped in the past because tests were deferred and then never landed. The bar:
  - **Every new function, method, branch, command wrapper, and event handler needs at least one test that exercises it.** Name the test in the PR body alongside the symbol it covers.
  - **Modifying an existing function counts as new code** if it adds a branch, changes a return shape, or changes a side-effect. Add or update the matching test in the same PR.
  - **The test fails before the change and passes after.** Prefer that pattern; it proves the test actually exercises the new path. Tests that pass against both versions of the code aren't covering the change.
  - **"Untestable in isolation" is a specific claim, not an escape hatch.** Acceptable forms: "this rewires the `tauri::Builder` plugin list at startup," "this is a thin wrapper around `pmset -g assertions` with no logic to mock." Restructure the code so the testable core lives in an `*_impl` / pure-function helper before declaring something untestable.
  - **Pure-docs and pure-chore PRs are exempt.** Everything else — `feat/`, `fix/`, `refactor/` — needs the tests.
- **If you find yourself adding a `#[cfg(test)]` test fixture (e.g. `Scheduler::for_test`), the same PR must also include at least one test that uses it.** A fixture without a consumer is dead code.
- **Patch coverage target is 100%.** Codecov fails the PR if any new line is uncovered. First instinct: restructure so the line is reachable from a test (the `*_impl` / pure-function pattern) — e.g. the per-OS detectors split their parse step into a pure, un-gated helper that's unit-tested on every OS, leaving only the thin "shell out to the OS command and hand its stdout to the parser" call site uncovered. **Note:** `cargo-llvm-cov` (our coverage tool) does **not** honor lcov's `LCOV_EXCL_LINE` / `LCOV_EXCL_START` comments — that's a geninfo feature. To genuinely exclude a function, use `#[cfg_attr(coverage_nightly, coverage(off))]` (requires the crate-root `#![cfg_attr(coverage_nightly, feature(coverage_attribute))]` and running coverage on nightly). For the handful of per-OS call sites that can't run in headless CI (no live `systemd-inhibit`/`gsettings`/`gdbus`/`pmset`/`powercfg`/registry), the current practice is an **admin bypass** of `codecov/patch` on that PR — the lines are unreachable in CI by construction, which is exactly the sanctioned bypass case. Don't lower the codecov target to ease a PR through.
- **Every PR names its risk tier.** The template's `## Risk` section carries a `Tier: T0|T1|T2` line classified from [RISK_TIERS.md](RISK_TIERS.md), and `## How to revert` follows [ROLLBACK.md](ROLLBACK.md). The `risk` job in `audit.yml` fails a PR without the tier line. Reviewers, human or agent, read [.review/REVIEW.md](../.review/REVIEW.md) for what counts as a failure in this repo.
- **PR descriptions list verification steps, not a "Test plan" header.** Don't include unchecked test-plan checkboxes for a reviewer to walk through — that's CI's job. Use the body to record what you actually ran (`cargo test --lib`, `npm run audit:a11y`, manual UI walk on macOS), what changed at a high level, and any platforms you couldn't test on. If a reviewer needs to do something to validate the PR, name it directly ("please trigger a long break on Windows to confirm the resize lock") rather than dressing it up as a checklist.
- Keep PRs focused — one logical change per PR. Multiple unrelated cleanups in one PR are harder to review and harder to revert.
- Don't force-push to `main`. Force-pushing to your own feature branch during review is fine.

## Audit infrastructure

Audits run in CI but every one is invokable locally. Configs live in [.github/audit/](audit/) (TS-side) and [src-tauri/deny.toml](../src-tauri/deny.toml) (Rust-side).

| Audit                                    | Command                        | Tool                 | Hard-fail or advisory? |
| ---------------------------------------- | ------------------------------ | -------------------- | ---------------------- |
| Unused TS exports / deps                 | `npm run audit:knip`           | knip                 | hard                   |
| Spell check `*.md`, `*.ts*`, `.github/`  | `npm run audit:spell`          | cspell               | hard                   |
| JS bundle size budget                    | `npm run audit:size`           | size-limit           | hard                   |
| Accessibility (axe + console-error gate) | `npm run audit:a11y`           | puppeteer + axe-core | hard                   |
| Rust licenses + CVEs + dupes             | `npm run audit:rust`           | cargo-deny           | advisory               |
| Broken links in `*.md`                   | `npm run audit:links`          | lychee               | hard                   |
| Workflow `run:` shell syntax             | `npm run audit:workflow-shell` | `bash -n`            | hard                   |
| npm CVEs                                 | `npm audit --audit-level=high` | npm                  | advisory               |

The `audit` CI job runs the always-hard-fail ones (knip / cspell / size-limit / a11y). The `advisory` job runs cargo-deny + lychee + npm audit with `continue-on-error: true` per-step so all three reports reach the sticky PR comment via `marocchino/sticky-pull-request-comment` — but a final step re-surfaces the lychee outcome as a job failure, so lychee breakage blocks merges.

**knip warnings vs errors:** unused exports / types / duplicates are configured as `warn` (reported but exit-0) since legitimate API surface and parity-test-referenced types would otherwise force noisy ignores. Genuinely unused dependencies are still hard-fail.

**Every gate must prove it analysed something.** A gate that analyses _nothing_ used to exit 0, which is the worst direction to be wrong in: the step is green, you believe the check ran, and the problem surfaces later or never. It happened twice in one day — `audit:spell` reported "Files checked: 0" from a worktree under `.claude/worktrees/`, and `audit:knip` downgraded "no project files matched" to a configuration _hint_ (#368). Both came from glob and path resolution.

[`scripts/audit-gates.mjs`](../scripts/audit-gates.mjs) is the inventory: every gate declares either a **count floor** (parsed from the tool's own "files checked" output by [`scripts/audit-nonvacuous.mjs`](../scripts/audit-nonvacuous.mjs)), a **native flag** that makes the tool itself fail on an empty run (knip's `--treat-config-hints-as-errors`), or an **exemption with a stated reason**. `src/test-fixtures/audit-gates.test.ts` asserts every `audit:*` script appears there, so a new gate cannot be added without answering the question.

A wrapped gate is two scripts: `audit:<gate>` runs the wrapper, `audit:<gate>:run` holds the real command. Keep the command in `:run` — moving it into the wrapper hides the binary from knip, which then reports the tool's own devDependency as unused. Floors are deliberately loose (`150` files against a real 207) so routine file churn does not move them; lower one only when the shrink is real.

**cspell scope, and the dot-directory trap.** A `**/`-prefixed glob does not descend into dot-directories, so `**/*.md` never reached `.github/AGENTS.md` or any workflow YAML — a whole tree of contributor-facing prose went unchecked (#365). The `.github` tree gets its own anchored glob for that reason, and `cspell-config.test.ts` pins the anchor so folding it back under `**/` cannot silently drop it again. Rust, TOML and JSON stay out of scope deliberately: they contribute ~290 issues that are almost entirely Windows FFI constants (`CLSCTX`, `HMONITOR`), errno names and crate identifiers, and every new platform shim would add more.

Note cspell **replaces** the config's `files` with a CLI glob rather than intersecting the two, so `audit:spell:run`'s globs — not `.github/audit/cspell.json` — decide the real scope. `files` only applies when no glob is passed. Widening coverage means editing both; the drift test enforces that.

**cspell project dictionary:** [`.github/audit/cspell/project-words.txt`](audit/cspell/project-words.txt) — add new words alphabetically-ish under a relevant comment if you can.

**lychee scope:** in-repo GitHub URLs (`github.com/drmowinckels/entracte/{blob,tree,issues,pull,commit}/…`) are excluded in [`.github/audit/lychee.toml`](audit/lychee.toml) because they only resolve after the referencing commit lands on `main` — checking them on PR runs would 404 every time the PR adds a link to the repo. Broken in-repo links surface as 404s in the rendered docs anyway.

## CI / deployment

The main workflows in [.github/workflows/](workflows/):

- **[ci.yml](workflows/ci.yml)** — runs on every push / PR. Four jobs in parallel:
  - **frontend** (ubuntu): `tsc --noEmit`, `npm run coverage`, `npm run build`, `audit:a11y`. Uploads `coverage/lcov.info` to Codecov with flag `frontend`.
  - **rust** (macOS + ubuntu + windows matrix): `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`. Ubuntu also runs `cargo llvm-cov` and uploads `src-tauri/lcov.info` to Codecov with flag `rust`, plus `cargo doc -D warnings` (catches broken intra-doc links).
  - **audit** (ubuntu, hard-fail): knip + cspell + size-limit.
  - **advisory** (ubuntu): cargo-deny + lychee + npm audit, results posted as a sticky PR comment. Step-level `continue-on-error: true` keeps the comment posting even when an audit fails; a final step re-fails the job on lychee breakage so broken links block merges.
- **[docs.yml](workflows/docs.yml)** — runs on push to `main` when `docs/**`, `src/**`, `src-tauri/**`, or `.config/typedoc/**` change. Builds the VitePress site + rustdoc + TypeDoc, deploys to GitHub Pages.
- **[docs-preview.yml](workflows/docs-preview.yml)** — runs on `pull_request` against the same path set. Mirrors the production docs build and pushes the result to Netlify as a per-PR preview, then sticky-comments the URL on the PR. Requires `NETLIFY_AUTH_TOKEN` (user token) and `NETLIFY_SITE_ID` (per-site) repo secrets. Skips fork PRs (no secret access). Production deploys stay on GitHub Pages via `docs.yml` — Netlify is preview-only.
- **[release.yml](workflows/release.yml)** — runs on `v*` tag push (or `workflow_dispatch`). Full bundle via `tauri-action` across all platforms, creates a draft GitHub release. It stays in `ci.yml`'s `paths-ignore`, so editing it does not run the test matrix — but `src/test-fixtures/scoop-manifest.test.ts` reads it to pin the portable-zip asset name, which is why `audit.yml` (no path filter) runs that test too.
- **[bump-scoop.yml](workflows/bump-scoop.yml)** — runs on `release: published` and commits `bucket/entracte.json` straight to `main`. (The Homebrew cask moved to [`drmowinckels/homebrew-tap`](https://github.com/drmowinckels/homebrew-tap), which polls this repo instead, so there is no `bump-cask.yml` here any more.) Actions cannot open PRs on this repo (`can_approve_pull_request_reviews` is off — see #349), so it ends with an `if: failure()` step that files or comments on an issue; nothing downstream would otherwise notice a red run. Stable releases only.

Codecov targets: project + patch, both `informational: true` (no merge block on coverage drops) — see [.github/codecov.yml](codecov.yml).

### Cutting a release

```sh
git tag v0.1.0
git push origin v0.1.0
```

The release workflow:

1. Builds aarch64 + x86_64 macOS, ubuntu, windows.
2. Signs (if signing secrets are present — see below; without them, the build still produces unsigned artifacts).
3. Attaches every artifact to a draft GitHub release named `Entracte v0.1.0`.
4. Review the draft, edit notes, publish.

### Signing secrets (repo settings → Secrets)

Configure these to enable signed/notarized builds. The workflow runs without them and produces unsigned artifacts, which trigger Gatekeeper / SmartScreen warnings.

- **macOS**: `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password), `APPLE_TEAM_ID`. See Tauri's [code-signing docs](https://v2.tauri.app/distribute/sign/macos/) for generating the cert.
- **Auto-update (any OS)**: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Generated with `npx @tauri-apps/cli signer generate`.
- **Windows**: not configured yet. Azure Trusted Signing is the cheapest credible option; will likely need a separate Azure-flavoured step in the workflow.

## Known gaps / next moves

- **Auto-installing updater**: [updater.rs](../src-tauri/src/updater.rs) is a manual GitHub-releases version check, not the Tauri auto-updater plugin. Notarization (macOS) and signed-updater wiring is the remaining work.
- **Linux DnD**: implemented for GNOME (`gsettings get org.gnome.desktop.notifications show-banners`, inverted) and KDE (the `Inhibited` DBus property on `org.freedesktop.Notifications`, read via `gdbus`). Other desktops fall through to "off" — no portable cross-DE DnD signal exists, so they fail safe. Both probes shell out and feed pure parsers (`parse_gnome_show_banners_dnd`, `parse_kde_inhibited`) that are unit-tested on every OS.
- **Wayland idle detection**: known flaky; X11-only Linux support may be the practical limit short-term.
- **Media pause on macOS/Windows** (`pause_media_during_breaks`): there is no portable way to enumerate players or read playback state, so the pause is a blind system Play/Pause media key. To avoid _starting_ media the user had paused (#104), it only fires when a display-wake assertion says something is likely playing (`media::media_key_pause_allowed`), and resume only reverses a toggle we ourselves sent (`media::media_key_resume_allowed`) — it never blindly hits the key on break end. It can still target the wrong player; the Settings row carries a warning InfoTip on these OSes. Linux (MPRIS) is precise and unaffected. The pause/resume path runs only from the overlay `fire_break`, never from the pre-break notification.

## Things that have bitten me

- **Tauri 2 build cache** keys on the absolute path. Moving the repo invalidates `target/`; wipe it if you see "failed to read plugin permissions" errors referencing an old path.
- **macOS transparent windows** require `macOSPrivateApi: true` in `tauri.conf.json` AND the `macos-private-api` feature on the `tauri` crate. Both. This precludes Mac App Store distribution, but is fine for notarized indie release.
- **CSS bleed between webviews**: both windows share one Vite bundle, so a `:root { background }` in one file overrides the other. Scope styles per-view and set body styles via JS in [App.tsx](../src/App.tsx) when the overlay window loads.
- **Event ordering on first break**: dynamically-created overlay windows haven't mounted their React listeners when `break:start` fires synchronously. `fire_break` adds a 200ms async delay only when it created a new window this cycle.
- **macOS native fullscreen** opens a Space per window. Never set `fullscreen: true` on the overlay; size + position manually instead.
- **`clamp(1, N)` on a 0-is-disabled setting** silently re-enables the feature on every config reload. Use `.min(N)` and add a `clamp_keeps_zero_*_as_disabled` regression test next to the impl.
- **Audio playback in tests** needs `vi.stubGlobal("Audio", FakeClass)`. Vite's lazy URL loader (`import.meta.glob`) resolves across macrotasks, not microtasks — polling for `lastAudio` with `await Promise.resolve()` won't trip the constructor; use `setTimeout(_, 1)` instead.
- **`BreakSound` / `BreakSoundMode` duplication**: the canonical types live in [src/lib/break-sound.ts](../src/lib/break-sound.ts); the per-feature `types.ts` files re-export them. Don't re-declare the unions — the IPC parity test in `ipc-parity.test.ts` will catch divergence between Rust and TS shapes, but textual duplication still bites.

## File-organisation conventions

- **Tool configs that aren't conventional at the root** live in `.github/audit/` (knip, cspell, lychee) and `.config/typedoc/` (typedoc.json + theme). Root stays for npm / Vite / TypeScript / Tauri configs only.
- **`deny.toml` is the exception** — cargo-deny resolves relative to its directory, so it lives next to `Cargo.toml` in `src-tauri/`.
- **size-limit config** is inlined in `package.json#size-limit` rather than a top-level `.size-limit.json`.
- **`docs/HOOKS.md`** holds the threat model for the user-supplied shell-hooks feature; the doc-comment in [hooks.rs](../src-tauri/src/hooks.rs) links to it.
- **Quarto-rendered README** (`README.html` + `README_files/`) is gitignored. Regenerate locally if you need the HTML version.
