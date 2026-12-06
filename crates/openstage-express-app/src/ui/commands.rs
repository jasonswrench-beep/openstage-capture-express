// SPDX-License-Identifier: Apache-2.0
//! Every command of the window in one list (the OpenStage suite's look): its words, its icon, its keys, a few words on what it is
//! for (which the command search also looks in), and the menu it is in. The menus, the command search and the Keyboard keys list
//! are all made from this list, so a command has the same name everywhere. Whether a command can be used now, and whether it is
//! ticked, is the window's to say (`App::command_state`).

use openstage_express_core::marks::Tool;

use super::icon::UiIcon;
use crate::i18n::{k, tr, trf};
use crate::settings::Appearance;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    // File
    StartCapturing,
    OpenCopy,
    ExportScreen,
    BackToGuides,
    Trash,
    // Edit
    Undo,
    Redo,
    ChooseAll,
    ChooseOne,
    DeletedSteps,
    // Step
    AddStep,
    DuplicateStep,
    DeleteStep,
    MoveUp,
    MoveDown,
    PreviousStep,
    NextStep,
    EditTitle,
    SkipInExport,
    FocusedView,
    // Marks
    AddMark(Tool),
    DeleteMark,
    // View
    FocusedAllOn,
    FocusedAllOff,
    Colours(Appearance),
    // Tools
    Settings,
    // Help
    SearchCommands,
    KeyboardKeys,
    CheckForUpdates,
    About,
}

/// One of the window's menus, in the order of the menu bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuPlan {
    pub title: &'static str,
    /// The commands in it; `None` is a line between groups.
    pub items: &'static [Option<Command>],
}

const MARKS: [Option<Command>; 11] = [
    Some(Command::AddMark(Tool::Rectangle)),
    Some(Command::AddMark(Tool::Oval)),
    Some(Command::AddMark(Tool::Line)),
    Some(Command::AddMark(Tool::Arrow)),
    Some(Command::AddMark(Tool::Text)),
    Some(Command::AddMark(Tool::Number)),
    Some(Command::AddMark(Tool::Highlight)),
    Some(Command::AddMark(Tool::Blur)),
    Some(Command::AddMark(Tool::Spotlight)),
    None,
    Some(Command::DeleteMark),
];

/// The menu bar: File, Edit, Step, Marks, View, Tools, Help.
pub const MENUS: [MenuPlan; 7] = [
    MenuPlan {
        title: k("File"),
        items: &[
            Some(Command::StartCapturing),
            Some(Command::OpenCopy),
            None,
            Some(Command::ExportScreen),
            None,
            Some(Command::BackToGuides),
            Some(Command::Trash),
        ],
    },
    MenuPlan {
        title: k("Edit"),
        items: &[
            Some(Command::Undo),
            Some(Command::Redo),
            None,
            Some(Command::ChooseAll),
            Some(Command::ChooseOne),
            None,
            Some(Command::DeletedSteps),
        ],
    },
    MenuPlan {
        title: k("Step"),
        items: &[
            Some(Command::AddStep),
            Some(Command::DuplicateStep),
            Some(Command::DeleteStep),
            None,
            Some(Command::MoveUp),
            Some(Command::MoveDown),
            Some(Command::PreviousStep),
            Some(Command::NextStep),
            None,
            Some(Command::EditTitle),
            Some(Command::SkipInExport),
            Some(Command::FocusedView),
        ],
    },
    MenuPlan { title: k("Marks"), items: &MARKS },
    MenuPlan {
        title: k("View"),
        items: &[
            Some(Command::FocusedAllOn),
            Some(Command::FocusedAllOff),
            None,
            Some(Command::Colours(Appearance::System)),
            Some(Command::Colours(Appearance::Light)),
            Some(Command::Colours(Appearance::Dark)),
        ],
    },
    MenuPlan { title: k("Tools"), items: &[Some(Command::Settings)] },
    MenuPlan {
        title: k("Help"),
        items: &[
            Some(Command::SearchCommands),
            Some(Command::KeyboardKeys),
            None,
            Some(Command::CheckForUpdates),
            Some(Command::About),
        ],
    },
];

/// The "..." menu of the steps list: what is done to the chosen steps.
pub const STEPS_MORE: [Option<Command>; 6] = [
    Some(Command::DuplicateStep),
    Some(Command::DeleteStep),
    None,
    Some(Command::ChooseAll),
    Some(Command::ChooseOne),
    Some(Command::DeletedSteps),
];

