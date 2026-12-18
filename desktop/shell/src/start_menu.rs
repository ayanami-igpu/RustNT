//! Start menu model: pinned apps, recently launched apps and all apps by
//! category.

use std::collections::BTreeMap;

use rustnt_launcher::{group_by_category, AppEntry};

use crate::pinned::PinnedApps;

/// How many recently launched apps are remembered.
pub const MAX_RECENT: usize = 8;

/// The start menu state.
#[derive(Debug, Clone, Default)]
pub struct StartMenu {
    pinned: PinnedApps,
    recent: Vec<String>,
}

/// What the start menu shows, resolved against the installed applications.
#[derive(Debug)]
pub struct StartMenuView<'a> {
    /// Pinned apps in pin order; ids of uninstalled apps are skipped.
    pub pinned: Vec<&'a AppEntry>,
    /// Recently launched apps, newest first; uninstalled apps are skipped.
    pub recent: Vec<&'a AppEntry>,
    /// Every app grouped by category.
    pub all_apps: BTreeMap<&'static str, Vec<&'a AppEntry>>,
}

impl StartMenu {
    /// Creates a start menu with the given pinned apps and no history.
    pub fn new(pinned: PinnedApps) -> Self {
        Self {
            pinned,
            recent: Vec::new(),
        }
    }

    /// The pinned list.
    pub fn pinned(&self) -> &PinnedApps {
        &self.pinned
    }

    /// The pinned list, for pinning, unpinning and reordering.
    pub fn pinned_mut(&mut self) -> &mut PinnedApps {
        &mut self.pinned
    }

    /// Recently launched app ids, newest first.
    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    /// Records a launch: the app moves to the front of the recent list.
    pub fn record_launch(&mut self, app_id: &str) {
        self.recent.retain(|existing| existing != app_id);
        self.recent.insert(0, app_id.to_string());
        self.recent.truncate(MAX_RECENT);
    }

    /// Resolves the menu against the installed applications.
    pub fn view<'a>(&self, apps: &'a [AppEntry]) -> StartMenuView<'a> {
        let find = |id: &String| apps.iter().find(|app| &app.id == id);
        StartMenuView {
            pinned: self.pinned.ids().iter().filter_map(find).collect(),
            recent: self.recent.iter().filter_map(find).collect(),
            all_apps: group_by_category(apps),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, categories: &[&str]) -> AppEntry {
        AppEntry {
            id: id.to_string(),
            name: id.to_uppercase(),
            comment: String::new(),
            exec: vec![id.to_string()],
            icon: None,
            categories: categories.iter().map(|c| c.to_string()).collect(),
            keywords: Vec::new(),
            terminal: false,
        }
    }

    fn apps() -> Vec<AppEntry> {
        vec![
            app("files", &["Utility"]),
            app("terminal", &["System"]),
            app("browser", &["Network"]),
        ]
    }

    #[test]
    fn recent_list_is_most_recent_first_without_repeats() {
        let mut menu = StartMenu::default();
        for id in ["a", "b", "c", "a"] {
            menu.record_launch(id);
        }
        assert_eq!(menu.recent(), ["a", "c", "b"]);
    }

    #[test]
    fn recent_list_is_capped() {
        let mut menu = StartMenu::default();
        for number in 0..20 {
            menu.record_launch(&format!("app{number}"));
        }
        assert_eq!(menu.recent().len(), MAX_RECENT);
        assert_eq!(menu.recent()[0], "app19");
    }

    #[test]
    fn view_resolves_ids_and_skips_uninstalled_apps() {
        let mut menu = StartMenu::new(PinnedApps::from_ids(["terminal", "gone", "files"]));
        menu.record_launch("browser");
        menu.record_launch("removed");

        let apps = apps();
        let view = menu.view(&apps);
        let pinned: Vec<&str> = view.pinned.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(pinned, vec!["terminal", "files"]);
        let recent: Vec<&str> = view.recent.iter().map(|app| app.id.as_str()).collect();
        assert_eq!(recent, vec!["browser"]);
        let groups: Vec<&str> = view.all_apps.keys().copied().collect();
        assert_eq!(groups, vec!["Internet", "System", "Utilities"]);
    }

    #[test]
    fn pinned_list_can_be_edited_through_the_menu() {
        let mut menu = StartMenu::default();
        assert!(menu.pinned_mut().pin("files"));
        assert!(menu.pinned().contains("files"));
    }
}
