//! Taskbar model: which icons appear, what a click does and where the panel
//! sits on the screen.

use std::collections::BTreeMap;

use rustnt_settings::Settings;
use rustnt_wm::{Rect, WindowId, WindowManager};

use crate::error::ShellError;
use crate::pinned::PinnedApps;

/// One taskbar icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskbarItem {
    /// Application id.
    pub app_id: String,
    /// Whether the app is pinned.
    pub pinned: bool,
    /// Windows of the app on the current desktop, bottom of the stack first.
    pub windows: Vec<WindowId>,
    /// Whether the focused window belongs to this app.
    pub active: bool,
}

/// What a click on a taskbar icon should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickAction {
    /// The app has no window: start it.
    Launch {
        /// Application id.
        app_id: String,
    },
    /// Bring a window to the front.
    Focus(WindowId),
    /// Minimize the app's only window, which is already active.
    Minimize(WindowId),
}

/// Builds the icon list: pinned apps first in their pinned order, then other
/// running apps in the order their first window was opened. Only windows of
/// the current virtual desktop count.
pub fn taskbar_items(pinned: &PinnedApps, wm: &WindowManager) -> Vec<TaskbarItem> {
    let visible = wm.windows_on(wm.current_desktop());
    let focused_app = wm
        .focused()
        .and_then(|id| wm.window(id))
        .map(|window| window.app_id.as_str());

    let mut windows_by_app: BTreeMap<&str, Vec<WindowId>> = BTreeMap::new();
    for window in &visible {
        windows_by_app
            .entry(window.app_id.as_str())
            .or_default()
            .push(window.id);
    }

    // Opening order is stable while stacking order is not.
    let mut by_opening: Vec<_> = visible.iter().collect();
    by_opening.sort_by_key(|window| window.id);
    let mut running_unpinned: Vec<&str> = Vec::new();
    for window in by_opening {
        let app = window.app_id.as_str();
        if !pinned.contains(app) && !running_unpinned.contains(&app) {
            running_unpinned.push(app);
        }
    }

    let make = |app_id: &str, is_pinned: bool| TaskbarItem {
        app_id: app_id.to_string(),
        pinned: is_pinned,
        windows: windows_by_app.get(app_id).cloned().unwrap_or_default(),
        active: focused_app == Some(app_id),
    };
    pinned
        .ids()
        .iter()
        .map(|id| make(id, true))
        .chain(running_unpinned.into_iter().map(|id| make(id, false)))
        .collect()
}

/// Decides what clicking an icon does, like the Windows 11 taskbar:
/// no window launches, an inactive app comes to the front, the active app's
/// only window minimizes, and with several windows repeated clicks cycle.
pub fn click_action(item: &TaskbarItem) -> ClickAction {
    match (item.windows.as_slice(), item.active) {
        ([], _) => ClickAction::Launch {
            app_id: item.app_id.clone(),
        },
        ([only], true) => ClickAction::Minimize(*only),
        ([first, ..], true) => ClickAction::Focus(*first),
        ([.., top], false) => ClickAction::Focus(*top),
    }
}

/// Carries out a click. Returns the app id to launch when the action is
/// [`ClickAction::Launch`]; the caller starts the process.
pub fn apply_click(
    action: &ClickAction,
    wm: &mut WindowManager,
) -> Result<Option<String>, ShellError> {
    match action {
        ClickAction::Launch { app_id } => Ok(Some(app_id.clone())),
        ClickAction::Focus(id) => {
            wm.focus(*id)?;
            Ok(None)
        }
        ClickAction::Minimize(id) => {
            wm.minimize(*id)?;
            Ok(None)
        }
    }
}

/// Where the taskbar goes and what is left for windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelLayout {
    /// The taskbar rectangle.
    pub taskbar: Rect,
    /// The rest of the screen, to pass to [`WindowManager::set_work_area`].
    pub work_area: Rect,
}

