// SPDX-License-Identifier: Apache-2.0
//! The Mac-only parts of OpenStage Capture Express, with the same modules and the same names as `openstage-express-windows`, so the
//! program picks one or the other in one place (`crates/openstage-express-app/src/os.rs`) and the rest of it does not name a system.
//!
//! What each part uses:
//!
//! * [`screen`]: the shared core's ScreenCaptureKit capture (`openstage_capture_windows::system_platform()`, which has a Mac side
//!   from tag `capture-v0.2.0`) for the displays, the window list and the pictures; the Mac's window list for a window's frame.
//! * [`input`]: a listen-only event tap for mouse buttons and keys. A key is turned into "typing", Enter, Tab or Escape inside the
//!   tap's callback and goes no further, as on Windows.
//! * [`uia`]: the Mac's accessibility information (the AX API) for what was clicked and what a field holds, with the password rules
//!   of the README proved again for it. (The module keeps the Windows crate's name so the program can use either.)
//! * [`hotkeys`]: Carbon's `RegisterEventHotKey`, which needs no permission and works while another program is in front.
//! * [`sound`], [`dialogs`], [`system`], [`permissions`], [`updates`]: NSSound, NSOpenPanel, the Mac's folders, language, clock
//!   and disk, the three privacy permissions, and the one network request (Check for updates, with the Mac's own HTTPS code).
//! * [`affinity`]: marks this program's windows `NSWindowSharingNone`; the core's capture also leaves out the windows open when it
//!   starts.
//!
//! Every module is `#[cfg(target_os = "macos")]`: on other systems this crate is empty. None of it has run on a Mac yet: it is
//! written and type-checked for Apple silicon from a Windows computer (TESTING-TODO.md).

#[cfg(target_os = "macos")]
pub mod affinity;
#[cfg(target_os = "macos")]
pub mod dialogs;
#[cfg(target_os = "macos")]
pub mod hotkeys;
#[cfg(target_os = "macos")]
pub mod input;
#[cfg(target_os = "macos")]
mod keys;
#[cfg(target_os = "macos")]
pub mod permissions;
#[cfg(target_os = "macos")]
pub mod run;
#[cfg(target_os = "macos")]
pub mod screen;
#[cfg(target_os = "macos")]
pub mod sound;
#[cfg(target_os = "macos")]
pub mod system;
#[cfg(target_os = "macos")]
pub mod uia;
#[cfg(target_os = "macos")]
pub mod updates;

/// The Mac's own text drawing (Core Text, from the shared core): the words on text marks and the numbers on step badges, in the
/// Mac's fonts.
#[cfg(target_os = "macos")]
pub use openstage_capture_windows::MacText;

/// The name of this program as the Mac's System Settings list it, for the words that say which switch to turn on.
pub const APP_NAME: &str = "OpenStage Capture Express";
