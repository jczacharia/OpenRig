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
os-build app="rpi5-pedalboard-app" key="~/.ssh/id_ed25519.pub":
    mkdir -p os/keys
    cp {{ key }} os/keys/authorized_keys
    # The first image has no app to rebuild
    [ ! -f os/output/rpi5/target/etc/pedalboard-release ] || make -C os docker-{{ app }}
    make -C os docker-rpi5

# Put this checkout on the pedal for real playing: `os-deploy` with the app fully optimized (longer build)
os-deploy-release pedal="root@openrig-42a7.local": (os-deploy pedal "rpi5-pedalboard-app")

# Put this checkout on the pedal, no flashing: the app alone when its system is up to date, else the whole system (longer, restarts the pedal)
os-deploy pedal="root@openrig-42a7.local" app="app-rpi5":
    #!/usr/bin/env zsh
    set -eu
    on_pedal() { ssh -o ConnectTimeout=5 -o ServerAliveInterval=5 "{{ pedal }}" "$@" }
    os_id='s/^OS_ID="\(.*\)"/\1/p'
    before=$(on_pedal pedalboard-update status | grep '^running:')
    pedal_id=$(on_pedal cat /etc/pedalboard-release | sed -n "$os_id")
    tree_id=$(sh os/os-id.sh rpi5)
    # An app update is built for the system of the last image build
    image_id=$(sed -n "$os_id" os/output/rpi5/target/etc/pedalboard-release || true)
    echo "pedal $pedal_id, checkout $tree_id, last image $image_id"
    if [[ $tree_id == $pedal_id && $image_id == $pedal_id ]]; then 
        make -C os docker-{{ app }}
        make -C os install-app-rpi5 PEDAL="{{ pedal }}"
    else
        {{ just_executable() }} os-build {{ app }}
        on_pedal 'f=/data/update.raucb; cat >$f && pedalboard-update install $f; s=$?; rm -f $f; exit $s' <os/output/rpi5/images/update.raucb
        # The connection drops with the restart; the check below tells how it went
        on_pedal pedalboard-update reboot || true
    fi
    echo "On trial: kept after 30 s of running, else rolled back"
    for _ in {1..120}; do
        sleep 5
        if on_pedal '[ ! -e /data/app/next ] && pedalboard-update settled' 2>/dev/null; then
            after=$(on_pedal pedalboard-update status | grep '^running:')
            echo "$after"
            if [[ $after == $before ]]; then
                echo "Rolled back: the pedal runs what it ran before" >&2
                exit 1
            fi
            exit 0
        fi
    done
    echo "No answer after 10 minutes: check the pedal" >&2
    exit 1 

# Try src/bin/ms4.rs on the pedal without restarting the app: the bridge alone, until the app or the pedal restarts. Keep it with `os-deploy`
os-deploy-ms4 pedal="root@openrig-42a7.local":
    #!/usr/bin/env zsh
    set -eu
    make -C os docker-app-rpi5
    ssh "{{ pedal }}" 'set -e
        grep -q /run/pedalboard/ms4 /usr/libexec/pedalboard/ms4 || { echo "This pedal needs one just os-deploy first" >&2; exit 1; }
        cd /run/pedalboard
        cat >ms4-dev.tmp
        chmod 755 ms4-dev.tmp
        mv ms4-dev.tmp ms4-dev
        echo /run/pedalboard/ms4-dev >ms4
        killall pedalboard-ms4 2>/dev/null || true
        sleep 3
        pidof pedalboard-ms4 >/dev/null || { echo "The bridge does not run: is the adapter plugged in? Last log:" >&2; grep "ms4:" /var/log/messages | tail -5 >&2; exit 1; }
        echo "MS-4 bridge replaced"' <os/output/rpi5/build/pedalboard-local/target/aarch64-unknown-linux-gnu/release/pedalboard-ms4

# The checks CI runs (CONTRIBUTING.md, "Pull requests")
ci-check:
    cargo fmt --check
    cargo clippy --all-targets
    cargo test
