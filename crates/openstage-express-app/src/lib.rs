// SPDX-License-Identifier: Apache-2.0
//! OpenStage Capture Express. Run with nothing after its name it opens the window (Home, the capture bar, the Editor, the Export
//! screen, Settings and About). The other commands are for the scripts: `export-demo`, `check-computer`, `test-clicks` and the
//! hidden `test-window`.
//!
//! On a Mac there is one program, `openstage-capture-express`, inside `OpenStage Capture Express.app/Contents/MacOS/`; the scripts'
//! commands work the same when it is run from Terminal (`test-clicks` and `test-window` are Windows only).
//!
//! On Windows two small programs call [`run`]: `openstage-capture-express.exe` (`main.rs`), which is a window program, so that no black console
//! box ever appears behind the window, and `openstage-capture-express-cli.exe` (`cli.rs`), a console program that the scripts run
//! (`EXPORT DEMO.bat` and the others), because a command prompt waits for a console program, and for nothing else, and its output can be
//! sent to a log file. The window program is the only one that is shipped.

#[cfg(capture_os)]
mod capture_os;
#[cfg(capture_os)]
mod check_computer;
#[cfg(windows)]
mod clicks_test;
mod demo_run;
mod export_options;
mod export_run;
mod export_templates;
mod guide_writer;
mod i18n;
mod library;
#[cfg(capture_os)]
mod os;
mod settings;
mod target;
mod text;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
OpenStage Capture Express: turns what you do on screen into a step-by-step guide

  openstage-capture-express                          open the window
  openstage-capture-express --screen editor          start in the editor (or: home, export, settings, about, trash, deleted,
                                                     bar, choose-window, choose-area)
  openstage-capture-express --theme dark             use the dark or the light colours (or: light) instead of the system's setting
  openstage-capture-express --height <pixels>        open the window this tall (so a picture shows more of a long screen)
  openstage-capture-express --choose-steps          choose the first three steps of the example guide (for a picture of the editor)
  openstage-capture-express --delete-steps          delete two steps of the example guide (for a picture of the Deleted steps button)
  openstage-capture-express --ask-to-empty          open the question about emptying the trash (with --screen deleted, for a picture)
  openstage-capture-express --scroll <pixels>    keep the Settings page scrolled this far down (for a picture of its lower part)
  openstage-capture-express --menu Edit              open one of the menus (File, Edit, Step, Marks, View, Tools, Help), for a picture
  openstage-capture-express --search <words>         open the command search with these words typed, for a picture
  openstage-capture-express --keys                   open the list of keyboard keys, for a picture
  openstage-capture-express --screenshot <file.png>  save a picture of the window, then close it
  openstage-capture-express --close-after <seconds>  close the window by itself
  openstage-capture-express export-demo --out <dir>  make every export of a made-up guide in a new folder inside <dir>
  openstage-capture-express check-computer           check that this computer is ready to capture (sends no keys, moves nothing)
  openstage-capture-express test-clicks --out <dir> [--wait <seconds>]
                                                     click and type in a test window while capturing, and check the steps (moves the pointer;
                                                     waits for a quiet computer, up to 90 seconds or <seconds>)
";

/// What `main` of either program does. `window_program` is true for the program that has no console of its own: when something is typed
/// after its name (so it is for the command line), it joins the console of the command prompt that started it, so that what it prints
/// shows there. A double-click has no arguments and no prompt, and opens the window with no console at all.
pub fn run(window_program: bool) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    if window_program && !args.is_empty() {
        openstage_express_windows::console::attach_parent();
    }
    #[cfg(not(windows))]
    let _ = window_program;
    match args.first().map(String::as_str) {
        None => match ui::run(ui::DevOptions::default()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("The window could not be opened: {error}");
                ExitCode::FAILURE
            }
        },
        Some("--version") | Some("--help") => {
            println!("OpenStage Capture Express {}", env!("CARGO_PKG_VERSION"));
            if args.first().map(String::as_str) == Some("--help") {
                print!("{USAGE}");
            }
            ExitCode::SUCCESS
        }
        Some("export-demo") => {
            let out = match args.as_slice() {
                [_, flag, folder] if flag == "--out" => PathBuf::from(folder),
                _ => {
                    eprintln!("export-demo needs a folder: export-demo --out <dir>");
                    return ExitCode::from(2);
                }
            };
            match demo_run::run(&out) {
                Ok(report) => {
                    print!("{report}");
                    ExitCode::SUCCESS
                }
                Err(message) => {
                    eprintln!("{message}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("check-computer") => {
            #[cfg(capture_os)]
            {
                let settings = settings::default_path().map(|p| settings::load(&p).0).unwrap_or_default();
                if check_computer::run(&library::guides_folder(settings.guides_path())) {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            #[cfg(not(capture_os))]
            {
                eprintln!("The computer check needs Windows or a Mac.");
                ExitCode::from(2)
            }
        }
        Some("test-window") => {
            #[cfg(windows)]
            {
                match openstage_express_windows::testwin::run_controls_window() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(message) => {
                        eprintln!("{message}");
                        ExitCode::FAILURE
                    }
                }
            }
            #[cfg(not(windows))]
            {
                eprintln!("The click test needs Windows.");
                ExitCode::from(2)
            }
        }
        Some("test-clicks") => {
            let (out, wait) = match args.as_slice() {
                [_, flag, folder] if flag == "--out" => (PathBuf::from(folder), 90),
                [_, flag, folder, wait_flag, seconds] if flag == "--out" && wait_flag == "--wait" => {
                    match seconds.parse::<u64>() {
                        Ok(seconds) => (PathBuf::from(folder), seconds),
                        Err(_) => {
                            eprintln!("--wait needs a number of seconds");
                            return ExitCode::from(2);
                        }
                    }
                }
                _ => {
                    eprintln!("test-clicks needs a folder: test-clicks --out <dir> [--wait <seconds>]");
                    return ExitCode::from(2);
                }
            };
            #[cfg(windows)]
            {
                if clicks_test::run(&out, std::time::Duration::from_secs(wait)) {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            #[cfg(not(windows))]
            {
                let _ = (out, wait);
                eprintln!("The click test needs Windows.");
                ExitCode::from(2)
            }
        }
        Some(flag) if flag.starts_with("--") => match ui::DevOptions::parse(&args) {
            Ok(options) => match ui::run(options) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("The window could not be opened: {error}");
                    ExitCode::FAILURE
                }
            },
            Err(message) => {
                eprintln!("{message}\n{USAGE}");
                ExitCode::from(2)
            }
        },
        Some(other) => {
            eprintln!("Unknown command {other:?}.\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
