//! Ordered lists of pinned applications, shared by the taskbar, the dock and
//! the start menu.

use crate::error::ShellError;

/// An ordered list of unique application ids.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PinnedApps {
    ids: Vec<String>,
}

impl PinnedApps {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a list from ids, dropping repeats after the first.
    pub fn from_ids<I, S>(ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut pinned = Self::new();
        for id in ids {
            pinned.pin(id.as_ref());
        }
        pinned
    }

    /// The ids in display order.
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// Returns true if the app is pinned.
    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|existing| existing == id)
    }

    /// Pins an app at the end. Returns false when it was already pinned.
    pub fn pin(&mut self, id: &str) -> bool {
        if self.contains(id) {
            return false;
        }
        self.ids.push(id.to_string());
        true
    }

    /// Unpins an app. Returns false when it was not pinned.
    pub fn unpin(&mut self, id: &str) -> bool {
        let before = self.ids.len();
        self.ids.retain(|existing| existing != id);
        self.ids.len() != before
    }

    /// Moves the item at `from` so it ends up at index `to`; this is the
    /// result of dragging an icon to a new slot.
    pub fn reorder(&mut self, from: usize, to: usize) -> Result<(), ShellError> {
        let len = self.ids.len();
        for index in [from, to] {
            if index >= len {
                return Err(ShellError::InvalidIndex { index, len });
            }
        }
        let id = self.ids.remove(from);
        self.ids.insert(to, id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_and_unpins_without_duplicates() {
        let mut pinned = PinnedApps::from_ids(["files", "terminal", "files"]);
        assert_eq!(pinned.ids(), ["files", "terminal"]);
        assert!(!pinned.pin("terminal"));
        assert!(pinned.pin("browser"));
        assert!(pinned.contains("browser"));
        assert!(pinned.unpin("files"));
        assert!(!pinned.unpin("files"));
        assert_eq!(pinned.ids(), ["terminal", "browser"]);
    }

    #[test]
    fn reorders_like_a_drag_and_drop() {
        let mut pinned = PinnedApps::from_ids(["a", "b", "c", "d"]);
        pinned.reorder(0, 2).expect("move right");
        assert_eq!(pinned.ids(), ["b", "c", "a", "d"]);
        pinned.reorder(3, 0).expect("move left");
        assert_eq!(pinned.ids(), ["d", "b", "c", "a"]);
        pinned.reorder(1, 1).expect("no-op");
        assert_eq!(pinned.ids(), ["d", "b", "c", "a"]);

        assert!(matches!(
            pinned.reorder(4, 0),
            Err(ShellError::InvalidIndex { index: 4, len: 4 })
        ));
        assert!(matches!(
            pinned.reorder(0, 9),
            Err(ShellError::InvalidIndex { .. })
        ));
        assert_eq!(
            pinned.ids(),
            ["d", "b", "c", "a"],
            "failed moves change nothing"
        );
    }
}
