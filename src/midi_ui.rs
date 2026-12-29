//! MIDI on the UI thread: the commands of `pedalboard::midi` (presets,
//! setlists, scenes, footswitches, looper, tap tempo, tuner, navigation
//! with the encoder's key presses), the controls
//! learned by the blocks, the clock, and Settings → MIDI.
//!
//! Learning, in the block editor: tap MIDI, then touch a control and move a
//! pedal or knob of the controller (in either order). The learned control
//! stays shown with its range (heel / toe), and its controller then plays
//! as usual so the range can be tried. A footswitch (CC 49–56) becomes a
//! stomp switch of the control: latching when pressed quickly, momentary
//! when held. An A/B split learns the same way from the rack.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model};
#[cfg(feature = "midi")]
use tracing::error;

use pedalboard::midi::{MidiAssign, MidiTarget, TOE};
use pedalboard::state::AppState;
#[cfg(feature = "midi")]
use pedalboard::{
    midi::{self, MidiAction, MidiMessage},
    state::PresetStep,
};

#[cfg(feature = "midi")]
use crate::{live_ui, show_status};
use crate::{report, App};

/// The activity LED stays lit this long after a message
const ACTIVITY: Duration = Duration::from_millis(120);
/// No clock for this long: the tempo is back in the player's hands
const CLOCK_LOST: Duration = Duration::from_secs(1);
/// Held this long while learning, a footswitch is momentary
#[cfg(feature = "midi")]
const LEARN_HOLD: Duration = Duration::from_secs(2);
/// `midi-learn-target` when no control is touched
const NO_TARGET: i32 = -2;
/// `midi-learn-target` of the block's on/off switch
const BYPASS_TARGET: i32 = -1;
/// Most steps one navigation message moves, so a stray value (an absolute
/// knob at 0) cannot run through a whole list
#[cfg(feature = "midi")]
const NAVIGATE_MAX_STEPS: u8 = 8;

#[derive(Default)]
#[cfg_attr(not(feature = "midi"), allow(dead_code))]
struct Midi {
    /// Group of 128 presets chosen by CC 0
    group: usize,
    last_message: Option<Instant>,
    last_clock: Option<Instant>,
    /// Tempo of the running clock
    clock_bpm: Option<f32>,
    /// Learning: the controller moved, or the control touched, first
    learn_controller: Option<u8>,
    learn_target: Option<MidiTarget>,
    /// Learning: the footswitch held down, and since when
    learn_press: Option<(usize, Instant)>,
    /// Learning: the footswitch moved first was held (momentary)
    learn_momentary: bool,
    /// Settings → MIDI: the next controller moved is the expression pedal
    learn_expression: bool,
    /// Navigation button presses so far; the one held down (0: none),
    /// until it is released or a long press consumes it
    nav_presses: u32,
    nav_held: u32,
    timer: Option<slint::Timer>,
    #[cfg(feature = "midi")]
    io: Option<crate::midi_io::MidiIo>,
}

thread_local! {
    static MIDI: RefCell<Midi> = RefCell::default();
}

