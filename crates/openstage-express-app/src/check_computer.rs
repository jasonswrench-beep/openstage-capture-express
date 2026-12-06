// SPDX-License-Identifier: Apache-2.0
//! `CHECK EXPRESS COMPUTER.bat` (spec section 12.2), or `openstage-capture-express check-computer` on a Mac: is this computer ready
//! for Express to capture? Each check says PASS, WARN (it will work, but something is worth knowing) or FAIL (capturing will not
//! work until it is fixed), in words for a person. It sends no keys, moves no pointer and saves nothing but one small file it makes
//! and deletes in the guides folder.
//!
//! On a Mac it first reports the three permissions capturing needs (Screen Recording, Accessibility, Input Monitoring), each with
//! the list in System Settings to turn it on in. It only asks the Mac whether each is allowed: it never makes the Mac show its own
//! question.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::os::hotkeys::{Hotkeys, DEFAULTS};
use crate::os::input::Hooks;
use crate::os::screen::{self, ScreenFeed};
use crate::os::system;
use crate::os::uia::Uia;
use crate::os::SYSTEM;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Pass,
    Warn,
    Fail,
}

struct Results {
    lines: Vec<(Level, String)>,
}

impl Results {
    fn add(&mut self, level: Level, text: impl Into<String>) {
        let text = text.into();
        let tag = match level {
            Level::Pass => "PASS",
            Level::Warn => "WARN",
            Level::Fail => "FAIL",
        };
        println!("{tag}  {text}");
        self.lines.push((level, text));
    }
}

/// Windows 10 version 2004 (build 19041) is the first with `WDA_EXCLUDEFROMCAPTURE`, which keeps Express's own windows out of
/// its pictures.
#[cfg(windows)]
const FIRST_BUILD_THAT_HIDES_OWN_WINDOWS: u32 = 19041;

/// The first macOS the shared core's screen capture works on (ScreenCaptureKit as the core uses it).
#[cfg(target_os = "macos")]
const FIRST_MACOS: u32 = 13;

/// Run every check. `guides` is the guides folder to look at. Returns whether nothing failed.
pub fn run(guides: &Path) -> bool {
    println!("OpenStage Capture Express: is this computer ready?\n");
    let mut r = Results { lines: Vec::new() };
    check_system(&mut r);
    check_common(&mut r, guides);
    check_pdf(&mut r);

    let fails = r.lines.iter().filter(|(l, _)| *l == Level::Fail).count();
    let warns = r.lines.iter().filter(|(l, _)| *l == Level::Warn).count();
    println!();
    if fails > 0 {
        println!("FAIL. {fails} thing{} must be fixed before capturing will work.", if fails == 1 { "" } else { "s" });
    } else if warns > 0 {
        println!("PASS, with {warns} thing{} worth knowing (marked WARN above).", if warns == 1 { "" } else { "s" });
    } else {
        println!("PASS. This computer is ready.");
    }
    fails == 0
}

/// Which Windows this is, and whether its capture service is there.
#[cfg(windows)]
fn check_system(r: &mut Results) {
    match screen::windows_version() {
        Ok((words, build)) => {
            r.add(Level::Pass, format!("Windows: {words}"));
            if build < FIRST_BUILD_THAT_HIDES_OWN_WINDOWS {
                r.add(
                    Level::Fail,
                    "This Windows is too old to keep Express's own windows out of its pictures (it needs Windows 10 version 2004 or later).",
                );
            }
        }
        Err(e) => r.add(Level::Fail, format!("Windows would not say which version it is: {e}")),
    }
    if screen::capture_supported() {
        r.add(Level::Pass, "Windows' screen capture service is available.");
    } else {
        r.add(
            Level::Fail,
            "Windows' screen capture service is not available, so no pictures of the screen can be taken.",
        );
    }
}

/// Which macOS this is, and the three permissions, each with where to turn it on.
#[cfg(target_os = "macos")]
fn check_system(r: &mut Results) {
    use openstage_express_mac::permissions::Permission;
    let (major, minor, patch) = system::mac_version();
    if major >= FIRST_MACOS {
        r.add(Level::Pass, format!("macOS {major}.{minor}.{patch}"));
    } else {
        r.add(
            Level::Fail,
            format!("This is macOS {major}.{minor}.{patch}. Express needs macOS {FIRST_MACOS} or later to take pictures of the screen."),
        );
    }
    for permission in Permission::ALL {
        if permission.granted() {
            r.add(Level::Pass, format!("{} is allowed in System Settings, Privacy and Security.", permission.pane()));
        } else {
            r.add(Level::Fail, permission.missing_words());
        }
    }
    println!(
        "        (Run from Terminal, the Mac asks about Terminal, not Express. Open Express from its app to check its own permissions.)"
    );
}

