// SPDX-License-Identifier: Apache-2.0
//! The one place the program chooses its system: `openstage-express-windows` on Windows, `openstage-express-mac` on a Mac. Both have
//! the same modules with the same names (`run`, `screen`, `input`, `hotkeys`, `uia`, `affinity`, `sound`, `dialogs`, `system`,
//! `updates`), so the rest of the program says `crate::os::system::documents_folder()` and does not name a system.
//!
//! Only on a system Express captures on (`#[cfg(capture_os)]`, set by build.rs). What only one system has (the console, the test
//! window and the synthetic clicks of `test-clicks`, and WebView2's PDF printing on Windows; the permissions on a Mac) is still named
//! by its own crate, under its own `#[cfg]`.

#[cfg(windows)]
pub use openstage_express_windows::*;

#[cfg(target_os = "macos")]
pub use openstage_express_mac::*;

#[cfg(target_os = "macos")]
pub use openstage_express_mac::MacText as SystemText;
/// The system's own text drawing (DirectWrite on Windows, Core Text on a Mac), from the shared core.
#[cfg(windows)]
pub use openstage_express_windows::WindowsText as SystemText;

/// The system's name in words for the person, as in "{SYSTEM} gave no picture of the screen".
#[cfg(windows)]
pub const SYSTEM: &str = "Windows";
#[cfg(target_os = "macos")]
pub const SYSTEM: &str = "The Mac";