/// `network`: the gate of network MIDI sessions, on the pedalboard OS
pub fn setup(
    app: &App,
    state: &Arc<AppState>,
    network: Option<Arc<pedalboard::network_midi::Gate>>,
) {
    let settings = state.midi_settings();
    app.set_midi_channel(i32::from(settings.channel));
    app.set_midi_clock(settings.clock);
    app.set_midi_switch_release(settings.switch_release);
    app.set_midi_expression(settings.expression.map_or(-1, i32::from));

    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_channel_changed(move |channel| {
        let Some(app) = weak.upgrade() else { return };
        st.set_midi_channel(channel.clamp(0, 16) as u8);
        app.set_midi_channel(i32::from(st.midi_settings().channel));
    });
    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_clock_changed(move |on| {
        let Some(app) = weak.upgrade() else { return };
        st.set_midi_clock(on);
        app.set_midi_clock(on);
        if !on {
            app.set_tempo_clock(false);
        }
    });
    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_switch_release_changed(move |on| {
        let Some(app) = weak.upgrade() else { return };
        st.set_midi_switch_release(on);
        app.set_midi_switch_release(on);
    });
    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_expression_step(move |steps| {
        let Some(app) = weak.upgrade() else { return };
        let current = st.midi_settings().expression;
        learn_expression(&app, false);
        set_expression(&app, &st, pedalboard::midi::expression_step(current, steps));
    });
    let weak = app.as_weak();
    app.on_midi_expression_learn(move |on| {
        if let Some(app) = weak.upgrade() {
            learn_expression(&app, on);
        }
    });
    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_learn_toggled(move |on| {
        if let Some(app) = weak.upgrade() {
            start_learning(&app, &st, on);
        }
    });
    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_learn_touch(move |target| {
        if let Some(app) = weak.upgrade() {
            learn_touch(&app, &st, target);
        }
    });
    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_learn_range(move |heel, toe| {
        let Some(app) = weak.upgrade() else { return };
        let Some(assign) = shown_assign(&app, &st) else {
            return;
        };
        let clamp = |v: i32| v.clamp(0, i32::from(TOE)) as u8;
        st.set_midi_range(assign.instance_id, assign.target, clamp(heel), clamp(toe));
        show_target(&app, &st, assign.target);
    });
    let (weak, st) = (app.as_weak(), state.clone());
    app.on_midi_learn_clear(move |target| {
        let Some(app) = weak.upgrade() else { return };
        let (Some(id), Some(target)) = (selected(&app), learn_target(target)) else {
            return;
        };
        st.clear_midi(id, target);
        crate::refresh_chain(&app, &st);
        crate::live_ui::refresh(&app, &st);
        if in_rack(&app) {
            start_learning(&app, &st, true);
        } else {
            reset_learning(&app, "Cleared. Touch another control, or Done.");
        }
    });

    // Activity LED, clock loss, blocks switched off by their pedal at rest
    let (weak, st) = (app.as_weak(), state.clone());
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            let Some(app) = weak.upgrade() else { return };
            let now = Instant::now();
            let old = |t: Option<Instant>, d| t.is_none_or(|t| now.duration_since(t) > d);
            // Not borrowed while the UI is told
            let (quiet, clock_lost) = MIDI.with(|m| {
                let mut m = m.borrow_mut();
                let lost = m.clock_bpm.is_some() && old(m.last_clock, CLOCK_LOST);
                if lost {
                    m.clock_bpm = None;
                }
                (old(m.last_message, ACTIVITY), lost)
            });
            if quiet && app.get_midi_activity() {
                app.set_midi_activity(false);
            }
            if clock_lost {
                app.set_tempo_clock(false);
            }
            let rested = st.pedals_rested(now);
            if !rested.is_empty() && crate::show_controlled(&app, &st, rested) {
                crate::live_ui::refresh(&app, &st);
            }
        },
    );
    MIDI.with(|m| m.borrow_mut().timer = Some(timer));

    // Without MIDI support there are no sessions to gate
    #[cfg(not(feature = "midi"))]
    drop(network);
    #[cfg(feature = "midi")]
    {
        let (weak, st) = (app.as_weak(), state.clone());
        let send = move |event| {
            let st = st.clone();
            crate::ui(&weak, move |app| on_event(app, &st, event));
        };
        let st = state.clone();
        let forward = move |bytes: &[u8]| st.forward_midi(bytes);
        match crate::midi_io::start(network, send, forward) {
            Ok(io) => {
                app.set_midi_available(true);
                MIDI.with(|m| m.borrow_mut().io = Some(io));
            }
            Err(e) => unavailable(app, &format!("{e:#}")),
        }
    }
    #[cfg(not(feature = "midi"))]
    app.set_midi_available(false);
}

#[cfg(feature = "midi")]
fn on_event(app: &App, state: &AppState, event: crate::midi_io::MidiEvent) {
    use crate::midi_io::MidiEvent;
    match event {
        MidiEvent::Devices(names) => app.set_midi_devices(names.join(", ").into()),
        MidiEvent::Clock(bpm) => clock(app, state, bpm),
        MidiEvent::Message(message) => on_message(app, state, message),
        MidiEvent::Unavailable(e) => unavailable(app, &e),
    }
}

/// MIDI could not be initialized: said once, nothing is tried again
#[cfg(feature = "midi")]
fn unavailable(app: &App, e: &str) {
    error!(error = e, "MIDI disabled");
    app.set_midi_available(false);
    app.set_midi_devices(format!("MIDI unavailable: {e}").into());
}