/// The "Add a mark" menu of the Marks section.
pub const ADD_MARK: [Option<Command>; 9] = [
    Some(Command::AddMark(Tool::Rectangle)),
    Some(Command::AddMark(Tool::Oval)),
    Some(Command::AddMark(Tool::Line)),
    Some(Command::AddMark(Tool::Arrow)),
    Some(Command::AddMark(Tool::Text)),
    Some(Command::AddMark(Tool::Number)),
    Some(Command::AddMark(Tool::Highlight)),
    Some(Command::AddMark(Tool::Blur)),
    Some(Command::AddMark(Tool::Spotlight)),
];

/// How a command shows in a menu: an ordinary item, one with a tick that turns on and off, or one of a few choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Plain,
    Tick,
    OneOf,
}

impl Command {
    /// Every command, in menu order, each once (for the command search and the tests).
    pub fn all() -> Vec<Command> {
        let mut out = Vec::new();
        for menu in MENUS {
            for command in menu.items.iter().flatten() {
                if !out.contains(command) {
                    out.push(*command);
                }
            }
        }
        out
    }

    /// Its words in a menu and in the command search. A command that opens a screen of choices ends in "...".
    pub fn words(self) -> String {
        match self {
            Command::StartCapturing => tr("Start capturing"),
            Command::OpenCopy => tr("Open a copy..."),
            Command::ExportScreen => tr("Export..."),
            Command::BackToGuides => tr("Back to guides"),
            Command::Trash => tr("Trash..."),
            Command::Undo => tr("Undo"),
            Command::Redo => tr("Redo"),
            Command::ChooseAll => tr("Choose all steps"),
            Command::ChooseOne => tr("Choose just one step"),
            Command::DeletedSteps => tr("Deleted steps..."),
            Command::AddStep => tr("Add a step"),
            Command::DuplicateStep => tr("Duplicate step"),
            Command::DeleteStep => tr("Delete step"),
            Command::MoveUp => tr("Move step up"),
            Command::MoveDown => tr("Move step down"),
            Command::PreviousStep => tr("Previous step"),
            Command::NextStep => tr("Next step"),
            Command::EditTitle => tr("Edit the step's title"),
            Command::SkipInExport => tr("Skip in export"),
            Command::FocusedView => tr("Focused view"),
            Command::AddMark(tool) => trf("Add {1}", &[&tool_words(tool)]),
            Command::DeleteMark => tr("Delete mark"),
            Command::FocusedAllOn => tr("Focused view on for every step"),
            Command::FocusedAllOff => tr("Focused view off for every step"),
            Command::Colours(Appearance::System) => {
                tr(on_this_system(k("Colours: follow Windows"), k("Colours: follow the Mac")))
            }
            Command::Colours(Appearance::Light) => tr("Colours: light"),
            Command::Colours(Appearance::Dark) => tr("Colours: dark"),
            Command::Settings => tr("Settings..."),
            Command::SearchCommands => tr("Search for a command"),
            Command::KeyboardKeys => tr("Keyboard keys"),
            Command::CheckForUpdates => tr("Check for updates..."),
            Command::About => tr("About and licences"),
        }
    }

    pub fn icon(self) -> UiIcon {
        match self {
            Command::StartCapturing => UiIcon::Camera,
            Command::OpenCopy => UiIcon::PackageOpen,
            Command::ExportScreen => UiIcon::FileOutput,
            Command::BackToGuides => UiIcon::ArrowLeft,
            Command::Trash => UiIcon::Archive,
            Command::Undo => UiIcon::Undo2,
            Command::Redo => UiIcon::Redo2,
            Command::ChooseAll => UiIcon::SquareDashed,
            Command::ChooseOne => UiIcon::Check,
            Command::DeletedSteps => UiIcon::ArchiveRestore,
            Command::AddStep => UiIcon::Plus,
            Command::DuplicateStep => UiIcon::CopyPlus,
            Command::DeleteStep | Command::DeleteMark => UiIcon::Trash,
            Command::MoveUp => UiIcon::ArrowUp,
            Command::MoveDown => UiIcon::ArrowDown,
            Command::PreviousStep => UiIcon::ChevronUp,
            Command::NextStep => UiIcon::ChevronDown,
            Command::EditTitle => UiIcon::Pencil,
            Command::SkipInExport => UiIcon::EyeOff,
            Command::FocusedView => UiIcon::Focus,
            Command::AddMark(tool) => tool_icon(tool),
            Command::FocusedAllOn => UiIcon::ZoomIn,
            Command::FocusedAllOff => UiIcon::ZoomOut,
            Command::Colours(Appearance::System) => UiIcon::Monitor,
            Command::Colours(Appearance::Light) => UiIcon::Sun,
            Command::Colours(Appearance::Dark) => UiIcon::Moon,
            Command::Settings => UiIcon::Settings,
            Command::SearchCommands => UiIcon::Search,
            Command::KeyboardKeys => UiIcon::Keyboard,
            Command::CheckForUpdates => UiIcon::RefreshCw,
            Command::About => UiIcon::Info,
        }
    }

