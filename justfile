# PipeWire's JACK layer: buffer size / sample rate forced while the app runs.
# Override per call: PIPEWIRE_QUANTUM=256/48000 just run
export PIPEWIRE_QUANTUM := env("PIPEWIRE_QUANTUM", "128/48000")

[private]
default:
    @just --list

# Run the app once, with a window; .slint edits reload live. Args go to cargo
run *args:
    SLINT_LIVE_PREVIEW=1 cargo run --bin pedalboard --features slint/live-preview {{ args }}

# Build as `run` does and write a timing report to target/cargo-timings/
timings:
    SLINT_LIVE_PREVIEW=1 cargo build --bin pedalboard --features slint/live-preview --timings

# Run and restart on Rust or web changes; args go to cargo. ui/ is not watched: .slint edits reload live in the running app
watch *args:
    PEDALBOARD_WINDOW_SIZE=1280x800 watchexec -r -w src -w crates -w web -w build.rs -w Cargo.toml -- {{ just_executable() }} run {{ args }}

# A second, headless copy to test on: a copy of your data (removed on exit), no audio connections, Editor on http://localhost:<port>/
sandbox port="8089" *args:
    #!/usr/bin/env zsh
    set -eu
    data=$(mktemp -d)
    # /tmp is RAM here: the copy goes away with the app
    trap 'rm -rf -- "$data"' EXIT
    trap 'exit 143' TERM INT HUP
    cp -R "${XDG_DATA_HOME:-$HOME/.local/share}/pedalboard/." "$data"
    echo "sandbox data: $data"
    PEDALBOARD_DATA_DIR=$data PEDALBOARD_REMOTE_PORT={{ port }} PEDALBOARD_NO_AUTOCONNECT=1 PEDALBOARD_DISPLAY=remote \
        {{ just_executable() }} run {{ args }}

# Claude's copy to drive from Chrome: the sandbox, signed in without the password. Restart it after a Rust change
claude-chrome port="8089":
    PEDALBOARD_REMOTE_NO_PASSWORD=1 {{ just_executable() }} sandbox {{ port }}

# Fender MS-4 footswitch as MIDI footswitches 1-4 (CC 49-52); run it beside `just watch`
ms4:
    cargo run --bin pedalboard-ms4

# Build the Raspberry Pi 5 image with the app as it is now and an SSH key on it: os/output/rpi5/images/sdcard.img
os-build key="~/.ssh/id_ed25519.pub":
    mkdir -p os/keys
    cp {{ key }} os/keys/authorized_keys
    make -C os docker-rpi5-pedalboard-rebuild
    make -C os docker-rpi5

# Build the app alone and install it on a pedal running an image from `os-build`, as an app update
os-deploy pedal="jrig":
    make -C os docker-app-rpi5
    make -C os install-app-rpi5 PEDAL={{ pedal }}

# The checks CI runs (CONTRIBUTING.md, "Pull requests")
ci-check:
    cargo fmt --check
    cargo clippy --all-targets
    cargo test