/// A clock is running (with its tempo when it changed): it sets the tempo,
/// including after a preset change brought its own
#[cfg(feature = "midi")]
fn clock(app: &App, state: &AppState, bpm: Option<f32>) {
    if !state.midi_settings().clock {
        return;
    }
    let bpm = MIDI.with(|m| {
        let mut m = m.borrow_mut();
        m.last_clock = Some(Instant::now());
        if bpm.is_some() {
            m.clock_bpm = bpm;
        }
        m.clock_bpm
    });
    app.set_tempo_clock(bpm.is_some());
    if let Some(bpm) = bpm {
        if state.tempo() != pedalboard::state::tempo::clamp_bpm(bpm) {
            live_ui::show_tempo(app, state, state.set_tempo(bpm));
        }
    }
}

#[cfg(feature = "midi")]
fn on_message(app: &App, state: &AppState, message: MidiMessage) {
    MIDI.with(|m| m.borrow_mut().last_message = Some(Instant::now()));
    app.set_midi_activity(true);
    let settings = state.midi_settings();

    // Settings → MIDI: the controller moved is the expression pedal (global
    // commands keep their meaning)
    if let MidiMessage::Control {
        channel,
        controller,
        ..
    } = message
    {
        if MIDI.with(|m| m.borrow().learn_expression)
            && settings.listens(channel)
            && !midi::is_global(controller)
        {
            learn_expression(app, false);
            set_expression(app, state, Some(controller));
            return;
        }
    }

    // Learning in the editor (an A/B split: in the rack): controllers go to
    // the control being learned
    if app.get_midi_learning() {
        if let MidiMessage::Control {
            channel,
            controller,
            value,
        } = message
        {
            if settings.listens(channel) {
                let learned = if midi::CC_FOOTSWITCH.contains(&controller) {
                    learn_footswitch(app, state, controller, value >= 64)
                } else {
                    learn_controller(app, state, controller)
                };
                if learned {
                    return;
                }
            }
        }
    }

    let Some(action) = midi::action(message, &settings) else {
        return;
    };
    match action {
        MidiAction::Program(n) => program(app, state, usize::from(n)),
        MidiAction::BankMsb(group) => MIDI.with(|m| m.borrow_mut().group = usize::from(group)),
        MidiAction::Bank(0) => {
            if state.current_setlist_id().is_some() {
                state.close_setlist();
                crate::refresh_setlists(app, state);
            }
        }
        MidiAction::Bank(n) => match usize::from(n)
            .checked_sub(1)
            .and_then(|i| state.list_setlists().into_iter().nth(i))
        {
            Some(setlist) => {
                if state.current_setlist_id().as_ref() != Some(&setlist.id) {
                    report(app, state.load_setlist(&setlist.id));
                    crate::refresh_setlists(app, state);
                }
            }
            None => show_status(app, format!("No setlist {}", n).into()),
        },
        MidiAction::Footswitch(slot, high) => live_ui::midi_switch(app, state, slot, high),
        MidiAction::Start => state.transport_start(),
        MidiAction::Looper(pedalboard::midi::LooperAction::FirstNote(on)) => {
            crate::looper_ui::set_first_note(app, state, on)
        }
        MidiAction::Looper(action) => {
            use pedalboard::midi::LooperAction;
            state.looper_control(|looper| match action {
                LooperAction::Record => looper.record(),
                LooperAction::Overdub => looper.overdub(),
                LooperAction::Play => looper.play(),
                LooperAction::Stop => looper.stop(),
                LooperAction::Undo => looper.undo(),
                LooperAction::Redo => looper.redo(),
                LooperAction::HalfSpeed(on) => looper.set_half_speed(on),
                LooperAction::Track(track) => looper.select(track),
                LooperAction::TrackStep(step) => {
                    looper.select_next(step == pedalboard::midi::Step::Next)
                }
                LooperAction::Mute(on) => looper.set_muted(looper.selected(), on),
                LooperAction::FirstNote(_) => {}
            })
        }
        MidiAction::Tap => live_ui::tap(app, state),
        MidiAction::Tuner => live_ui::toggle_tuner(app),
        MidiAction::Metronome(on) => crate::metronome_ui::set_on(app, state, on),
        MidiAction::Scene(slot) => live_ui::select_scene(app, state, slot),
        MidiAction::SceneStep(step) => live_ui::step_scene(app, state, step),
        MidiAction::Mode(mode) => live_ui::set_mode(app, state, mode),
        MidiAction::ModeStep(step) => live_ui::step_mode(app, state, step),
        MidiAction::PresetStep(step) => match state.preset_step(step) {
            Some(PresetStep::Slot(slot)) => crate::setlist_slot(app, state, slot),
            Some(PresetStep::Preset(id)) => crate::load_preset(app, state, &id),
            None => {}
        },
        MidiAction::Navigate(steps) => navigate(app, steps),
        MidiAction::NavigateButton(down) => navigate_button(app, down),
        MidiAction::Controller { controller, value } => controlled(app, state, controller, value),
    }
}

