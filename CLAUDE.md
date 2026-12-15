# OpenRig, notes for agents

Binary and data dir are named `pedalboard`. Data: `~/.local/share/pedalboard` (presets/*.json, routing.json, models/).
Architecture and file map: docs/*.md (ROUTING.md, REMOTE.md, SCENES.md).
User-level cargo config: `~/.cargo/config.toml`

## User guide: always check it

- Repo: https://github.com/Siryu6/openrig-doc, cloned at /mnt/data/src/github.com/Siryu6/openrig-doc (if missing: `ghq get -u` that URL). Pages: src/content/docs/**/*.mdx. Read its AGENTS.md before editing there.
- Read the matching page before answering how a feature works or changing it. Walk through what the page shows before adding your own reasoning, and say which parts are yours.
- Any code change that alters what a user sees or does must be reflected there, and in docs/ here (CONTRIBUTING.md, "Pull requests"). A change is not done until both match.

## Branches

- `jeremy`: the owner's personal local branch, where OpenRig is adapted to his own use. Work here by default. It is not meant to be merged as a whole.
- A change worth upstreaming gets its own branch from `main` and a PR against `main` (CONTRIBUTING.md), carrying only that change.

## Commands (justfile)

- `just run [cargo args]`: run once, with a window.
- `just watch`: run with a window, restart on changes to src, crates, web, ui.
- `just watch true`: same, headless. Required to drive the UI from a browser.
- `just sandbox [port]`: second headless copy on port 8089, on a temp copy of the data dir, no audio connections. Use it to reproduce crashes or try destructive edits. Never test those in the user's running app.
- `just ci-check`: fmt, clippy, tests. Run before proposing a PR.
- All recipes export PIPEWIRE_QUANTUM=128/48000 (JACK here is pipewire-jack; it forces buffer/rate for the whole graph while the app runs).

Do not add `--features slint/live-preview` or SLINT_LIVE_PREVIEW. Slint 1.18.1's interpreter panics at rtti.rs:260 ("binding was of the wrong type: ()") when an `if`-conditional element in a layout is torn down. Fixed on Slint master, not in 1.19.1. Recheck when Slint is bumped.

## Driving the UI in Chrome

Setup
- The Editor tab only exists when the app is headless (`just watch true` or sandbox). With a window there are only Live and Status.
- Open http://localhost/ (port 80; 8080 fallback; PEDALBOARD_REMOTE_PORT). Use localhost, not the .local name. Ask the user for the remote password; never write it to a file.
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
