// SPDX-License-Identifier: Apache-2.0
//! The global hotkeys as a person chooses them (spec section 8.7, and C1 and C7). This file knows nothing of Windows or the Mac: it
//! turns what was typed ("ctrl + shift + F7", "cmd + shift + K") into a key, writes it in each system's words, says in words why a key
//! cannot be used, and refuses the choices that would take a key from every other program, by Windows' rules or the Mac's.
//! Registering the keys is in `openstage-express-windows` (Windows) and `openstage-express-mac` (the Mac).
//!
//! A hotkey is typed as text rather than picked by pressing the keys. A box that waits for a key press has to take the keyboard from
//! the person, which is a trap for a keyboard user and unreadable for a screen reader; a text box works the same for everyone.

use serde::{Deserialize, Serialize, Serializer};

/// What a hotkey does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyAction {
    StartOrFinish,
    PauseOrResume,
    CaptureNow,
}

impl HotkeyAction {
    pub const ALL: [HotkeyAction; 3] =
        [HotkeyAction::StartOrFinish, HotkeyAction::PauseOrResume, HotkeyAction::CaptureNow];

    /// For example "start or finish", to finish "Ctrl+Shift+F7 ...".
    pub fn words(self) -> &'static str {
        match self {
            HotkeyAction::StartOrFinish => "start or finish",
            HotkeyAction::PauseOrResume => "pause or resume",
            HotkeyAction::CaptureNow => "capture now",
        }
    }

    /// The name of its box on the Settings screen.
    pub fn label(self) -> &'static str {
        match self {
            HotkeyAction::StartOrFinish => "Start or finish",
            HotkeyAction::PauseOrResume => "Pause or resume",
            HotkeyAction::CaptureNow => "Capture now",
        }
    }
}

/// Which system's keyboard a hotkey is written and checked for. The keys are the same four on both (a Mac's Control, Option, Shift
/// and Command are kept where Windows has Ctrl, Alt, Shift and the Windows key), but their names differ, and so do the keys each
/// system keeps for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySystem {
    Windows,
    Mac,
}

impl KeySystem {
    /// The system this program was built for. Every system that is not a Mac uses Windows' words and rules.
    pub const HERE: KeySystem = if cfg!(target_os = "macos") { KeySystem::Mac } else { KeySystem::Windows };

    /// The modifier keys' names in the order they are written: Ctrl, Alt, Shift, Windows; on a Mac Control, Option, Shift, Cmd (the
    /// order the Mac's own menus show them in).
    fn names(self) -> [&'static str; 4] {
        match self {
            KeySystem::Windows => ["Ctrl", "Alt", "Shift", "Windows"],
            KeySystem::Mac => ["Control", "Option", "Shift", "Cmd"],
        }
    }

    /// "Ctrl, Alt, Shift and Windows" (or the Mac's names), joined with `last` (and, or).
    fn all_names(self, last: &str) -> String {
        let [a, b, c, d] = self.names();
        format!("{a}, {b}, {c} {last} {d}")
    }

    fn example(self) -> &'static str {
        match self {
            KeySystem::Windows => "Ctrl+Shift+F7",
            KeySystem::Mac => "Shift+Cmd+F7",
        }
    }

    /// The highest function key the system's keyboards have: F24 on Windows, F20 on a Mac.
    fn last_function_key(self) -> u32 {
        match self {
            KeySystem::Windows => 24,
            KeySystem::Mac => 20,
        }
    }
}

/// A key with the modifier keys held with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyCombo {
    /// Ctrl on Windows, Control on a Mac.
    pub ctrl: bool,
    /// Alt on Windows, Option on a Mac.
    pub alt: bool,
    pub shift: bool,
    /// The Windows key on Windows, Command on a Mac.
    pub win: bool,
    /// The virtual-key code of the key itself (Windows' numbers for letters, digits and function keys, on both systems).
    pub vk: u32,
}

const VK_F1: u32 = 0x70;
const VK_F12: u32 = 0x7B;
const VK_F24: u32 = 0x87;

fn is_function_key(vk: u32) -> bool {
    (VK_F1..=VK_F24).contains(&vk)
}

fn is_character_key(vk: u32) -> bool {
    matches!(vk, 0x30..=0x39 | 0x41..=0x5A)
}

/// Function key `n` (1 to 24) as a virtual-key code.
const fn f(n: u32) -> u32 {
    0x6F + n
}

impl KeyCombo {
    /// Ctrl+Shift with a function key (`n` is 1 to 24).
    pub const fn ctrl_shift_f(n: u32) -> KeyCombo {
        KeyCombo { ctrl: true, alt: false, shift: true, win: false, vk: f(n) }
    }

