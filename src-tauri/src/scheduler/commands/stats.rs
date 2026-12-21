use jiff::ZonedDateTime;
use tauri::{AppHandle, Emitter, Runtime};

use crate::stats;

use super::super::break_stats::BreakStats;
use super::super::screen_time::{persist_screen_time, rollover_if_new_day, ScreenTimeState};
use super::super::timers::local_today_string;
use super::super::types::BreakEvent;
use super::super::Scheduler;

/// In-session counters (taken / skipped / postponed). Reset on
/// every scheduler start.
#[tauri::command]
pub async fn get_break_stats(scheduler: tauri::State<'_, Scheduler>) -> Result<BreakStats, String> {
    Ok(scheduler.stats.lock().await.clone())
}

/// Zero out the in-session counters and emit `stats:changed`.
/// The persistent event log under `events.jsonl` is untouched —
/// `clear_event_log` does that.
#[tauri::command]
pub async fn reset_break_stats<R: Runtime>(
    app: AppHandle<R>,
    scheduler: tauri::State<'_, Scheduler>,
) -> Result<(), String> {
    // Snapshot under the lock so a concurrent `BreakStart` increment
    // can't slip in between the reset and the emit and ship a
    // post-reset count to the renderer (regression: the old code
    // dropped the guard, re-took it, and the racing writer could land
    // in the gap).
    let snapshot = reset_and_snapshot_break_stats(&scheduler).await;
    let _ = app.emit("stats:changed", &snapshot);
    Ok(())
}

/// Atomically replace the scheduler's in-session counters with their
/// default and return the snapshot the emit should ship. Extracted as
/// a separate helper so the lock-then-snapshot ordering can be tested
/// against a real concurrent writer.
async fn reset_and_snapshot_break_stats(scheduler: &Scheduler) -> BreakStats {
    reset_and_snapshot_break_stats_inner(&scheduler.stats).await
}

/// Pure-ish helper: zero the cell under the supplied mutex and return
/// a snapshot of the post-reset value, both atomic to outside writers.
/// Tested in isolation because `Scheduler` is not constructible in unit
/// tests (it spawns camera/video monitor threads at boot).
async fn reset_and_snapshot_break_stats_inner(
    stats: &tokio::sync::Mutex<BreakStats>,
) -> BreakStats {
    let mut guard = stats.lock().await;
    *guard = BreakStats::default();
    guard.clone()
}

/// Aggregate the persistent event log into a digest for the Insights
/// tab. `range` is `"week"` (default) or `"month"`. Reads `events.jsonl`
/// every call — small enough to be cheap, large enough that the
/// renderer should debounce range toggles.
#[tauri::command]
pub async fn get_stats_digest(
    scheduler: tauri::State<'_, Scheduler>,
    range: Option<String>,
) -> Result<stats::Digest, String> {
    let range = range.unwrap_or_else(|| "week".to_string());
    let events = stats::read_all(&scheduler.events_path);
    Ok(stats::compute_digest(&events, &range, ZonedDateTime::now()))
}

/// Serialise every persisted event as a CSV string. The renderer
/// hands the result to a Blob → download for "Export CSV" on Insights.
#[tauri::command]
pub async fn export_stats_csv(scheduler: tauri::State<'_, Scheduler>) -> Result<String, String> {
    let events = stats::read_all(&scheduler.events_path);
    Ok(stats::export_csv(&events))
}

/// Seconds since the last keyboard/mouse input, as the overlay's
/// typing-pause should see them. Used by the overlay to drive the
/// typing-pause feature: while the user is mid-keystroke the countdown
/// is paused.
///
/// A confidently-locked session reports a promoted idle instead of the
/// raw HID reading. While the screen is locked the HID idle counter can
/// stay pinned at zero (macOS with the lid shut but the Mac awake,
/// #425), which the raw value reports as "still typing" — so the overlay
/// keeps the break paused for the whole lock and never fires
/// `break_end`. The scheduler run loop already promotes idle this way
/// when locked (`run_loop::idle_secs_with_lock`); this is the equivalent
/// promotion for the typing-pause command.
#[tauri::command]
pub fn get_idle_secs() -> Result<u64, String> {
    let raw = super::super::idle::idle_secs()?;
    Ok(idle_secs_typing_pause(
        raw,
        super::super::session_lock::screen_locked(),
    ))
}

/// Idle floor reported while the session is locked. Comfortably above
/// the overlay's `TYPING_PAUSE_THRESHOLD_SECS` (2s, in
/// `src/views/break-overlay/types.ts`) so a locked screen whose HID idle
/// reads zero is never mistaken for active typing (#425).
const LOCKED_IDLE_FLOOR_SECS: u64 = 60;

