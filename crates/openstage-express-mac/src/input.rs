// SPDX-License-Identifier: Apache-2.0
//! The mouse and the keyboard on a Mac (spec sections 6.4 and 8.4): an event tap that only listens. It can never change, delay or
//! block what the person does, and the Mac sends it a copy of each mouse-button press and key press.
//!
//! As on Windows, the tap's callback does almost nothing: it works out what kind of thing happened, stamps it with the time and hands
//! it to a bounded queue without waiting. The Mac switches off a tap that is slow to answer (`kCGEventTapDisabledByTimeout`), the way
//! Windows removes a slow hook; the callback switches it straight back on when told so. The noting thread ([`crate::run`]) does
//! everything slow, and if it falls behind, what the tap hands over is thrown away and counted.
//!
//! **No key is ever recorded.** The callback reads the key's code and the modifier keys held, and in the same function decides one of
//! three things: Enter, Tab or Escape (which end a typing step), "a key that types something", or "nothing that matters here". Only
//! that answer leaves the function. [`Raw`] has no variant that could carry a key, so a character cannot reach the queue, a file or
//! the screen by accident. The characters themselves are never asked for. The text of a `Type` step is read from the field when typing
//! finishes (spec D8), never for a password field ([`crate::uia`]).
//!
//! Seeing keys needs the person's permission (Input Monitoring). If the Mac has not given it, the tap cannot start and the words say
//! where to turn it on.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use objc2_core_foundation::{kCFRunLoopCommonModes, CFMachPort, CFRetained, CFRunLoop};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, CGPreflightListenEventAccess, CGRequestListenEventAccess,
};
use openstage_express_core::builder::{Key, Mods, MouseButton};

use crate::hotkeys::Hotkey;
use crate::keys;
use crate::permissions::Permission;

/// How many happenings the tap may have handed over and not yet been dealt with before more are thrown away.
const QUEUE: usize = 8192;

/// What the tap hands over. There is deliberately no variant that carries a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Raw {
    /// A mouse button went down at this point of the desktop (in pixels), with these modifier keys held.
    Click { x: i32, y: i32, button: MouseButton, mods: Mods },
    /// A key that types something went down.
    Typing,
    /// Enter, Tab or Escape went down.
    Special(Key),
}

/// A happening and the moment it was seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamped {
    pub at: Instant,
    pub raw: Raw,
}

/// What a key that went down means to the capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyClass {
    /// Nothing the capture cares about: a modifier on its own, an arrow, a function key, a shortcut.
    Ignore,
    /// A key that puts something into a field (a letter, a digit, delete, a pasted text).
    Typing,
    /// Enter, Tab or Escape.
    Special(Key),
}

/// Decide what a key means, from its Mac key code and the modifiers held (Command is `meta`, Option is `alt`, Control is `ctrl`). The
/// code is looked at here and nowhere else. The rules are Windows' (`openstage-express-windows/src/input.rs`) in a Mac's terms:
///
/// * Enter, Tab and Escape end a typing step, unless they are part of a shortcut (Command, Option or Control held).
/// * Command makes a shortcut, except the four that change a field: paste, cut, undo and redo (Cmd+V, Cmd+X, Cmd+Z, Shift+Cmd+Z).
/// * Option, alone or with Shift, types a character on a Mac (Option+E, Option+2), so it counts as typing. (On Windows Alt alone is a
///   shortcut; there Ctrl with Alt types characters, which on a Mac is VoiceOver's pair and so is never typing.)
/// * Control alone makes a shortcut, except the text keys every Mac text field has that change it: Control+D, H, K, Y, T and O.
pub fn classify_key(code: u16, mods: Mods) -> KeyClass {
    let command = mods.ctrl || mods.alt || mods.meta;
    if !command {
        match code {
            keys::RETURN | keys::KEYPAD_ENTER => return KeyClass::Special(Key::Enter),
            keys::TAB => return KeyClass::Special(Key::Tab),
            keys::ESCAPE => return KeyClass::Special(Key::Escape),
            _ => {}
        }
    }
    if !keys::types_something(code) {
        return KeyClass::Ignore;
    }
    let letter = keys::letter_of(code);
    match (mods.ctrl, mods.alt, mods.meta) {
        (false, _, true) => {
            if matches!(letter, Some('V' | 'X' | 'Z')) {
                KeyClass::Typing
            } else {
                KeyClass::Ignore
            }
        }
        (true, _, true) => KeyClass::Ignore,
        (true, true, false) => KeyClass::Ignore,
        (true, false, false) => {
            if matches!(letter, Some('D' | 'H' | 'K' | 'Y' | 'T' | 'O')) {
                KeyClass::Typing
            } else {
                KeyClass::Ignore
            }
        }
        (false, true, false) | (false, false, false) => KeyClass::Typing,
    }
}