    /// The keys that do it, as a person types them on this system: Ctrl on Windows is Cmd on a Mac and Alt is Option (egui's
    /// `Modifiers::COMMAND` is Cmd on a Mac), written in the Mac's order. Redo is written Shift+Cmd+Z on a Mac, as Mac programs do;
    /// Cmd+Y works too.
    pub fn keys(self) -> Option<&'static str> {
        Some(match self {
            Command::Undo => on_this_system("Ctrl+Z", "Cmd+Z"),
            Command::Redo => on_this_system("Ctrl+Y", "Shift+Cmd+Z"),
            Command::ChooseAll => on_this_system("Ctrl+A", "Cmd+A"),
            Command::DeleteStep => on_this_system("Ctrl+Shift+Delete", "Shift+Cmd+Delete"),
            Command::MoveUp => on_this_system("Alt+Up", "Option+Up"),
            Command::MoveDown => on_this_system("Alt+Down", "Option+Down"),
            Command::PreviousStep => on_this_system("Ctrl+Shift+Up", "Shift+Cmd+Up"),
            Command::NextStep => on_this_system("Ctrl+Shift+Down", "Shift+Cmd+Down"),
            Command::EditTitle => "F2",
            Command::DeleteMark => "Delete",
            Command::SearchCommands => on_this_system("Ctrl+K", "Cmd+K"),
            Command::KeyboardKeys => on_this_system("Ctrl+/", "Cmd+/"),
            _ => return None,
        })
    }

    /// A few words on what it does or where it is, which the command search also looks in.
    pub fn what_for(self) -> String {
        match self {
            Command::StartCapturing => tr("record a new guide from what you do on screen, capture bar"),
            Command::OpenCopy => tr("open a guide saved as one file, zip, import"),
            Command::ExportScreen => tr("make a web page, Word, PowerPoint, PDF, pictures, GIF, Markdown, JSON, share"),
            Command::BackToGuides => tr("home, the list of guides, close the guide"),
            Command::Trash => tr("guides that were deleted, bring one back, restore"),
            Command::Undo => tr("take back the last change"),
            Command::Redo => tr("do again what was undone"),
            Command::ChooseAll => tr("select every step"),
            Command::ChooseOne => tr("select only the step with the keyboard"),
            Command::DeletedSteps => tr("put a deleted step back, restore, empty the trash"),
            Command::AddStep => tr("a new step after the chosen one, new"),
            Command::DuplicateStep => tr("copy the step"),
            Command::DeleteStep => tr("remove the chosen steps, they can be put back"),
            Command::MoveUp => tr("earlier in the guide"),
            Command::MoveDown => tr("later in the guide"),
            Command::PreviousStep => tr("choose the step before"),
            Command::NextStep => tr("choose the step after"),
            Command::EditTitle => tr("rename the step, go to its title"),
            Command::SkipInExport => tr("leave the step out of exports"),
            Command::FocusedView => tr("close-up of the click, crop, zoom"),
            Command::AddMark(_) => tr("draw on the picture, annotate, mark"),
            Command::DeleteMark => tr("remove the chosen mark"),
            Command::FocusedAllOn => tr("close-up for the whole guide, crop, zoom"),
            Command::FocusedAllOff => tr("whole pictures for the whole guide"),
            Command::Colours(_) => tr("appearance, theme, dark mode, light mode"),
            Command::Settings => tr("hotkeys, folders, sounds, appearance, capturing, preferences, options"),
            Command::SearchCommands => tr("find a command by its name"),
            Command::KeyboardKeys => tr("shortcuts, every key"),
            Command::CheckForUpdates => tr("new version, release, upgrade, asks GitHub once, installs nothing"),
            Command::About => tr("version, licence, notices, what it is built from"),
        }
    }

    /// The menu it is in, for the command search ("Step menu").
    pub fn menu(self) -> String {
        MENUS.iter().find(|m| m.items.contains(&Some(self))).map(|m| tr(m.title)).unwrap_or_default()
    }

    pub fn kind(self) -> ItemKind {
        match self {
            Command::SkipInExport | Command::FocusedView => ItemKind::Tick,
            Command::Colours(_) => ItemKind::OneOf,
            _ => ItemKind::Plain,
        }
    }
}

