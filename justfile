# PipeWire's JACK layer: buffer size / sample rate forced while the app runs.
# Override per call: PIPEWIRE_QUANTUM=256/48000 just run
export PIPEWIRE_QUANTUM := env("PIPEWIRE_QUANTUM", "128/48000")

[private]
default:
    @just --list

# Run the app once; args go to cargo (e.g. `just run --release`)
run *args:
    cargo run --bin pedalboard {{ args }}

# Run and restart on changes. `just watch true` is headless: no window, the UI is the Editor tab of http://localhost/
watch headless="false" *args:
    {{ if headless == "true" { "PEDALBOARD_DISPLAY=remote" } else if headless == "false" { "PEDALBOARD_WINDOW_SIZE=1280x800" } else { error("headless must be true or false") } }} \
    watchexec --restart \
        --watch src --watch crates --watch web --watch ui --watch build.rs --watch Cargo.toml \
        -- {{ just_executable() }} run {{ args }}

# A second, headless copy to test on: a copy of your data, no audio connections, Editor on http://localhost:<port>/
sandbox port="8089" *args:
    #!/usr/bin/env zsh
    set -eu
    data=$(mktemp -d)
    cp -R "${XDG_DATA_HOME:-$HOME/.local/share}/pedalboard/." "$data"
    echo "sandbox data: $data"
    PEDALBOARD_DATA_DIR=$data PEDALBOARD_REMOTE_PORT={{ port }} PEDALBOARD_NO_AUTOCONNECT=1 PEDALBOARD_DISPLAY=remote \
        cargo run --bin pedalboard {{ args }}

# Fender MS-4 footswitch as MIDI footswitches 1-4 (CC 49-52); run it beside `just watch`
ms4:
    cargo run --bin pedalboard-ms4

# The checks CI runs (CONTRIBUTING.md, "Pull requests")
ci-check:
    cargo fmt --check
    cargo clippy --all-targets
    cargo test