/// Computes the taskbar placement from `taskbar.position` and
/// `taskbar.height`. The height is limited to half the screen.
pub fn panel_layout(settings: &Settings, screen: &Rect) -> PanelLayout {
    let wanted = settings.get_int("taskbar.height").unwrap_or(48).max(0) as u32;
    let height = wanted.min(screen.height / 2);
    let bar_on_top = settings.get_text("taskbar.position") == Some("top");

    let remaining = screen.height - height;
    if bar_on_top {
        PanelLayout {
            taskbar: Rect::new(screen.x, screen.y, screen.width, height),
            work_area: Rect::new(
                screen.x,
                screen.y.saturating_add(height as i32),
                screen.width,
                remaining,
            ),
        }
    } else {
        PanelLayout {
            taskbar: Rect::new(
                screen.x,
                screen.y.saturating_add(remaining as i32),
                screen.width,
                height,
            ),
            work_area: Rect::new(screen.x, screen.y, screen.width, remaining),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnt_settings::SettingValue;

    fn wm() -> WindowManager {
        WindowManager::new(Rect::new(0, 0, 1000, 700), 2)
    }

    fn open(wm: &mut WindowManager, app: &str) -> WindowId {
        wm.open(app, app, Rect::new(10, 10, 300, 200))
    }

    fn item<'a>(items: &'a [TaskbarItem], app: &str) -> &'a TaskbarItem {
        items
            .iter()
            .find(|item| item.app_id == app)
            .expect("item exists")
    }

    #[test]
    fn lists_pinned_then_running_apps() {
        let mut wm = wm();
        let pinned = PinnedApps::from_ids(["files", "terminal"]);
        let _terminal = open(&mut wm, "terminal");
        let _editor = open(&mut wm, "editor");
        let _calc = open(&mut wm, "calc");

        let items = taskbar_items(&pinned, &wm);
        let order: Vec<&str> = items.iter().map(|i| i.app_id.as_str()).collect();
        assert_eq!(order, vec!["files", "terminal", "editor", "calc"]);
        assert!(item(&items, "files").windows.is_empty());
        assert!(item(&items, "files").pinned);
        assert!(!item(&items, "editor").pinned);
        assert_eq!(item(&items, "terminal").windows.len(), 1);
    }

    #[test]
    fn icon_order_does_not_change_when_stacking_changes() {
        let mut wm = wm();
        let pinned = PinnedApps::new();
        let a = open(&mut wm, "a");
        let _b = open(&mut wm, "b");
        wm.focus(a).expect("focus");
        let order: Vec<String> = taskbar_items(&pinned, &wm)
            .into_iter()
            .map(|i| i.app_id)
            .collect();
        assert_eq!(order, vec!["a", "b"]);
    }

    #[test]
    fn marks_the_active_app_and_respects_the_current_desktop() {
        let mut wm = wm();
        let pinned = PinnedApps::new();
        let a = open(&mut wm, "a");
        let b = open(&mut wm, "b");
        wm.move_to_desktop(b, 1).expect("move");

        let items = taskbar_items(&pinned, &wm);
        assert_eq!(items.len(), 1, "windows of other desktops are not listed");
        assert!(item(&items, "a").active);

        wm.switch_desktop(1).expect("switch");
        let items = taskbar_items(&pinned, &wm);
        assert_eq!(items.len(), 1);
        assert_eq!(item(&items, "b").windows, vec![b]);
        assert_ne!(a, b);
    }

    #[test]
    fn click_behavior_matches_windows_11() {
        let mut wm = wm();
        let pinned = PinnedApps::from_ids(["files"]);

        // No window: launch.
        let items = taskbar_items(&pinned, &wm);
        let action = click_action(item(&items, "files"));
        assert_eq!(
            action,
            ClickAction::Launch {
                app_id: "files".to_string()
            }
        );
        assert_eq!(
            apply_click(&action, &mut wm).expect("apply"),
            Some("files".to_string())
        );

        // Inactive app: focus its window.
        let files = open(&mut wm, "files");
        let other = open(&mut wm, "other");
        assert_eq!(wm.focused(), Some(other));
        let items = taskbar_items(&pinned, &wm);
        let action = click_action(item(&items, "files"));
        assert_eq!(action, ClickAction::Focus(files));
        assert_eq!(apply_click(&action, &mut wm).expect("apply"), None);
        assert_eq!(wm.focused(), Some(files));

        // Active app with one window: minimize.
        let items = taskbar_items(&pinned, &wm);
        let action = click_action(item(&items, "files"));
        assert_eq!(action, ClickAction::Minimize(files));
        apply_click(&action, &mut wm).expect("apply");
        assert_eq!(wm.window(files).map(|w| w.minimized), Some(true));

        // Minimized app: a click restores it.
        let items = taskbar_items(&pinned, &wm);
        let action = click_action(item(&items, "files"));
        assert_eq!(action, ClickAction::Focus(files));
        apply_click(&action, &mut wm).expect("apply");
        assert_eq!(wm.focused(), Some(files));
    }

    #[test]
    fn repeated_clicks_cycle_through_an_apps_windows() {
        let mut wm = wm();
        let pinned = PinnedApps::new();
        let first = open(&mut wm, "term");
        let second = open(&mut wm, "term");
        assert_eq!(wm.focused(), Some(second));

        let items = taskbar_items(&pinned, &wm);
        let action = click_action(item(&items, "term"));
        assert_eq!(
            action,
            ClickAction::Focus(first),
            "active app with two windows cycles to the other"
        );
        apply_click(&action, &mut wm).expect("apply");
        assert_eq!(wm.focused(), Some(first));

        let items = taskbar_items(&pinned, &wm);
        assert_eq!(
            click_action(item(&items, "term")),
            ClickAction::Focus(second)
        );
    }

    #[test]
    fn stale_window_ids_are_reported() {
        let mut wm = wm();
        let id = open(&mut wm, "a");
        wm.close(id).expect("close");
        assert!(matches!(
            apply_click(&ClickAction::Focus(id), &mut wm),
            Err(ShellError::Wm(_))
        ));
    }

    #[test]
    fn panel_layout_follows_settings() {
        let screen = Rect::new(0, 0, 1920, 1080);
        let mut settings = Settings::with_defaults();

        let layout = panel_layout(&settings, &screen);
        assert_eq!(layout.taskbar, Rect::new(0, 1032, 1920, 48));
        assert_eq!(layout.work_area, Rect::new(0, 0, 1920, 1032));

        settings
            .set("taskbar.position", SettingValue::Text("top".into()))
            .expect("set");
        settings
            .set("taskbar.height", SettingValue::Int(64))
            .expect("set");
        let layout = panel_layout(&settings, &screen);
        assert_eq!(layout.taskbar, Rect::new(0, 0, 1920, 64));
        assert_eq!(layout.work_area, Rect::new(0, 64, 1920, 1016));
        assert!(!layout.taskbar.intersects(&layout.work_area));

        let tiny = Rect::new(0, 0, 400, 60);
        let layout = panel_layout(&settings, &tiny);
        assert_eq!(
            layout.taskbar.height, 30,
            "the bar never takes more than half the screen"
        );
    }
}