/// CC 57: the arrow keys the encoder sends when turned
#[cfg(feature = "midi")]
fn navigate(app: &App, steps: i8) {
    use slint::platform::Key;
    let key = if steps > 0 {
        Key::RightArrow
    } else {
        Key::LeftArrow
    };
    for _ in 0..steps.unsigned_abs().min(NAVIGATE_MAX_STEPS) {
        crate::press_key(app, key);
    }
}

/// CC 58: as the encoder's button, Return when released, or Escape once
/// held for a long press
#[cfg(feature = "midi")]
fn navigate_button(app: &App, down: bool) {
    use slint::platform::Key;
    if !down {
        if MIDI.with(|m| std::mem::take(&mut m.borrow_mut().nav_held)) != 0 {
            crate::press_key(app, Key::Return);
        }
        return;
    }
    let press = MIDI.with(|m| {
        let mut m = m.borrow_mut();
        m.nav_presses = m.nav_presses.wrapping_add(1).max(1);
        m.nav_held = m.nav_presses;
        m.nav_presses
    });
    let weak = app.as_weak();
    slint::Timer::single_shot(pedalboard::hardware::LONG_PRESS, move || {
        let held = MIDI.with(|m| {
            let mut m = m.borrow_mut();
            let held = m.nav_held == press;
            if held {
                m.nav_held = 0;
            }
            held
        });
        if let (true, Some(app)) = (held, weak.upgrade()) {
            crate::press_key(&app, Key::Escape);
        }
    });
}

/// Program Change: a slot of the setlist, or a preset of the list. The
/// preset already playing is not reloaded (a controller resending its PC
/// would restart the tails).
#[cfg(feature = "midi")]
fn program(app: &App, state: &AppState, n: usize) {
    if state.current_setlist_id().is_some() {
        if state.active_setlist_slot() != Some(n) {
            crate::setlist_slot(app, state, n);
        }
        return;
    }
    let index = MIDI.with(|m| m.borrow().group) * 128 + n;
    match state.preset_refs().get(index) {
        Some((id, _)) if state.current_preset_id().as_ref() == Some(id) => {}
        Some((id, _)) => crate::load_preset(app, state, id),
        None => show_status(app, format!("No preset {}", index + 1).into()),
    }
}

/// A learned controller moved: show what it changed
#[cfg(feature = "midi")]
fn controlled(app: &App, state: &AppState, controller: u8, value: u8) {
    let changed = state.midi_controller(controller, value);
    if changed.is_empty() {
        return;
    }
    if crate::show_controlled(app, state, changed) {
        live_ui::refresh(app, state);
    }
}

/// Wait, or stop waiting, for the expression pedal to move
fn learn_expression(app: &App, on: bool) {
    MIDI.with(|m| m.borrow_mut().learn_expression = on);
    app.set_midi_expression_learning(on);
}

/// Set the expression pedal: the pedals of the chain follow it at once
fn set_expression(app: &App, state: &AppState, controller: Option<u8>) {
    report(app, state.set_midi_expression(controller));
    app.set_midi_expression(state.midi_settings().expression.map_or(-1, i32::from));
    crate::refresh_chain(app, state);
}

fn selected(app: &App) -> Option<usize> {
    usize::try_from(app.get_selected_instance_id()).ok()
}

fn learn_target(target: i32) -> Option<MidiTarget> {
    match target {
        BYPASS_TARGET => Some(MidiTarget::Bypass),
        i => usize::try_from(i).ok().map(MidiTarget::Parameter),
    }
}

/// Learning an A/B split, from its panel in the rack: its only target is
/// A/B, already touched
fn in_rack(app: &App) -> bool {
    app.get_current_view() == crate::View::Rack
}