/// Whether this key, with exactly these modifiers held, is one of Express's own hotkeys (kept as Windows codes, with Command where
/// the Windows key is). The tap sees a hotkey's key press too, and it must not be counted as typing.
pub fn is_chord(chords: &[Hotkey], code: u16, mods: Mods) -> bool {
    chords.iter().any(|c| {
        keys::mac_code_of(c.vk) == Some(code)
            && c.ctrl == mods.ctrl
            && c.alt == mods.alt
            && c.shift == mods.shift
            && c.win == mods.meta
    })
}

/// Which modifier keys an event says are held.
fn mods_of(flags: CGEventFlags) -> Mods {
    Mods {
        ctrl: flags.contains(CGEventFlags::MaskControl),
        alt: flags.contains(CGEventFlags::MaskAlternate),
        shift: flags.contains(CGEventFlags::MaskShift),
        meta: flags.contains(CGEventFlags::MaskCommand),
    }
}

/// The modifier keys held right now.
pub fn current_mods() -> Mods {
    match CGEvent::new(None) {
        Some(event) => mods_of(CGEvent::flags(Some(&event))),
        None => Mods::none(),
    }
}

/// What the tap's callback needs. It lives on the tap thread, boxed, and the tap is given its address.
struct TapState {
    tx: SyncSender<Stamped>,
    dropped: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    /// Express's own hotkeys, which are never typing.
    chords: Vec<Hotkey>,
    /// Pixels to a point (2 on a Retina display), so the positions are in the same pixels as the pictures.
    scale: f64,
    /// The tap itself, so the callback can switch it back on when the Mac switches it off.
    port: Option<CFRetained<CFMachPort>>,
}

// SAFETY: the state is made on the calling thread with no tap in it (`port` is None) and moved to the tap thread, where the tap is
// made, kept and used; it never goes back.
unsafe impl Send for TapState {}

impl TapState {
    /// Hand a happening on. Nothing while capturing is paused. Never waits.
    fn hand_over(&self, raw: Raw) {
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        match self.tx.try_send(Stamped { at: Instant::now(), raw }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }
}

unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: the tap was made with the address of the boxed state, which outlives the tap (see `run_tap`).
    let state = unsafe { &*(user_info as *const TapState) };
    if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
        // The Mac switched the tap off (it was slow, or the person's input switched it off): switch it straight back on.
        if let Some(port) = &state.port {
            CGEvent::tap_enable(port, true);
        }
        return event.as_ptr();
    }
    let event_ref = unsafe { event.as_ref() };
    let button = if kind == CGEventType::LeftMouseDown {
        Some(MouseButton::Left)
    } else if kind == CGEventType::RightMouseDown {
        Some(MouseButton::Right)
    } else if kind == CGEventType::OtherMouseDown {
        match CGEvent::integer_value_field(Some(event_ref), CGEventField::MouseEventButtonNumber) {
            2 => Some(MouseButton::Middle),
            _ => Some(MouseButton::Other),
        }
    } else {
        None
    };
    if let Some(button) = button {
        let at = CGEvent::location(Some(event_ref));
        let mods = mods_of(CGEvent::flags(Some(event_ref)));
        let (x, y) = ((at.x * state.scale).round() as i32, (at.y * state.scale).round() as i32);
        state.hand_over(Raw::Click { x, y, button, mods });
    } else if kind == CGEventType::KeyDown {
        // The key code is read into `class` and goes no further.
        let class = {
            let code = CGEvent::integer_value_field(Some(event_ref), CGEventField::KeyboardEventKeycode) as u16;
            let mods = mods_of(CGEvent::flags(Some(event_ref)));
            if is_chord(&state.chords, code, mods) {
                KeyClass::Ignore
            } else {
                classify_key(code, mods)
            }
        };
        match class {
            KeyClass::Typing => state.hand_over(Raw::Typing),
            KeyClass::Special(key) => state.hand_over(Raw::Special(key)),
            KeyClass::Ignore => {}
        }
    }
    // A listening tap's answer is ignored: the event goes on unchanged.
    event.as_ptr()
}

