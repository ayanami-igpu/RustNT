//! Notification center.
//!
//! Timestamps are supplied by the caller (seconds since the Unix epoch) so
//! behavior is deterministic and testable.

use std::collections::{BTreeMap, VecDeque};

use crate::error::ShellError;

/// How urgent a notification is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    /// Background information.
    Low,
    /// Ordinary notification.
    Normal,
    /// Needs attention; shown even in do-not-disturb mode.
    Critical,
}

/// A notification in the center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// Unique id; never reused.
    pub id: u64,
    /// Application that sent it.
    pub app_id: String,
    /// Short title.
    pub summary: String,
    /// Longer text.
    pub body: String,
    /// Urgency.
    pub urgency: Urgency,
    /// Seconds since the Unix epoch when it was posted.
    pub timestamp: u64,
    /// Whether the user has seen it.
    pub read: bool,
}

/// How a new notification should be presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Show a popup now.
    Popup(u64),
    /// Store it in the center without a popup.
    Silent(u64),
}

/// Stores notifications, newest last, up to a capacity.
#[derive(Debug, Clone)]
pub struct NotificationCenter {
    items: VecDeque<Notification>,
    next_id: u64,
    capacity: usize,
    do_not_disturb: bool,
}

impl NotificationCenter {
    /// Creates a center that keeps at most `capacity` notifications (at least
    /// one); the oldest are dropped first.
    pub fn new(capacity: usize) -> Self {
        Self {
            items: VecDeque::new(),
            next_id: 1,
            capacity: capacity.max(1),
            do_not_disturb: false,
        }
    }

    /// Turns do-not-disturb on or off.
    pub fn set_do_not_disturb(&mut self, enabled: bool) {
        self.do_not_disturb = enabled;
    }

    /// Whether do-not-disturb is on.
    pub fn do_not_disturb(&self) -> bool {
        self.do_not_disturb
    }

    /// Adds a notification. In do-not-disturb mode everything except
    /// critical notifications is delivered silently.
    pub fn post(
        &mut self,
        app_id: &str,
        summary: &str,
        body: &str,
        urgency: Urgency,
        timestamp: u64,
    ) -> Delivery {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push_back(Notification {
            id,
            app_id: app_id.to_string(),
            summary: summary.to_string(),
            body: body.to_string(),
            urgency,
            timestamp,
            read: false,
        });
        while self.items.len() > self.capacity {
            self.items.pop_front();
        }
        if self.do_not_disturb && urgency != Urgency::Critical {
            Delivery::Silent(id)
        } else {
            Delivery::Popup(id)
        }
    }

    /// Looks up a notification.
    pub fn get(&self, id: u64) -> Option<&Notification> {
        self.items.iter().find(|item| item.id == id)
    }

    /// All notifications, newest first.
    pub fn all(&self) -> impl Iterator<Item = &Notification> {
        self.items.iter().rev()
    }

    /// Number of stored notifications.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns true if the center is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Number of unread notifications.
    pub fn unread_count(&self) -> usize {
        self.items.iter().filter(|item| !item.read).count()
    }

    /// Notifications grouped by app, newest first inside each group.
    pub fn grouped(&self) -> BTreeMap<&str, Vec<&Notification>> {
        let mut groups: BTreeMap<&str, Vec<&Notification>> = BTreeMap::new();
        for item in self.all() {
            groups.entry(item.app_id.as_str()).or_default().push(item);
        }
        groups
    }

    /// Marks one notification as read.
    pub fn mark_read(&mut self, id: u64) -> Result<(), ShellError> {
        self.items
            .iter_mut()
            .find(|item| item.id == id)
            .ok_or(ShellError::UnknownNotification(id))?
            .read = true;
        Ok(())
    }

    /// Marks everything as read.
    pub fn mark_all_read(&mut self) {
        for item in &mut self.items {
            item.read = true;
        }
    }

    /// Removes one notification and returns it.
    pub fn dismiss(&mut self, id: u64) -> Result<Notification, ShellError> {
        let position = self
            .items
            .iter()
            .position(|item| item.id == id)
            .ok_or(ShellError::UnknownNotification(id))?;
        self.items
            .remove(position)
            .ok_or(ShellError::UnknownNotification(id))
    }

