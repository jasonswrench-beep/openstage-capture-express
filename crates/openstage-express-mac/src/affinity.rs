// SPDX-License-Identifier: Apache-2.0
//! Keeping Express's own windows out of its screenshots on a Mac (spec section 8.5), in two ways:
//!
//! * The core's screen capture leaves out every window this program has open when capturing starts (its ScreenCaptureKit
//!   `SCContentFilter` lists them as excluded). That covers the capture bar.
//! * Every window of this program is also marked `NSWindowSharingNone`, the Mac's counterpart of Windows' `WDA_EXCLUDEFROMCAPTURE`, so
//!   a window opened after capturing started (a dialog, the editor) is left out too. The app calls this twice a second.
//!
//! On macOS 15 and later, Apple has said ScreenCaptureKit may still show windows marked this way; the first way does not depend on
//! it, and whether the second still works is one of the things only a real Mac can confirm (TESTING-TODO.md).

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSWindowSharingType};

/// Mark every window of this program as left out of pictures of the screen. Windows made later are marked the next time this is
/// called. Returns how many windows were newly marked and how many this program has in all. Does nothing off the main thread
/// (AppKit's windows belong to it).
pub fn exclude_own_windows() -> (usize, usize) {
    let Some(mtm) = MainThreadMarker::new() else { return (0, 0) };
    let windows = NSApplication::sharedApplication(mtm).windows();
    let mut changed = 0;
    for window in windows.iter() {
        if window.sharingType() != NSWindowSharingType::None {
            window.setSharingType(NSWindowSharingType::None);
            changed += 1;
        }
    }
    (changed, windows.count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_the_main_thread_nothing_is_touched() {
        assert_eq!(exclude_own_windows(), (0, 0));
    }
}
