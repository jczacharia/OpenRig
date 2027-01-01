# What `jeremy` adds to OpenRig

Everything this branch has that upstream `main` does not (compared on 2026-12-29, at `5f51e95`).
Each numbered section is one pull request, in the order to send them.

| # | Pull request | Who notices | Size | Risk |
|---|---|---|---|---|
| 1 | Easier editing on a touchscreen | Everyone | Medium | Low |
| 2 | Better TONE3000 browsing | Anyone who downloads tones | Medium | Low |
| 3 | Switch an A/B split with your foot | Players using splits and footswitches | Small | Medium |
| 4 | Clear text on a rotated screen (Slint 1.19) | Pi users with a rotated screen | Large | High |
| 5 | Raspberry Pi update fixes and faster builds | People who build OpenRig | Small | Low |
| 6 | Development switches | Developers | Small | Low, but touches sign-in |
| 7 | Fine control of knobs and sliders by touch | Everyone | Small | Low |

## 1. Easier editing on a touchscreen

Suggested title: `feat(ui): easier editing on a touchscreen`

**Double tap to reset, with a finger**
- Double taps now work with a finger everywhere they exist: knobs, graph points, and opening a
  block. Before, both taps had to land within 10 pixels of each other.
- Sliders reset too: the split mix to 50/50, the split pans to the centre, the looper volume to 100%.
- Graph points reset what they drag: EQ, compressor, delay, reverb, filter and the others. EQ bands
  that have an on/off switch keep their current double tap, which switches the band.
- A graph point no longer jumps to the finger when you start dragging it.
- In the code, one shared part (`ui/components/drag_area.slint`) tells taps from drags. The 10 pixels
  are fixed inside Slint: once Slint allows more for touch, that part gets simpler and nothing else
  changes. Say so in the pull request, with a link to the Slint one.

**Knobs**
- Touching a knob no longer nudges its value. It starts turning after 10 pixels, without a jump.
- Holding a knob to compare with its previous value shows that value right away, and a small
  finger movement no longer cancels it.

**Rack**
- The rack no longer follows the mouse after a quick click on a block. Holding a block to lift it
  takes slightly longer: about half a second.
- Tapping between the controls of the strip or the split panel no longer closes it.

**Presets page**
- A **Clear** button starts a new, empty chain. Saved presets are not touched, and **Undo** brings
  back unsaved edits.