    /// Shift+Cmd with a function key, the Mac's form of [`KeyCombo::ctrl_shift_f`] (Command is where a Mac's shortcuts are).
    pub const fn shift_cmd_f(n: u32) -> KeyCombo {
        KeyCombo { ctrl: false, alt: false, shift: true, win: true, vk: f(n) }
    }

    fn modifier_count(&self) -> usize {
        [self.ctrl, self.alt, self.shift, self.win].into_iter().filter(|m| *m).count()
    }

    /// For example `Ctrl+Shift+F7` on Windows and `Shift+Cmd+F7` on a Mac.
    pub fn describe(&self) -> String {
        self.describe_on(KeySystem::HERE)
    }

    /// The key in one system's words. The modifiers come in the order Ctrl, Alt, Shift, Windows (on a Mac Control, Option, Shift,
    /// Cmd).
    pub fn describe_on(&self, system: KeySystem) -> String {
        let names = system.names();
        let mut parts: Vec<String> = [self.ctrl, self.alt, self.shift, self.win]
            .iter()
            .zip(names)
            .filter(|(held, _)| **held)
            .map(|(_, name)| name.to_string())
            .collect();
        parts.push(match self.vk {
            vk if is_function_key(vk) => format!("F{}", vk - 0x6F),
            vk if is_character_key(vk) => ((vk as u8) as char).to_string(),
            other => format!("key {other:#x}"),
        });
        parts.join("+")
    }

    /// Read a key written as words: `Ctrl+Shift+F7`, `ctrl + alt + k`, `Windows+Shift+5`, and on a Mac `Shift+Cmd+F7` or
    /// `control+option+k`. Capitals and spaces do not matter, and either system's names are understood. The answer is a key that has
    /// not yet been checked with [`KeyCombo::check`].
    pub fn parse(text: &str) -> Result<KeyCombo, String> {
        KeyCombo::parse_on(KeySystem::HERE, text)
    }

    /// [`KeyCombo::parse`], with the messages in one system's words.
    pub fn parse_on(system: KeySystem, text: &str) -> Result<KeyCombo, String> {
        let example = format!("Write the keys joined with plus signs, for example {}.", system.example());
        if text.trim().is_empty() {
            return Err(format!("Nothing is written there. {example}"));
        }
        let [ctrl_name, alt_name, shift_name, win_name] = system.names();
        let mut combo = KeyCombo { ctrl: false, alt: false, shift: false, win: false, vk: 0 };
        for part in text.split('+') {
            let word = part.trim();
            if word.is_empty() {
                return Err(format!("There is an empty part between two plus signs. {example}"));
            }
            let lower = word.to_ascii_lowercase();
            let slot = match lower.as_str() {
                "ctrl" | "control" => Some((&mut combo.ctrl, ctrl_name)),
                "alt" | "option" | "opt" => Some((&mut combo.alt, alt_name)),
                "shift" => Some((&mut combo.shift, shift_name)),
                "win" | "windows" | "cmd" | "command" => Some((&mut combo.win, win_name)),
                _ => None,
            };
            if let Some((flag, name)) = slot {
                if *flag {
                    return Err(format!("{name} is written twice. {example}"));
                }
                *flag = true;
                continue;
            }
            let vk = key_from_word(&lower).ok_or_else(|| {
                format!(
                    "\"{word}\" is not a key Express can use. Use a letter, a digit or F1 to F{}. {example}",
                    system.last_function_key()
                )
            })?;
            if combo.vk != 0 {
                return Err(format!(
                    "There are two keys, {} and {word}. Only one key can go with {}.",
                    combo.key_name(),
                    system.all_names("and")
                ));
            }
            combo.vk = vk;
        }
        if combo.vk == 0 {
            return Err(format!("There is no key, only {}. {example}", system.all_names("or")));
        }
        Ok(combo)
    }

    fn key_name(&self) -> String {
        KeyCombo { ctrl: false, alt: false, shift: false, win: false, vk: self.vk }.describe()
    }

    /// Whether Express may take this key from every other program, and if not, why, in words that say what to do.
    pub fn check(&self) -> Result<(), String> {
        self.check_on(KeySystem::HERE)
    }

    /// [`KeyCombo::check`] by one system's rules.
    pub fn check_on(&self, system: KeySystem) -> Result<(), String> {
        match system {
            KeySystem::Windows => self.check_windows(),
            KeySystem::Mac => self.check_mac(),
        }
    }