/// Pure decision behind [`get_idle_secs`]: pass the raw HID idle through
/// untouched unless the OS confidently reports the session as locked, in
/// which case promote it to at least [`LOCKED_IDLE_FLOOR_SECS`]. `None`
/// (lock state unknown) trusts the raw reading, mirroring
/// `run_loop::idle_secs_with_lock`.
fn idle_secs_typing_pause(raw_idle_secs: u64, locked: Option<bool>) -> u64 {
    if matches!(locked, Some(true)) {
        raw_idle_secs.max(LOCKED_IDLE_FLOOR_SECS)
    } else {
        raw_idle_secs
    }
}

/// Today's accumulated screen time + the last-reminder marker.
/// Rolls over to a fresh day if local midnight has passed since the
/// last call.
#[tauri::command]
pub async fn get_screen_time(
    scheduler: tauri::State<'_, Scheduler>,
) -> Result<ScreenTimeState, String> {
    let today = local_today_string();
    let mut st = scheduler.screen_time.lock().await;
    if rollover_if_new_day(&mut st, &today) {
        persist_screen_time(&scheduler.screen_time_path, &st);
    }
    Ok(st.clone())
}

/// Delete the persistent `events.jsonl` log (the "Clear history"
/// button on Insights). In-session counters are unaffected. Emits
/// `stats:cleared` so the renderer can refresh.
#[tauri::command]
pub async fn clear_event_log<R: Runtime>(
    app: AppHandle<R>,
    scheduler: tauri::State<'_, Scheduler>,
) -> Result<(), String> {
    stats::clear_log(&scheduler.events_path, scheduler.logger.write_lock())
        .map_err(|e| e.to_string())?;
    let _ = app.emit("stats:cleared", ());
    Ok(())
}

/// Snapshot of the in-flight break event, or `None` between breaks.
/// Used by the overlay on cold-mount so it can re-render the right
/// state if the window was reloaded mid-break.
#[tauri::command]
pub fn get_current_break(
    scheduler: tauri::State<'_, Scheduler>,
) -> Result<Option<BreakEvent>, String> {
    Ok(super::super::lock_current_break(&scheduler.current_break).clone())
}

// `BreakStats` doesn't derive `PartialEq` in production (no consumer
// compares them outside tests). Add it under cfg(test) so the contention
// assertion in the test module can match against the default snapshot.
#[cfg(test)]
impl PartialEq for BreakStats {
    fn eq(&self, other: &Self) -> bool {
        self.taken == other.taken
            && self.skipped == other.skipped
            && self.postponed == other.postponed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::Mutex;

    use super::*;

    // Fix #4 regression: the old `reset_break_stats` dropped the guard
    // between writing the default and re-reading for the emit, so a
    // concurrent `BreakStart` increment landing in that gap would ship a
    // post-reset count to the renderer. The fixed helper holds the lock
    // across the snapshot. We assert that by racing a writer that grabs
    // the lock as soon as the resetter releases it: the emitted payload
    // must still show the reset state, and the writer's mutation must
    // land *after* the reset.
    #[tokio::test]
    async fn reset_and_snapshot_holds_lock_across_clone() {
        let stats = Arc::new(Mutex::new(BreakStats {
            taken: 5,
            skipped: 2,
            postponed: 1,
        }));

        let stats_writer = stats.clone();
        // Spin up a contender that wants to increment `taken` the
        // instant the lock becomes available.
        let writer = tokio::spawn(async move {
            let mut g = stats_writer.lock().await;
            g.taken = g.taken.saturating_add(1);
        });

        let snapshot = reset_and_snapshot_break_stats_inner(&stats).await;

        // The snapshot must be the post-reset state, regardless of when
        // the writer scheduled its increment.
        assert_eq!(snapshot.taken, 0, "emitted payload must reflect reset");
        assert_eq!(snapshot.skipped, 0);
        assert_eq!(snapshot.postponed, 0);

        // Let the writer run; it lands AFTER the reset's snapshot.
        writer.await.unwrap();
        let final_state = stats.lock().await.clone();
        assert_eq!(
            final_state.taken, 1,
            "writer's increment lands after the reset, not before"
        );
    }

    #[tokio::test]
    async fn reset_and_snapshot_under_repeated_contention() {
        // Stress-test the lock ordering: fire many resetters and writers
        // concurrently and confirm every emitted snapshot is the
        // zero-state. The bug would surface as some snapshots carrying
        // increments from racing writers.
        let stats = Arc::new(Mutex::new(BreakStats::default()));

        let mut writers = Vec::new();
        for _ in 0..20 {
            let s = stats.clone();
            writers.push(tokio::spawn(async move {
                tokio::time::sleep(Duration::from_micros(50)).await;
                let mut g = s.lock().await;
                g.taken = g.taken.saturating_add(1);
            }));
        }

        let mut resetters = Vec::new();
        for _ in 0..20 {
            let s = stats.clone();
            resetters.push(tokio::spawn(async move {
                reset_and_snapshot_break_stats_inner(&s).await
            }));
        }

        for r in resetters {
            let snap = r.await.unwrap();
            assert_eq!(
                snap,
                BreakStats::default(),
                "snapshot must always be the zero-state, never a partial increment",
            );
        }
        for w in writers {
            w.await.unwrap();
        }
    }

    // #425: a locked screen can pin the raw HID idle at zero (macOS lid
    // shut, Mac awake). The overlay's typing-pause treats idle below its
    // 2s threshold as active typing and freezes the break countdown, so
    // the raw value would keep a locked break paused forever and never
    // fire `break_end`. The command must promote idle while locked.
    #[test]
    fn locked_session_promotes_zero_idle_above_typing_threshold() {
        let promoted = idle_secs_typing_pause(0, Some(true));
        assert_eq!(promoted, LOCKED_IDLE_FLOOR_SECS);
        // The whole point: it must clear the overlay's 2s typing-pause
        // threshold so a locked screen is never read as typing.
        assert!(
            promoted >= 2,
            "locked idle must clear the typing-pause threshold"
        );
    }

    #[test]
    fn locked_session_keeps_higher_raw_idle() {
        // A genuinely long idle while locked is already past the floor;
        // the promotion must not shrink it.
        assert_eq!(idle_secs_typing_pause(600, Some(true)), 600);
    }

    #[test]
    fn unlocked_session_passes_raw_idle_through() {
        // The typing-pause must still engage for a real keystroke (idle
        // below the threshold) when the screen is unlocked.
        assert_eq!(idle_secs_typing_pause(0, Some(false)), 0);
        assert_eq!(idle_secs_typing_pause(5, Some(false)), 5);
    }

    #[test]
    fn unknown_lock_state_trusts_raw_idle() {
        // `None` means we couldn't read the lock state (e.g. Wayland);
        // trust the HID reading rather than falsely promoting, mirroring
        // `run_loop::idle_secs_with_lock`.
        assert_eq!(idle_secs_typing_pause(0, None), 0);
        assert_eq!(idle_secs_typing_pause(42, None), 42);
    }
}

// =====================================================================
// Integration-test rig: drives `reset_break_stats` and `clear_event_log`
// (now generic over `R: Runtime`) end-to-end so the AppHandle-emit
// branches are covered. The impl-level lock-ordering tests above stay
// the canonical source for race-condition coverage; these only verify
// the wrapper threads through and fires its event.
// =====================================================================
#[cfg(all(test, not(target_os = "windows")))]
mod rig_smoke_tests {
    use super::*;
    use crate::scheduler::Settings;
    use crate::test_support::mock_app_with_scheduler;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tauri::{Listener, Manager};