    /// Removes every notification of one app; returns how many were removed.
    pub fn clear_app(&mut self, app_id: &str) -> usize {
        let before = self.items.len();
        self.items.retain(|item| item.app_id != app_id);
        before - self.items.len()
    }

    /// Removes everything; returns how many were removed.
    pub fn clear_all(&mut self) -> usize {
        let removed = self.items.len();
        self.items.clear();
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(center: &mut NotificationCenter, app: &str, summary: &str, urgency: Urgency) -> u64 {
        match center.post(app, summary, "", urgency, 1000) {
            Delivery::Popup(id) | Delivery::Silent(id) => id,
        }
    }

    #[test]
    fn posts_and_lists_newest_first() {
        let mut center = NotificationCenter::new(10);
        let first = post(&mut center, "mail", "one", Urgency::Normal);
        let second = post(&mut center, "chat", "two", Urgency::Low);
        assert_ne!(first, second);
        let order: Vec<&str> = center.all().map(|n| n.summary.as_str()).collect();
        assert_eq!(order, vec!["two", "one"]);
        assert_eq!(center.unread_count(), 2);
        assert_eq!(center.get(first).map(|n| n.app_id.as_str()), Some("mail"));
    }

    #[test]
    fn do_not_disturb_silences_all_but_critical() {
        let mut center = NotificationCenter::new(10);
        assert!(matches!(
            center.post("a", "s", "b", Urgency::Normal, 1),
            Delivery::Popup(_)
        ));
        center.set_do_not_disturb(true);
        assert!(center.do_not_disturb());
        assert!(matches!(
            center.post("a", "s", "b", Urgency::Normal, 2),
            Delivery::Silent(_)
        ));
        assert!(matches!(
            center.post("a", "s", "b", Urgency::Low, 3),
            Delivery::Silent(_)
        ));
        assert!(matches!(
            center.post("a", "s", "b", Urgency::Critical, 4),
            Delivery::Popup(_)
        ));
        assert_eq!(center.len(), 4, "silent notifications are still stored");
        center.set_do_not_disturb(false);
        assert!(matches!(
            center.post("a", "s", "b", Urgency::Normal, 5),
            Delivery::Popup(_)
        ));
    }

    #[test]
    fn capacity_drops_the_oldest_and_ids_are_not_reused() {
        let mut center = NotificationCenter::new(2);
        let first = post(&mut center, "a", "1", Urgency::Normal);
        let second = post(&mut center, "a", "2", Urgency::Normal);
        let third = post(&mut center, "a", "3", Urgency::Normal);
        assert_eq!(center.len(), 2);
        assert!(center.get(first).is_none());
        assert!(center.get(second).is_some() && center.get(third).is_some());
        assert!(third > second && second > first);
        assert_eq!(NotificationCenter::new(0).capacity, 1);
    }

    #[test]
    fn read_state_and_dismissal() {
        let mut center = NotificationCenter::new(10);
        let a = post(&mut center, "a", "1", Urgency::Normal);
        let b = post(&mut center, "a", "2", Urgency::Normal);
        center.mark_read(a).expect("mark");
        assert_eq!(center.unread_count(), 1);
        center.mark_all_read();
        assert_eq!(center.unread_count(), 0);

        let dismissed = center.dismiss(b).expect("dismiss");
        assert_eq!(dismissed.summary, "2");
        assert!(matches!(
            center.dismiss(b),
            Err(ShellError::UnknownNotification(_))
        ));
        assert!(matches!(
            center.mark_read(999),
            Err(ShellError::UnknownNotification(999))
        ));
    }

    #[test]
    fn groups_and_clears_by_app() {
        let mut center = NotificationCenter::new(10);
        post(&mut center, "mail", "m1", Urgency::Normal);
        post(&mut center, "chat", "c1", Urgency::Normal);
        post(&mut center, "mail", "m2", Urgency::Normal);

        let groups = center.grouped();
        assert_eq!(
            groups.keys().copied().collect::<Vec<_>>(),
            vec!["chat", "mail"]
        );
        let mail: Vec<&str> = groups["mail"].iter().map(|n| n.summary.as_str()).collect();
        assert_eq!(mail, vec!["m2", "m1"], "newest first inside a group");

        assert_eq!(center.clear_app("mail"), 2);
        assert_eq!(center.clear_app("mail"), 0);
        assert_eq!(center.clear_all(), 1);
        assert!(center.is_empty());
    }
}