    fn check_windows(&self) -> Result<(), String> {
        let name = self.describe_on(KeySystem::Windows);
        if !is_function_key(self.vk) && !is_character_key(self.vk) {
            return Err(format!("{name} is not a key Express can use. Use a letter, a digit or F1 to F24."));
        }
        if self.vk == VK_F12 {
            return Err(format!("{name} is not allowed: Windows keeps F12 for debuggers. Choose another key."));
        }
        let count = self.modifier_count();
        if count == 0 {
            return Err(format!(
                "{name} has no Ctrl, Alt, Shift or Windows with it. A key on its own would stop working for typing in every other program."
            ));
        }
        if self.ctrl && self.alt && is_character_key(self.vk) {
            return Err(format!(
                "{name} would stop some keyboards typing characters such as @ and the euro sign, which they type with Ctrl and Alt together (AltGr). Choose another."
            ));
        }
        if count == 1 && is_character_key(self.vk) {
            return Err(format!(
                "{name} is used by too many programs, or (with Shift) types a capital letter. Add a second key such as Shift, or use a function key."
            ));
        }
        let reserved = [
            (false, true, false, 0x73, "close the window"),
            (true, false, false, 0x73, "close a tab"),
            (false, false, true, 0x79, "open the context menu"),
        ];
        for (ctrl, alt, shift, vk, does) in reserved {
            if self.vk == vk && self.ctrl == ctrl && self.alt == alt && self.shift == shift && !self.win {
                return Err(format!("{name} is how Windows and most programs {does}. Choose another."));
            }
        }
        Ok(())
    }

    /// A Mac's rules. Command is where its shortcuts are; Option with a letter or a digit types a character (Option+E, Option+G);
    /// Control and Option together are VoiceOver's keys, held for every one of its commands; and the Mac keeps some keys for itself
    /// (quitting, hiding, screenshots, moving the keyboard focus with Control and a function key).
    fn check_mac(&self) -> Result<(), String> {
        let name = self.describe_on(KeySystem::Mac);
        let last = KeySystem::Mac.last_function_key();
        if is_function_key(self.vk) && self.vk > f(last) {
            return Err(format!("{name} is not a key a Mac keyboard has. Use a letter, a digit or F1 to F{last}."));
        }
        if !is_function_key(self.vk) && !is_character_key(self.vk) {
            return Err(format!("{name} is not a key Express can use. Use a letter, a digit or F1 to F{last}."));
        }
        let count = self.modifier_count();
        if count == 0 {
            return Err(format!(
                "{name} has no Control, Option, Shift or Cmd with it. A key on its own would stop working for typing in every other program."
            ));
        }
        let key = |c: char| c as u32;
        // (Control, Option, Shift, Cmd, key, what the Mac does with it)
        let mut reserved: Vec<(bool, bool, bool, bool, u32, &str)> = vec![
            (false, false, false, true, key('Q'), "quit a program"),
            (false, false, false, true, key('W'), "close a window"),
            (false, false, false, true, key('H'), "hide a program"),
            (false, false, false, true, key('M'), "minimise a window"),
            (false, false, true, true, key('3'), "take a screenshot"),
            (false, false, true, true, key('4'), "take a screenshot"),
            (false, false, true, true, key('5'), "take a screenshot"),
            (false, false, true, true, key('6'), "take a screenshot"),
            (false, false, true, true, key('Q'), "log out"),
            (true, false, false, true, key('Q'), "lock the screen"),
            (true, false, false, true, key('F'), "make a window fill the screen"),
            (false, true, false, true, key('D'), "show or hide the Dock"),
            (false, true, false, true, key('H'), "hide the other programs"),
            (false, true, false, true, key('M'), "minimise every window"),
            (false, true, false, true, key('W'), "close every window"),
            (false, false, false, true, f(5), "turn VoiceOver on or off"),
            (false, true, false, true, f(5), "open the accessibility shortcuts"),
        ];
        for n in 1..=8 {
            reserved.push((
                true,
                false,
                false,
                false,
                f(n),
                "move the keyboard to the menu bar, the Dock, a window or a toolbar",
            ));
        }
        for (ctrl, alt, shift, cmd, vk, does) in reserved {
            if self.vk == vk && self.ctrl == ctrl && self.alt == alt && self.shift == shift && self.win == cmd {
                return Err(format!("{name} is how the Mac and most programs {does}. Choose another."));
            }
        }
        if self.ctrl && self.alt {
            return Err(format!(
                "{name} holds Control and Option together, the keys VoiceOver (the Mac's screen reader) uses for all its commands. Choose another."
            ));
        }
        if self.alt && !self.win && !self.ctrl && is_character_key(self.vk) {
            return Err(format!(
                "{name} types a character on a Mac (Option with a letter or a digit types characters such as \u{e9} and \u{a9}). Add Cmd, or use a function key."
            ));
        }
        if count == 1 && is_character_key(self.vk) {
            return Err(format!(
                "{name} is used by too many programs, or (with Shift) types a capital letter. Add a second key such as Shift, or use a function key."
            ));
        }
        Ok(())
    }
}