    #[tokio::test]
    async fn reset_break_stats_command_via_rig_emits_stats_changed() {
        let (_dir, app, sched) = mock_app_with_scheduler(Settings::default());
        // Pre-populate so the reset is observable.
        {
            let mut s = sched.stats.lock().await;
            s.taken = 3;
            s.skipped = 2;
        }

        let captured: Arc<std::sync::Mutex<Option<serde_json::Value>>> =
            Arc::new(std::sync::Mutex::new(None));
        {
            let captured = captured.clone();
            app.listen("stats:changed", move |event| {
                let v: serde_json::Value =
                    serde_json::from_str(event.payload()).expect("stats:changed payload is JSON");
                *captured.lock().unwrap() = Some(v);
            });
        }

        let state = app.state::<Scheduler>();
        reset_break_stats(app.handle().clone(), state)
            .await
            .expect("reset_break_stats succeeds");

        let emitted = captured
            .lock()
            .unwrap()
            .clone()
            .expect("stats:changed was emitted");
        assert_eq!(emitted["taken"], 0, "emit ships post-reset taken");
        assert_eq!(emitted["skipped"], 0, "emit ships post-reset skipped");
        assert_eq!(emitted["postponed"], 0);
        let live = sched.stats.lock().await;
        assert_eq!(live.taken, 0);
        assert_eq!(live.skipped, 0);
    }

    #[tokio::test]
    async fn clear_event_log_command_via_rig_emits_stats_cleared() {
        let (_dir, app, sched) = mock_app_with_scheduler(Settings::default());
        // Seed the log so clear has something to do (and verify the
        // file is gone after).
        std::fs::write(&sched.events_path, b"{\"type\":\"pause_start\"}\n").unwrap();

        let fired = Arc::new(AtomicUsize::new(0));
        {
            let fired = fired.clone();
            app.listen("stats:cleared", move |_event| {
                fired.fetch_add(1, Ordering::SeqCst);
            });
        }

        let state = app.state::<Scheduler>();
        clear_event_log(app.handle().clone(), state)
            .await
            .expect("clear_event_log succeeds");

        assert_eq!(fired.load(Ordering::SeqCst), 1, "stats:cleared fired once");
        // The log file is gone (or empty) after clear — `read_all`
        // tolerates both.
        let leftovers = crate::stats::read_all(&sched.events_path);
        assert!(leftovers.is_empty(), "event log emptied by clear");
    }
}
