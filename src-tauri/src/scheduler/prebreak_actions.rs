//! Postpone / Skip buttons on the pre-break notification (#1).
//!
//! The toast names an action type per break kind, so the id of a clicked
//! button carries both the verb and the kind. Clicks arrive on a plugin
//! background thread and are executed on the Tokio runtime through the same
//! AppHandle-free cores the hotkeys use.

use tauri::{AppHandle, Emitter, Runtime};

use super::types::{BreakKind, LastBreakInfo};
use super::Scheduler;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrebreakAction {
    Postpone,
    Skip,
}

/// The action type a pre-break toast for `kind` names, or `None` when the
/// toast gets no buttons (sleep prompts never postpone or skip).
pub fn action_type_for(kind: BreakKind) -> Option<&'static str> {
    match kind {
        BreakKind::Micro => Some("prebreak-micro"),
        BreakKind::Long => Some("prebreak-long"),
        BreakKind::Sleep => None,
    }
}

pub fn action_id(action: PrebreakAction, kind: BreakKind) -> String {
    let verb = match action {
        PrebreakAction::Postpone => "postpone",
        PrebreakAction::Skip => "skip",
    };
    let kind = match kind {
        BreakKind::Micro => "micro",
        BreakKind::Long => "long",
        BreakKind::Sleep => "sleep",
    };
    format!("{verb}:{kind}")
}

/// Inverse of [`action_id`]. Anything else (the plugin's `tap` for a click
/// on the toast body, or an id from another notification) is `None`.
pub fn parse_action_id(id: &str) -> Option<(PrebreakAction, BreakKind)> {
    let (verb, kind) = id.split_once(':')?;
    let action = match verb {
        "postpone" => PrebreakAction::Postpone,
        "skip" => PrebreakAction::Skip,
        _ => return None,
    };
    let kind = match kind {
        "micro" => BreakKind::Micro,
        "long" => BreakKind::Long,
        _ => return None,
    };
    Some((action, kind))
}

/// Apply a clicked button. Postpone pushes the upcoming break out by the
/// configured postpone length and counts toward escalation, exactly as the
/// overlay's Postpone does; Skip resets the interval. Both refuse under the
/// same settings as their overlay / hotkey counterparts and log the refusal.
// Only the mock-app rig calls this under test, and that rig is not
// compiled on Windows (see test_support.rs).
#[cfg_attr(all(test, target_os = "windows"), allow(dead_code))]
pub async fn execute<R: Runtime>(
    app: &AppHandle<R>,
    scheduler: &Scheduler,
    action: PrebreakAction,
    kind: BreakKind,
) {
    let outcome = match action {
        PrebreakAction::Postpone => super::postpone_break_impl(scheduler, kind)
            .await
            .map(|_| ()),
        PrebreakAction::Skip => super::skip_next_break_impl(scheduler, kind).await,
    };
    match outcome {
        Ok(()) => {
            let stats = scheduler.stats.lock().await.clone();
            let _ = app.emit("stats:changed", &stats);
            let _ = app.emit("last_break:changed", LastBreakInfo { kind: Some(kind) });
        }
        Err(e) => log::info!("prebreak notification: {action:?} {kind:?} refused: {e}"),
    }
}

#[cfg(not(test))]
pub fn register<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Manager;
    use tauri_plugin_notification::{Action, ActionType, NotificationExt};

    let action_types = [BreakKind::Micro, BreakKind::Long]
        .into_iter()
        .filter_map(|kind| {
            let id = action_type_for(kind)?;
            Some(
                ActionType::builder(id)
                    .actions(vec![
                        Action::builder(action_id(PrebreakAction::Postpone, kind), "Postpone")
                            .build(),
                        Action::builder(action_id(PrebreakAction::Skip, kind), "Skip").build(),
                    ])
                    .build(),
            )
        })
        .collect();
    if let Err(e) = app.notification().register_action_types(action_types) {
        log::warn!("prebreak notification: failed to register actions: {e}");
        return;
    }
    let handle = app.clone();
    let registered = app.notification().on_action(move |performed| {
        let Some((action, kind)) = parse_action_id(performed.action_id()) else {
            return;
        };
        let app = handle.clone();
        tauri::async_runtime::spawn(async move {
            let Some(scheduler) = app.try_state::<Scheduler>() else {
                return;
            };
            let scheduler = scheduler.inner().clone();
            execute(&app, &scheduler, action, kind).await;
        });
    });
    if let Err(e) = registered {
        log::warn!("prebreak notification: failed to listen for actions: {e}");
    }
}

#[cfg(test)]
pub fn register<R: Runtime>(_app: &AppHandle<R>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_ids_round_trip_for_micro_and_long() {
        for kind in [BreakKind::Micro, BreakKind::Long] {
            for action in [PrebreakAction::Postpone, PrebreakAction::Skip] {
                assert_eq!(
                    parse_action_id(&action_id(action, kind)),
                    Some((action, kind))
                );
            }
        }
    }

    #[test]
    fn foreign_and_sleep_ids_are_ignored() {
        assert_eq!(parse_action_id("tap"), None);
        assert_eq!(parse_action_id("postpone"), None);
        assert_eq!(parse_action_id("snooze:micro"), None);
        assert_eq!(
            parse_action_id(&action_id(PrebreakAction::Skip, BreakKind::Sleep)),
            None
        );
    }

    #[test]
    fn only_micro_and_long_toasts_get_buttons() {
        assert_eq!(action_type_for(BreakKind::Micro), Some("prebreak-micro"));
        assert_eq!(action_type_for(BreakKind::Long), Some("prebreak-long"));
        assert_eq!(action_type_for(BreakKind::Sleep), None);
    }

    // The mock-app rig is not compiled on Windows (see test_support.rs).
    #[cfg(not(target_os = "windows"))]
    mod rig {
        use super::*;
        use crate::scheduler::settings::Settings;
        use crate::test_support::mock_app_with_scheduler;

        #[tokio::test]
        async fn postpone_from_the_toast_counts_like_the_overlay_postpone() {
            let (_dir, app, sched) = mock_app_with_scheduler(Settings::default());
            execute(
                app.handle(),
                &sched,
                PrebreakAction::Postpone,
                BreakKind::Long,
            )
            .await;
            assert_eq!(sched.timers.lock().await.long_postpone_count, 1);
            assert_eq!(sched.stats.lock().await.postponed, 1);
        }

        #[tokio::test]
        async fn skip_from_the_toast_is_refused_in_strict_mode_without_panicking() {
            let settings = Settings {
                strict_mode: true,
                ..Settings::default()
            };
            let (_dir, app, sched) = mock_app_with_scheduler(settings);
            execute(app.handle(), &sched, PrebreakAction::Skip, BreakKind::Micro).await;
            assert_eq!(sched.stats.lock().await.skipped, 0);
            execute(app.handle(), &sched, PrebreakAction::Skip, BreakKind::Micro).await;
        }
    }
}