Why first: every player benefits, it is easy to show in a short clip, and it follows on from the
larger-screen fix (#429).

## 2. Better TONE3000 browsing

Suggested title: `feat(tone3000): popular tab, filters and endless lists`

- New **Popular** tab: the most downloaded tones of all time.
- Trending and Latest no longer stop at 10 tones.
- Two filters: **Verified** (tones from verified creators) and **Calibrated** (tones with a
  calibrated model). Calibrated is off on your own lists, because TONE3000 does not say it there.
- More tones load by themselves as you scroll, without the list jumping.
- Going back to a list is instant: pages are remembered for 5 minutes. A refresh button asks again.
- When TONE3000 says it had too many requests, the page explains it and offers **Try again**.

Why second: the most visible new feature, and it barely touches the rest of the app.

## 3. Switch an A/B split with your foot

Suggested title: `feat(live): assign an A/B split to a footswitch`

- On the Live page, in Stomp mode, **Assign** now lists A/B splits next to the blocks. Before, only
  a scene could change the side by foot, and it recalled the other blocks' settings too.
- The tile shows which side plays.
- It works from any footswitch: wired, MIDI (CC49 to CC56), the keys `1` to `8`, or the tile.
- It works latching (each press changes side) or momentary (the other side while held).
- Changing the split to another type removes the assignment, so a leftover switch cannot
  bypass the split by accident.

Why third: useful on stage, but it changes how switches act on the chain, so it needs a closer
review.

## 4. Clear text on a rotated screen (Slint 1.19)

Suggested title: `fix(ui): heavy, fuzzy text on a rotated screen (Slint 1.19.1)`

- The problem: on a Raspberry Pi with the screen rotated, text is drawn far too bold and looks
  fuzzy.
- The change: the user interface toolkit, Slint, moves from 1.18.1 to 1.19.1.
- OpenRig's own copy of Slint's display code moves to the same version, keeping its fixes: touch on
  a rotated screen, no crash without keyboard data, choice of the graphics card, and mouse position
  after a zoom change. One fix was dropped because Slint now has it.
- Side benefit for developers: live preview is usable, so interface edits show in the running app
  within seconds. It crashed on 1.18.1 and has not on 1.19.1 so far.

Why fourth: a bug people see, but about 5,000 changed lines, nearly all copied from Slint, and a
mistake could leave a pedal with no picture. Open an issue early, with photos of the text before
and after, as CONTRIBUTING.md asks for large changes.

## 5. Raspberry Pi update fixes and faster builds

Suggested title: `fix(os): app updates over SSH, and faster builds`

**Fixes**
- Installing an app update over SSH could make every bundled OpenRig plugin disappear, because the
  app was not allowed to read the new folder. The folder is now always readable.
- Each app build gets its own version. Before, two builds of the same version shared a folder, so
  a new one could overwrite the one it should roll back to.

**Builds**
- Quick builds and release builds are kept apart, so switching between them no longer recompiles
  everything.
- Slint's part of a development build takes about 1 second instead of 70, and of a pedal build 2
  instead of 10. The first build is longer.
- After a one-line change, `just os-deploy` builds the app in 6 to 10 seconds (Rust) or about
  40 seconds (a page; up to 90 with new properties or callbacks) instead of 3 minutes
  (16-thread PC).
  - Buildroot, which takes 6 seconds to start, is skipped while no build setting changed.
  - The screens are a crate of their own (`crates/openrig-ui`), so a Rust change no longer compiles
    them again.
  - The pedal's app is linked with lld, which comes with Rust.
  - The pages no longer set their size to 100%. That made Slint put all 13 pages in one huge block
    of code, which a single core had to compile. They look exactly the same.
  - Quick builds compile in smaller parts and skip link-time optimization. Images and releases keep
    it. The pedal's benchmark shows no difference in audio load.
- NAM blocks take about a third less CPU on the Raspberry Pi 5: four in a row went from 49 % to 31 %
  load (`pedalboard-bench`). The image is built with GCC 15, which turns on a faster calculation in
  NAM's library, and NAM processes 128 samples at once instead of 64.
- The Rust code is compiled for the Raspberry Pi 5's own CPU, as NAM already was. It makes no
  measurable difference to NAM blocks.
- You can put your own SSH key in the image, so a new card accepts SSH from its first start.

Why fifth: real bugs, but they mostly affect people who build and install OpenRig themselves.

## 6. Development switches

Suggested title: `feat(dev): window size and local sign-in switches`

- `PEDALBOARD_WINDOW_SIZE=1280x800` opens the desktop window at the size of another screen.
- `PEDALBOARD_REMOTE_NO_PASSWORD` signs in a browser on the same computer without the password.
  Other devices still need it.

Why last: only developers gain from it, and the maintainer may not want a way around the password.
Ask first, or offer the window size alone.

## 7. Fine control of knobs and sliders by touch

Not in pull request 1 (#451), and it needs that one merged first.
Suggested title: `feat(ui): fine control of knobs and sliders by touch`

- Drag a knob up or down to get near the value, then left or right to fine-tune it: 40 pixels change
  it by 1 %. On a slider it is the other way round.
- Lifting the finger no longer changes the value.
- A knob takes 300 pixels for its full range instead of 160.
- Touching a slider no longer makes it jump to the finger: drag it from where it is.

## Stays in this branch

- `justfile`: personal commands to run, test and deploy.
- `CLAUDE.md`: notes for Claude.
- `BRANCH_FEATURES.md`: this file.

## Before sending

**For every pull request**
- Upstream is still on Slint 1.18.1 and this code was written on 1.19.1: build it there.
- Run the three checks in CONTRIBUTING.md. Nothing has been built or tested since the MS-4 removal
  and the last merge.
- Send the user guide pages to the docs repository too.

**For one pull request**

| # | To do |
|---|---|
| 1 | The guide edits are written, not committed (`rack.mdx`, `presets.mdx`, `plugin-views.mdx`, `tuner-looper.mdx`, `tour.mdx`). |
| 1 | Send Slint a fix for the 10 pixels (touch only), and link it. |
| 2 | The guide page (`tone3000.mdx`) does not mention Popular, the filters or refresh yet. |
| 3 | The guide edits are written, not committed (`live.mdx`, `rack.mdx`). Try it with the M-VAVE Chocolate. |
| 4 | Confirm on the Pi that rotated text looks right on 1.19.1, and take the before and after photos. No earlier note records that check. |
| 4 | `PATCHED.md` says the display code was never run on a real screen. Update it with what you saw on the Pi. |
| 5 | `docs/OS.md` mentions `just` commands that upstream does not have: reword them. |
