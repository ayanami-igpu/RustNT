# Desktop (Phase 2)

Phase 2 delivers the **state and rules** of the desktop as pure, tested Rust
libraries. It does not yet draw anything: no compositor, no renderer.

| Crate | Path | Contents |
|---|---|---|
| `rustnt-theme` | `desktop/theme` | Colors, light/dark themes, WCAG contrast validation, custom themes |
| `rustnt-settings` | `desktop/settings` | Typed settings schema, atomic save, toggle/reset; the Settings window renders as a macOS System Settings-style pane (`render/src/previews.rs`) |
| `rustnt-wm` | `desktop/window-manager` | Windows, focus, 14 snap zones, virtual desktops, overview layout |
| `rustnt-launcher` | `desktop/launcher` | `.desktop` parsing, categories, fuzzy search over apps and files |
| `rustnt-shell` | `desktop/shell` | Taskbar, dock magnification, start menu, notifications, quick settings, lock screen, login manager |
| `rustnt-security` | `core/security` | PBKDF2-HMAC-SHA256 passwords, account store |

Built-in themes live in `themes/`. Throttling after three failed logins grows
from 5 seconds up to 300 seconds.

## Not done yet

- Compositor and window rendering (needs a smithay or wlroots decision).
- UI toolkit, file manager, settings app, app store, terminal, system monitor.
- Drag and drop between applications (only pinned-list reordering exists).

These need external crates and system libraries, so each is a dependency
decision recorded in `docs/ROADMAP.md`.
