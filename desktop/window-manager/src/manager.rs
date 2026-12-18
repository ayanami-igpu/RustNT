//! Window state, focus, virtual desktops and overview layout.

use std::collections::BTreeMap;
use std::fmt;

use crate::geometry::Rect;
use crate::snap::SnapZone;

/// Smallest width a window can be resized to.
pub const MIN_WINDOW_WIDTH: u32 = 120;
/// Smallest height a window can be resized to.
pub const MIN_WINDOW_HEIGHT: u32 = 80;
/// Largest number of virtual desktops.
pub const MAX_DESKTOPS: usize = 16;

/// Identifies a window for its whole lifetime. Ids are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(pub u64);

/// How a window currently fills the work area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    /// Free-floating at its own size.
    Normal,
    /// Filling the work area.
    Maximized,
    /// Snapped to a zone.
    Snapped(SnapZone),
}

/// A window and its placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// Window id.
    pub id: WindowId,
    /// Title shown in the title bar and taskbar.
    pub title: String,
    /// Identifier of the owning application, for example the desktop entry id.
    pub app_id: String,
    /// Current rectangle.
    pub rect: Rect,
    /// Maximized, snapped or normal.
    pub state: WindowState,
    /// Whether the window is minimized.
    pub minimized: bool,
    /// Index of the virtual desktop that holds the window.
    pub desktop: usize,
    /// The floating rectangle to return to when leaving maximized or snapped.
    pub restore_rect: Option<Rect>,
}

/// Errors produced by window management operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WmError {
    /// No window has this id.
    UnknownWindow(WindowId),
    /// The desktop index does not exist.
    UnknownDesktop(usize),
    /// The last remaining desktop cannot be removed.
    LastDesktop,
    /// The maximum number of desktops is reached.
    TooManyDesktops,
}

impl fmt::Display for WmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownWindow(id) => write!(f, "unknown window {}", id.0),
            Self::UnknownDesktop(index) => write!(f, "unknown virtual desktop {index}"),
            Self::LastDesktop => write!(f, "the last virtual desktop cannot be removed"),
            Self::TooManyDesktops => {
                write!(f, "at most {MAX_DESKTOPS} virtual desktops are supported")
            }
        }
    }
}

impl std::error::Error for WmError {}

/// The window manager state.
#[derive(Debug, Clone)]
pub struct WindowManager {
    work_area: Rect,
    windows: BTreeMap<WindowId, Window>,
    /// Stacking order, bottom first.
    stack: Vec<WindowId>,
    desktop_count: usize,
    current: usize,
    next_id: u64,
}

impl WindowManager {
    /// Creates a manager. `desktop_count` is limited to `1..=MAX_DESKTOPS`.
    pub fn new(work_area: Rect, desktop_count: usize) -> Self {
        Self {
            work_area,
            windows: BTreeMap::new(),
            stack: Vec::new(),
            desktop_count: desktop_count.clamp(1, MAX_DESKTOPS),
            current: 0,
            next_id: 1,
        }
    }

    /// The area windows may occupy (the screen minus panels).
    pub fn work_area(&self) -> &Rect {
        &self.work_area
    }

    /// Changes the work area, for example when a panel moves or the screen
    /// resolution changes, and refits every window.
    pub fn set_work_area(&mut self, work_area: Rect) {
        self.work_area = work_area;
        for window in self.windows.values_mut() {
            window.rect = match window.state {
                WindowState::Maximized => work_area,
                WindowState::Snapped(zone) => zone.rect_in(&work_area),
                WindowState::Normal => work_area.fit(&window.rect),
            };
        }
    }

    /// Number of virtual desktops.
    pub fn desktop_count(&self) -> usize {
        self.desktop_count
    }

    /// Index of the visible virtual desktop.
    pub fn current_desktop(&self) -> usize {
        self.current
    }

    /// Looks up a window.
    pub fn window(&self, id: WindowId) -> Option<&Window> {
        self.windows.get(&id)
    }

    /// Windows of one desktop in stacking order, bottom first.
    pub fn windows_on(&self, desktop: usize) -> Vec<&Window> {
        self.stack
            .iter()
            .filter_map(|id| self.windows.get(id))
            .filter(|window| window.desktop == desktop)
            .collect()
    }

