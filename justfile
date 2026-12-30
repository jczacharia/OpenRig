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

# Record `claude-chrome` (start it first) in Chrome, with clicks and keys, until Ctrl+Shift+9 there or Ctrl+C here
# Record `claude-chrome` (start it first) for an agent: video, voice, every mouse press and release. Stop: Ctrl+Shift+9 in Chrome or Ctrl+C here
chrome-record port="8089":
    #!/usr/bin/env python3
    # Clipy records X11 only, so Chrome runs through XWayland, with a profile of its own that keeps the sign-in
    import json, os, re, shutil, subprocess, sys, time, urllib.request
    from Xlib import XK, display

    url = "http://localhost:{{ port }}/"
    profile = os.path.expanduser("~/.cache/openrig-chrome-record")
    for command, fix in {
        "clipy": "npm i -g @clipy/cli",
        "xwininfo": "sudo pacman -S xorg-xwininfo",
        "google-chrome-stable": "install google-chrome from the AUR",
    }.items():
        if not shutil.which(command):
            sys.exit(f"{command} is missing: {fix}")
    try:
        urllib.request.urlopen(url, timeout=5).close()
    except OSError as error:
        sys.exit(f"No app on {url} ({error}): run 'just claude-chrome {{ port }}' in another terminal first")

    def find_window():
        tree = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
        # The large one: Chrome also has tiny helper windows of the same class
        for line in tree.splitlines():
            match = re.search(r'(0x[0-9a-f]+) .*"openrig-record"\)\s+(\d+)x(\d+)', line)
            if match and int(match[2]) > 300 and int(match[3]) > 300:
                return match[1]

    if find_window():
        sys.exit("A recording window is already open: close it first")
    chrome = subprocess.Popen(
        ["google-chrome-stable", "--ozone-platform=x11", "--class=openrig-record", f"--user-data-dir={profile}",
         "--no-first-run", "--no-default-browser-check", "--window-size=1280,850", f"--app={url}"],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    try:
        deadline = time.time() + 20
        while not (window := find_window()):
            if time.time() > deadline:
                sys.exit("Chrome opened no X11 window in 20 s: is XWayland running (echo $DISPLAY)?")
            time.sleep(0.2)
        input("Sign in to OpenRig in the new window if it asks, then press Enter here to record ")

        # Clipy stops when its stdin closes; a session of its own keeps Ctrl+C here from killing it mid-save
        clipy = subprocess.Popen(["clipy", "record", "--local", "--mic", "--window", f"window:{window}", "--json"],
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, start_new_session=True)
        print("Ctrl+Shift+9 in Chrome (or Ctrl+C here) stops. Say what you do and what goes wrong.")
        screen = display.Display()
        hotkey = [screen.keysym_to_keycode(key) for key in (XK.XK_Control_L, XK.XK_Shift_L, XK.XK_9)]
        try:
            while clipy.poll() is None:
                keys = screen.query_keymap()
                if all(keys[code // 8] >> code % 8 & 1 for code in hotkey):
                    break
                time.sleep(0.03)
        except KeyboardInterrupt:
            pass
        print("Saving...")
        result = json.loads(clipy.communicate()[0] or "{}")
        if not result.get("ok"):
            sys.exit(f"Clipy saved nothing: {result.get('error', 'see its message above')}")
    finally:
        chrome.terminate()

    with open(os.path.join(result["dir"], "recording.cursor.json")) as log:
        kinds = [event["kind"] for event in json.load(log)["events"]]
    print(f"Logged {kinds.count('down')} presses, {kinds.count('up')} releases, {kinds.count('move')} moves")
    if "down" not in kinds:
        print("No press was logged: this recording does not show your clicks", file=sys.stderr)
    print(result["arec"])

# Build the Raspberry Pi 5 image with the app as it is now and an SSH key on it: os/output/rpi5/images/sdcard.img
os-build app="rpi5-pedalboard-app" key="~/.ssh/id_ed25519.pub":
    mkdir -p os/keys
    cp {{ key }} os/keys/authorized_keys
    # The first image has no app to rebuild
    [ ! -f os/output/rpi5/target/etc/pedalboard-release ] || make -C os docker-{{ app }}
    make -C os docker-rpi5

# Put this checkout on the pedal for real playing: `os-deploy` with the app fully optimized (longer build)
os-deploy-release pedal="root@10.42.0.211": (os-deploy pedal "rpi5-pedalboard-app")

# Put this checkout on the pedal, no flashing: the app alone when its system is up to date, else the whole system (longer, restarts the pedal)
os-deploy pedal="root@10.42.0.211" app="app-rpi5":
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

# The checks CI runs (CONTRIBUTING.md, "Pull requests")
ci-check:
    cargo fmt --check
    cargo clippy --all-targets
    cargo test