fn key_from_word(lower: &str) -> Option<u32> {
    let mut chars = lower.chars();
    let first = chars.next()?;
    if chars.next().is_none() {
        return match first {
            'a'..='z' => Some(first.to_ascii_uppercase() as u32),
            '0'..='9' => Some(first as u32),
            _ => None,
        };
    }
    let number: u32 = lower.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then(|| f(number))
}

impl Serialize for KeyCombo {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.describe())
    }
}

/// The defaults (spec 8.7) on one system: Ctrl+Shift+F7, F8 and F9 on Windows, and Shift+Cmd+F7, F8 and F9 on a Mac, where Command is
/// what Ctrl is on Windows. (On most Mac keyboards the top row gives its printed actions, such as the volume, unless Fn is held, so
/// there the hotkeys are Fn+Shift+Cmd+F7 and so on, or the plain keys once "Use F1, F2, etc. keys as standard function keys" is on in
/// the Mac's keyboard settings.)
pub const fn defaults_on(system: KeySystem) -> [(HotkeyAction, KeyCombo); 3] {
    match system {
        KeySystem::Windows => [
            (HotkeyAction::StartOrFinish, KeyCombo::ctrl_shift_f(7)),
            (HotkeyAction::PauseOrResume, KeyCombo::ctrl_shift_f(8)),
            (HotkeyAction::CaptureNow, KeyCombo::ctrl_shift_f(9)),
        ],
        KeySystem::Mac => [
            (HotkeyAction::StartOrFinish, KeyCombo::shift_cmd_f(7)),
            (HotkeyAction::PauseOrResume, KeyCombo::shift_cmd_f(8)),
            (HotkeyAction::CaptureNow, KeyCombo::shift_cmd_f(9)),
        ],
    }
}

/// The defaults on the system this program was built for.
pub const DEFAULTS: [(HotkeyAction, KeyCombo); 3] = defaults_on(KeySystem::HERE);

/// The three hotkeys the person has chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeySet {
    pub start_or_finish: KeyCombo,
    pub pause_or_resume: KeyCombo,
    pub capture_now: KeyCombo,
}

impl Default for HotkeySet {
    fn default() -> HotkeySet {
        HotkeySet::default_on(KeySystem::HERE)
    }
}

impl HotkeySet {
    /// The usual keys on one system.
    pub fn default_on(system: KeySystem) -> HotkeySet {
        let [a, b, c] = defaults_on(system);
        HotkeySet { start_or_finish: a.1, pause_or_resume: b.1, capture_now: c.1 }
    }

    pub fn get(&self, action: HotkeyAction) -> KeyCombo {
        match action {
            HotkeyAction::StartOrFinish => self.start_or_finish,
            HotkeyAction::PauseOrResume => self.pause_or_resume,
            HotkeyAction::CaptureNow => self.capture_now,
        }
    }

    fn put(&mut self, action: HotkeyAction, combo: KeyCombo) {
        match action {
            HotkeyAction::StartOrFinish => self.start_or_finish = combo,
            HotkeyAction::PauseOrResume => self.pause_or_resume = combo,
            HotkeyAction::CaptureNow => self.capture_now = combo,
        }
    }

    /// The three, each with what it does.
    pub fn entries(&self) -> [(HotkeyAction, KeyCombo); 3] {
        HotkeyAction::ALL.map(|action| (action, self.get(action)))
    }

    /// Give `action` the key written in `text`. If the text cannot be read, the key is not allowed, or another hotkey already has it,
    /// the answer says why in words and nothing changes.
    pub fn try_set(&mut self, action: HotkeyAction, text: &str) -> Result<KeyCombo, String> {
        self.try_set_on(KeySystem::HERE, action, text)
    }

    /// [`HotkeySet::try_set`] by one system's rules and in its words.
    pub fn try_set_on(&mut self, system: KeySystem, action: HotkeyAction, text: &str) -> Result<KeyCombo, String> {
        let combo = KeyCombo::parse_on(system, text)?;
        combo.check_on(system)?;
        for other in HotkeyAction::ALL {
            if other != action && self.get(other) == combo {
                return Err(format!(
                    "{} is already the hotkey to {}. Each hotkey needs its own keys.",
                    combo.describe_on(system),
                    other.words()
                ));
            }
        }
        self.put(action, combo);
        Ok(combo)
    }
}