fn mask(kind: CGEventType) -> CGEventMask {
    1u64 << kind.0
}

/// The run loop of the tap thread, to stop it from another thread.
struct LoopHandle(CFRetained<CFRunLoop>);
// SAFETY: a run loop may be stopped from any thread (CFRunLoopStop is thread-safe); nothing else is done with it here.
unsafe impl Send for LoopHandle {}

/// The thread that owns the tap. A tap works only while its thread's run loop runs.
fn run_tap(state: TapState, ready: mpsc::Sender<Result<LoopHandle, String>>) {
    let mut state = Box::new(state);
    let events = mask(CGEventType::LeftMouseDown)
        | mask(CGEventType::RightMouseDown)
        | mask(CGEventType::OtherMouseDown)
        | mask(CGEventType::KeyDown);
    let user_info = &mut *state as *mut TapState as *mut c_void;
    // SAFETY: the callback only reads the state, which stays where it is (boxed) until after the tap is switched off below.
    let port = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            events,
            Some(tap_callback),
            user_info,
        )
    };
    let Some(port) = port else {
        let _ = ready.send(Err(format!(
            "The Mac would not let {} watch the mouse buttons and the keyboard. {} {}",
            crate::APP_NAME,
            Permission::InputMonitoring.missing_words(),
            Permission::Accessibility.missing_words()
        )));
        return;
    };
    let (Some(source), Some(run_loop)) = (CFMachPort::new_run_loop_source(None, Some(&port), 0), CFRunLoop::current())
    else {
        let _ = ready.send(Err("The Mac would not let the program listen for clicks and keys.".to_string()));
        return;
    };
    run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    CGEvent::tap_enable(&port, true);
    state.port = Some(port.clone());
    let _ = ready.send(Ok(LoopHandle(run_loop)));
    CFRunLoop::run();
    CGEvent::tap_enable(&port, false);
    // `state` (and with it the sender) is let go here, which tells the other thread that nothing more will come.
    drop(state);
}

/// The running tap. Dropping this takes it out.
pub struct Hooks {
    inbox: Receiver<Stamped>,
    dropped: Arc<AtomicU64>,
    active: Arc<AtomicBool>,
    run_loop: Option<LoopHandle>,
    thread: Option<JoinHandle<()>>,
}

