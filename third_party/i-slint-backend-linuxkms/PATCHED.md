# i-slint-backend-linuxkms 1.19.1, patched

Copy of Slint's [linuxkms backend](https://crates.io/crates/i-slint-backend-linuxkms)
1.19.1 (licenses in LICENSES), used through `[patch.crates-io]` in the
pedalboard's Cargo.toml. Drop this copy once a release has these fixes, and
keep its version equal to Slint's.

Ported from 1.18.1 on 2026-12-15, compiled but not run on a KMS display. The
framebuffer modifier change of the 1.18.1 copy is gone: 1.19 checks
`DRM_CAP_ADDFB2_MODIFIERS` itself (`DrmOutput::takes_modifiers`).

Change, in `calloop_backend/input.rs` (with `RenderingRotation::screen_to_window_position`
in `display.rs` and `FullscreenWindowAdapter::rotation`): touchscreen and
tablet positions turn with `SLINT_KMS_ROTATION`. They are positions on the
panel, which does not turn, but were scaled to the rotated window as is, so
touch was wrong on a rotated screen (e.g. the portrait Raspberry Pi Touch
Display 2 turned to landscape). Mouse moves are not changed. Still present
in 1.19.1.

Change, in `calloop_backend/input.rs` (`new_xkb_state`): when the keymap
cannot be compiled, keyboard input is ignored with one warning instead of
taking the app down. Without the xkb data (/usr/share/X11/xkb),
`xkb_context_new()` returns NULL, which the xkbcommon crate does not check:
the first key pressed segfaulted in libxkbcommon (and a keymap that failed
to compile panicked). Still present in 1.19.1.

Change, in `drmoutput.rs` (`DrmOutput::new`): only the primary nodes
(`/dev/dri/card*`) are tried, in order, and the error of each is kept.
Every entry of `/dev/dri` was tried in directory order and only the last
error was reported, usually the render node's (`renderD128`, which cannot
drive a display and refuses mode setting with "Permission denied"): with no
monitor plugged in, the log said "Error reading DRM resource handles:
Permission denied" instead of "No connected display connector found".
Still present in 1.19.1.

Change, in `calloop_backend/input.rs` (`MousePosition`): the mouse position
is kept in pixels of the screen, not in logical ones. The app changes the
scale factor while it runs (the screen zoom): the pointer jumped, or left
the screen, until the next move. Still present in 1.19.1, where Slint draws
the cursor itself (`MouseCursorHandling`), so the `fullscreenwindowadapter.rs`
half of the 1.18.1 change is gone: the drawn cursor stays where the last
event put it until the next move.

Also, so the app's builds have no warning: in `drmoutput.rs`,
`get_supported_formats` allows dead code when the software display is not
built (femtovg alone, as here), and so does `is_write_combined_memory` in
`display/swdisplay.rs`; in `display/gbmdisplay.rs`, the catch-all
arm of `filter_gl_config` allows being unreachable (glutin with EGL only,
as in the image).