    /// Number of open windows on all desktops.
    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    fn get_mut(&mut self, id: WindowId) -> Result<&mut Window, WmError> {
        self.windows.get_mut(&id).ok_or(WmError::UnknownWindow(id))
    }

    fn raise(&mut self, id: WindowId) {
        self.stack.retain(|existing| *existing != id);
        self.stack.push(id);
    }

    /// Opens a window on the current desktop, on top. The rectangle is
    /// enlarged to the minimum size and moved inside the work area.
    pub fn open(&mut self, title: &str, app_id: &str, rect: Rect) -> WindowId {
        let wanted = Rect::new(
            rect.x,
            rect.y,
            rect.width.max(MIN_WINDOW_WIDTH),
            rect.height.max(MIN_WINDOW_HEIGHT),
        );
        let id = WindowId(self.next_id);
        self.next_id += 1;
        self.windows.insert(
            id,
            Window {
                id,
                title: title.to_string(),
                app_id: app_id.to_string(),
                rect: self.work_area.fit(&wanted),
                state: WindowState::Normal,
                minimized: false,
                desktop: self.current,
                restore_rect: None,
            },
        );
        self.stack.push(id);
        id
    }

    /// Closes a window and returns it.
    pub fn close(&mut self, id: WindowId) -> Result<Window, WmError> {
        let window = self.windows.remove(&id).ok_or(WmError::UnknownWindow(id))?;
        self.stack.retain(|existing| *existing != id);
        Ok(window)
    }

    /// Gives a window focus: raises it, un-minimizes it and, when it lives on
    /// another desktop, switches to that desktop.
    pub fn focus(&mut self, id: WindowId) -> Result<(), WmError> {
        let window = self.get_mut(id)?;
        window.minimized = false;
        let desktop = window.desktop;
        self.current = desktop;
        self.raise(id);
        Ok(())
    }

    /// The window that has focus: the topmost visible one on the current desktop.
    pub fn focused(&self) -> Option<WindowId> {
        self.stack.iter().rev().copied().find(|id| {
            self.windows
                .get(id)
                .is_some_and(|window| window.desktop == self.current && !window.minimized)
        })
    }

    /// Minimizes a window.
    pub fn minimize(&mut self, id: WindowId) -> Result<(), WmError> {
        self.get_mut(id)?.minimized = true;
        Ok(())
    }

    /// Maximizes a window and focuses it.
    pub fn maximize(&mut self, id: WindowId) -> Result<(), WmError> {
        let work_area = self.work_area;
        let window = self.get_mut(id)?;
        remember_floating_rect(window);
        window.rect = work_area;
        window.state = WindowState::Maximized;
        self.focus(id)
    }

    /// Snaps a window to a zone and focuses it. [`SnapZone::Full`] maximizes.
    pub fn snap(&mut self, id: WindowId, zone: SnapZone) -> Result<(), WmError> {
        if zone == SnapZone::Full {
            return self.maximize(id);
        }
        let work_area = self.work_area;
        let window = self.get_mut(id)?;
        remember_floating_rect(window);
        window.rect = zone.rect_in(&work_area);
        window.state = WindowState::Snapped(zone);
        self.focus(id)
    }

    /// Returns a maximized or snapped window to its floating rectangle.
    /// Does nothing for a window that is already floating.
    pub fn restore_size(&mut self, id: WindowId) -> Result<(), WmError> {
        let work_area = self.work_area;
        let window = self.get_mut(id)?;
        if window.state == WindowState::Normal {
            return Ok(());
        }
        if let Some(previous) = window.restore_rect.take() {
            window.rect = work_area.fit(&previous);
        }
        window.state = WindowState::Normal;
        Ok(())
    }

    /// Maximizes a window, or restores it when it is already maximized.
    pub fn toggle_maximize(&mut self, id: WindowId) -> Result<(), WmError> {
        let maximized =
            self.window(id).ok_or(WmError::UnknownWindow(id))?.state == WindowState::Maximized;
        if maximized {
            self.restore_size(id)
        } else {
            self.maximize(id)
        }
    }

    /// Moves a window. A maximized or snapped window is first restored to its
    /// floating size, like dragging its title bar. The window stays inside the
    /// work area.
    pub fn move_to(&mut self, id: WindowId, x: i32, y: i32) -> Result<(), WmError> {
        self.restore_size(id)?;
        let work_area = self.work_area;
        let window = self.get_mut(id)?;
        window.rect = work_area.fit(&Rect::new(x, y, window.rect.width, window.rect.height));
        Ok(())
    }