impl Hooks {
    /// Start the tap. It starts out active. `chords` are Express's own hotkeys, which are never counted as typing. Fails, in words that
    /// say where to turn it on, if the Mac has not allowed Express to see keys (Input Monitoring); the first time, the Mac asks.
    pub fn start(chords: &[Hotkey]) -> Result<Hooks, String> {
        if !CGPreflightListenEventAccess() && !CGRequestListenEventAccess() {
            return Err(Permission::InputMonitoring.missing_words());
        }
        let (tx, inbox) = mpsc::sync_channel::<Stamped>(QUEUE);
        let dropped = Arc::new(AtomicU64::new(0));
        let active = Arc::new(AtomicBool::new(true));
        let state = TapState {
            tx,
            dropped: Arc::clone(&dropped),
            active: Arc::clone(&active),
            chords: chords.to_vec(),
            scale: crate::screen::main_scale(),
            port: None,
        };
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("express-tap".into())
            .spawn(move || run_tap(state, ready_tx))
            .map_err(|e| format!("The program could not start watching the mouse and keyboard: {e}"))?;
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(run_loop)) => Ok(Hooks { inbox, dropped, active, run_loop: Some(run_loop), thread: Some(thread) }),
            Ok(Err(why)) => {
                let _ = thread.join();
                Err(why)
            }
            Err(_) => Err("The Mac did not set up the watching of the mouse and keyboard in time.".to_string()),
        }
    }

    /// While not active the tap hands nothing over (capturing is paused).
    pub fn set_active(&self, on: bool) {
        self.active.store(on, Ordering::Relaxed);
    }

    /// The next happening, waiting up to `wait` for one.
    pub fn next(&self, wait: Duration) -> Result<Stamped, RecvTimeoutError> {
        self.inbox.recv_timeout(wait)
    }

    /// How many happenings were thrown away because the queue was full.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        // Stopping the run loop ends the tap thread, which switches the tap off.
        if let Some(run_loop) = self.run_loop.take() {
            run_loop.0.stop();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u16 = 0x00;
    const C: u16 = 0x08;
    const D: u16 = 0x02;
    const S: u16 = 0x01;
    const V: u16 = 0x09;
    const X: u16 = 0x07;
    const Z: u16 = 0x06;
    const Q: u16 = 0x0C;
    const E: u16 = 0x0E;
    const K: u16 = 0x28;
    const F7: u16 = 0x62;

    fn none() -> Mods {
        Mods::none()
    }
    fn cmd() -> Mods {
        Mods { meta: true, ..Mods::none() }
    }
    fn option() -> Mods {
        Mods { alt: true, ..Mods::none() }
    }
    fn control() -> Mods {
        Mods { ctrl: true, ..Mods::none() }
    }
    fn shift() -> Mods {
        Mods { shift: true, ..Mods::none() }
    }

    #[test]
    fn return_tab_and_escape_are_the_special_keys() {
        assert_eq!(classify_key(keys::RETURN, none()), KeyClass::Special(Key::Enter));
        assert_eq!(classify_key(keys::KEYPAD_ENTER, none()), KeyClass::Special(Key::Enter));
        assert_eq!(classify_key(keys::TAB, none()), KeyClass::Special(Key::Tab));
        assert_eq!(classify_key(keys::ESCAPE, none()), KeyClass::Special(Key::Escape));
        assert_eq!(classify_key(keys::TAB, shift()), KeyClass::Special(Key::Tab), "Shift+Tab still leaves the field");
    }

    #[test]
    fn those_keys_inside_a_shortcut_are_not_special() {
        assert_eq!(classify_key(keys::TAB, cmd()), KeyClass::Ignore, "Cmd+Tab switches programs");
        assert_eq!(classify_key(keys::TAB, control()), KeyClass::Ignore, "Control+Tab switches tabs");
        assert_eq!(classify_key(keys::RETURN, cmd()), KeyClass::Ignore);
        assert_eq!(classify_key(keys::ESCAPE, option()), KeyClass::Ignore);
    }

    #[test]
    fn letters_digits_and_editing_keys_count_as_typing() {
        for code in [A, Z, 0x1D, 0x19, keys::SPACE, keys::DELETE, keys::FORWARD_DELETE, 0x2F, 0x52, 0x0A] {
            assert_eq!(classify_key(code, none()), KeyClass::Typing, "{code:#x}");
            assert_eq!(classify_key(code, shift()), KeyClass::Typing, "{code:#x} with Shift");
        }
    }

    #[test]
    fn keys_that_type_nothing_are_ignored() {
        // The arrows, Home, End, the page keys, F1, F7, F12, the modifiers on their own, Caps Lock, the volume keys.
        for code in [0x7B, 0x7C, 0x7D, 0x7E, 0x73, 0x77, 0x74, 0x79, 0x7A, F7, 0x6F, 0x37, 0x38, 0x3A, 0x3B, 0x39, 0x48]
        {
            assert_eq!(classify_key(code, none()), KeyClass::Ignore, "{code:#x}");
        }
    }

    #[test]
    fn command_shortcuts_are_not_typing_but_paste_cut_undo_and_redo_are() {
        assert_eq!(classify_key(S, cmd()), KeyClass::Ignore, "Cmd+S");
        assert_eq!(classify_key(C, cmd()), KeyClass::Ignore, "Cmd+C changes nothing");
        assert_eq!(classify_key(A, cmd()), KeyClass::Ignore, "Cmd+A");
        assert_eq!(classify_key(Q, cmd()), KeyClass::Ignore, "Cmd+Q");
        assert_eq!(classify_key(V, cmd()), KeyClass::Typing, "Cmd+V");
        assert_eq!(classify_key(X, cmd()), KeyClass::Typing, "Cmd+X");
        assert_eq!(classify_key(Z, cmd()), KeyClass::Typing, "Cmd+Z");
        assert_eq!(classify_key(Z, Mods { shift: true, meta: true, ..Mods::none() }), KeyClass::Typing, "Shift+Cmd+Z");
        assert_eq!(
            classify_key(V, Mods { alt: true, shift: true, meta: true, ..Mods::none() }),
            KeyClass::Typing,
            "paste and match style"
        );
        assert_eq!(classify_key(V, Mods { ctrl: true, meta: true, ..Mods::none() }), KeyClass::Ignore);
    }

    #[test]
    fn option_types_a_character_on_a_mac() {
        assert_eq!(classify_key(E, option()), KeyClass::Typing, "Option+E starts an accent");
        assert_eq!(
            classify_key(0x13, Mods { alt: true, shift: true, ..Mods::none() }),
            KeyClass::Typing,
            "Option+Shift+2"
        );
        assert_eq!(
            classify_key(E, Mods { alt: true, ctrl: true, ..Mods::none() }),
            KeyClass::Ignore,
            "VoiceOver's keys"
        );
    }

    #[test]
    fn control_is_a_shortcut_except_the_text_keys_that_change_a_field() {
        assert_eq!(classify_key(A, control()), KeyClass::Ignore, "Control+A moves to the start of the line");
        assert_eq!(classify_key(0x0E, control()), KeyClass::Ignore, "Control+E moves to the end");
        for code in [D, 0x04, K, 0x10, 0x11, 0x1F] {
            assert_eq!(classify_key(code, control()), KeyClass::Typing, "{code:#x}");
        }
    }

    #[test]
    fn a_hotkey_is_never_typing_but_the_same_key_without_its_modifiers_still_is() {
        let shift_cmd = Mods { shift: true, meta: true, ..Mods::none() };
        let chosen = [Hotkey { ctrl: false, alt: false, shift: true, win: true, vk: 0x5A }];
        assert_eq!(classify_key(Z, shift_cmd), KeyClass::Typing, "Shift+Cmd+Z is redo in a field");
        assert!(is_chord(&chosen, Z, shift_cmd), "but here it is the hotkey");
        assert!(!is_chord(&chosen, Z, cmd()), "Cmd+Z is not: the modifiers must match exactly");
        assert!(!is_chord(&chosen, X, shift_cmd), "another key is not");
        assert!(!is_chord(&[], Z, shift_cmd));
        let defaults: Vec<Hotkey> = crate::hotkeys::DEFAULTS.iter().map(|(_, k)| *k).collect();
        assert!(is_chord(&defaults, F7, shift_cmd), "Shift+Cmd+F7 is the usual start-or-finish key");
        assert!(!is_chord(&defaults, F7, cmd()));
    }

    /// What leaves the tap has no room for a key: if a variant that carries a code were ever added to `Raw`, this match would have to
    /// change, and the change would be seen in review.
    #[test]
    fn what_the_tap_hands_over_has_no_key_in_it() {
        fn what(raw: Raw) -> &'static str {
            match raw {
                Raw::Click { .. } => "click",
                Raw::Typing => "typing",
                Raw::Special(Key::Enter | Key::Tab | Key::Escape) => "special",
            }
        }
        assert_eq!(what(Raw::Typing), "typing");
        assert!(std::mem::size_of::<Raw>() <= 24, "a click and a few flags, nothing more");
    }
}
