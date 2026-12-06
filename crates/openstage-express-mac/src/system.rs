// SPDX-License-Identifier: Apache-2.0
//! Small questions for the Mac that the rest of the program needs: the person's language, where their Documents folder is, whether
//! a process is still running (a guide folder whose lock names a process that is gone was left by a crash), the local time, how much
//! disk space is free (asked of the core), and opening a folder, a web page or System Settings.
//!
//! Things are opened with `/usr/bin/open`, named by its full path, so no program is looked for by its bare name (the security review
//! of 2026-11-13 asked the same of Windows).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use objc2_foundation::{NSFileManager, NSLocale, NSProcessInfo, NSSearchPathDirectory, NSSearchPathDomainMask};

/// The Mac's own program for opening a file, a folder or an address the way a double-click would.
const OPEN: &str = "/usr/bin/open";

/// Which macOS this is: major, minor and patch numbers (`(14, 6, 1)`).
pub fn mac_version() -> (u32, u32, u32) {
    let v = NSProcessInfo::processInfo().operatingSystemVersion();
    let n = |x: isize| u32::try_from(x).unwrap_or(0);
    (n(v.majorVersion), n(v.minorVersion), n(v.patchVersion))
}

/// A locale name as the Mac writes it (`de_DE`, `fr-CA`, `en_GB@rg=dezzzz`) the way Windows does (`de-DE`).
fn as_locale_name(mac: &str) -> String {
    mac.split('@').next().unwrap_or("").replace('_', "-")
}

/// The language the person reads, as a name such as `de-DE` (empty if the Mac will not say): the first of their preferred
/// languages, else the region's language.
pub fn user_language() -> String {
    let preferred = NSLocale::preferredLanguages();
    if let Some(first) = preferred.firstObject() {
        let name = as_locale_name(&first.to_string());
        if !name.is_empty() {
            return name;
        }
    }
    as_locale_name(&NSLocale::currentLocale().localeIdentifier().to_string())
}

fn open(what: &std::ffi::OsStr) -> bool {
    Command::new(OPEN)
        .arg(what)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Show a folder in the Finder.
pub fn open_folder(folder: &Path) {
    if !folder.is_dir() {
        return;
    }
    let _ = open(folder.as_os_str());
}

/// Open an address (a web page, or a page of System Settings). Says whether the Mac took it.
pub fn open_address(address: &str) -> bool {
    open(std::ffi::OsStr::new(address))
}

/// Where Do Not Disturb is turned on: System Settings, Focus. A program cannot turn on a Focus itself.
pub const NOTIFICATION_SETTINGS: &str = "x-apple.systempreferences:com.apple.Focus-Settings.extension";

/// Open System Settings at Focus, where Do Not Disturb is.
pub fn open_notification_settings() {
    let _ = open_address(NOTIFICATION_SETTINGS);
}

/// The person's Documents folder as the Mac has it, or `None` if the Mac will not say.
pub fn documents_folder() -> Option<PathBuf> {
    let manager = NSFileManager::defaultManager();
    let urls = manager
        .URLsForDirectory_inDomains(NSSearchPathDirectory::DocumentDirectory, NSSearchPathDomainMask::UserDomainMask);
    let url = urls.firstObject()?;
    url.path().map(|p| PathBuf::from(p.to_string()))
}

/// Whether the process with this id is running now. One that exists but belongs to someone else counts as running.
pub fn process_is_running(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    if pid <= 0 {
        return false;
    }
    // Signal 0 sends nothing: it only asks whether the process could be sent one.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// The local date and time as the person's clock shows it, for naming a guide: `2026-11-01 09.38` (no colon, which the Finder
/// shows as a slash).
pub fn local_time_stamp() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut local) }.is_null() {
        return "2000-01-01 00.00".to_string();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}.{:02}",
        local.tm_year + 1900,
        local.tm_mon + 1,
        local.tm_mday,
        local.tm_hour,
        local.tm_min
    )
}

/// How many bytes are free for this person on the disk that holds `folder` (the folder need not exist yet: its nearest existing
/// parent is asked). `None` if the Mac will not say. The core asks (`statvfs`).
pub fn free_space(folder: &Path) -> Option<u64> {
    openstage_capture_windows::system_facts().free_disk_bytes(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_says_which_version_it_is() {
        let (major, _, _) = mac_version();
        assert!(major >= 13, "the shared core's capture needs macOS 13 or later: {major}");
    }

    #[test]
    fn mac_locale_names_are_written_the_windows_way() {
        assert_eq!(as_locale_name("de_DE"), "de-DE");
        assert_eq!(as_locale_name("fr-CA"), "fr-CA");
        assert_eq!(as_locale_name("en_GB@rg=dezzzz"), "en-GB");
        assert_eq!(as_locale_name(""), "");
    }

    #[test]
    fn the_language_is_a_name_like_de_de() {
        let language = user_language();
        assert!(!language.is_empty());
        assert!(!language.contains('_'), "{language}");
    }

    #[test]
    fn some_space_is_free_where_the_temp_folder_is() {
        let free = free_space(&std::env::temp_dir()).expect("the Mac says how much is free");
        assert!(free > 1024 * 1024, "{free}");
        let deeper = std::env::temp_dir().join("a folder that does not exist yet").join("nor this");
        assert!(free_space(&deeper).is_some(), "a folder that is not there yet is asked about by its nearest parent");
    }

    #[test]
    fn the_time_stamp_is_a_date_and_a_time_that_can_be_a_folder_name() {
        let stamp = local_time_stamp();
        assert_eq!(stamp.len(), 16, "{stamp}");
        let bytes = stamp.as_bytes();
        assert!(bytes[4] == b'-' && bytes[7] == b'-' && bytes[10] == b' ' && bytes[13] == b'.', "{stamp}");
        assert!(stamp.starts_with("20"), "{stamp}");
    }

    #[test]
    fn documents_is_a_folder_in_the_home_folder() {
        let docs = documents_folder().expect("the Mac knows where Documents is");
        assert!(docs.ends_with("Documents"), "{docs:?}");
    }

    #[test]
    fn this_process_is_running_and_process_zero_is_not() {
        assert!(process_is_running(std::process::id()));
        assert!(!process_is_running(0));
        assert!(!process_is_running(u32::MAX), "not a process number");
    }

    #[test]
    fn a_finished_process_is_not_running() {
        let mut child = Command::new("/usr/bin/true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!process_is_running(pid));
    }
}
