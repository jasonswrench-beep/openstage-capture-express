// SPDX-License-Identifier: Apache-2.0
//! The global hotkeys on a Mac (spec section 8.7), registered with Carbon's `RegisterEventHotKey` so they work while another program
//! has the focus. It is the one way a Mac program can own a key combination everywhere, needs no permission, and is what the Mac's
//! own menu-bar utilities use; the Mac delivers a hotkey to the program's main thread only, so registering and the handler live there.
//!
//! Command takes the place of Ctrl on a Mac: the defaults are Shift+Cmd+F7, F8 and F9 ([`DEFAULTS`]). On most Mac keyboards the top
//! row is brightness, volume and media keys, and F7 to F9 are reached by holding Fn, unless "Use F1, F2, etc. keys as standard
//! function keys" is on in System Settings, Keyboard. The Mac sees Fn+F7 as F7, so the hotkey works either way; the Settings screen
//! says so. A key combination the Mac keeps for itself (Cmd+Q, Shift+Cmd+3 to 6, ...) is refused when it is chosen
//! (`KeyCombo::check_on`), and refused again here in case a settings file was edited by hand.
//!
//! If another program already holds a hotkey, that one is left unassigned and the reason is kept in words for the capture bar to
//! show; Express never fails to start because of a hotkey.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use dispatch2::DispatchQueue;
use openstage_express_core::hotkey::KeySystem;

pub use openstage_express_core::hotkey::{HotkeyAction as Action, KeyCombo as Hotkey, DEFAULTS};

use crate::keys::mac_code_of;

type OSStatus = i32;
type EventTargetRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventHandlerUPP = unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(key: EventHotKeyRef) -> OSStatus;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerUPP,
        count: u32,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out: *mut EventHandlerRef,
    ) -> OSStatus;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        actual_type: *mut u32,
        size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> OSStatus;
}

const fn four(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

// Carbon's modifier bits (Events.h).
const CMD_KEY: u32 = 0x0100;
const SHIFT_KEY: u32 = 0x0200;
const OPTION_KEY: u32 = 0x0800;
const CONTROL_KEY: u32 = 0x1000;

const K_EVENT_CLASS_KEYBOARD: u32 = four(b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = four(b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = four(b"hkid");
/// Express's mark on its own hotkeys, so the handler never acts on another's.
const SIGNATURE: u32 = four(b"OSCE");
/// Carbon's answer when another program already holds the combination.
const EVENT_HOT_KEY_EXISTS_ERR: OSStatus = -9878;

/// What Carbon wants to be told about the modifier keys. A hotkey's `win` is the Command key on a Mac.
fn modifiers(key: &Hotkey) -> u32 {
    let mut m = 0;
    if key.ctrl {
        m |= CONTROL_KEY;
    }
    if key.alt {
        m |= OPTION_KEY;
    }
    if key.shift {
        m |= SHIFT_KEY;
    }
    if key.win {
        m |= CMD_KEY;
    }
    m
}

/// Why a hotkey could not be set, in words for the person.
pub fn problem_words(action: Action, key: &Hotkey, mac_error: i32) -> String {
    let keys = key.describe_on(KeySystem::Mac);
    if mac_error == EVENT_HOT_KEY_EXISTS_ERR {
        format!(
            "{keys} ({}) is already used by another program, so it is not set. You can still use the buttons on the capture bar.",
            action.words()
        )
    } else {
        format!(
            "The Mac would not set {keys} ({}), error code {mac_error}. You can still use the buttons on the capture bar.",
            action.words()
        )
    }
}

/// Every hotkey Express has registered, by its number, with where to send it.
struct Registry {
    next_id: u32,
    senders: HashMap<u32, (Action, Sender<Action>)>,
    handler_installed: bool,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry { next_id: 1, senders: HashMap::new(), handler_installed: false }))
}

/// Carbon calls this on the main thread when one of the program's hotkeys is pressed.
unsafe extern "C" fn on_hotkey(_call: EventHandlerCallRef, event: EventRef, _data: *mut c_void) -> OSStatus {
    let mut id = EventHotKeyID::default();
    let status = unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            std::mem::size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            &mut id as *mut EventHotKeyID as *mut c_void,
        )
    };
    if status == 0 && id.signature == SIGNATURE {
        let registry = registry().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((action, tx)) = registry.senders.get(&id.id) {
            let _ = tx.send(*action);
        }
    }
    0
}

/// Run `work` on the main thread and wait for its answer (at once if this is the main thread).
fn on_main_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    if unsafe { libc::pthread_main_np() } == 1 {
        work()
    } else {
        let mut answer = None;
        DispatchQueue::main().exec_sync(|| answer = Some(work()));
        answer.expect("the main thread ran the work")
    }
}

/// A registered hotkey's handle, which may be handed to the main thread to let it go.
struct Registered(EventHotKeyRef);
// SAFETY: the handle is only an opaque number here; it is used on the main thread only.
unsafe impl Send for Registered {}

/// Register `wanted` on the main thread. Returns the problems, the working ones and the handles to let go.
/// What registering gives: the problems in words, the hotkeys that work, and the handles to let go.
type Outcome = (Vec<String>, Vec<(Action, Hotkey)>, Vec<(u32, Registered)>);