fn start_learning(app: &App, state: &AppState, on: bool) {
    app.set_midi_learning(on);
    MIDI.with(|m| m.borrow_mut().learn_press = None);
    reset_learning(
        app,
        if on {
            "Touch a control, then press a footswitch, or move a pedal or knob."
        } else {
            ""
        },
    );
    if on && in_rack(app) {
        learn_touch(app, state, BYPASS_TARGET);
    }
}

fn reset_learning(app: &App, message: &str) {
    MIDI.with(|m| {
        let mut m = m.borrow_mut();
        m.learn_controller = None;
        m.learn_target = None;
        m.learn_momentary = false;
    });
    app.set_midi_learn_target(NO_TARGET);
    app.set_midi_learn_assigned(false);
    app.set_midi_learn_message(message.into());
}

/// A control of the editor was touched while learning
fn learn_touch(app: &App, state: &AppState, target: i32) {
    let Some(learned) = learn_target(target) else {
        return;
    };
    match MIDI.with(|m| m.borrow().learn_controller) {
        Some(controller) => assign(app, state, controller, learned),
        None => {
            MIDI.with(|m| m.borrow_mut().learn_target = Some(learned));
            show_target(app, state, learned);
            app.set_midi_learn_message(
                format!(
                    "{}: press a footswitch (hold it 2 s for on while held), or move a knob.",
                    target_name(app, learned)
                )
                .into(),
            );
        }
    }
}

/// A controller moved while learning; false when it is the one of the
/// control just learned, which then plays as usual (to try its range)
#[cfg(feature = "midi")]
fn learn_controller(app: &App, state: &AppState, controller: u8) -> bool {
    let waiting = waiting_target(app, state, Some(controller));
    if waiting.is_none() && shown_assign(app, state).is_some_and(|a| a.controller == controller) {
        return false;
    }
    // Navigation keeps working while learning, so a board with no touch
    // screen can still move to Done
    if matches!(controller, midi::CC_NAVIGATE | midi::CC_NAVIGATE_BUTTON) {
        return false;
    }
    if midi::is_global(controller) {
        app.set_midi_learn_message(
            format!(
                "CC {} is used for {}: pick another control on your controller.",
                controller,
                midi::global_name(controller)
            )
            .into(),
        );
        return true;
    }
    match waiting {
        Some(target) => assign(app, state, controller, target),
        None => {
            MIDI.with(|m| m.borrow_mut().learn_controller = Some(controller));
            app.set_midi_learn_target(NO_TARGET);
            app.set_midi_learn_assigned(false);
            app.set_midi_learn_message(
                format!("CC {}: now touch the control it drives.", controller).into(),
            );
        }
    }
    true
}

/// The target waiting for a controller. On an A/B split, any other
/// controller than its own replaces it.
#[cfg(feature = "midi")]
fn waiting_target(app: &App, state: &AppState, controller: Option<u8>) -> Option<MidiTarget> {
    let own = shown_assign(app, state).map(|a| a.controller);
    MIDI.with(|m| m.borrow().learn_target)
        .or_else(|| (in_rack(app) && own != controller).then_some(MidiTarget::Bypass))
}

/// The footswitch of the control shown in the banner, and whether it is
/// momentary
fn shown_switch(app: &App, state: &AppState) -> Option<(usize, bool)> {
    state.learned_switch(selected(app)?, learn_target(app.get_midi_learn_target())?)
}

/// A footswitch pressed or released while learning; false when it is the
/// one of the control just learned, which then plays as usual. Assigned as
/// soon as it is pressed: a controller sending one message per press
/// (Helix-style) never says how long it was held, and is latching.
#[cfg(feature = "midi")]
fn learn_footswitch(app: &App, state: &AppState, controller: u8, high: bool) -> bool {
    let slot = usize::from(controller - midi::CC_FOOTSWITCH.start());
    let shown = shown_switch(app, state).is_some_and(|(s, _)| s == slot);
    let press = MIDI.with(|m| {
        let mut m = m.borrow_mut();
        m.learn_press.take_if(|(s, _)| *s == slot && !high)
    });
    if let Some((_, since)) = press {
        // Its releases must not count as presses (Settings → MIDI)
        if !state.midi_settings().switch_release {
            state.set_midi_switch_release(true);
            app.set_midi_switch_release(true);
        }
        if since.elapsed() < LEARN_HOLD {
            return true;
        }
        if !shown {
            MIDI.with(|m| m.borrow_mut().learn_momentary = true);
        } else if report(app, state.set_stomp_momentary(slot, true)).is_some() {
            live_ui::refresh(app, state);
            app.set_midi_learn_message(
                format!(
                    "FS {}: on while held. Touch another control, or Done.",
                    slot + 1
                )
                .into(),
            );
        }
        return true;
    }
    if MIDI.with(|m| m.borrow().learn_target).is_none() && shown {
        // Tried at once, in the only mode where it plays the control
        return state.live_settings().mode != pedalboard::state::FootswitchMode::Stomp;
    }
    if !high && state.midi_settings().switch_release {
        return true;
    }
    MIDI.with(|m| {
        let mut m = m.borrow_mut();
        m.learn_press = Some((slot, Instant::now()));
        m.learn_momentary = false;
    });
    match waiting_target(app, state, Some(controller)) {
        Some(target) => assign(app, state, controller, target),
        None => {
            MIDI.with(|m| m.borrow_mut().learn_controller = Some(controller));
            app.set_midi_learn_target(NO_TARGET);
            app.set_midi_learn_assigned(false);
            app.set_midi_learn_message(
                format!("FS {}: now touch the control it switches.", slot + 1).into(),
            );
        }
    }
    true
}