/// The name of a kind of mark, in the language in use (`rectangle`, `step number`).
pub fn tool_words(tool: Tool) -> String {
    match tool {
        Tool::Rectangle => tr("rectangle"),
        Tool::Oval => tr("oval"),
        Tool::Line => tr("line"),
        Tool::Arrow => tr("arrow"),
        Tool::Text => tr("text"),
        Tool::Number => tr("step number"),
        Tool::Highlight => tr("highlight"),
        Tool::Blur => tr("blur"),
        Tool::Spotlight => tr("spotlight"),
    }
}

/// The icon of each kind of mark.
pub fn tool_icon(tool: Tool) -> UiIcon {
    match tool {
        Tool::Rectangle => UiIcon::Square,
        Tool::Oval => UiIcon::Circle,
        Tool::Line => UiIcon::Minus,
        Tool::Arrow => UiIcon::MoveUpRight,
        Tool::Text => UiIcon::Type,
        Tool::Number => UiIcon::Hash,
        Tool::Highlight => UiIcon::Highlighter,
        Tool::Blur => UiIcon::Droplets,
        Tool::Spotlight => UiIcon::Flashlight,
    }
}

/// How well a command matches what was typed in the command search: 0 is no match. Every word typed must be found; a word at the
/// start of the command's name counts most, then anywhere in its name, then in its menu or what it is for.
pub fn score(command: Command, typed: &str) -> u32 {
    let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return 1;
    }
    let name = command.words().to_lowercase().replace("...", "");
    let extra = format!(
        "{} {} {}",
        command.menu().to_lowercase(),
        command.what_for().to_lowercase(),
        command.keys().unwrap_or("").to_lowercase()
    );
    let mut total = 0;
    for word in &words {
        let points = if name.starts_with(word.as_str()) {
            30
        } else if name.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(word.as_str())) {
            20
        } else if name.contains(word.as_str()) {
            12
        } else if extra.split(|c: char| !c.is_alphanumeric() && c != '+').any(|w| w.starts_with(word.as_str())) {
            6
        } else if extra.contains(word.as_str()) {
            3
        } else {
            return 0;
        };
        total += points;
    }
    total
}

/// The commands that match what was typed, best first; commands that tie keep their menu order.
pub fn search(typed: &str) -> Vec<Command> {
    let mut found: Vec<(u32, usize, Command)> = Command::all()
        .into_iter()
        .enumerate()
        .map(|(i, c)| (score(c, typed), i, c))
        .filter(|(s, _, _)| *s > 0)
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, c)| c).collect()
}

/// The first words on Windows (and any system but a Mac), the second on a Mac.
pub const fn on_this_system(windows: &'static str, mac: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        windows
    }
}

/// Keys written the Windows way (`Ctrl+Shift+Up, Alt+click`) as a person on this system writes them.
pub fn keys_here(windows: &str) -> String {
    keys_on(windows, cfg!(target_os = "macos"))
}

