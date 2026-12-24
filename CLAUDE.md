# OpenRig, notes for agents

Binary and data dir are named `pedalboard`. Data: `~/.local/share/pedalboard` (presets/*.json, routing.json, models/).
Architecture and file map: docs/*.md (ROUTING.md, REMOTE.md, SCENES.md).
User-level cargo config: `~/.cargo/config.toml`

## User guide: always check it

- Repo: https://github.com/jczacharia/openrig-doc (the owner's fork of Siryu6/openrig-doc, branch `jeremy`), cloned at /mnt/data/src/github.com/jczacharia/openrig-doc (if missing: `ghq get -u` that URL). Edit the fork, not the upstream clone. Pages: src/content/docs/**/*.mdx. Read its AGENTS.md before editing there.
- Read the matching page before answering how a feature works or changing it. Walk through what the page shows before adding your own reasoning, and say which parts are yours.
- Any code change that alters what a user sees or does must be reflected there, and in docs/ here (CONTRIBUTING.md, "Pull requests"). A change is not done until both match.

## Branches

- `jeremy`: the owner's personal local branch, where OpenRig is adapted to his own use. Work here by default. It is not meant to be merged as a whole.
- A change worth upstreaming gets its own branch from `main` and a PR against `main` (CONTRIBUTING.md), carrying only that change.

## Commands (justfile)

- `just run [cargo args]`: run once, with a window, with Slint live preview. `sandbox`, `watch` and `claude-chrome` all go through it, so there is one build to keep warm.
- `just watch [cargo args]`: run with a window, restart on changes to src, crates, web. ui/ is not watched: .slint edits reload live.
- `just timings`: the same build with a report in target/cargo-timings/.
- `just sandbox [port]`: second copy, headless, on port 8089, on a temp copy of the data dir (removed on exit), no audio connections. Use it to reproduce crashes or try destructive edits. Never test those in the user's running app.
- `just claude-chrome [port]`: the copy to drive from Chrome. It is the sandbox (port 8089, temp copy of the data, no audio connections) with live preview and no password for a browser on this machine. Start it once in the background and leave it running; .slint edits need nothing, a Rust change needs it stopped and started again (the data copy is then fresh).
- `just os-build [app] [key]`: Raspberry Pi 5 image (os/output/rpi5/images/sdcard.img) with the app as it is now and the user's SSH public key on it. Long (docker, Buildroot). Only a new card needs flashing; `os-deploy` runs this by itself when needed.
- `just os-deploy [pedal]`: the one command to put this checkout on the pedal (default `root@openrig-42a7.local`), no flashing. Compares OS_IDs: same system = app update (app restarts); anything changed under os/ (except pedalboard.mk) = `os-build` plus a full system update to the other slot (pedal restarts). Waits for the trial and fails if it rolled back. App updates carry `pedalboard`, `pedalboard-ms4` and the plugins; the trial only watches the app, so a broken MS-4 bridge is not rolled back (`grep ms4 /var/log/messages`). A change to the splash or pedalboard.mk alone needs `os-build` and a system update by hand (docs/OS.md, "By hand"). Audio stops either way: say so first.
- `just os-deploy-release [pedal]`: `os-deploy` with the app built as upstream's images are (not incremental), for real playing. The next `os-deploy` puts a dev build back. Dev and release keep separate caches (target, target-release).
- `just os-deploy-ms4 [pedal]`: try src/bin/ms4.rs on the pedal without restarting the app (audio goes on). Lost when the app or the pedal restarts; `os-deploy` keeps it.
- `just ci-check`: fmt, clippy, tests. Only before submitting a PR, and only when the user explicitly asks for it. Never run it on your own (it is a second multi-minute build).
- All recipes export PIPEWIRE_QUANTUM=128/48000 (JACK here is pipewire-jack; it forces buffer/rate for the whole graph while the app runs).

Slint live preview (`SLINT_LIVE_PREVIEW=1` with `--features slint/live-preview`) is used by every justfile recipe that runs the app: a saved .slint file shows in the running app in seconds, with no rebuild. It panicked on Slint 1.18.1 (rtti.rs:260, "binding was of the wrong type: ()", when an `if` element in a layout was torn down); on 1.19.1 it ran without that panic on 2026-12-15 (rack, strip, block editor). If it comes back, note the steps here. A change to a callback or property that Rust uses still needs a rebuild.

## Driving the UI in Chrome

Setup
- The Editor tab only exists when the app is headless (PEDALBOARD_DISPLAY=remote: `just sandbox` or `just claude-chrome`). With a window there are only Live and Status.
- Open http://localhost/ (port 80; 8080 fallback; PEDALBOARD_REMOTE_PORT). Use localhost, not the .local name. Ask the user for the remote password; never write it to a file. `just claude-chrome` (port 8089) needs none: PEDALBOARD_REMOTE_NO_PASSWORD signs in a browser on this machine.
- First resize the browser window to 1280x800 (resize_window) so screenshot coordinates stay the same from one run to the next.
- The Editor is one canvas (`canvas#screen`) streamed from the app. No DOM, no accessibility tree: work from screenshots and coordinates.

What works with the normal mouse/keyboard tools
- Click: select a block, press buttons, switch pages.
- Double-click a block: open its editor. Double-click a knob: reset to default.
- Vertical drag on a knob: change it (about 30 px per 23 %). Mouse wheel does nothing.
- Typing into a focused search field.

Hold gestures (move a block, drag to Remove, hold to bypass)
- They need a press held 350 ms before moving. A normal click-drag is too fast and does nothing.
- Send them with javascript_tool as PointerEvents on the canvas:
  - First `canvas.setPointerCapture = () => {}`. Otherwise the page's handler throws on a synthetic pointerId and nothing is sent.
  - clientX/clientY are CSS pixels. Multiply screenshot coordinates by `window.innerWidth / <screenshot width>`.
  - Sequence: pointerdown, wait 600 ms, ~12 pointermove steps 60 ms apart, wait, pointerup. pointerId 1, pointerType "mouse", buttons 1.
- While held, drop slots show as small circles and a Remove target shows at the bottom centre. Drop on a slot to move, on Remove to delete.
- The rack re-lays out after every move. Take a new screenshot before the next drag; old coordinates are wrong.

Other ways to remove
- Block strip (bottom panel of a selected block): trash under the name, two clicks (first turns it red, disarms after 4 s).
- Block editor: trash button top right, two clicks (arm, then confirm).
- Split: select it, trash at the right of the bottom panel. Blocks left in its branches go with it; drag out the ones to keep first.

Saving and checking
- Rack edits change the loaded preset in memory. Press Save (top bar) before loading another preset.
- Routing & EQ (⋮ menu) is global, not per preset, and saves itself about 1 s after a change.
- Verify results by reading the preset JSON and routing.json, not only the screenshot. You cannot hear the output: say so.

## Signal-chain facts worth not re-deriving

- Effects in a Mix split branch are parallel: a reverb there needs 100 % mix; in series it needs its default (25 %).
- Cabinet block with no IR passes audio through. IRs and captures come from ⋮ → TONE3000.
- Guitar amp FX Return or guitar speaker: Amp block, no Cabinet. Full-range speaker, PA, headphones: Amp + Cabinet.
- Send/Return blocks are interface outputs/inputs, unrelated to an amp's FX loop jacks. A strip set to a Send with no Send block in the preset is silent.
