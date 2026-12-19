# Rendering and the desktop preview

`rustnt-render` (`render/`) draws the desktop with a software renderer that
uses only the standard library: pixel canvas, rounded rectangles, shadows,
gradients, a 5x7 bitmap font and a PNG encoder. The scene is built from the
real model crates: theme colors, window manager state (stacking, focus,
minimized), taskbar items and click state, dock magnification, quick settings
tiles and notifications.

```sh
cargo run --release -p rustnt-render --bin rustnt-desktop-preview -- \
    --theme ayanami-light --size 1280x720 --dir . --out preview.png
```

The preview shows live data: a real folder listing (file manager engine), real
CPU and memory figures (system monitor engine) and a colored terminal session
through the terminal emulator core. Screenshots: `docs/screenshots/`.

## Icons

Application icons (`render/src/icons.rs`) are drawn from shapes: lines, rings
and rounded rectangles. Pictograms exist for files, terminal, system monitor,
settings, app store and browser, chosen from the last part of the application
id; other apps get a letter tile. They are original drawings, not copies of
anyone's logos, so there are no trademark or license questions. Third-party
brand logos (for example a specific browser) should only be added from the
vendor's official brand assets and with their usage rules.

## What this is and is not

- It is a real renderer that produces real frames, tested with pixel checks.
- It is not a compositor: it does not talk to a display, GPU or input
  devices, and nothing here handles mouse or keyboard events yet.
- The font has capitals, digits and punctuation only (lowercase is drawn as
  capitals) and no non-ASCII text.
- Running as an actual desktop session needs a Wayland compositor
  (smithay is the planned base) and system libraries (libwayland, libxkbcommon,
  libinput, libseat, Mesa) that are not available in this build environment, so
  that step could not be built or tested here. The canvas is the contract: a
  compositor hands each frame's pixels to the display.
