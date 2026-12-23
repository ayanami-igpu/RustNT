//! Software renderer.
//!
//! Draws the desktop from the model crates (theme, window manager, shell,
//! settings) into an RGBA [`canvas::Canvas`] using only the standard library.
//! It needs no GPU, display server or system libraries, so it also works in
//! tests and on servers. A compositor would hand the same canvas to the
//! display; until one exists the canvas is written as a PNG ([`png`]).
//!
//! - [`font`]: 5x7 bitmap font (capitals, digits, punctuation)
//! - [`canvas`]: pixels, rectangles, rounded corners, gradients, shadows, text
//! - [`icons`]: vector-style application icons drawn from shapes
//! - [`png`]: PNG encoder
//! - [`scene`]: the desktop scene

pub mod canvas;
pub mod compositor;
pub mod font;
pub mod icons;
pub mod png;
pub mod previews;
pub mod scene;