/// On a Mac: Cmd for Ctrl (egui's `Modifiers::COMMAND`), Option for Alt, and the modifiers in the Mac's order (Control, Option, Shift,
/// Cmd). Each combination of a list (`A, B`) is turned on its own; anything else is left as it is.
pub fn keys_on(windows: &str, mac: bool) -> String {
    if !mac {
        return windows.to_string();
    }
    const ORDER: [&str; 4] = ["Control", "Option", "Shift", "Cmd"];
    windows
        .split(", ")
        .map(|combo| {
            let parts: Vec<&str> = combo.split('+').collect();
            let Some((last, modifiers)) = parts.split_last() else { return combo.to_string() };
            let mut mac_modifiers: Vec<&str> = modifiers
                .iter()
                .map(|m| match *m {
                    "Ctrl" => "Cmd",
                    "Alt" => "Option",
                    other => other,
                })
                .collect();
            mac_modifiers.sort_by_key(|m| ORDER.iter().position(|o| o == m).unwrap_or(ORDER.len()));
            mac_modifiers.push(last);
            mac_modifiers.join("+")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_is_in_one_menu_has_words_and_an_icon_and_no_two_share_words() {
        let all = Command::all();
        assert!(all.len() > 30);
        let mut seen = std::collections::HashSet::new();
        for c in &all {
            assert!(!c.menu().is_empty(), "{c:?} is in no menu");
            assert!(seen.insert(c.words()), "two commands are called {:?}", c.words());
            assert!(!c.what_for().is_empty());
        }
        for tool in Tool::ALL {
            assert!(all.contains(&Command::AddMark(tool)), "{tool:?} can be added from the Marks menu");
        }
        assert_eq!(MENUS.map(|m| m.title), ["File", "Edit", "Step", "Marks", "View", "Tools", "Help"]);
    }

    #[test]
    fn the_search_finds_by_name_first_then_by_what_it_is_for_and_every_word_must_match() {
        assert_eq!(search("undo").first(), Some(&Command::Undo));
        assert_eq!(search("exp").first(), Some(&Command::ExportScreen));
        assert_eq!(search("dark").first(), Some(&Command::Colours(Appearance::Dark)));
        assert!(search("hotkeys").contains(&Command::Settings), "found by what it is for");
        assert!(search("pdf").contains(&Command::ExportScreen));
        assert_eq!(search("add arrow"), [Command::AddMark(Tool::Arrow)]);
        assert!(search("nothing like this").is_empty());
        assert_eq!(search("").len(), Command::all().len(), "nothing typed lists every command");
        assert_eq!(search("  ").first(), Command::all().first());
    }

    #[test]
    fn keys_are_written_in_the_macs_words_on_a_mac() {
        assert_eq!(keys_on("Ctrl+K", true), "Cmd+K");
        assert_eq!(keys_on("Ctrl+Shift+Up, Ctrl+Shift+Down", true), "Shift+Cmd+Up, Shift+Cmd+Down");
        assert_eq!(keys_on("Alt+Up, Alt+Down", true), "Option+Up, Option+Down");
        assert_eq!(keys_on("Ctrl+click, Shift+click", true), "Cmd+click, Shift+click");
        assert_eq!(keys_on("Ctrl+Y, Ctrl+Shift+Z", true), "Cmd+Y, Shift+Cmd+Z");
        assert_eq!(keys_on("Space while dragging", true), "Space while dragging");
        assert_eq!(keys_on("Ctrl+Shift+Up", false), "Ctrl+Shift+Up", "Windows' words are left as they are");
        for c in Command::all() {
            if let Some(keys) = c.keys() {
                let windows_words = match c {
                    Command::Undo => "Ctrl+Z",
                    Command::Redo => "Ctrl+Y",
                    Command::ChooseAll => "Ctrl+A",
                    Command::DeleteStep => "Ctrl+Shift+Delete",
                    Command::MoveUp => "Alt+Up",
                    Command::MoveDown => "Alt+Down",
                    Command::PreviousStep => "Ctrl+Shift+Up",
                    Command::NextStep => "Ctrl+Shift+Down",
                    Command::SearchCommands => "Ctrl+K",
                    Command::KeyboardKeys => "Ctrl+/",
                    _ => keys,
                };
                if cfg!(target_os = "macos") && c != Command::Redo {
                    assert_eq!(keys, keys_on(windows_words, true), "{c:?}");
                } else if !cfg!(target_os = "macos") {
                    assert_eq!(keys, windows_words, "{c:?}");
                }
            }
        }
    }

    #[test]
    fn keys_are_written_the_way_a_person_types_them() {
        for c in Command::all() {
            if let Some(keys) = c.keys() {
                assert!(!keys.contains(' ') && !keys.ends_with('+'), "{keys:?}");
            }
        }
        let (search, list) = if cfg!(target_os = "macos") { ("Cmd+K", "Cmd+/") } else { ("Ctrl+K", "Ctrl+/") };
        assert_eq!(Command::SearchCommands.keys(), Some(search));
        assert_eq!(Command::KeyboardKeys.keys(), Some(list));
    }
}
