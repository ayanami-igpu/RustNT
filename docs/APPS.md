# Native applications (Phase 3)

These crates are the engines of the native apps. They hold the logic and the
state; a renderer (Phase 2 follow-up) will draw them.

| Crate | Path | Contents |
|---|---|---|
| `rustnt-files` | `apps/file-manager` | Sorted listings with natural name order, copy/move/rename that never overwrite, freedesktop-style trash with restore, bounded name search; the Files window renders as a Windows Explorer-style details view (`render/src/previews.rs`) |
| `rustnt-monitor` | `apps/system-monitor` | Sampler producing CPU, memory and per-process CPU percent (pid reuse detected), history ring buffer, sortable and filterable process view |
| `rustnt-terminal` | `apps/terminal` | VT100/xterm-subset parser, screen grid with colors, scrollback, resize, window titles |

## Known limits

- The terminal core is not connected to a shell: that needs a pseudo-terminal
  (`openpty`), which requires system calls and `unsafe`, which the workspace
  forbids. It will be added as a small, isolated crate with its own review.
- Wide (double-width) characters take one cell; private modes, scroll regions
  and mouse reporting are ignored.
- File manager drag and drop is expressed as `copy_into` / `move_into` calls;
  the pointer interaction belongs to the renderer.
- Not started: app store, package archive format (`{PACKAGE_EXTENSION}` is
  still undecided).