/// What both systems check: the displays, a picture, the accessibility information, the mouse and keyboard, the hotkeys and the
/// guides folder.
fn check_common(r: &mut Results, guides: &Path) {
    // Displays.
    match screen::displays() {
        Ok(all) if !all.is_empty() => {
            r.add(Level::Pass, format!("{} display{}:", all.len(), if all.len() == 1 { "" } else { "s" }));
            for d in &all {
                let note = if d.x < 0 || d.y < 0 { " (its corner is left of or above the main display)" } else { "" };
                println!("        {}, scaling {} percent{note}", d.describe(), screen::dpi_percent(d));
            }
        }
        Ok(_) => r.add(Level::Fail, format!("{SYSTEM} reports no display.")),
        Err(e) => r.add(Level::Fail, format!("{SYSTEM} would not list the displays: {e}")),
    }

    // Pictures actually arrive.
    let started = Instant::now();
    match ScreenFeed::start(1, Duration::from_millis(40)) {
        Ok(feed) => match feed.next(Duration::from_secs(5)) {
            Ok((_, picture)) => r.add(
                Level::Pass,
                format!(
                    "A picture of the screen arrived in {} ms: {} by {}.",
                    started.elapsed().as_millis(),
                    picture.width,
                    picture.height
                ),
            ),
            Err(_) => r.add(
                Level::Warn,
                "The screen capture started but no picture arrived in five seconds. That can happen when nothing on the screen changes; move a window and try again.",
            ),
        },
        Err(e) => r.add(Level::Fail, format!("The screen capture would not start: {e}")),
    }

    // UI Automation, or the AX API on a Mac.
    match Uia::new() {
        Some(uia) => {
            let found = screen::displays()
                .ok()
                .and_then(|all| screen::pick_display(&all, 1).cloned())
                .and_then(|d| uia.element_at(d.x + (d.width / 2) as i32, d.y + (d.height / 2) as i32));
            match found {
                Some(e) => r.add(Level::Pass, format!("{} accessibility information answers: the middle of the screen is a {} ({:?}).", system_owner(), e.role, e.name)),
                None => r.add(
                    Level::Warn,
                    format!("{} accessibility information started but did not answer for the middle of the screen. Steps may say Click here.", system_owner()),
                ),
            }
        }
        None => r.add(Level::Fail, if cfg!(target_os = "macos") {
            "The Mac's accessibility information could not be used (Accessibility is not allowed), so the names of clicked things cannot be found.".to_string()
        } else {
            "Windows' accessibility information (UI Automation) could not start, so the names of clicked things cannot be found.".to_string()
        }),
    }

    // Hooks.
    match Hooks::start(&[]) {
        Ok(hooks) => {
            r.add(Level::Pass, "The mouse and keyboard can be watched.");
            drop(hooks);
        }
        Err(why) => r.add(Level::Fail, why),
    }

    // Hotkeys.
    let hotkeys = Hotkeys::start(&DEFAULTS);
    if hotkeys.problems.is_empty() {
        r.add(
            Level::Pass,
            format!(
                "The hotkeys can be set: {}.",
                DEFAULTS.iter().map(|(a, k)| format!("{} {}", k.describe(), a.words())).collect::<Vec<_>>().join(", ")
            ),
        );
    } else {
        for problem in &hotkeys.problems {
            r.add(Level::Warn, problem.clone());
        }
    }
    drop(hotkeys);

    // The guides folder.
    match std::fs::create_dir_all(guides) {
        Ok(()) => {
            let probe = guides.join(format!("express-check-{}.tmp", std::process::id()));
            match std::fs::write(&probe, b"check") {
                Ok(()) => {
                    let _ = std::fs::remove_file(&probe);
                    r.add(Level::Pass, format!("The guides folder can be written to: {}", guides.display()));
                }
                Err(e) => {
                    r.add(Level::Fail, format!("The guides folder {} cannot be written to: {e}", guides.display()))
                }
            }
        }
        Err(e) => r.add(Level::Fail, format!("The guides folder {} could not be made: {e}", guides.display())),
    }
    match system::free_space(guides) {
        Some(bytes) => {
            let gigabytes = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            if bytes < 1024 * 1024 * 1024 {
                r.add(
                    Level::Warn,
                    format!("Only {gigabytes:.1} GB is free where guides are kept. A step is about 0.7 MB."),
                );
            } else {
                r.add(Level::Pass, format!("{gigabytes:.0} GB is free where guides are kept."));
            }
        }
        None => r.add(Level::Warn, format!("{SYSTEM} would not say how much disk space is free.")),
    }
}

/// "Windows'" or "The Mac's", at the start of a sentence.
fn system_owner() -> &'static str {
    if cfg!(target_os = "macos") {
        "The Mac's"
    } else {
        "Windows'"
    }
}

/// Whether PDF export works here.
#[cfg(windows)]
fn check_pdf(r: &mut Results) {
    use openstage_express_windows::pdf::WebView2Pdf;
    match WebView2Pdf::runtime_version() {
        Some(version) => {
            r.add(Level::Pass, format!("The WebView2 runtime is installed (version {version}), so PDF export works."))
        }
        None => r.add(
            Level::Warn,
            "The WebView2 runtime is not installed, so PDF export will say so. Every other export works.",
        ),
    }
}

/// PDF export is not in the Mac version yet.
#[cfg(target_os = "macos")]
fn check_pdf(r: &mut Results) {
    r.add(Level::Warn, format!("{} Every other export works.", crate::export_run::NO_PDF_ENGINE));
}