    /// Resizes a window, respecting the minimum size and the work area. A
    /// maximized or snapped window becomes floating.
    pub fn resize(&mut self, id: WindowId, width: u32, height: u32) -> Result<(), WmError> {
        let work_area = self.work_area;
        let window = self.get_mut(id)?;
        window.state = WindowState::Normal;
        window.restore_rect = None;
        window.rect = work_area.fit(&Rect::new(
            window.rect.x,
            window.rect.y,
            width.max(MIN_WINDOW_WIDTH),
            height.max(MIN_WINDOW_HEIGHT),
        ));
        Ok(())
    }

    /// Adds a virtual desktop and returns its index.
    pub fn add_desktop(&mut self) -> Result<usize, WmError> {
        if self.desktop_count >= MAX_DESKTOPS {
            return Err(WmError::TooManyDesktops);
        }
        self.desktop_count += 1;
        Ok(self.desktop_count - 1)
    }

    /// Removes a virtual desktop. Its windows move to the previous desktop
    /// (or the next one when removing the first).
    pub fn remove_desktop(&mut self, index: usize) -> Result<(), WmError> {
        if index >= self.desktop_count {
            return Err(WmError::UnknownDesktop(index));
        }
        if self.desktop_count == 1 {
            return Err(WmError::LastDesktop);
        }
        let target = if index > 0 { index - 1 } else { 1 };
        for window in self.windows.values_mut() {
            if window.desktop == index {
                window.desktop = target;
            }
            if window.desktop > index {
                window.desktop -= 1;
            }
        }
        if self.current == index {
            self.current = target;
        }
        if self.current > index {
            self.current -= 1;
        }
        self.desktop_count -= 1;
        Ok(())
    }

    /// Shows another virtual desktop.
    pub fn switch_desktop(&mut self, index: usize) -> Result<(), WmError> {
        if index >= self.desktop_count {
            return Err(WmError::UnknownDesktop(index));
        }
        self.current = index;
        Ok(())
    }

    /// Moves a window to another virtual desktop.
    pub fn move_to_desktop(&mut self, id: WindowId, desktop: usize) -> Result<(), WmError> {
        if desktop >= self.desktop_count {
            return Err(WmError::UnknownDesktop(desktop));
        }
        self.get_mut(id)?.desktop = desktop;
        Ok(())
    }

    /// Alt+Tab style cycling: focuses the lowest visible window of the
    /// current desktop, so repeated calls rotate through all of them.
    /// Returns `None` when fewer than two windows are visible.
    pub fn cycle_focus(&mut self) -> Option<WindowId> {
        let visible: Vec<WindowId> = self
            .windows_on(self.current)
            .into_iter()
            .filter(|window| !window.minimized)
            .map(|window| window.id)
            .collect();
        if visible.len() < 2 {
            return None;
        }
        let next = visible[0];
        self.focus(next).ok()?;
        Some(next)
    }

    /// Computes a Mission Control style overview: thumbnails of every window
    /// of a desktop (minimized ones included) arranged in a grid inside
    /// `area`, each scaled down (never up) to keep its aspect ratio.
    ///
    /// Returns an empty list when the desktop has no windows or when `area`
    /// is too small to give every window at least one pixel.
    pub fn overview_layout(
        &self,
        desktop: usize,
        area: &Rect,
    ) -> Result<Vec<(WindowId, Rect)>, WmError> {
        if desktop >= self.desktop_count {
            return Err(WmError::UnknownDesktop(desktop));
        }
        let windows: Vec<&Window> = self
            .windows
            .values()
            .filter(|window| window.desktop == desktop)
            .collect();
        if windows.is_empty() {
            return Ok(Vec::new());
        }

        let count = windows.len() as u32;
        let mut columns = 1u32;
        while columns * columns < count {
            columns += 1;
        }
        let rows = count.div_ceil(columns);
        let cell_width = area.width / columns;
        let cell_height = area.height / rows;
        if cell_width == 0 || cell_height == 0 {
            return Ok(Vec::new());
        }
        let padding = 16u32.min(cell_width / 4).min(cell_height / 4);
        let available_width = cell_width - 2 * padding;
        let available_height = cell_height - 2 * padding;

        let mut layout = Vec::with_capacity(windows.len());
        for (index, window) in windows.iter().enumerate() {
            let index = index as u32;
            let (column, row) = (index % columns, index / columns);
            let (width, height) = fit_thumbnail(
                window.rect.width,
                window.rect.height,
                available_width,
                available_height,
            );
            let x = i64::from(area.x)
                + i64::from(column * cell_width)
                + i64::from((cell_width - width) / 2);
            let y = i64::from(area.y)
                + i64::from(row * cell_height)
                + i64::from((cell_height - height) / 2);
            // Cells lie inside `area`, whose coordinates fit in i32.
            layout.push((window.id, Rect::new(x as i32, y as i32, width, height)));
        }
        Ok(layout)
    }
}