fn register(wanted: Vec<(Action, Hotkey)>, tx: Sender<Action>) -> Outcome {
    let mut problems = Vec::new();
    let mut working = Vec::new();
    let mut handles = Vec::new();
    let mut registry = registry().lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        if !registry.handler_installed {
            let spec = EventTypeSpec { event_class: K_EVENT_CLASS_KEYBOARD, event_kind: K_EVENT_HOT_KEY_PRESSED };
            let mut handler: EventHandlerRef = std::ptr::null_mut();
            let status = InstallEventHandler(
                GetApplicationEventTarget(),
                on_hotkey,
                1,
                &spec,
                std::ptr::null_mut(),
                &mut handler,
            );
            if status != 0 {
                problems.push(format!(
                    "The Mac would not let the hotkeys be heard (error code {status}). You can use the buttons on the capture bar."
                ));
                return (problems, working, handles);
            }
            registry.handler_installed = true;
        }
        for (action, key) in wanted {
            if let Err(why) = key.check_on(KeySystem::Mac) {
                problems.push(format!("{} ({}) is not set: {why}", key.describe_on(KeySystem::Mac), action.words()));
                continue;
            }
            let Some(code) = mac_code_of(key.vk) else {
                problems.push(format!(
                    "{} ({}) is not a key a Mac keyboard has. Choose another key.",
                    key.describe_on(KeySystem::Mac),
                    action.words()
                ));
                continue;
            };
            let id = registry.next_id;
            registry.next_id += 1;
            let mut handle: EventHotKeyRef = std::ptr::null_mut();
            let status = RegisterEventHotKey(
                u32::from(code),
                modifiers(&key),
                EventHotKeyID { signature: SIGNATURE, id },
                GetApplicationEventTarget(),
                0,
                &mut handle,
            );
            if status == 0 && !handle.is_null() {
                registry.senders.insert(id, (action, tx.clone()));
                handles.push((id, Registered(handle)));
                working.push((action, key));
            } else {
                problems.push(problem_words(action, &key, status));
            }
        }
    }
    (problems, working, handles)
}

/// The hotkeys, listening. Dropping this lets them go.
pub struct Hotkeys {
    events: Receiver<Action>,
    /// Hotkeys that could not be set, each in words.
    pub problems: Vec<String>,
    /// The hotkeys that are set, which is `wanted` less the ones in `problems`.
    pub working: Vec<(Action, Hotkey)>,
    handles: Vec<(u32, Registered)>,
}

impl Hotkeys {
    /// Register `wanted`. This does not fail: a hotkey that cannot be set is listed in `problems`. The Mac hands hotkeys to the main
    /// thread, so this registers them there (and waits for it, so it must not be called from code the main thread is waiting on).
    pub fn start(wanted: &[(Action, Hotkey)]) -> Hotkeys {
        let (tx, events) = mpsc::channel::<Action>();
        let wanted = wanted.to_vec();
        let (problems, working, handles) = on_main_thread(move || register(wanted, tx));
        Hotkeys { events, problems, working, handles }
    }

    /// The next hotkey pressed, waiting up to `wait` for one.
    pub fn next(&self, wait: Duration) -> Result<Action, RecvTimeoutError> {
        self.events.recv_timeout(wait)
    }

    pub fn try_next(&self) -> Option<Action> {
        self.events.try_recv().ok()
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        let handles = std::mem::take(&mut self.handles);
        if handles.is_empty() {
            return;
        }
        {
            let mut registry = registry().lock().unwrap_or_else(|e| e.into_inner());
            for (id, _) in &handles {
                registry.senders.remove(id);
            }
        }
        let let_go = move || {
            for (_, handle) in handles {
                unsafe {
                    UnregisterEventHotKey(handle.0);
                }
            }
        };
        if unsafe { libc::pthread_main_np() } == 1 {
            let_go();
        } else {
            // Not waited for: the main thread may be the one waiting for this to be dropped.
            DispatchQueue::main().exec_async(let_go);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modifiers_become_carbon_flags_with_command_where_windows_has_its_key() {
        assert_eq!(modifiers(&Hotkey::shift_cmd_f(7)), SHIFT_KEY | CMD_KEY);
        let all = modifiers(&Hotkey { ctrl: true, alt: true, shift: true, win: true, vk: 0x76 });
        assert_eq!(all, CONTROL_KEY | OPTION_KEY | SHIFT_KEY | CMD_KEY);
        assert_eq!(modifiers(&Hotkey { ctrl: false, alt: false, shift: false, win: false, vk: 0x76 }), 0);
    }

    #[test]
    fn the_message_for_a_taken_hotkey_says_which_in_the_macs_words_and_what_to_do() {
        let words = problem_words(Action::CaptureNow, &Hotkey::shift_cmd_f(9), EVENT_HOT_KEY_EXISTS_ERR);
        assert!(words.contains("Shift+Cmd+F9"), "{words}");
        assert!(words.contains("capture now"), "{words}");
        assert!(words.contains("another program"), "{words}");
        assert!(words.contains("buttons on the capture bar"), "{words}");
        let other = problem_words(Action::StartOrFinish, &Hotkey::shift_cmd_f(7), -50);
        assert!(other.contains("error code -50"), "{other}");
    }

    #[test]
    fn the_four_letter_codes_are_carbons() {
        assert_eq!(K_EVENT_CLASS_KEYBOARD, 0x6B65_7962);
        assert_eq!(TYPE_EVENT_HOT_KEY_ID, 0x686B_6964);
        assert_eq!(K_EVENT_PARAM_DIRECT_OBJECT, 0x2D2D_2D2D);
    }
}
