// SPDX-License-Identifier: Apache-2.0
//! The Mac's own dialog for choosing a file or a folder (`NSOpenPanel`). It is the system's, so it works with VoiceOver, with the
//! keyboard and with the person's favourite places, and Express draws nothing of it.
//!
//! AppKit allows it on the main thread only (the one egui draws on); called from any other thread it shows nothing and says `None`.
//! Written and type-checked; it needs a person to open it, so it is listed in `TESTING-TODO.md`.

use std::path::{Path, PathBuf};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;

/// The nearest folder that exists, starting at `start`.
fn existing_folder(start: &Path) -> Option<&Path> {
    let mut existing = start;
    while !existing.is_dir() {
        existing = existing.parent()?;
    }
    Some(existing)
}

/// The file name extension a pattern such as `*.zip` stands for.
fn extension_of(pattern: &str) -> Option<&str> {
    let extension = pattern.trim().strip_prefix("*.")?;
    (!extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphanumeric())).then_some(extension)
}

fn panel(mtm: MainThreadMarker, start: &Path, title: &str) -> objc2::rc::Retained<NSOpenPanel> {
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setAllowsMultipleSelection(false);
    panel.setCanCreateDirectories(true);
    // The panel has no title bar on a Mac: the message is what says what it is for.
    let words = NSString::from_str(title);
    panel.setTitle(Some(&words));
    panel.setMessage(Some(&words));
    if let Some(folder) = existing_folder(start) {
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&folder.to_string_lossy()), true);
        panel.setDirectoryURL(Some(&url));
    }
    panel
}

fn chosen(panel: &NSOpenPanel) -> Option<PathBuf> {
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    let url = panel.URLs().firstObject()?;
    url.path().map(|p| PathBuf::from(p.to_string()))
}

/// Ask the person to choose one existing file, starting in the folder `start` if it exists. `pattern` (such as `*.zip`) limits the
/// files that can be chosen; `type_name` is not shown, since the Mac names the kind of file itself. `None` if they cancelled.
pub fn choose_file(start: &Path, title: &str, _type_name: &str, pattern: &str) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = panel(mtm, start, title);
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    if let Some(kind) = extension_of(pattern).and_then(|e| UTType::typeWithFilenameExtension(&NSString::from_str(e))) {
        panel.setAllowedContentTypes(&NSArray::from_retained_slice(&[kind]));
    }
    chosen(&panel)
}

/// Ask the person to choose a folder, starting at `start` if it exists. `None` if they cancelled.
pub fn choose_folder(start: &Path, title: &str) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = panel(mtm, start, title);
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    chosen(&panel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_gives_its_extension() {
        assert_eq!(extension_of("*.zip"), Some("zip"));
        assert_eq!(extension_of(" *.docx "), Some("docx"));
        assert_eq!(extension_of("*.*"), None);
        assert_eq!(extension_of("zip"), None);
    }

    #[test]
    fn the_start_is_the_nearest_folder_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        let deeper = dir.path().join("not yet").join("nor this");
        assert_eq!(existing_folder(&deeper), Some(dir.path()));
    }

    #[test]
    fn off_the_main_thread_nothing_is_shown() {
        // Tests run on threads of their own, never the main thread.
        assert_eq!(choose_folder(Path::new("/"), "Choose"), None);
    }
}
