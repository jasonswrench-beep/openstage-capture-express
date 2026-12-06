// SPDX-License-Identifier: Apache-2.0
//! The three things a Mac asks its owner to allow before Express can capture (System Settings, Privacy and Security):
//!
//! * **Screen Recording**, for the pictures of the screen, the titles in the list of windows and the picture an area is drawn on;
//! * **Accessibility**, for the names of the things clicked and the text of the field that was typed in;
//! * **Input Monitoring**, for the event tap that sees keys go down (typing steps, and Enter, Tab and Escape).
//!
//! None needs an entitlement or an Info.plist entry. The Mac remembers a choice against the program's signature and its bundle
//! identifier, and a program only learns of a change when it starts, so the words always end with "quit and open it again".

use objc2_application_services::{kAXTrustedCheckOptionPrompt, AXIsProcessTrusted, AXIsProcessTrustedWithOptions};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};
use objc2_core_graphics::{
    CGPreflightListenEventAccess, CGPreflightScreenCaptureAccess, CGRequestListenEventAccess,
    CGRequestScreenCaptureAccess,
};

use crate::APP_NAME;

/// One of the three permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    ScreenRecording,
    Accessibility,
    InputMonitoring,
}

impl Permission {
    pub const ALL: [Permission; 3] =
        [Permission::ScreenRecording, Permission::Accessibility, Permission::InputMonitoring];

    /// The name of its list in System Settings, Privacy and Security.
    pub fn pane(self) -> &'static str {
        match self {
            // macOS 15 calls it "Screen and System Audio Recording"; macOS 13 and 14 call it "Screen Recording".
            Permission::ScreenRecording => "Screen Recording (on newer Macs, Screen and System Audio Recording)",
            Permission::Accessibility => "Accessibility",
            Permission::InputMonitoring => "Input Monitoring",
        }
    }

    /// What Express cannot do without it, to finish "The Mac has not allowed OpenStage Capture Express to ...".
    fn needed_for(self) -> &'static str {
        match self {
            Permission::ScreenRecording => "take pictures of the screen, so nothing can be captured",
            Permission::Accessibility => {
                "use its accessibility information, so the names of the things you click are not noted and typed text cannot be read"
            }
            Permission::InputMonitoring => "notice keys being pressed, so typing steps and Enter, Tab and Escape are not noted",
        }
    }

    /// Whether the Mac allows it now. This never shows anything to the person.
    pub fn granted(self) -> bool {
        match self {
            Permission::ScreenRecording => CGPreflightScreenCaptureAccess(),
            Permission::Accessibility => unsafe { AXIsProcessTrusted() },
            Permission::InputMonitoring => CGPreflightListenEventAccess(),
        }
    }

    /// Ask for it. The first time, the Mac shows its own question and adds Express to the list in System Settings, turned off; after
    /// that it shows nothing. Says whether it is allowed now (a change made in System Settings counts only after Express is opened
    /// again).
    pub fn request(self) -> bool {
        match self {
            Permission::ScreenRecording => CGRequestScreenCaptureAccess(),
            Permission::Accessibility => {
                let key: &CFString = unsafe { kAXTrustedCheckOptionPrompt };
                let options = CFDictionary::from_slices(&[key], &[CFBoolean::new(true)]);
                unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
            }
            Permission::InputMonitoring => CGRequestListenEventAccess(),
        }
    }

    /// What to tell the person when it is missing: what does not work, and where to turn it on.
    pub fn missing_words(self) -> String {
        format!(
            "The Mac has not allowed {APP_NAME} to {}. Open System Settings, choose Privacy and Security, then {}, turn on {APP_NAME}, \
             then quit {APP_NAME} and open it again.",
            self.needed_for(),
            self.pane()
        )
    }

    /// The address that opens its list in System Settings.
    pub fn settings_address(self) -> &'static str {
        match self {
            Permission::ScreenRecording => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            Permission::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            Permission::InputMonitoring => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
            }
        }
    }

    /// Open its list in System Settings.
    pub fn open_settings(self) {
        crate::system::open_address(self.settings_address());
    }
}

/// The permissions the Mac does not allow now, in the order the person should turn them on.
pub fn missing() -> Vec<Permission> {
    Permission::ALL.into_iter().filter(|p| !p.granted()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_say_which_list_to_open_and_to_open_express_again() {
        for permission in Permission::ALL {
            let words = permission.missing_words();
            assert!(words.contains("System Settings, choose Privacy and Security"), "{words}");
            assert!(words.contains(permission.pane()), "{words}");
            assert!(words.contains("turn on OpenStage Capture Express"), "{words}");
            assert!(words.contains("quit OpenStage Capture Express and open it again"), "{words}");
            assert!(!words.contains('\u{2014}'), "no long dashes in words for a person");
            assert!(permission.settings_address().starts_with("x-apple.systempreferences:"));
        }
        assert!(Permission::ScreenRecording.missing_words().contains("Screen Recording"));
        assert!(Permission::InputMonitoring.missing_words().contains("Input Monitoring"));
    }
}
