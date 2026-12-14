set positional-arguments

default:
    @just --list

# Run the app and restart it when Rust or web files change; .slint edits reload live, without a restart
watch:
    # ui/ is left out on purpose: Slint's live preview reloads those files in the running app
    SLINT_LIVE_PREVIEW=1 PEDALBOARD_WINDOW_SIZE=1280x800 watchexec --restart \
        --watch src --watch crates --watch web --watch build.rs --watch Cargo.toml \
        -- cargo run --bin pedalboard --features slint/live-preview

# Fender MS-4 footswitch as MIDI footswitches 1-4 (CC 49-52); run it beside `just watch`
ms4:
    cargo run --bin pedalboard-ms4