/// What Express's hotkeys are, in a sentence, for the capture bar and the Settings screen. `working` is the ones that are set.
pub fn sentence(working: &[(HotkeyAction, KeyCombo)]) -> String {
    if working.is_empty() {
        return String::new();
    }
    let each: Vec<String> =
        working.iter().map(|(action, key)| format!("{} {}", key.describe(), action.words())).collect();
    format!("Hotkeys: {}.", each.join(", "))
}

/// A settings file is read key by key: one that is missing, unreadable, not allowed or the same as another becomes the usual key for
/// that job, and the others are kept. A hand-edited file never stops the program from starting, or loses the other settings.
impl<'de> Deserialize<'de> for HotkeySet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<HotkeySet, D::Error> {
        Ok(HotkeySet::from_written(KeySystem::HERE, &Written::deserialize(deserializer)?))
    }
}

/// The three keys as a settings file has them, each read on its own.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Written {
    start_or_finish: Option<serde_json::Value>,
    pause_or_resume: Option<serde_json::Value>,
    capture_now: Option<serde_json::Value>,
}

impl HotkeySet {
    fn from_written(system: KeySystem, written: &Written) -> HotkeySet {
        let mut chosen = HotkeySet::default_on(system);
        for (action, value) in [
            (HotkeyAction::StartOrFinish, &written.start_or_finish),
            (HotkeyAction::PauseOrResume, &written.pause_or_resume),
            (HotkeyAction::CaptureNow, &written.capture_now),
        ] {
            let combo = value.as_ref().and_then(|v| v.as_str()).and_then(|text| KeyCombo::parse_on(system, text).ok());
            if let Some(combo) = combo.filter(|c| c.check_on(system).is_ok()) {
                chosen.put(action, combo);
            }
        }
        let [a, b, c] = chosen.entries().map(|(_, key)| key);
        let all_different = a != b && a != c && b != c;
        if all_different {
            chosen
        } else {
            HotkeySet::default_on(system)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // These are Windows' words and rules, tried on every system; the Mac's are tried in the `mac_*` tests below.
    const W: KeySystem = KeySystem::Windows;
    const M: KeySystem = KeySystem::Mac;

    fn combo(text: &str) -> KeyCombo {
        KeyCombo::parse_on(W, text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn mac(text: &str) -> KeyCombo {
        KeyCombo::parse_on(M, text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    #[test]
    fn the_defaults_are_the_specs_and_never_f12() {
        let words: Vec<String> = defaults_on(W).iter().map(|(_, k)| k.describe_on(W)).collect();
        assert_eq!(words, ["Ctrl+Shift+F7", "Ctrl+Shift+F8", "Ctrl+Shift+F9"]);
        assert!(defaults_on(W).iter().all(|(_, k)| k.vk != VK_F12 && k.check_on(W).is_ok()));
        assert_eq!(HotkeySet::default_on(W).entries(), defaults_on(W));
        assert_eq!(HotkeySet::default().entries(), DEFAULTS, "the usual keys are this system's");
    }

    #[test]
    fn a_key_is_described_in_words() {
        assert_eq!(combo("ctrl+alt+shift+k").describe_on(W), "Ctrl+Alt+Shift+K");
        assert_eq!(KeyCombo { ctrl: false, alt: false, shift: false, win: true, vk: 0x31 }.describe_on(W), "Windows+1");
        assert_eq!(KeyCombo::ctrl_shift_f(12).describe_on(W), "Ctrl+Shift+F12");
        assert_eq!(KeyCombo::ctrl_shift_f(24).describe_on(W), "Ctrl+Shift+F24");
    }

    #[test]
    fn what_is_typed_is_read_however_it_is_spaced_or_capitalised() {
        let want = combo("Ctrl+Shift+F7");
        assert_eq!(want, KeyCombo::ctrl_shift_f(7));
        for text in ["ctrl+shift+f7", "  CTRL + SHIFT + F7  ", "Shift+Control+f7", "shift+ctrl+F7"] {
            assert_eq!(combo(text), want, "{text}");
        }
        assert_eq!(combo("Windows+Shift+5").describe_on(W), "Shift+Windows+5");
        assert_eq!(combo("win+shift+q"), combo("Windows+Shift+Q"));
        assert_eq!(combo("alt+shift+z").vk, 0x5A);
        assert_eq!(combo("ctrl+f24").vk, 0x87);
    }

    #[test]
    fn what_cannot_be_read_says_what_is_wrong() {
        let say = |text: &str| KeyCombo::parse_on(W, text).unwrap_err();
        assert!(say("").contains("Nothing is written"));
        assert!(say("   ").contains("Nothing is written"));
        assert!(say("Ctrl+Shift").contains("no key"), "{}", say("Ctrl+Shift"));
        assert!(say("Ctrl++F7").contains("empty part"));
        assert!(say("Ctrl+Ctrl+F7").contains("Ctrl is written twice"));
        assert!(say("Ctrl+Q+W").contains("two keys, Q and W"), "{}", say("Ctrl+Q+W"));
        assert!(say("Ctrl+Enter").contains("\"Enter\" is not a key Express can use"));
        assert!(say("Ctrl+F25").contains("F25"));
        assert!(say("Ctrl+F0").contains("F0"));
        assert!(say("Ctrl+Shift+?").contains("not a key"));
        for text in ["", "Ctrl+Shift", "Ctrl+Enter"] {
            assert!(say(text).contains("for example Ctrl+Shift+F7") || say(text).contains("Nothing"), "{text}");
        }
    }

    #[test]
    fn keys_that_would_take_a_key_from_every_other_program_are_refused() {
        let refused = |text: &str| combo(text).check_on(W).unwrap_err();
        assert!(refused("Ctrl+Shift+F12").contains("F12"));
        assert!(refused("F7").contains("no Ctrl"));
        assert!(refused("Q").contains("no Ctrl"));
        assert!(refused("Ctrl+C").contains("too many programs"));
        assert!(refused("Shift+Q").contains("capital letter"));
        assert!(refused("Windows+L").contains("too many programs"));
        assert!(refused("Ctrl+Alt+K").contains("AltGr"));
        assert!(refused("Ctrl+Alt+Shift+K").contains("AltGr"));
        assert!(refused("Alt+F4").contains("close the window"));
        assert!(refused("Ctrl+F4").contains("close a tab"));
        assert!(refused("Shift+F10").contains("context menu"));
        // A function key with one modifier is fine, and so is a letter with two.
        for text in [
            "Ctrl+F7",
            "Alt+F2",
            "Shift+F7",
            "Ctrl+Shift+Q",
            "Alt+Shift+9",
            "Windows+Shift+K",
            "Ctrl+Alt+F7",
            "Ctrl+Shift+F24",
        ] {
            assert_eq!(combo(text).check_on(W), Ok(()), "{text}");
        }
        // Alt+F4 with Shift added is a different key and is allowed.
        assert_eq!(combo("Alt+Shift+F4").check_on(W), Ok(()));
        assert!(KeyCombo { ctrl: true, alt: false, shift: true, win: false, vk: 0x0D }.check_on(W).is_err());
    }

    #[test]
    fn setting_a_hotkey_checks_the_text_and_leaves_the_others_alone_when_it_is_refused() {
        let mut set = HotkeySet::default_on(W);
        assert!(set.try_set_on(W, HotkeyAction::CaptureNow, "ctrl+alt+shift+k").unwrap_err().contains("AltGr"));
        assert_eq!(set, HotkeySet::default_on(W), "a refusal changes nothing");
        let key = set.try_set_on(W, HotkeyAction::CaptureNow, "Ctrl + Shift + S").unwrap();
        assert_eq!(key.describe_on(W), "Ctrl+Shift+S");
        assert_eq!(set.capture_now, key);
        assert_eq!(set.start_or_finish, defaults_on(W)[0].1);
        // Another job already has Ctrl+Shift+F7.
        let clash = set.try_set_on(W, HotkeyAction::PauseOrResume, "ctrl+shift+f7").unwrap_err();
        assert!(
            clash.contains("Ctrl+Shift+F7") && clash.contains("start or finish") && clash.contains("own keys"),
            "{clash}"
        );
        assert_eq!(set.pause_or_resume, defaults_on(W)[1].1);
        // The job's own key is not a clash with itself.
        assert!(set.try_set_on(W, HotkeyAction::StartOrFinish, "Ctrl+Shift+F7").is_ok());
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn the_sentence_names_the_keys_that_are_set() {
        assert_eq!(
            sentence(&DEFAULTS),
            "Hotkeys: Ctrl+Shift+F7 start or finish, Ctrl+Shift+F8 pause or resume, Ctrl+Shift+F9 capture now."
        );
        assert_eq!(sentence(&DEFAULTS[..2]), "Hotkeys: Ctrl+Shift+F7 start or finish, Ctrl+Shift+F8 pause or resume.");
        assert_eq!(sentence(&[]), "");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_sentence_names_the_keys_that_are_set_in_the_macs_words() {
        assert_eq!(
            sentence(&DEFAULTS),
            "Hotkeys: Shift+Cmd+F7 start or finish, Shift+Cmd+F8 pause or resume, Shift+Cmd+F9 capture now."
        );
        assert_eq!(sentence(&[]), "");
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn the_set_is_saved_as_words_and_read_back() {
        let mut set = HotkeySet::default();
        set.try_set(HotkeyAction::CaptureNow, "Alt+Shift+K").unwrap();
        let text = serde_json::to_string(&set).unwrap();
        assert_eq!(
            text,
            r#"{"startOrFinish":"Ctrl+Shift+F7","pauseOrResume":"Ctrl+Shift+F8","captureNow":"Alt+Shift+K"}"#
        );
        let back: HotkeySet = serde_json::from_str(&text).unwrap();
        assert_eq!(back, set);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_set_is_saved_in_the_macs_words_and_read_back() {
        let mut set = HotkeySet::default();
        set.try_set(HotkeyAction::CaptureNow, "Shift+Cmd+K").unwrap();
        let text = serde_json::to_string(&set).unwrap();
        assert_eq!(
            text,
            r#"{"startOrFinish":"Shift+Cmd+F7","pauseOrResume":"Shift+Cmd+F8","captureNow":"Shift+Cmd+K"}"#
        );
        let back: HotkeySet = serde_json::from_str(&text).unwrap();
        assert_eq!(back, set);
    }

    #[test]
    fn a_settings_file_is_read_by_this_systems_rules() {
        assert_eq!(serde_json::from_str::<HotkeySet>("{}").unwrap(), HotkeySet::default());
    }

    fn read_on(system: KeySystem, json: &str) -> HotkeySet {
        HotkeySet::from_written(system, &serde_json::from_str::<Written>(json).unwrap())
    }

    #[test]
    fn a_file_with_a_bad_key_keeps_the_good_ones_or_falls_back_to_the_usual() {
        let read = |json: &str| read_on(W, json);
        // Missing keys are the usual ones.
        assert_eq!(read("{}"), HotkeySet::default_on(W));
        let partly = read(r#"{"captureNow": "Alt+Shift+K"}"#);
        assert_eq!(partly.capture_now.describe_on(W), "Alt+Shift+K");
        assert_eq!(partly.start_or_finish, defaults_on(W)[0].1);
        // A key that cannot be read, or is not allowed, is the usual key for that job.
        let bad = read(r#"{"startOrFinish": "banana", "pauseOrResume": "Ctrl+C", "captureNow": "Alt+Shift+K"}"#);
        assert_eq!(bad.start_or_finish, defaults_on(W)[0].1);
        assert_eq!(bad.pause_or_resume, defaults_on(W)[1].1);
        assert_eq!(bad.capture_now.describe_on(W), "Alt+Shift+K");
        // Two jobs with the same key cannot both have it: the usual keys come back.
        let twice = read(r#"{"startOrFinish": "Alt+Shift+K", "pauseOrResume": "alt+shift+k"}"#);
        assert_eq!(twice, HotkeySet::default_on(W));
        // Swapping two jobs' keys is fine.
        let swapped = read(r#"{"startOrFinish": "Ctrl+Shift+F8", "pauseOrResume": "Ctrl+Shift+F7"}"#);
        assert_eq!(swapped.start_or_finish.describe_on(W), "Ctrl+Shift+F8");
        assert_eq!(swapped.pause_or_resume.describe_on(W), "Ctrl+Shift+F7");
        // Something that is not even text for a key is not a reason to lose the whole settings file.
        assert_eq!(read(r#"{"captureNow": 5, "pauseOrResume": null}"#), HotkeySet::default_on(W));
    }

    #[test]
    fn mac_defaults_use_command_where_windows_uses_ctrl() {
        let words: Vec<String> = defaults_on(M).iter().map(|(_, k)| k.describe_on(M)).collect();
        assert_eq!(words, ["Shift+Cmd+F7", "Shift+Cmd+F8", "Shift+Cmd+F9"]);
        assert!(defaults_on(M).iter().all(|(_, k)| k.win && !k.ctrl && k.check_on(M).is_ok()));
        assert_eq!(HotkeySet::default_on(M).entries(), defaults_on(M));
    }

    #[test]
    fn mac_keys_are_written_in_the_macs_words_and_either_systems_words_are_read() {
        assert_eq!(mac("control+option+shift+cmd+k").describe_on(M), "Control+Option+Shift+Cmd+K");
        assert_eq!(mac("Cmd+Shift+F7"), KeyCombo::shift_cmd_f(7));
        assert_eq!(mac("command + shift + f7"), mac("Windows+Shift+F7"), "Cmd is where the Windows key is");
        assert_eq!(mac("opt+cmd+k"), mac("Alt+Cmd+K"), "Option is where Alt is");
        assert_eq!(mac("ctrl+shift+k"), mac("Control+Shift+K"));
        let say = |text: &str| KeyCombo::parse_on(M, text).unwrap_err();
        assert!(say("").contains("for example Shift+Cmd+F7"), "{}", say(""));
        assert!(say("Cmd+Cmd+F7").contains("Cmd is written twice"), "{}", say("Cmd+Cmd+F7"));
        assert!(say("Command+Shift").contains("only Control, Option, Shift or Cmd"), "{}", say("Command+Shift"));
        assert!(say("Cmd+Tab").contains("\"Tab\" is not a key"), "Cmd+Tab cannot even be written");
        assert!(say("Cmd+Space").contains("\"Space\" is not a key"), "nor Cmd+Space");
    }

    #[test]
    fn mac_keys_the_mac_keeps_for_itself_are_refused() {
        let refused = |text: &str| mac(text).check_on(M).unwrap_err();
        assert!(refused("Cmd+Q").contains("quit a program"), "{}", refused("Cmd+Q"));
        assert!(refused("Cmd+H").contains("hide a program"));
        assert!(refused("Cmd+M").contains("minimise a window"));
        assert!(refused("Cmd+W").contains("close a window"));
        assert!(refused("Shift+Cmd+3").contains("screenshot"));
        assert!(refused("Shift+Cmd+4").contains("screenshot"));
        assert!(refused("Shift+Cmd+5").contains("screenshot"));
        assert!(refused("Shift+Cmd+Q").contains("log out"));
        assert!(refused("Control+Cmd+Q").contains("lock the screen"));
        assert!(refused("Control+Cmd+F").contains("fill the screen"));
        assert!(refused("Option+Cmd+D").contains("Dock"));
        assert!(refused("Cmd+F5").contains("VoiceOver"));
        assert!(refused("Option+Cmd+F5").contains("accessibility shortcuts"));
        for n in 1..=8 {
            assert!(refused(&format!("Control+F{n}")).contains("move the keyboard"), "Control+F{n}");
        }
        // Control and Option together are VoiceOver's keys; Option with a letter types a character.
        assert!(refused("Control+Option+F7").contains("VoiceOver"));
        assert!(refused("Control+Option+K").contains("VoiceOver"));
        assert!(refused("Option+K").contains("types a character"));
        assert!(refused("Option+Shift+K").contains("types a character"));
        assert!(refused("Cmd+K").contains("too many programs"));
        assert!(refused("Shift+K").contains("capital letter"));
        assert!(refused("F7").contains("no Control, Option, Shift or Cmd"));
        assert!(refused("Cmd+F21").contains("not a key a Mac keyboard has"));
        // What is left is fine, F12 included (a Mac does not keep it for debuggers).
        for text in [
            "Shift+Cmd+F7",
            "Cmd+F7",
            "Control+F9",
            "Option+F7",
            "Option+Cmd+K",
            "Control+Shift+K",
            "Shift+Cmd+K",
            "Shift+Cmd+F12",
            "Shift+Cmd+F20",
            "Control+Cmd+K",
        ] {
            assert_eq!(mac(text).check_on(M), Ok(()), "{text}");
        }
    }

    #[test]
    fn mac_rules_are_used_when_a_mac_set_is_changed_or_read() {
        let mut set = HotkeySet::default_on(M);
        assert!(set.try_set_on(M, HotkeyAction::CaptureNow, "Cmd+Q").unwrap_err().contains("quit"));
        assert_eq!(set, HotkeySet::default_on(M), "a refusal changes nothing");
        let clash = set.try_set_on(M, HotkeyAction::PauseOrResume, "cmd+shift+f7").unwrap_err();
        assert!(clash.contains("Shift+Cmd+F7") && clash.contains("start or finish"), "{clash}");
        let read = read_on(M, r#"{"startOrFinish": "Cmd+Q", "captureNow": "Shift+Cmd+K"}"#);
        assert_eq!(read.start_or_finish, defaults_on(M)[0].1, "a key the Mac keeps is the usual one");
        assert_eq!(read.capture_now.describe_on(M), "Shift+Cmd+K");
        assert_eq!(
            read_on(M, r#"{"captureNow": "Alt+Shift+K"}"#),
            HotkeySet::default_on(M),
            "Option+Shift+K types a character"
        );
    }
}
