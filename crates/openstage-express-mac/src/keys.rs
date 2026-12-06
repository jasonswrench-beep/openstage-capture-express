// SPDX-License-Identifier: Apache-2.0
//! The Mac's key codes (Apple's `kVK_` numbers). They name the key, not the character it types, so they are the same on every
//! keyboard layout, as Windows' virtual-key codes are. Two uses only: the event tap decides from a code what kind of key went down
//! ([`crate::input::classify_key`]), and a hotkey, kept as a Windows code in the settings, is registered with its Mac code.

/// The letters A to Z, in order, as Mac key codes.
const LETTERS: [u16; 26] = [
    0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D, 0x1F, 0x23, 0x0C, 0x0F, 0x01,
    0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
];

/// The digits 0 to 9 on the main block, in order.
const DIGITS: [u16; 10] = [0x1D, 0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19];

/// F1 to F20, in order. (A Mac keyboard has no F21 to F24.)
const FUNCTION_KEYS: [u16; 20] = [
    0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71, 0x6A, 0x40, 0x4F, 0x50,
    0x5A,
];

pub const RETURN: u16 = 0x24;
pub const KEYPAD_ENTER: u16 = 0x4C;
pub const TAB: u16 = 0x30;
pub const ESCAPE: u16 = 0x35;
pub const SPACE: u16 = 0x31;
/// The key marked delete, which deletes backwards (Backspace on a PC keyboard).
pub const DELETE: u16 = 0x33;
pub const FORWARD_DELETE: u16 = 0x75;

/// The Mac key code for a key a hotkey may use: a letter, a digit, or F1 to F20, given as Windows' virtual-key code.
pub fn mac_code_of(vk: u32) -> Option<u16> {
    match vk {
        0x41..=0x5A => Some(LETTERS[(vk - 0x41) as usize]),
        0x30..=0x39 => Some(DIGITS[(vk - 0x30) as usize]),
        0x70..=0x83 => Some(FUNCTION_KEYS[(vk - 0x70) as usize]),
        _ => None,
    }
}

/// The letter (`'A'` to `'Z'`) a key code is, if it is one.
pub fn letter_of(code: u16) -> Option<char> {
    LETTERS.iter().position(|c| *c == code).map(|i| (b'A' + i as u8) as char)
}

/// Whether the key puts something into a field when it is pressed without Command or Control: a letter, a digit, a mark on the main
/// block, the space bar, delete and forward delete, the number pad's digits and signs, the extra key ISO keyboards have beside the
/// left Shift, and the Japanese keyboards' extra marks.
pub fn types_something(code: u16) -> bool {
    LETTERS.contains(&code)
        || DIGITS.contains(&code)
        || matches!(
            code,
            SPACE | DELETE | FORWARD_DELETE
            | 0x18 | 0x1B | 0x1E | 0x21 | 0x27 | 0x29 | 0x2A | 0x2B | 0x2C | 0x2F | 0x32 // = - ] [ ' ; \ , / . `
            | 0x0A                                                                     // the ISO key beside the left Shift
            | 0x41 | 0x43 | 0x45 | 0x4B | 0x4E | 0x51                                  // the number pad's . * + / - =
            | 0x52
                ..=0x59 | 0x5B | 0x5C                                                // the number pad's digits
            | 0x5D | 0x5E | 0x5F // yen, underscore and comma (Japanese)
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hotkey_key_has_a_mac_code_and_no_two_share_one() {
        let mut seen = std::collections::BTreeSet::new();
        for vk in (0x30..=0x39).chain(0x41..=0x5A).chain(0x70..=0x83) {
            let code = mac_code_of(vk).unwrap_or_else(|| panic!("{vk:#x}"));
            assert!(seen.insert(code), "{vk:#x} shares {code:#x}");
        }
        assert_eq!(mac_code_of(0x41), Some(0x00), "A");
        assert_eq!(mac_code_of(0x51), Some(0x0C), "Q");
        assert_eq!(mac_code_of(0x31), Some(0x12), "1");
        assert_eq!(mac_code_of(0x76), Some(0x62), "F7");
        assert_eq!(mac_code_of(0x7B), Some(0x6F), "F12");
        assert_eq!(mac_code_of(0x83), Some(0x5A), "F20");
        assert_eq!(mac_code_of(0x84), None, "F21 is on no Mac keyboard");
        assert_eq!(mac_code_of(0x0D), None, "Enter is not a hotkey key");
    }

    #[test]
    fn letters_are_found_by_their_code() {
        assert_eq!(letter_of(0x09), Some('V'));
        assert_eq!(letter_of(0x06), Some('Z'));
        assert_eq!(letter_of(SPACE), None);
    }

    #[test]
    fn the_keys_that_type_are_told_from_the_ones_that_do_not() {
        for code in [0x00, 0x06, 0x1D, 0x19, SPACE, DELETE, FORWARD_DELETE, 0x2F, 0x0A, 0x52, 0x45, 0x5D] {
            assert!(types_something(code), "{code:#x}");
        }
        // Return, Tab and Escape are not typing (they end it), nor are the arrows, Home, End, the page keys, the function keys,
        // the modifiers, Caps Lock, the volume keys or the Japanese input-mode keys.
        for code in [
            RETURN,
            KEYPAD_ENTER,
            TAB,
            ESCAPE,
            0x7B,
            0x7E,
            0x73,
            0x77,
            0x74,
            0x79,
            0x7A,
            0x6F,
            0x37,
            0x38,
            0x3A,
            0x3B,
            0x39,
            0x48,
            0x66,
            0x68,
        ] {
            assert!(!types_something(code), "{code:#x}");
        }
    }
}