/// Make a stomp switch play the target
fn assign_switch(app: &App, state: &AppState, slot: usize, id: usize, target: MidiTarget) {
    let name = target_name(app, target);
    let momentary = MIDI.with(|m| m.borrow().learn_momentary);
    crate::live_ui::release(app, state, slot);
    if report(app, state.learn_switch(slot, id, target, momentary)).is_none() {
        return;
    }
    crate::refresh_chain(app, state);
    crate::live_ui::refresh(app, state);
    let how = if momentary {
        "on while held"
    } else {
        "each press switches it"
    };
    let mode = if state.live_settings().mode == pedalboard::state::FootswitchMode::Stomp {
        ""
    } else {
        ", in Stomp mode"
    };
    reset_learning(app, &format!("FS {} → {name}: {how}{mode}.", slot + 1));
    show_target(app, state, target);
}

fn assign(app: &App, state: &AppState, controller: u8, target: MidiTarget) {
    let Some(id) = selected(app) else { return };
    let switches = pedalboard::midi::CC_FOOTSWITCH;
    if switches.contains(&controller) {
        let slot = usize::from(controller - switches.start());
        assign_switch(app, state, slot, id, target);
        return;
    }
    let name = target_name(app, target);
    if report(app, state.learn_midi(controller, id, target)).is_some() {
        crate::refresh_chain(app, state);
        // It may have been a footswitch's
        crate::live_ui::refresh(app, state);
        // The learned control stays shown, with its range to set
        let next = if in_rack(app) {
            "64–127 plays A, 0–63 B."
        } else {
            "Set its range, touch another control, or Done."
        };
        reset_learning(app, &format!("CC {controller} → {name}. {next}"));
        show_target(app, state, target);
    }
}

/// Show a touched control in the banner, with its range when it has a
/// controller
fn show_target(app: &App, state: &AppState, target: MidiTarget) {
    app.set_midi_learn_target(match target {
        MidiTarget::Bypass => BYPASS_TARGET,
        MidiTarget::Parameter(index) => index as i32,
    });
    let assign = selected(app).and_then(|id| state.midi_assign(id, target));
    let switch = shown_switch(app, state).is_some();
    app.set_midi_learn_assigned(assign.is_some() || switch);
    app.set_midi_learn_switch(switch);
    if let Some(assign) = assign {
        app.set_midi_learn_heel(i32::from(assign.heel));
        app.set_midi_learn_toe(i32::from(assign.toe));
    }
}

/// Assignment of the control shown in the banner
#[cfg_attr(not(feature = "midi"), allow(dead_code))]
fn shown_assign(app: &App, state: &AppState) -> Option<MidiAssign> {
    let target = learn_target(app.get_midi_learn_target())?;
    state.midi_assign(selected(app)?, target)
}

fn target_name(app: &App, target: MidiTarget) -> String {
    match target {
        MidiTarget::Bypass if in_rack(app) => "A/B".to_string(),
        MidiTarget::Bypass => "On / Off".to_string(),
        MidiTarget::Parameter(index) => app
            .get_selected_parameters()
            .iter()
            .find(|p| p.index == index as i32)
            .map(|p| p.name.to_string())
            .unwrap_or_else(|| format!("Parameter {}", index + 1)),
    }
}