/// Scales `width` x `height` down to fit `max_width` x `max_height`, keeping
/// the aspect ratio, using integer math. Sizes that already fit are unchanged.
fn fit_thumbnail(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    if width <= max_width && height <= max_height {
        return (width, height);
    }
    let (w, h) = (u64::from(width), u64::from(height));
    let (mw, mh) = (u64::from(max_width), u64::from(max_height));
    let (scaled_width, scaled_height) = if mw * h <= mh * w {
        (mw, h * mw / w)
    } else {
        (w * mh / h, mh)
    };
    // Both values are at most the maximums, which are u32.
    ((scaled_width as u32).max(1), (scaled_height as u32).max(1))
}

fn remember_floating_rect(window: &mut Window) {
    if window.state == WindowState::Normal {
        window.restore_rect = Some(window.rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager() -> WindowManager {
        WindowManager::new(Rect::new(0, 0, 1000, 700), 2)
    }

    fn open(manager: &mut WindowManager, app: &str) -> WindowId {
        manager.open(app, app, Rect::new(100, 100, 400, 300))
    }

    #[test]
    fn open_clamps_size_and_position() {
        let mut wm = manager();
        let id = wm.open("big", "big", Rect::new(900, 650, 5000, 5000));
        assert_eq!(
            wm.window(id).map(|w| w.rect),
            Some(Rect::new(0, 0, 1000, 700))
        );
        let tiny = wm.open("tiny", "tiny", Rect::new(10, 10, 1, 1));
        assert_eq!(
            wm.window(tiny).map(|w| (w.rect.width, w.rect.height)),
            Some((MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT))
        );
    }

    #[test]
    fn focus_follows_stacking_order() {
        let mut wm = manager();
        let a = open(&mut wm, "a");
        let b = open(&mut wm, "b");
        assert_eq!(wm.focused(), Some(b));
        wm.focus(a).expect("focus a");
        assert_eq!(wm.focused(), Some(a));
        let order: Vec<WindowId> = wm.windows_on(0).iter().map(|w| w.id).collect();
        assert_eq!(order, vec![b, a]);

        wm.minimize(a).expect("minimize");
        assert_eq!(wm.focused(), Some(b), "minimized windows are skipped");
        wm.focus(a).expect("focus restores");
        assert_eq!(wm.window(a).map(|w| w.minimized), Some(false));
        assert_eq!(wm.focused(), Some(a));
    }

    #[test]
    fn closing_removes_windows_everywhere() {
        let mut wm = manager();
        let a = open(&mut wm, "a");
        let closed = wm.close(a).expect("close");
        assert_eq!(closed.app_id, "a");
        assert_eq!(wm.window_count(), 0);
        assert_eq!(wm.focused(), None);
        assert_eq!(wm.close(a), Err(WmError::UnknownWindow(a)));
        assert_eq!(wm.focus(a), Err(WmError::UnknownWindow(a)));
    }

    #[test]
    fn maximize_and_restore_round_trip() {
        let mut wm = manager();
        let id = open(&mut wm, "a");
        let original = wm.window(id).map(|w| w.rect).expect("window");

        wm.maximize(id).expect("maximize");
        assert_eq!(wm.window(id).map(|w| w.rect), Some(*wm.work_area()));
        assert_eq!(wm.window(id).map(|w| w.state), Some(WindowState::Maximized));

        wm.toggle_maximize(id).expect("toggle");
        assert_eq!(wm.window(id).map(|w| w.rect), Some(original));
        assert_eq!(wm.window(id).map(|w| w.state), Some(WindowState::Normal));
        wm.toggle_maximize(id).expect("toggle again");
        assert_eq!(wm.window(id).map(|w| w.state), Some(WindowState::Maximized));
    }

    #[test]
    fn snapping_remembers_the_floating_rectangle() {
        let mut wm = manager();
        let id = open(&mut wm, "a");
        let original = wm.window(id).map(|w| w.rect).expect("window");

        wm.snap(id, SnapZone::Left).expect("snap left");
        assert_eq!(
            wm.window(id).map(|w| w.rect),
            Some(Rect::new(0, 0, 500, 700))
        );
        wm.snap(id, SnapZone::TopRight).expect("snap again");
        assert_eq!(
            wm.window(id).map(|w| w.state),
            Some(WindowState::Snapped(SnapZone::TopRight))
        );
        wm.restore_size(id).expect("restore");
        assert_eq!(
            wm.window(id).map(|w| w.rect),
            Some(original),
            "original size survives re-snapping"
        );

        wm.snap(id, SnapZone::Full).expect("full snaps maximize");
        assert_eq!(wm.window(id).map(|w| w.state), Some(WindowState::Maximized));
    }

    #[test]
    fn dragging_a_maximized_window_restores_it() {
        let mut wm = manager();
        let id = open(&mut wm, "a");
        wm.maximize(id).expect("maximize");
        wm.move_to(id, 50, 60).expect("move");
        let window = wm.window(id).expect("window");
        assert_eq!(window.state, WindowState::Normal);
        assert_eq!((window.rect.x, window.rect.y), (50, 60));
        assert_eq!((window.rect.width, window.rect.height), (400, 300));

        wm.move_to(id, 5000, 5000).expect("move far away");
        assert!(wm
            .work_area()
            .contains_rect(&wm.window(id).expect("window").rect));
    }

    #[test]
    fn resizing_respects_limits() {
        let mut wm = manager();
        let id = open(&mut wm, "a");
        wm.resize(id, 10, 10).expect("resize");
        let rect = wm.window(id).expect("window").rect;
        assert_eq!(
            (rect.width, rect.height),
            (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
        );
        wm.resize(id, 9999, 9999).expect("resize");
        assert_eq!(wm.window(id).map(|w| w.rect), Some(*wm.work_area()));
    }

    #[test]
    fn changing_the_work_area_refits_windows() {
        let mut wm = manager();
        let maximized = open(&mut wm, "a");
        let snapped = open(&mut wm, "b");
        let floating = open(&mut wm, "c");
        wm.maximize(maximized).expect("maximize");
        wm.snap(snapped, SnapZone::Right).expect("snap");

        let smaller = Rect::new(0, 40, 800, 560);
        wm.set_work_area(smaller);
        assert_eq!(wm.window(maximized).map(|w| w.rect), Some(smaller));
        assert_eq!(
            wm.window(snapped).map(|w| w.rect),
            Some(SnapZone::Right.rect_in(&smaller))
        );
        assert!(smaller.contains_rect(&wm.window(floating).expect("window").rect));
    }

    #[test]
    fn virtual_desktops_hide_other_windows() {
        let mut wm = manager();
        let a = open(&mut wm, "a");
        let b = open(&mut wm, "b");
        wm.move_to_desktop(b, 1).expect("move");

        assert_eq!(wm.focused(), Some(a));
        assert_eq!(wm.windows_on(1).len(), 1);
        wm.switch_desktop(1).expect("switch");
        assert_eq!(wm.focused(), Some(b));
        let c = open(&mut wm, "c");
        assert_eq!(
            wm.window(c).map(|w| w.desktop),
            Some(1),
            "new windows open on the current desktop"
        );

        assert_eq!(wm.switch_desktop(9), Err(WmError::UnknownDesktop(9)));
        assert_eq!(wm.move_to_desktop(a, 9), Err(WmError::UnknownDesktop(9)));
    }

    #[test]
    fn focusing_a_window_on_another_desktop_switches_to_it() {
        let mut wm = manager();
        let a = open(&mut wm, "a");
        wm.move_to_desktop(a, 1).expect("move");
        assert_eq!(wm.current_desktop(), 0);
        wm.focus(a).expect("focus");
        assert_eq!(wm.current_desktop(), 1);
    }

    #[test]
    fn removing_desktops_moves_windows_and_fixes_indexes() {
        let mut wm = WindowManager::new(Rect::new(0, 0, 1000, 700), 3);
        let a = open(&mut wm, "a");
        let b = open(&mut wm, "b");
        let c = open(&mut wm, "c");
        wm.move_to_desktop(b, 1).expect("move");
        wm.move_to_desktop(c, 2).expect("move");
        wm.switch_desktop(2).expect("switch");

        wm.remove_desktop(1).expect("remove middle");
        assert_eq!(wm.desktop_count(), 2);
        assert_eq!(wm.window(a).map(|w| w.desktop), Some(0));
        assert_eq!(
            wm.window(b).map(|w| w.desktop),
            Some(0),
            "moved to the previous desktop"
        );
        assert_eq!(
            wm.window(c).map(|w| w.desktop),
            Some(1),
            "later desktops shift down"
        );
        assert_eq!(
            wm.current_desktop(),
            1,
            "the current desktop keeps its windows"
        );

        wm.remove_desktop(0).expect("remove first");
        assert_eq!(wm.desktop_count(), 1);
        assert!(wm.windows_on(0).len() == 3);
        assert_eq!(wm.current_desktop(), 0);
        assert_eq!(wm.remove_desktop(0), Err(WmError::LastDesktop));
        assert_eq!(wm.remove_desktop(5), Err(WmError::UnknownDesktop(5)));
    }

    #[test]
    fn desktops_have_an_upper_limit() {
        let mut wm = WindowManager::new(Rect::new(0, 0, 100, 100), 1000);
        assert_eq!(wm.desktop_count(), MAX_DESKTOPS);
        assert_eq!(wm.add_desktop(), Err(WmError::TooManyDesktops));
        let mut small = WindowManager::new(Rect::new(0, 0, 100, 100), 0);
        assert_eq!(small.desktop_count(), 1);
        assert_eq!(small.add_desktop(), Ok(1));
    }

    #[test]
    fn cycling_rotates_through_visible_windows() {
        let mut wm = manager();
        assert_eq!(wm.cycle_focus(), None);
        let a = open(&mut wm, "a");
        assert_eq!(wm.cycle_focus(), None, "one window has nothing to cycle to");
        let b = open(&mut wm, "b");
        let c = open(&mut wm, "c");
        assert_eq!(wm.cycle_focus(), Some(a));
        assert_eq!(wm.cycle_focus(), Some(b));
        assert_eq!(wm.cycle_focus(), Some(c));
        assert_eq!(wm.cycle_focus(), Some(a));
    }

    #[test]
    fn overview_arranges_every_window_without_overlap() {
        let mut wm = manager();
        for name in ["a", "b", "c", "d", "e"] {
            open(&mut wm, name);
        }
        let area = Rect::new(0, 0, 1200, 800);
        let layout = wm.overview_layout(0, &area).expect("layout");
        assert_eq!(layout.len(), 5);
        for (_, rect) in &layout {
            assert!(area.contains_rect(rect), "{rect:?} outside {area:?}");
            assert!(
                rect.width <= 400 && rect.height <= 300,
                "thumbnails are never scaled up"
            );
        }
        for (index, (_, first)) in layout.iter().enumerate() {
            for (_, second) in &layout[index + 1..] {
                assert!(!first.intersects(second), "{first:?} overlaps {second:?}");
            }
        }
    }

    #[test]
    fn overview_keeps_aspect_ratio_and_handles_edge_cases() {
        let mut wm = manager();
        let id = wm.open("wide", "wide", Rect::new(0, 0, 800, 200));
        let area = Rect::new(0, 0, 400, 400);
        let layout = wm.overview_layout(0, &area).expect("layout");
        assert_eq!(layout.len(), 1);
        let (found, rect) = layout[0];
        assert_eq!(found, id);
        assert_eq!(rect.width, 368);
        assert_eq!(rect.height, 92);

        assert!(wm
            .overview_layout(1, &area)
            .expect("empty desktop")
            .is_empty());
        assert_eq!(
            wm.overview_layout(7, &area),
            Err(WmError::UnknownDesktop(7))
        );
        assert!(wm
            .overview_layout(0, &Rect::new(0, 0, 0, 0))
            .expect("empty area")
            .is_empty());
    }
}
