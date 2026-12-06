// SPDX-License-Identifier: Apache-2.0
//! Whole screens run without a window, and read back what a screen reader would be told.
//!
//! A `Harness` runs the program's real drawing code through egui with AccessKit switched on, exactly as the window does, and
//! keeps the accessibility tree each pass produces: every node's role, name, value, state and place. It can then do what a
//! screen reader or a keyboard does (invoke a control by its name, press keys, type) and read the tree again. Nothing here
//! looks at pixels: what is checked is what an assistive technology is given.

use std::collections::HashMap;

use eframe::egui::{self, accesskit, Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};

use std::cell::RefCell;
use std::rc::Rc;

use super::app::{App, Screen, WindowMode};
use super::bar::{BarAction, BarPhase, BarView};
use super::capture::{CaptureControl, Finished, HotkeyAction, Outcome, Starter};
use super::theme;

use accesskit::{Action, ActionRequest, Live, Node, NodeId, Role, TreeId};

struct Harness {
    ctx: egui::Context,
    app: App,
    size: Vec2,
    time: f64,
    nodes: HashMap<NodeId, Node>,
    /// Every node in reading order: the tree's own parent-and-child order, which is what a screen reader walks.
    order: Vec<NodeId>,
    depth: HashMap<NodeId, usize>,
    focus: Option<NodeId>,
    events: Vec<Event>,
    /// The modifier keys held down (Ctrl, Shift) while the next frames run, as when a person clicks with a key held.
    held: Modifiers,
}

impl Harness {
    fn new(screen: Screen) -> Harness {
        Harness::sized(screen, egui::vec2(1280.0, 720.0), 1.0, true)
    }

    fn sized(screen: Screen, size: Vec2, pixels_per_point: f32, dark: bool) -> Harness {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::install(&ctx);
        ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
        ctx.set_pixels_per_point(pixels_per_point);
        let mut h = Harness {
            ctx,
            app: App::new(screen),
            size,
            time: 0.0,
            nodes: HashMap::new(),
            order: Vec::new(),
            depth: HashMap::new(),
            focus: None,
            events: Vec::new(),
            held: Modifiers::NONE,
        };
        h.settle();
        h
    }

    /// One pass of the whole window, with whatever has been queued as input.
    fn frame(&mut self) {
        self.time += 1.0 / 60.0;
        // The keys held down are told to the window first, as a keyboard does, so that a click in this pass is made with them.
        let mut events = std::mem::take(&mut self.events);
        events.insert(0, Event::ModifiersChanged(self.held));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.draw(ui));
        // There is no screen to draw on, so the changes to the pictures are dropped on purpose.
        output.textures_delta.clear();
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes.into_iter().collect();
            self.focus = Some(update.focus);
            self.order.clear();
            self.depth.clear();
            if let Some(tree) = update.tree {
                let mut stack = vec![(tree.root, 0usize)];
                while let Some((id, depth)) = stack.pop() {
                    let Some(node) = self.nodes.get(&id) else { continue };
                    self.order.push(id);
                    self.depth.insert(id, depth);
                    for child in node.children().iter().rev() {
                        stack.push((*child, depth + 1));
                    }
                }
            }
        }
    }

    /// Enough passes for the layout to settle and for what a key or a click did to show.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame();
        }
    }

    /// The name a screen reader says for a node: its own label, or else the words of what labels it, or (for plain text) its
    /// text. A box's own contents are not its name.
    fn name(&self, id: NodeId) -> Option<String> {
        let node = self.nodes.get(&id)?;
        if let Some(label) = node.label().filter(|l| !l.is_empty()) {
            return Some(label.to_string());
        }
        let by: Vec<String> = node.labelled_by().iter().filter_map(|l| self.name(*l)).collect();
        if !by.is_empty() {
            return Some(by.join(" "));
        }
        if matches!(node.role(), Role::Label | Role::TextRun | Role::Heading | Role::Status) {
            return node.value().map(str::to_string);
        }
        None
    }

    fn find_all(&self, role: Role, words: &str) -> Vec<NodeId> {
        self.order
            .iter()
            .copied()
            .filter(|id| self.nodes[id].role() == role && self.name(*id).is_some_and(|w| w.trim_end() == words))
            .collect()
    }

    fn find(&self, role: Role, words: &str) -> NodeId {
        let found = self.find_all(role, words);
        assert_eq!(
            found.len(),
            1,
            "expected one {role:?} named {words:?}, found {}. The tree has:\n{}",
            found.len(),
            self.dump()
        );
        found[0]
    }

    fn has(&self, role: Role, words: &str) -> bool {
        !self.find_all(role, words).is_empty()
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[&id]
    }

    fn dump(&self) -> String {
        self.order
            .iter()
            .map(|id| {
                let n = &self.nodes[id];
                format!(
                    "{}{:?} {:?}{}{}{}",
                    "  ".repeat(self.depth[id] + 1),
                    n.role(),
                    self.name(*id),
                    n.value()
                        .filter(|_| !matches!(n.role(), Role::Label | Role::TextRun | Role::Heading))
                        .map(|v| format!(" value={v:?}"))
                        .unwrap_or_default(),
                    if n.is_disabled() { " [disabled]" } else { "" },
                    if n.is_selected() == Some(true) { " [selected]" } else { "" }
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// What a screen reader's "press" does.
    fn invoke(&mut self, role: Role, words: &str) {
        let id = self.find(role, words);
        self.events.push(Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        }));
        self.settle();
    }

    /// Press a command wherever it is: a button on the screen with these words, or else an item with them in one of the menus (the
    /// menu bar's, or a menu button's such as "..."), which is opened the way a screen reader opens it and closed again when the
    /// item is not in it. Commands moved into menus in the suite's look (2026-11-11), so the tests about what a command does say
    /// only which command, not where it sits.
    fn press(&mut self, words: &str) {
        if self.find_all(Role::Button, words).len() == 1 {
            self.invoke(Role::Button, words);
            return;
        }
        let item = self
            .open_menu_with(words)
            .unwrap_or_else(|| panic!("no button or menu item {words:?}. The tree has:\n{}", self.dump()));
        self.events.push(Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: item,
            data: None,
        }));
        self.settle();
        // An item that cannot be used does nothing and leaves its menu open, as a click on it does: close it again.
        if self.nodes.contains_key(&item) {
            self.key(Key::Escape, Modifiers::NONE);
        }
    }

    /// Open, one after another, every menu the screen has until one holds an item with these words; return that item (its menu
    /// is left open), or None (every menu closed again).
    fn open_menu_with(&mut self, words: &str) -> Option<NodeId> {
        let openers: Vec<String> = self
            .order
            .iter()
            .filter(|id| self.nodes[id].has_popup() == Some(accesskit::HasPopup::Menu))
            .filter_map(|id| self.name(*id).map(|n| n.trim_end().to_string()))
            .collect();
        for opener in openers {
            let id = self.order.iter().copied().find(|id| {
                self.nodes[id].has_popup() == Some(accesskit::HasPopup::Menu)
                    && self.name(*id).as_deref().map(str::trim_end) == Some(opener.as_str())
            })?;
            self.events.push(Event::AccessKitActionRequest(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: id,
                data: None,
            }));
            self.settle();
            let found = self.order.iter().copied().find(|id| {
                matches!(self.nodes[id].role(), Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio)
                    && self.nodes[id].has_popup().is_none()
                    && self.name(*id).is_some_and(|w| w.trim_end() == words)
            });
            if found.is_some() {
                return found;
            }
            self.key(Key::Escape, Modifiers::NONE);
        }
        None
    }

    /// Whether the command with these words, in whichever menu it is, can be used now (its menu is closed again afterwards).
    fn usable_in_menu(&mut self, words: &str) -> bool {
        let item = self.open_menu_with(words).unwrap_or_else(|| panic!("no menu item {words:?}"));
        let usable = !self.nodes[&item].is_disabled();
        self.key(Key::Escape, Modifiers::NONE);
        usable
    }

    /// What a screen reader's "move the keyboard here" does.
    fn focus_on(&mut self, role: Role, words: &str) {
        let id = self.find(role, words);
        self.events.push(Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        }));
        self.settle();
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.events.push(Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers });
        }
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.events.push(Event::Text(text.to_string()));
        self.settle();
    }

    fn focused_words(&self) -> Option<String> {
        self.name(self.focus?)
    }

    fn status_node(&self) -> NodeId {
        self.order.iter().copied().find(|id| self.nodes[id].role() == Role::Status).expect("a status line")
    }

    fn status(&self) -> String {
        self.name(self.status_node()).unwrap_or_default().trim_end().to_string()
    }

    fn selected_rows(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| self.nodes[id].role() == Role::ListBoxOption && self.nodes[id].is_selected() == Some(true))
            .filter_map(|id| self.name(*id))
            .filter(|words| !words.starts_with("Mark "))
            .collect()
    }

    fn rows(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| self.nodes[id].role() == Role::ListBoxOption)
            .filter_map(|id| self.name(*id))
            .filter(|words| !words.starts_with("Mark "))
            .collect()
    }

    /// The rows of the marks list (not the steps list).
    fn mark_rows(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| self.nodes[id].role() == Role::ListBoxOption)
            .filter_map(|id| self.name(*id))
            .filter(|words| words.starts_with("Mark "))
            .collect()
    }
}
const NO_MODS: Modifiers = Modifiers::NONE;

fn ctrl() -> Modifiers {
    Modifiers::COMMAND
}

#[test]
fn home_is_a_heading_a_button_a_search_box_and_the_guide_all_with_names() {
    let h = Harness::new(Screen::Home);
    // The navy bar says the program's name; the screen's own first heading is the list of guides.
    h.find(Role::Label, "OpenStage Capture Express");
    let title = h.find(Role::Heading, "Your guides");
    assert_eq!(h.node(title).level(), Some(1));
    h.find(Role::Button, "Start capturing");
    h.find(Role::Button, "Search for a command");
    let search = h.find(Role::TextInput, "Search");
    assert_eq!(h.node(search).placeholder(), Some("Search your guides"));
    h.find(Role::Button, "How to submit an assignment, 5 steps, example guide");
    assert_eq!(h.status(), "Ready.");
}

#[test]
fn every_control_on_every_screen_has_a_name_and_can_be_reached_by_the_keyboard() {
    for screen in [
        Screen::Home,
        Screen::Editor,
        Screen::DeletedSteps,
        Screen::Bar,
        Screen::Export,
        Screen::Settings,
        Screen::About,
    ] {
        for dark in [true, false] {
            let h = Harness::sized(screen, egui::vec2(1280.0, 720.0), 1.0, dark);
            let mut inputs = 0;
            for id in &h.order {
                let node = h.node(*id);
                if egui::accessibility::is_input(node.role()) {
                    inputs += 1;
                    let named = h.name(*id).is_some_and(|w| !w.trim().is_empty());
                    assert!(named, "{screen:?}: an unnamed {:?}. The tree has:\n{}", node.role(), h.dump());
                    assert!(
                        node.supports_action(Action::Focus) || node.is_disabled(),
                        "{screen:?}: {:?} {:?} cannot be given the keyboard",
                        node.role(),
                        h.name(*id)
                    );
                }
            }
            let wanted = if screen == Screen::About { 1 } else { 2 }; // the About screen is something to read, with one way back
            assert!(inputs >= wanted, "{screen:?}: only {inputs} controls");
        }
    }
}

#[test]
fn invoking_the_guide_opens_the_editor_and_says_so() {
    let mut h = Harness::new(Screen::Home);
    h.invoke(Role::Button, "How to submit an assignment, 5 steps, example guide");
    assert_eq!(h.app.screen, Screen::Editor);
    assert_eq!(h.status(), "Opened the example guide, 5 steps. It is made up, for trying the editor.");
    h.find(Role::Button, "Back to guides");
    h.find(Role::Heading, "How to submit an assignment");
}

#[test]
fn start_capturing_opens_the_capture_bar_ready_to_start() {
    let mut h = Harness::new(Screen::Home);
    assert_eq!(h.app.window_mode(), WindowMode::Normal);
    h.invoke(Role::Button, "Start capturing");
    assert_eq!(h.app.screen, Screen::Bar);
    assert_eq!(h.app.window_mode(), WindowMode::Bar, "the window becomes the strip");
    h.find(Role::Heading, "Ready to capture");
    h.find(Role::Button, "Start");
    h.find(Role::Button, "Cancel");
    assert!(h.status().starts_with("The capture bar is open."), "{}", h.status());
    assert_eq!(h.focused_words().as_deref(), Some("Start"), "the keyboard is on Start, so Enter starts");
}

#[test]
fn the_editor_lists_every_step_as_a_choice_and_marks_the_chosen_one() {
    let h = Harness::new(Screen::Editor);
    assert_eq!(
        h.rows(),
        [
            "1. Click \"Assignments\"",
            "2. Click \"New assignment\"",
            "2.1. Type \"Week 3 reflection\"",
            "3. Select \"Course\"",
            "Click \"Debug\" (skipped)",
            "Note: Tip",
            "4. Click \"Submit\""
        ]
    );
    assert_eq!(h.selected_rows(), ["1. Click \"Assignments\""]);
}

#[test]
fn the_details_are_named_boxes_with_the_steps_words_in_them() {
    let h = Harness::new(Screen::Editor);
    let title = h.find(Role::TextInput, "Title");
    assert_eq!(h.node(title).value(), Some("Click \"Assignments\""));
    let description = h.find(Role::MultilineTextInput, "Description");
    assert!(h.node(description).value().unwrap().starts_with("Open the **Assignments** page"));
    let words = h.find(Role::MultilineTextInput, "Picture description, for people who cannot see the picture");
    assert_eq!(h.node(words).value(), Some("The course site with the Assignments item in the left menu circled"));
    let focused = h.find(Role::CheckBox, "Focused view");
    assert_eq!(h.node(focused).toggled(), Some(accesskit::Toggled::True));
    let skip = h.find(Role::CheckBox, "Skip in export");
    assert_eq!(h.node(skip).toggled(), Some(accesskit::Toggled::False));
}

#[test]
fn the_picture_is_an_image_with_the_authors_words() {
    let h = Harness::new(Screen::Editor);
    let image = h.find(Role::Image, "The course site with the Assignments item in the left menu circled");
    assert!(h.node(image).bounds().is_some_and(|b| b.x1 > b.x0 && b.y1 > b.y0));
}

#[test]
fn undo_and_redo_are_unavailable_until_there_is_something_to_undo() {
    let h = Harness::new(Screen::Editor);
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled());
    assert!(h.node(h.find(Role::Button, "Redo")).is_disabled());
}

#[test]
fn down_arrow_in_the_list_chooses_the_next_step_and_the_keyboard_goes_with_it() {
    let mut h = Harness::new(Screen::Editor);
    h.focus_on(Role::ListBoxOption, "1. Click \"Assignments\"");
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(h.selected_rows(), ["2. Click \"New assignment\""]);
    assert_eq!(
        h.focused_words().as_deref(),
        Some("2. Click \"New assignment\""),
        "the keyboard stays with the chosen row"
    );
    assert_eq!(
        h.node(h.find(Role::TextInput, "Title")).value(),
        Some("Click \"New assignment\""),
        "the details follow"
    );
    h.key(Key::ArrowUp, NO_MODS);
    assert_eq!(h.selected_rows(), ["1. Click \"Assignments\""]);
    assert_eq!(h.focused_words().as_deref(), Some("1. Click \"Assignments\""));
    h.key(Key::ArrowUp, NO_MODS);
    assert_eq!(h.selected_rows(), ["1. Click \"Assignments\""], "going up past the top does not choose another step");
}

#[test]
fn invoking_a_row_chooses_that_step() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::ListBoxOption, "3. Select \"Course\"");
    assert_eq!(h.selected_rows(), ["3. Select \"Course\""]);
    assert_eq!(h.node(h.find(Role::TextInput, "Title")).value(), Some("Select \"Course\""));
}

#[test]
fn alt_down_moves_the_step_and_the_status_line_says_where_it_went() {
    let mut h = Harness::new(Screen::Editor);
    h.key(Key::ArrowDown, Modifiers::ALT);
    assert_eq!(h.status(), "Moved down. Now 2. Click \"Assignments\".");
    assert!(h.rows()[0].starts_with("1. Click \"New assignment\""), "{:?}", h.rows());
    assert!(!h.node(h.find(Role::Button, "Undo")).is_disabled());
    h.key(Key::ArrowUp, Modifiers::ALT);
    assert_eq!(h.rows()[0], "1. Click \"Assignments\"");
}

#[test]
fn control_z_undoes_and_control_y_redoes() {
    let mut h = Harness::new(Screen::Editor);
    h.key(Key::ArrowDown, Modifiers::ALT);
    h.key(Key::Z, ctrl());
    assert_eq!(h.status(), "Undone.");
    assert!(h.rows()[0].starts_with("1. Click \"Assignments\""));
    h.key(Key::Y, ctrl());
    assert_eq!(h.status(), "Redone.");
    assert!(h.rows()[0].starts_with("1. Click \"New assignment\""));
}

#[test]
fn control_shift_delete_deletes_the_step_and_undo_brings_it_back() {
    let mut h = Harness::new(Screen::Editor);
    let before = h.rows();
    h.key(Key::Delete, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(h.status().starts_with("Deleted 1. Click \"Assignments\". Undo brings it back"), "{}", h.status());
    assert_eq!(h.rows().len(), before.len() - 1);
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.rows(), before);
}

#[test]
fn f2_puts_the_keyboard_in_the_title_and_typing_then_leaving_keeps_the_words_as_one_undo() {
    let mut h = Harness::new(Screen::Editor);
    h.key(Key::F2, NO_MODS);
    assert_eq!(h.focused_words().as_deref(), Some("Title"));
    h.key(Key::A, ctrl());
    h.type_text("Open the Assignments page");
    h.key(Key::Enter, NO_MODS);
    assert!(h.has(Role::ListBoxOption, "1. Open the Assignments page"), "{:?}", h.rows());
    h.invoke(Role::Button, "Undo");
    assert!(h.has(Role::ListBoxOption, "1. Click \"Assignments\""), "{:?}", h.rows());
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled(), "the whole edit was one change");
}

#[test]
fn control_z_in_a_text_box_belongs_to_the_box_and_does_not_undo_the_guide() {
    let mut h = Harness::new(Screen::Editor);
    h.key(Key::ArrowDown, Modifiers::ALT);
    let before = h.rows();
    h.focus_on(Role::TextInput, "Title");
    h.key(Key::Z, ctrl());
    assert_eq!(h.rows(), before, "the guide was not undone from inside a text box");
}

#[test]
fn the_check_boxes_change_the_step_and_say_so() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::CheckBox, "Skip in export");
    assert!(h.status().contains("left out of exports"), "{}", h.status());
    assert!(h.rows()[0].ends_with("(skipped)"), "{:?}", h.rows());
    h.invoke(Role::CheckBox, "Focused view");
    assert_eq!(h.status(), "Focused view is off for this step.");
    assert_eq!(h.node(h.find(Role::CheckBox, "Focused view")).toggled(), Some(accesskit::Toggled::False));
}

#[test]
fn a_note_has_no_picture_and_the_focused_view_box_is_unavailable() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::ListBoxOption, "Note: Tip");
    assert!(h.node(h.find(Role::CheckBox, "Focused view")).is_disabled());
    assert!(
        !h.has(Role::MultilineTextInput, "Picture description, for people who cannot see the picture"),
        "no picture, no description of it"
    );
    assert!(h.order.iter().all(|id| h.nodes[id].role() != Role::Image));
}

#[test]
fn adding_a_step_puts_the_keyboard_in_its_title() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::Button, "Add a step");
    assert_eq!(h.status(), "Added an empty step. Type its title.");
    assert_eq!(h.focused_words().as_deref(), Some("Title"));
    assert!(
        h.has(Role::ListBoxOption, "8. New step") || h.rows().iter().any(|r| r.contains("New step")),
        "{:?}",
        h.rows()
    );
}

#[test]
fn back_to_guides_returns_home_and_keeps_the_guide_for_next_time() {
    let mut h = Harness::new(Screen::Editor);
    h.key(Key::ArrowDown, Modifiers::ALT);
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
    assert_eq!(h.status(), "Back at your guides.");
    h.invoke(Role::Button, "How to submit an assignment, 5 steps, example guide");
    assert!(h.rows()[0].starts_with("1. Click \"New assignment\""), "the change is still there: {:?}", h.rows());
}

#[test]
fn the_status_line_is_a_polite_live_region_and_a_repeated_message_is_heard_again() {
    let mut h = Harness::new(Screen::Home);
    let status = h.status_node();
    assert_eq!(h.node(status).live(), Some(Live::Polite));
    h.app.status.say("Saved.");
    h.settle();
    let first = h.node(h.status_node()).label().unwrap().to_string();
    h.app.status.say("Saved.");
    h.settle();
    let second = h.node(h.status_node()).label().unwrap().to_string();
    assert_ne!(first, second, "the same words said twice must still change the node, or the second is not announced");
    assert_eq!(first.trim_end(), second.trim_end());
}

#[test]
fn tab_visits_every_control_on_home_in_order_and_does_not_get_stuck() {
    let mut h = Harness::new(Screen::Home);
    let mut seen = Vec::new();
    for _ in 0..8 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    // The navy bar (Search for a command, Start capturing), the menu bar (one stop), then the screen.
    assert_eq!(seen[0], "Search for a command", "{seen:?}");
    assert_eq!(seen[1], "Start capturing");
    assert_eq!(seen[2], "File", "the menu bar is one stop");
    assert_eq!(seen[3], "Search");
    assert_eq!(seen[4], "How to submit an assignment, 5 steps, example guide");
    assert!(seen[5..].contains(&"Search for a command".to_string()), "Tab comes back round to the start: {seen:?}");
}

#[test]
fn tab_visits_every_control_in_the_editor_and_comes_back_round() {
    let mut h = Harness::new(Screen::Editor);
    let mut seen = Vec::new();
    for _ in 0..40 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    for must in
        ["Back to guides", "Title", "Description", "Focused view", "Skip in export", "Move step down", "Add a step"]
    {
        assert!(seen.iter().any(|w| w == must), "Tab never reached {must:?}: {seen:?}");
    }
    assert!(seen.iter().any(|w| w.starts_with("1. Click")), "the steps list is reachable: {seen:?}");
    let first = seen[0].clone();
    assert!(seen[1..].contains(&first), "Tab goes all the way round: {seen:?}");
}

#[test]
fn the_window_works_at_the_smallest_size_and_at_200_percent_in_both_colour_schemes() {
    for (size, scale) in
        [(egui::vec2(900.0, 560.0), 1.0), (egui::vec2(1280.0, 720.0), 2.0), (egui::vec2(900.0, 560.0), 2.0)]
    {
        for dark in [true, false] {
            for screen in [Screen::Home, Screen::Editor, Screen::DeletedSteps] {
                let h = Harness::sized(screen, size, scale, dark);
                let window = Rect::from_min_size(Pos2::ZERO, size / scale * scale);
                let _ = window;
                // Every control that is not scrolled out of a list is inside the window.
                let area = Rect::from_min_size(Pos2::ZERO, size);
                let fixed: &[(Role, &str)] = match screen {
                    Screen::Home => &[
                        (Role::Button, "Start capturing"),
                        (Role::TextInput, "Search"),
                        (Role::Button, "How to submit an assignment, 5 steps, example guide"),
                    ],
                    Screen::Bar => &[(Role::Button, "Start"), (Role::Button, "Cancel")],
                    Screen::Export => &[(Role::Button, "Back to the guide")],
                    Screen::Settings | Screen::About | Screen::Trash | Screen::OpenCopy => {
                        &[(Role::Button, "Back to guides")]
                    }
                    Screen::Welcome => &[(Role::Button, "Start")],
                    Screen::DeletedSteps => &[
                        (Role::Button, "Back to the steps"),
                        (Role::Button, "Restore all 2 steps"),
                        (Role::Button, "Restore Note: Tip"),
                    ],
                    Screen::ChooseWindow => &[(Role::Button, "Back")],
                    Screen::ChooseArea => &[(Role::Button, "Back")],
                    Screen::Editor => &[
                        (Role::Button, "Back to guides"),
                        (Role::Button, "Undo"),
                        (Role::Button, "Redo"),
                        (Role::Button, "Add a step"),
                        (Role::ListBoxOption, "1. Click \"Assignments\""),
                    ],
                };
                for (role, words) in fixed {
                    let id = h.find(*role, words);
                    let b = h.node(id).bounds().expect("a control has a place");
                    let inside = b.x0 >= -1.0
                        && b.y0 >= -1.0
                        && b.x1 <= f64::from(area.max.x) + 1.0
                        && b.y1 <= f64::from(area.max.y) + 1.0;
                    assert!(
                        inside,
                        "{screen:?} {size:?} x{scale} dark={dark}: {words:?} is at {b:?}, outside the window"
                    );
                }
                // The details are in a scrolling panel, so a control can be below the edge, but each is there and has a place.
                if screen == Screen::Editor {
                    for (role, words) in [
                        (Role::TextInput, "Title"),
                        (Role::MultilineTextInput, "Description"),
                        (Role::CheckBox, "Focused view"),
                        (Role::CheckBox, "Skip in export"),
                    ] {
                        assert!(h.node(h.find(role, words)).bounds().is_some());
                    }
                }
            }
        }
    }
}

#[test]
fn the_dev_switches_are_read_and_bad_ones_are_refused_in_plain_words() {
    use super::DevOptions;
    let words = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let ok = DevOptions::parse(&words(&[
        "--screen",
        "editor",
        "--theme",
        "light",
        "--screenshot",
        "a.png",
        "--close-after",
        "2.5",
    ]))
    .unwrap();
    assert_eq!(ok.screen, Some(Screen::Editor));
    assert_eq!(ok.theme, Some(egui::Theme::Light));
    assert_eq!(ok.screenshot.as_deref(), Some(std::path::Path::new("a.png")));
    assert_eq!(ok.close_after, Some(std::time::Duration::from_millis(2500)));
    for bad in [
        &["--screen", "nowhere"][..],
        &["--theme", "purple"],
        &["--close-after", "soon"],
        &["--close-after", "-1"],
        &["--screenshot"],
        &["--bogus"],
    ] {
        let error = DevOptions::parse(&words(bad)).unwrap_err();
        assert!(error.ends_with('.'), "{error}");
    }
}

#[test]
fn the_editor_is_read_in_a_natural_order_title_bar_steps_picture_details_then_the_status_line() {
    let h = Harness::new(Screen::Editor);
    let at = |role: Role, words: &str| h.order.iter().position(|id| *id == h.find(role, words)).unwrap();
    let back = at(Role::Button, "Back to guides");
    let undo = at(Role::Button, "Undo");
    let redo = at(Role::Button, "Redo");
    let title = at(Role::Heading, "How to submit an assignment");
    let menus = at(Role::MenuBar, "Menus");
    let steps = at(Role::Heading, "Steps");
    let first_row = at(Role::ListBoxOption, "1. Click \"Assignments\"");
    let add = at(Role::Button, "Add a step");
    let picture = at(Role::Image, "The course site with the Assignments item in the left menu circled");
    let details = at(Role::Heading, "Step details");
    let title_box = at(Role::TextInput, "Title");
    let status = h.order.iter().position(|id| *id == h.status_node()).unwrap();
    // The navy bar (way back, the guide's title, Undo, Redo), the menus, the steps (the pane's Add before its list), the picture,
    // the details, then the status line.
    let order = [back, title, undo, redo, menus, steps, add, first_row, picture, details, title_box, status];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "the reading order is wrong: {order:?}\n{}", h.dump());
}

#[test]
fn nothing_the_keyboard_reaches_is_a_control_that_does_nothing() {
    for screen in [Screen::Home, Screen::Editor] {
        let h = Harness::new(screen);
        assert!(
            h.order.iter().all(|id| h.nodes[id].role() != Role::Splitter),
            "{screen:?}: a drag handle has no keyboard use\n{}",
            h.dump()
        );
    }
}

#[test]
fn the_steps_list_is_one_stop_for_the_tab_key_however_long_it_is() {
    let mut h = Harness::new(Screen::Editor);
    let mut stops = Vec::new();
    for _ in 0..10 {
        h.key(Key::Tab, NO_MODS);
        stops.push(h.focused_words().unwrap_or_default());
    }
    let in_the_list = stops
        .iter()
        .filter(|w| {
            w.starts_with("1. ")
                || w.starts_with("2. ")
                || w.starts_with("3. ")
                || w.starts_with("4. ")
                || w.starts_with("Note")
        })
        .count();
    assert_eq!(in_the_list, 1, "the list should be a single stop: {stops:?}");
    let row = stops.iter().position(|w| w.starts_with("1. ")).expect("the list is reached");
    assert_eq!(stops[row - 1], "More for the steps", "the pane's Add and ... come just before it: {stops:?}");
    assert_eq!(stops[row + 1], "Guide", "and straight from the list to the next control: {stops:?}");
}

// ---- the capture bar, and capturing through a stand-in that takes no pictures

/// What the stand-in capture has been asked, and what it will say next. Shared so the test can steer it.
#[derive(Default)]
struct FakeState {
    phase: Option<BarPhase>,
    steps: usize,
    /// The step count the capture reaches the next time it is polled (a step is counted when the capture is looked at, as the
    /// real one does when the saving thread answers).
    step_to: Option<usize>,
    /// Something went wrong since the capture was last asked.
    trouble: bool,
    acts: Vec<BarAction>,
    said: Vec<String>,
    outcome: Option<Outcome>,
}

struct FakeCapture(Rc<RefCell<FakeState>>);

impl CaptureControl for FakeCapture {
    fn view(&self) -> BarView {
        let s = self.0.borrow();
        BarView {
            phase: s.phase.unwrap_or(BarPhase::Capturing),
            steps: s.steps,
            last: None,
            what: "the whole screen".to_string(),
            target: crate::target::TargetKind::Screen,
            can_start: false,
            hotkeys: String::new(),
        }
    }

    fn act(&mut self, action: BarAction) {
        let mut s = self.0.borrow_mut();
        s.acts.push(action);
        match action {
            BarAction::Pause => s.phase = Some(BarPhase::Paused),
            BarAction::Resume => s.phase = Some(BarPhase::Capturing),
            BarAction::Finish => s.phase = Some(BarPhase::Saving),
            _ => {}
        }
    }

    fn poll(&mut self) -> Vec<String> {
        let mut s = self.0.borrow_mut();
        if let Some(n) = s.step_to.take() {
            s.steps = n;
        }
        std::mem::take(&mut s.said)
    }

    fn finished(&mut self) -> Option<Outcome> {
        self.0.borrow_mut().outcome.take()
    }

    fn trouble(&mut self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().trouble)
    }
}

fn fake_starter(state: &Rc<RefCell<FakeState>>) -> Starter {
    let state = Rc::clone(state);
    Box::new(move |_, _, _| Ok(Box::new(FakeCapture(Rc::clone(&state))) as Box<dyn CaptureControl>))
}

impl Harness {
    /// Give the window a guides folder and a stand-in for capturing.
    fn with_capture(&mut self, library: std::path::PathBuf, starter: Starter) {
        let app = std::mem::replace(&mut self.app, App::new(Screen::Home));
        self.app = app.with_capture(library, starter, "the whole screen", Box::new(|_| false));
        self.settle();
    }
}

fn started_harness() -> (Harness, Rc<RefCell<FakeState>>) {
    let state = Rc::new(RefCell::new(FakeState::default()));
    let mut h = Harness::new(Screen::Home);
    h.with_capture(std::path::PathBuf::new(), fake_starter(&state));
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    (h, state)
}

#[test]
fn cancel_on_the_ready_bar_goes_back_to_home_and_captures_nothing() {
    let state = Rc::new(RefCell::new(FakeState::default()));
    let mut h = Harness::new(Screen::Home);
    h.with_capture(std::path::PathBuf::new(), fake_starter(&state));
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Cancel");
    assert_eq!(h.app.screen, Screen::Home);
    assert!(!h.app.is_capturing());
    assert_eq!(h.status(), "Cancelled. Nothing was captured.");
}

#[test]
fn start_begins_capturing_and_the_bar_shows_pause_capture_now_and_finish() {
    let (h, _state) = started_harness();
    assert!(h.app.is_capturing());
    h.find(Role::Heading, "Capturing, step 1");
    h.find(Role::Button, "Pause");
    h.find(Role::Button, "Capture now");
    h.find(Role::Button, "Finish");
    assert!(!h.has(Role::Button, "Start"), "Start is gone once capturing");
    assert!(h.status().starts_with("Capturing."), "{}", h.status());
    assert_eq!(h.focused_words().as_deref(), Some("Pause"), "the keyboard moves to the first button of the new state");
}

#[test]
fn the_bar_buttons_reach_the_capture() {
    let (mut h, state) = started_harness();
    h.invoke(Role::Button, "Pause");
    h.find(Role::Heading, "Paused, 0 steps");
    h.find(Role::Button, "Resume");
    assert_eq!(h.focused_words().as_deref(), Some("Resume"));
    h.invoke(Role::Button, "Resume");
    h.invoke(Role::Button, "Capture now");
    h.invoke(Role::Button, "Finish");
    assert_eq!(state.borrow().acts, [BarAction::Pause, BarAction::Resume, BarAction::CaptureNow, BarAction::Finish]);
    h.find(Role::Heading, "Saving your guide, 0 steps");
}

#[test]
fn each_step_the_capture_makes_is_announced_in_the_status_line() {
    let (mut h, state) = started_harness();
    state.borrow_mut().said = vec!["Step 1 captured: Click \"Save\".".to_string()];
    h.settle();
    assert_eq!(h.status(), "Step 1 captured: Click \"Save\".");
    state.borrow_mut().said =
        vec!["Step 2 captured: Type \"Ann\".".to_string(), "Step 3 captured: Click \"OK\".".to_string()];
    h.settle();
    assert_eq!(h.status(), "Step 2 captured: Type \"Ann\". Step 3 captured: Click \"OK\".", "all of them, none lost");
}

#[test]
fn the_hotkeys_start_pause_resume_and_finish() {
    let state = Rc::new(RefCell::new(FakeState::default()));
    let mut h = Harness::new(Screen::Home);
    h.with_capture(std::path::PathBuf::new(), fake_starter(&state));
    h.app.hotkey(HotkeyAction::PauseOrResume);
    h.app.hotkey(HotkeyAction::CaptureNow);
    assert!(
        state.borrow().acts.is_empty() && !h.app.is_capturing(),
        "pause and capture-now do nothing before a capture"
    );
    h.app.hotkey(HotkeyAction::StartOrFinish);
    h.settle();
    assert!(h.app.is_capturing());
    assert_eq!(h.app.screen, Screen::Bar);
    h.app.hotkey(HotkeyAction::PauseOrResume);
    h.app.hotkey(HotkeyAction::PauseOrResume);
    h.app.hotkey(HotkeyAction::CaptureNow);
    h.app.hotkey(HotkeyAction::StartOrFinish);
    assert_eq!(state.borrow().acts, [BarAction::Pause, BarAction::Resume, BarAction::CaptureNow, BarAction::Finish]);
}

#[test]
fn a_start_hotkey_in_the_editor_does_not_throw_the_guide_away() {
    let state = Rc::new(RefCell::new(FakeState::default()));
    let mut h = Harness::new(Screen::Editor);
    h.with_capture(std::path::PathBuf::new(), fake_starter(&state));
    h.app.hotkey(HotkeyAction::StartOrFinish);
    h.settle();
    assert_eq!(h.app.screen, Screen::Editor);
    assert!(!h.app.is_capturing());
    assert!(h.status().starts_with("Go back to your guides first"), "{}", h.status());
}

#[test]
fn capture_that_cannot_start_says_why_and_stays_on_the_bar() {
    let mut h = Harness::new(Screen::Home);
    h.with_capture(
        std::path::PathBuf::new(),
        Box::new(|_, _, _| Err("Windows would not let the program watch the mouse.".to_string())),
    );
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    assert_eq!(h.app.screen, Screen::Bar);
    assert!(!h.app.is_capturing());
    assert_eq!(h.status(), "Capturing could not start. Windows would not let the program watch the mouse.");
    h.find(Role::Button, "Start");
}

fn one_captured_step() -> Finished {
    use openstage_express_core::builder::{Draft, DraftKind, ShotId};
    use openstage_express_core::capture::{Captured, MarkOptions, Picture};
    use openstage_express_core::model::{Button, Click, Control};
    let captured = Captured {
        draft: Draft {
            kind: DraftKind::Click,
            title: "Click \"Save\"".to_string(),
            shot: ShotId(1),
            click: Some(Click { x: 8, y: 4, button: Button::Left, extra: Default::default() }),
            control: Some(Control { name: "Save".into(), role: "button".into(), extra: Default::default() }),
            typed: None,
            at: 10,
        },
        picture: Picture::new(16, 9, vec![200; 16 * 9 * 4]).unwrap(),
    };
    let dir = tempfile::tempdir().unwrap();
    let mut writer =
        crate::guide_writer::GuideWriter::create(dir.path(), "Captured guide", "en", MarkOptions::default()).unwrap();
    writer.add(&captured).unwrap();
    let (folder, doc) = writer.into_parts();
    // The folder must outlive the test body: leak the directory handle (the operating system's temp cleanup removes it).
    std::mem::forget(dir);
    Finished { folder, doc }
}

#[test]
fn finishing_opens_the_editor_over_the_new_guide() {
    let (mut h, state) = started_harness();
    state.borrow_mut().outcome = Some(Outcome::Guide(Box::new(one_captured_step())));
    h.settle();
    assert_eq!(h.app.screen, Screen::Editor);
    assert!(!h.app.is_capturing());
    assert_eq!(h.window_mode(), WindowMode::Normal, "the window is the whole program again");
    assert_eq!(h.status(), "Finished. 1 step captured. Your guide is open for editing.");
    h.find(Role::Heading, "Captured guide");
    assert_eq!(h.rows(), ["1. Click \"Save\""]);
}

#[test]
fn finishing_with_nothing_captured_makes_no_guide() {
    let (mut h, state) = started_harness();
    state.borrow_mut().outcome = Some(Outcome::Nothing);
    h.settle();
    assert_eq!(h.app.screen, Screen::Home);
    assert_eq!(h.status(), "Finished. No steps were captured, so no guide was made.");
}

#[test]
fn a_capture_that_fails_goes_home_and_says_why() {
    let (mut h, state) = started_harness();
    state.borrow_mut().outcome = Some(Outcome::Failed("The disk is full.".to_string()));
    h.settle();
    assert_eq!(h.app.screen, Screen::Home);
    assert_eq!(h.status(), "Capturing stopped. The disk is full.");
}

#[test]
fn a_real_guide_in_the_folder_is_listed_opened_and_every_change_is_saved() {
    let finished = one_captured_step();
    let folder_path = finished.folder.path().to_path_buf();
    let library = folder_path.parent().unwrap().to_path_buf();
    drop(finished); // lets go of the guide's lock, as closing it would
    let mut h = Harness::new(Screen::Home);
    h.with_capture(library, super::capture::cannot_capture());
    h.find(Role::Button, "Captured guide, 1 step");
    assert!(
        !h.has(Role::Button, "How to submit an assignment, 5 steps, example guide"),
        "the example gives way to real guides"
    );
    h.invoke(Role::Button, "Captured guide, 1 step");
    assert_eq!(h.app.screen, Screen::Editor);
    assert_eq!(h.rows(), ["1. Click \"Save\""]);
    h.invoke(Role::CheckBox, "Skip in export");
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
    assert!(h.app.editor.is_none(), "the guide's folder is let go of when the person leaves it");
    let saved = std::fs::read_to_string(folder_path.join("guide.json")).unwrap();
    assert!(saved.contains("\"skipped\": true"), "the change reached the disk: {saved}");
    assert!(!folder_path.join("guide.lock").exists(), "and the lock is gone");
}

impl Harness {
    fn window_mode(&self) -> WindowMode {
        self.app.window_mode()
    }
}

// ---- the Export screen

use std::path::PathBuf;
use std::time::Duration;

/// Let the export thread finish, frame by frame, as the window would.
fn wait_for_export(h: &mut Harness) {
    for _ in 0..400 {
        h.frame();
        if !h.app.is_exporting() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    h.settle();
}

type Opened = Rc<RefCell<Vec<PathBuf>>>;

/// An editor over the example guide with an exports folder in a temporary place, a stand-in for the folder dialog (it answers
/// with `chosen`, or is cancelled when `None`) and a stand-in for opening a folder that records what it was asked to open.
fn export_harness(exports: &std::path::Path, chosen: Option<PathBuf>) -> (Harness, Opened) {
    let opened: Opened = Rc::default();
    let mut h = Harness::new(Screen::Editor);
    let record = Rc::clone(&opened);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_system(
        exports.to_path_buf(),
        false,
        Box::new(move |_| chosen.clone()),
        Box::new(move |folder| record.borrow_mut().push(folder.to_path_buf())),
    );
    h.app.screen = Screen::Editor;
    h.settle();
    (h, opened)
}

#[test]
fn the_editor_has_an_export_button_that_opens_the_export_screen() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    assert_eq!(h.app.screen, Screen::Export);
    h.find(Role::Heading, "Export");
    h.find(Role::Button, "Back to the guide");
    for format in crate::export_run::Format::ALL {
        h.find(Role::CheckBox, format.name());
    }
    h.find(Role::Button, "Choose folder...");
    h.find(Role::CheckBox, "Open the folder when it is done");
    h.find(Role::Button, "Export 2 formats");
    assert!(h.status().starts_with("Export. Choose the formats"), "{}", h.status());
    // This computer is pretending to have no PDF engine, so PDF cannot be chosen and says why.
    assert!(h.node(h.find(Role::CheckBox, "PDF")).is_disabled());
    h.invoke(Role::Button, "Back to the guide");
    assert_eq!(h.app.screen, Screen::Editor);
}

#[test]
fn choosing_formats_changes_the_button_and_nothing_chosen_cannot_be_exported() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::CheckBox, "Markdown");
    h.find(Role::Button, "Export 3 formats");
    for name in ["Web page", "Markdown", "Word document"] {
        h.invoke(Role::CheckBox, name);
    }
    assert!(h.node(h.find(Role::Button, "Export")).is_disabled(), "nothing chosen: no export");
    h.find(Role::Label, "Choose at least one format.");
}

#[test]
fn exporting_makes_the_chosen_formats_in_a_new_folder_says_so_and_opens_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, opened) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    for name in ["Web page", "Word document"] {
        h.invoke(Role::CheckBox, name);
    }
    h.invoke(Role::CheckBox, "Markdown");
    h.invoke(Role::CheckBox, "JSON data");
    h.invoke(Role::Button, "Export 2 formats");
    assert!(h.status().starts_with("Exporting 2 formats."), "{}", h.status());
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 2 formats to "), "{}", h.status());
    let runs: Vec<_> = std::fs::read_dir(dir.path().join("How to submit an assignment")).unwrap().flatten().collect();
    assert_eq!(runs.len(), 1, "one new folder for this run");
    let run = runs[0].path();
    assert!(run.join("markdown/How to submit an assignment.md").is_file());
    assert!(run.join("json/How to submit an assignment.json").is_file());
    assert!(!run.join("html").exists());
    assert_eq!(*opened.borrow(), [run], "the new folder was shown to the person");
}

#[test]
fn a_second_export_goes_into_another_new_folder_and_does_not_open_it_when_that_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, opened) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::CheckBox, "Open the folder when it is done");
    for name in ["Word document", "Web page"] {
        h.invoke(Role::CheckBox, name);
    }
    h.invoke(Role::CheckBox, "JSON data");
    h.invoke(Role::Button, "Export 1 format");
    wait_for_export(&mut h);
    std::thread::sleep(Duration::from_millis(1100)); // run folders are named by the second
    h.invoke(Role::Button, "Export 1 format");
    wait_for_export(&mut h);
    let runs = std::fs::read_dir(dir.path().join("How to submit an assignment")).unwrap().count();
    assert_eq!(runs, 2, "each export has a folder of its own");
    assert!(opened.borrow().is_empty());
}

#[test]
fn choosing_another_folder_changes_where_exports_go_and_cancelling_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere");
    let (mut h, _) = export_harness(dir.path(), Some(elsewhere.clone()));
    h.invoke(Role::Button, "Export");
    h.invoke(Role::Button, "Choose folder...");
    assert_eq!(h.app.export.folder, elsewhere);
    assert!(h.status().starts_with("Exports will go into "), "{}", h.status());
    h.find(Role::Label, &format!("Export folder: {}", elsewhere.display()));
    let (mut h2, _) = export_harness(dir.path(), None);
    h2.invoke(Role::Button, "Export");
    h2.invoke(Role::Button, "Choose folder...");
    assert_eq!(h2.app.export.folder, dir.path());
}

#[test]
fn a_real_guide_is_exported_from_its_folder_with_its_pictures() {
    let finished = one_captured_step();
    let folder_path = finished.folder.path().to_path_buf();
    let library = folder_path.parent().unwrap().to_path_buf();
    drop(finished);
    let exports = tempfile::tempdir().unwrap();
    let mut h = Harness::new(Screen::Home);
    h.with_capture(library, super::capture::cannot_capture());
    let opened: Opened = Rc::default();
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_system(exports.path().to_path_buf(), false, Box::new(|_| None), Box::new(|_| {}));
    h.settle();
    h.invoke(Role::Button, "Captured guide, 1 step");
    h.invoke(Role::Button, "Export");
    h.invoke(Role::CheckBox, "Pictures (PNG)");
    h.invoke(Role::Button, "Export 3 formats");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 3 formats to "), "{}", h.status());
    let run = std::fs::read_dir(exports.path().join("Captured guide")).unwrap().next().unwrap().unwrap().path();
    let png = std::fs::read(run.join("images/step-01.png")).expect("the picture was read from the guide's folder");
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    assert!(opened.borrow().is_empty());
}

#[test]
fn a_guide_with_no_steps_cannot_be_exported() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    // Delete every step of the example guide in the editor.
    h.invoke(Role::Button, "Back to the guide");
    for _ in 0..8 {
        h.key(Key::Delete, Modifiers::COMMAND | Modifiers::SHIFT);
    }
    assert!(h.rows().is_empty(), "{:?}", h.rows());
    assert!(h.node(h.find(Role::Button, "Export")).is_disabled());
}

// ---- the Export screen's picture choices

fn is_on(h: &Harness, role: Role, words: &str) -> bool {
    h.node(h.find(role, words)).toggled() == Some(accesskit::Toggled::True)
}

const PREVIEW_CHECK: &str = "Make a preview of the first steps only";
const OTHER_QUALITY: &str = "JPG quality, another number typed in the box";
const DOCUMENT_PICTURES: &str = "Pictures inside the web page, Word, PowerPoint and PDF";
const DOCUMENTS_PNG: &str = "Pictures inside the web page, Word, PowerPoint and PDF: PNG, every pixel kept";
const DOCUMENTS_JPG: &str = "Pictures inside the web page, Word, PowerPoint and PDF: JPG, smaller files";
const DOCUMENTS_SMALLER: &str =
    "Pictures inside the web page, Word, PowerPoint and PDF: whichever is smaller for each picture, PNG or JPG";
const NOT_A_QUALITY: &str = "Type a whole number from 1 to 100 for the quality, such as 80.";
const NOT_A_COUNT: &str = "Type a whole number from 1 to 9999 for the number of steps, such as 5.";

/// Type `words` into the text box called `name`, replacing what is in it, as a keyboard user does.
fn type_in_box(h: &mut Harness, name: &str, words: &str) {
    h.focus_on(Role::TextInput, name);
    h.key(Key::A, ctrl());
    if words.is_empty() {
        h.key(Key::Backspace, NO_MODS);
    } else {
        h.type_text(words);
    }
}

/// An editor over the example guide with an exports folder and settings saved in `dir`.
fn picture_harness(dir: &std::path::Path, settings: AppSettings) -> Harness {
    let mut h = Harness::new(Screen::Editor);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_system(dir.join("exports"), false, Box::new(|_| None), Box::new(|_| {})).with_settings(
        settings,
        Some(dir.join("settings.json")),
        None,
    );
    h.app.screen = Screen::Editor;
    h.settle();
    h
}

fn files_in(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path()).collect();
    files.sort();
    files
}

#[test]
fn the_export_screen_offers_widths_qualities_and_a_preview_each_named_for_what_it_is_a_choice_of() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    for width in [640, 800, 1024, 1280, 1600, 1920] {
        assert_eq!(is_on(&h, Role::RadioButton, &format!("Picture width {width} pixels")), width == 1280, "{width}");
    }
    let qualities = [
        ("JPG quality 100, best picture", false),
        ("JPG quality 90, the usual", true),
        ("JPG quality 70, smaller file", false),
        ("JPG quality 50, smallest file", false),
        (OTHER_QUALITY, false),
    ];
    for (name, on) in qualities {
        assert_eq!(is_on(&h, Role::RadioButton, name), on, "{name}");
    }
    assert_eq!(h.node(h.find(Role::TextInput, "Quality, 1 to 100")).value(), Some("90"));
    assert_eq!(h.node(h.find(Role::TextInput, "Steps in the preview")).value(), Some("5"));
    assert!(!is_on(&h, Role::CheckBox, PREVIEW_CHECK));
    // The words on the screen are short; the names say what they are for.
    h.find(Role::Heading, "How wide the pictures are");
    h.find(Role::Heading, DOCUMENT_PICTURES);
    h.find(Role::Heading, "Quality of the JPG pictures");
    h.find(Role::Heading, "Try it on a few steps first");
    assert!(is_on(&h, Role::RadioButton, DOCUMENTS_PNG), "documents keep PNG pictures to begin with");
    assert!(!is_on(&h, Role::RadioButton, DOCUMENTS_JPG) && !is_on(&h, Role::RadioButton, DOCUMENTS_SMALLER));
    // Nothing is wrong, so no message about a number shows.
    assert!(!h.has(Role::Label, NOT_A_QUALITY) && !h.has(Role::Label, NOT_A_COUNT));
    // They sit between the formats and the folder, in reading order.
    let at = |role: Role, words: &str| h.order.iter().position(|id| *id == h.find(role, words)).unwrap();
    let order = [
        at(Role::CheckBox, "PowerPoint presentation"),
        at(Role::Heading, "How wide the pictures are"),
        at(Role::RadioButton, "Picture width 640 pixels"),
        at(Role::Heading, DOCUMENT_PICTURES),
        at(Role::RadioButton, DOCUMENTS_PNG),
        at(Role::RadioButton, DOCUMENTS_JPG),
        at(Role::RadioButton, DOCUMENTS_SMALLER),
        at(Role::Heading, "Quality of the JPG pictures"),
        at(Role::RadioButton, "JPG quality 100, best picture"),
        at(Role::TextInput, "Quality, 1 to 100"),
        at(Role::Heading, "Try it on a few steps first"),
        at(Role::CheckBox, PREVIEW_CHECK),
        at(Role::TextInput, "Steps in the preview"),
        at(Role::Button, "Choose folder..."),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}\n{}", h.dump());
}

#[test]
fn every_picture_choice_can_be_reached_and_changed_with_the_keyboard_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.focus_on(Role::Button, "Back to the guide");
    let mut seen = Vec::new();
    for _ in 0..80 {
        h.key(Key::Tab, NO_MODS);
        seen.extend(h.focused_words());
    }
    for name in [
        "Picture width 640 pixels",
        "Picture width 1920 pixels",
        "JPG quality 100, best picture",
        "JPG quality 50, smallest file",
        OTHER_QUALITY,
        "Quality, 1 to 100",
        PREVIEW_CHECK,
        "Steps in the preview",
    ] {
        assert!(seen.iter().any(|s| s == name), "the keyboard never reached {name:?}: {seen:?}");
    }
    // A radio button is chosen with the keyboard's Space, and a check box too.
    h.focus_on(Role::RadioButton, "Picture width 1600 pixels");
    h.key(Key::Space, NO_MODS);
    assert!(is_on(&h, Role::RadioButton, "Picture width 1600 pixels"));
    assert!(!is_on(&h, Role::RadioButton, "Picture width 1280 pixels"));
    assert_eq!(h.focused_words().as_deref(), Some("Picture width 1600 pixels"), "the keyboard stays where it was");
    h.focus_on(Role::CheckBox, PREVIEW_CHECK);
    h.key(Key::Space, NO_MODS);
    assert!(is_on(&h, Role::CheckBox, PREVIEW_CHECK));
}

#[test]
fn a_width_a_quality_and_a_preview_chosen_on_the_screen_decide_the_files_and_the_name_of_the_folder() {
    use openstage_express_export::picture::decode_png;
    let dir = tempfile::tempdir().unwrap();
    let (mut h, opened) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    for name in ["Web page", "Word document"] {
        h.invoke(Role::CheckBox, name);
    }
    h.invoke(Role::CheckBox, "Pictures (PNG)");
    h.invoke(Role::CheckBox, "Pictures (JPG)");
    h.invoke(Role::RadioButton, "Picture width 640 pixels");
    h.invoke(Role::RadioButton, "JPG quality 50, smallest file");
    type_in_box(&mut h, "Steps in the preview", "2");
    assert!(is_on(&h, Role::CheckBox, PREVIEW_CHECK), "typing a number of steps asks for a preview");
    h.invoke(Role::Button, "Export 2 formats");
    assert!(h.status().starts_with("Exporting a preview in 2 formats."), "{}", h.status());
    wait_for_export(&mut h);
    let said = h.status();
    assert!(said.starts_with("Exported 2 formats to "), "{said}");
    assert!(said.contains("It is a preview, not the whole guide: the first 2 of the guide's "), "{said}");
    let guide_folder = dir.path().join("How to submit an assignment");
    let runs = files_in(&guide_folder);
    assert_eq!(runs.len(), 1);
    assert!(runs[0].to_string_lossy().ends_with(" (preview of 2 steps)"), "{:?}", runs[0]);
    assert_eq!(*opened.borrow(), [runs[0].clone()]);
    let pngs = files_in(&runs[0].join("images"));
    assert_eq!(pngs.len(), 2, "only the first two steps");
    for png in &pngs {
        assert_eq!(decode_png(&std::fs::read(png).unwrap()).unwrap().width, 640);
    }
    let small: u64 = files_in(&runs[0].join("jpg")).iter().map(|p| std::fs::metadata(p).unwrap().len()).sum();
    assert_eq!(files_in(&runs[0].join("jpg")).len(), 2);
    // Another run with the best quality is bigger, and a run of every step is not called a preview.
    std::thread::sleep(Duration::from_millis(1100));
    h.invoke(Role::RadioButton, "JPG quality 100, best picture");
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    let runs = files_in(&guide_folder);
    assert_eq!(runs.len(), 2);
    let best: u64 = files_in(&runs[1].join("jpg")).iter().map(|p| std::fs::metadata(p).unwrap().len()).sum();
    assert!(best > small, "quality 100 ({best}) is bigger than quality 50 ({small})");
    std::thread::sleep(Duration::from_millis(1100));
    h.invoke(Role::CheckBox, PREVIEW_CHECK);
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    let runs = files_in(&guide_folder);
    assert_eq!(runs.len(), 3);
    assert!(!runs[2].to_string_lossy().contains("preview"), "every step: {:?}", runs[2]);
    assert!(files_in(&runs[2].join("images")).len() > 2);
    assert!(!h.status().contains("preview"), "{}", h.status());
}

#[test]
fn a_preview_as_long_as_the_guide_is_not_called_a_preview_but_the_report_says_what_happened() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    type_in_box(&mut h, "Steps in the preview", "500");
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    let said = h.status();
    assert!(said.contains("You asked for a preview, but the guide has only "), "{said}");
    assert!(said.contains("so all of it is in."), "{said}");
    let runs = files_in(&dir.path().join("How to submit an assignment"));
    assert_eq!(runs.len(), 1);
    assert!(!runs[0].to_string_lossy().contains("preview"), "{:?}", runs[0]);
}

#[test]
fn what_is_typed_in_a_box_is_used_even_when_the_button_is_pressed_before_the_box_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = picture_harness(dir.path(), AppSettings::default());
    h.invoke(Role::Button, "Export");
    // The saved settings start with only the web page (the PDF in them is left out on a computer without a PDF engine).
    h.invoke(Role::CheckBox, "Web page");
    h.invoke(Role::CheckBox, "Pictures (JPG)");
    type_in_box(&mut h, "Quality, 1 to 100", "35");
    assert!(is_on(&h, Role::RadioButton, OTHER_QUALITY), "typing a quality chooses another number");
    assert!(!is_on(&h, Role::RadioButton, "JPG quality 90, the usual"));
    assert_eq!(h.focused_words().as_deref(), Some("Quality, 1 to 100"), "the keyboard is still in the box");
    h.invoke(Role::Button, "Export 1 format");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 1 format to "), "{}", h.status());
    assert_eq!(h.app.settings.export_jpg_quality, 35);
    let run = files_in(&dir.path().join("exports").join("How to submit an assignment")).remove(0);
    assert!(!run.to_string_lossy().contains("preview"));
    assert!(files_in(&run.join("jpg")).len() > 2, "every step, as the preview was not asked for");
}

#[test]
fn a_box_with_something_that_is_not_a_number_stops_the_export_and_says_why_and_the_message_goes_when_it_is_put_right() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    type_in_box(&mut h, "Quality, 1 to 100", "abc");
    h.find(Role::Label, NOT_A_QUALITY);
    h.invoke(Role::Button, "Export 2 formats");
    assert_eq!(h.status(), format!("Nothing was exported. {NOT_A_QUALITY}"));
    assert!(!h.app.is_exporting());
    assert!(!dir.path().join("How to submit an assignment").exists(), "nothing was made");
    h.find(Role::Label, &format!("Nothing was exported. {NOT_A_QUALITY}"));
    // A quality out of range is just as wrong.
    for wrong in ["0", "101", "", "7.5"] {
        type_in_box(&mut h, "Quality, 1 to 100", wrong);
        h.find(Role::Label, NOT_A_QUALITY);
        h.invoke(Role::Button, "Export 2 formats");
        assert_eq!(h.status(), format!("Nothing was exported. {NOT_A_QUALITY}"), "{wrong:?}");
    }
    // Choosing one of the four qualities puts it right, whatever is left in the box.
    h.invoke(Role::RadioButton, "JPG quality 70, smaller file");
    assert!(!h.has(Role::Label, NOT_A_QUALITY), "the box is not in use now");
    // The number of steps is read the same way, but only while a preview is wanted.
    type_in_box(&mut h, "Steps in the preview", "0");
    h.find(Role::Label, NOT_A_COUNT);
    h.invoke(Role::Button, "Export 2 formats");
    assert_eq!(h.status(), format!("Nothing was exported. {NOT_A_COUNT}"));
    assert!(!dir.path().join("How to submit an assignment").exists());
    h.invoke(Role::CheckBox, PREVIEW_CHECK);
    assert!(!h.has(Role::Label, NOT_A_COUNT), "no preview, so the box is not in use");
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 2 formats to "), "{}", h.status());
}

#[test]
fn choosing_another_number_starts_from_the_quality_in_use_and_the_box_then_decides() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::RadioButton, "JPG quality 70, smaller file");
    h.invoke(Role::RadioButton, OTHER_QUALITY);
    assert!(is_on(&h, Role::RadioButton, OTHER_QUALITY));
    assert!(!is_on(&h, Role::RadioButton, "JPG quality 70, smaller file"));
    assert_eq!(h.node(h.find(Role::TextInput, "Quality, 1 to 100")).value(), Some("70"), "the box starts from 70");
    assert_eq!(h.app.export.jpg_quality_now(), Ok(70));
    type_in_box(&mut h, "Quality, 1 to 100", "64");
    h.invoke(Role::RadioButton, OTHER_QUALITY);
    assert_eq!(h.node(h.find(Role::TextInput, "Quality, 1 to 100")).value(), Some("64"), "pressing it again keeps 64");
    assert_eq!(h.app.export.jpg_quality_now(), Ok(64));
    h.invoke(Role::RadioButton, "JPG quality 50, smallest file");
    assert!(!is_on(&h, Role::RadioButton, OTHER_QUALITY));
    assert_eq!(h.app.export.jpg_quality_now(), Ok(50), "a preset takes over from the box");
}
#[test]
fn the_picture_choices_are_kept_in_the_settings_and_a_preview_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut h = picture_harness(dir.path(), AppSettings::default());
    h.invoke(Role::Button, "Export");
    h.invoke(Role::RadioButton, "Picture width 800 pixels");
    h.invoke(Role::RadioButton, "JPG quality 70, smaller file");
    type_in_box(&mut h, "Steps in the preview", "12");
    let (kept, note) = crate::settings::load(&path);
    assert!(note.is_none());
    assert_eq!((kept.export_picture_width, kept.export_jpg_quality, kept.export_preview_steps), (800, 70, 12));
    // Half of a number being typed is not kept: only a whole number in range, so a box being emptied keeps the last good one.
    type_in_box(&mut h, "Quality, 1 to 100", "5");
    assert_eq!(crate::settings::load(&path).0.export_jpg_quality, 5);
    h.type_text("5");
    assert_eq!(crate::settings::load(&path).0.export_jpg_quality, 55);
    type_in_box(&mut h, "Quality, 1 to 100", "");
    assert_eq!(crate::settings::load(&path).0.export_jpg_quality, 55, "an empty box keeps the last good number");
    h.type_text("77");
    type_in_box(&mut h, "Steps in the preview", "x");
    assert_eq!(crate::settings::load(&path).0.export_preview_steps, 12, "and so does a box with something else");
    type_in_box(&mut h, "Steps in the preview", "12");
    // A new run of the program starts from the settings file.
    let (settings, note) = crate::settings::load(&path);
    assert!(note.is_none());
    assert_eq!((settings.export_picture_width, settings.export_jpg_quality), (800, 77));
    assert!(
        !std::fs::read_to_string(&path).unwrap().contains("exportPreview\""),
        "no on-or-off for a preview is written"
    );
    let mut again = picture_harness(dir.path(), settings);
    again.invoke(Role::Button, "Export");
    assert!(is_on(&again, Role::RadioButton, "Picture width 800 pixels"));
    assert!(!is_on(&again, Role::RadioButton, "Picture width 1280 pixels"));
    assert!(is_on(&again, Role::RadioButton, OTHER_QUALITY));
    assert_eq!(again.node(again.find(Role::TextInput, "Quality, 1 to 100")).value(), Some("77"));
    assert_eq!(again.node(again.find(Role::TextInput, "Steps in the preview")).value(), Some("12"));
    assert!(!is_on(&again, Role::CheckBox, PREVIEW_CHECK), "a preview is never on by itself");
}

#[test]
fn the_pictures_inside_documents_are_chosen_with_the_keyboard_and_the_three_choices_exclude_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.focus_on(Role::Button, "Back to the guide");
    let mut seen = Vec::new();
    for _ in 0..40 {
        h.key(Key::Tab, NO_MODS);
        seen.extend(h.focused_words());
    }
    for name in [DOCUMENTS_PNG, DOCUMENTS_JPG, DOCUMENTS_SMALLER] {
        assert!(seen.iter().any(|s| s == name), "the keyboard never reached {name:?}: {seen:?}");
    }
    let all = [
        (DOCUMENTS_PNG, DocumentPicturesChoice::Png),
        (DOCUMENTS_JPG, DocumentPicturesChoice::Jpg),
        (DOCUMENTS_SMALLER, DocumentPicturesChoice::Smaller),
    ];
    // Each one in turn, from the keyboard: it alone is on, the keyboard stays where it was, and the screen holds what was chosen.
    for (name, choice) in [all[1], all[2], all[0], all[2], all[1]] {
        h.focus_on(Role::RadioButton, name);
        h.key(Key::Space, NO_MODS);
        for (other, _) in all {
            assert_eq!(is_on(&h, Role::RadioButton, other), other == name, "{other:?} after choosing {name:?}");
        }
        assert_eq!(h.focused_words().as_deref(), Some(name), "the keyboard stays where it was");
        assert_eq!(h.app.export.documents, choice);
    }
}

#[test]
fn jpg_chosen_on_the_screen_decides_what_the_web_page_and_word_hold_and_png_is_the_way_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::RadioButton, DOCUMENTS_JPG);
    h.invoke(Role::RadioButton, "JPG quality 70, smaller file");
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 2 formats to "), "{}", h.status());
    let guide_folder = dir.path().join("How to submit an assignment");
    let first = files_in(&guide_folder).remove(0);
    let in_folder = |run: &std::path::Path, format: &str, ending: &str| -> Vec<u8> {
        let file = files_in(&run.join(format)).into_iter().find(|p| p.to_string_lossy().ends_with(ending)).unwrap();
        std::fs::read(file).unwrap()
    };
    let holds = |bytes: &[u8], words: &str| bytes.windows(words.len()).any(|w| w == words.as_bytes());
    let page = in_folder(&first, "html", ".html");
    assert!(holds(&page, "data:image/jpeg;base64,") && !holds(&page, "data:image/png"));
    let word = in_folder(&first, "word", ".docx");
    assert!(holds(&word, "word/media/image1.jpg") && !holds(&word, "word/media/image1.png"));
    // PNG is the way back.
    std::thread::sleep(Duration::from_millis(1100));
    h.invoke(Role::RadioButton, DOCUMENTS_PNG);
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    let second = files_in(&guide_folder).remove(1);
    let page = in_folder(&second, "html", ".html");
    assert!(holds(&page, "data:image/png;base64,") && !holds(&page, "data:image/jpeg"));
    assert!(holds(&in_folder(&second, "word", ".docx"), "word/media/image1.png"));
}

#[test]
fn whichever_is_smaller_chosen_on_the_screen_reaches_the_export_and_keeps_the_flat_example_screens_as_png() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::RadioButton, DOCUMENTS_SMALLER);
    assert_eq!(h.app.export.documents, DocumentPicturesChoice::Smaller);
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 2 formats to "), "{}", h.status());
    let first = files_in(&dir.path().join("How to submit an assignment")).remove(0);
    let page = {
        let file = files_in(&first.join("html")).into_iter().find(|p| p.to_string_lossy().ends_with(".html")).unwrap();
        std::fs::read(file).unwrap()
    };
    let holds = |bytes: &[u8], words: &str| bytes.windows(words.len()).any(|w| w == words.as_bytes());
    // The example guide's screens are big flat areas, which are smaller as PNG, so nothing is turned into a JPG; the mixed case, with
    // a busy picture that is, is tried in export_run.rs.
    assert!(holds(&page, "data:image/png;base64,") && !holds(&page, "data:image/jpeg"));
}

#[test]
fn jpg_inside_documents_is_kept_in_the_settings_and_comes_back_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut h = picture_harness(dir.path(), AppSettings::default());
    h.invoke(Role::Button, "Export");
    let png = DocumentPicturesChoice::Png;
    assert!(
        h.app.export.documents == png && AppSettings::default().export_document_pictures == png,
        "PNG to begin with"
    );
    h.invoke(Role::RadioButton, DOCUMENTS_JPG);
    let (kept, note) = crate::settings::load(&path);
    assert!(note.is_none());
    assert_eq!(kept.export_document_pictures, DocumentPicturesChoice::Jpg, "saved the moment it was chosen");
    assert!(std::fs::read_to_string(&path).unwrap().contains("\"exportDocumentPictures\": \"jpg\""));
    let mut again = picture_harness(dir.path(), kept);
    again.invoke(Role::Button, "Export");
    assert!(is_on(&again, Role::RadioButton, DOCUMENTS_JPG));
    assert!(!is_on(&again, Role::RadioButton, DOCUMENTS_PNG) && !is_on(&again, Role::RadioButton, DOCUMENTS_SMALLER));
    // Whichever is smaller is kept and comes back too.
    again.invoke(Role::RadioButton, DOCUMENTS_SMALLER);
    let (kept, _) = crate::settings::load(&path);
    assert_eq!(kept.export_document_pictures, DocumentPicturesChoice::Smaller);
    let mut third = picture_harness(dir.path(), kept);
    third.invoke(Role::Button, "Export");
    assert!(is_on(&third, Role::RadioButton, DOCUMENTS_SMALLER));
    assert!(!is_on(&third, Role::RadioButton, DOCUMENTS_JPG) && !is_on(&third, Role::RadioButton, DOCUMENTS_PNG));
    third.invoke(Role::RadioButton, DOCUMENTS_PNG);
    assert_eq!(crate::settings::load(&path).0.export_document_pictures, png, "and saved again when it is put back");
}

#[test]
fn a_setting_that_is_not_on_offer_is_shown_as_the_nearest_choice_that_is() {
    let dir = tempfile::tempdir().unwrap();
    let wild = AppSettings {
        export_picture_width: 1000,
        export_jpg_quality: 9000,
        export_preview_steps: 0,
        ..AppSettings::default()
    };
    let mut h = picture_harness(dir.path(), wild);
    h.invoke(Role::Button, "Export");
    assert!(is_on(&h, Role::RadioButton, "Picture width 1024 pixels"));
    assert!(is_on(&h, Role::RadioButton, "JPG quality 100, best picture"));
    assert_eq!(h.node(h.find(Role::TextInput, "Steps in the preview")).value(), Some("1"));
    // The screen tidies the file up the next time it is open.
    let kept = crate::settings::load(&dir.path().join("settings.json")).0;
    assert_eq!((kept.export_picture_width, kept.export_jpg_quality, kept.export_preview_steps), (1024, 100, 1));
}

// ---- the Settings screen

use crate::settings::{AppSettings, Appearance, DocumentPicturesChoice, KeyChoice, ModeChoice};

/// A window that saves its settings in `dir`, with the folder dialog answering `chosen`.
fn settings_harness(dir: &std::path::Path, chosen: Option<PathBuf>) -> Harness {
    let mut h = Harness::new(Screen::Home);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app
        .with_system(dir.join("exports"), false, Box::new(move |_| chosen.clone()), Box::new(|_| {}))
        .with_settings(AppSettings::default(), Some(dir.join("settings.json")), None);
    h.settle();
    h
}

#[test]
fn settings_open_from_home_and_every_choice_has_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    assert_eq!(h.app.screen, Screen::Settings);
    h.find(Role::Heading, "Settings");
    for heading in ["Appearance", "Capturing", "Folders", "Hotkeys"] {
        h.find(Role::Heading, heading);
    }
    for radio in [
        super::commands::on_this_system("Follow Windows", "Follow the Mac"),
        "Light",
        "Dark",
        "every time",
        "English",
        "German",
        "French",
    ] {
        h.find(Role::RadioButton, radio);
    }
    for check in [
        "Draw a pointer at each click",
        "Draw a circle round each click",
        "Make a step for what I type (never for a password)",
        "Start new steps with a close-up of the click",
        "Open the folder when an export is done",
    ] {
        h.find(Role::CheckBox, check);
    }
    h.find(Role::Button, "Choose guides folder...");
    h.find(Role::Button, "Choose exports folder...");
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
}

#[test]
fn a_change_is_saved_at_once_and_said_and_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    h.invoke(Role::RadioButton, "Dark");
    assert_eq!(h.app.appearance(), Appearance::Dark);
    assert_eq!(h.status(), "Saved.");
    let (back, note) = crate::settings::load(&dir.path().join("settings.json"));
    assert_eq!(back.appearance, Appearance::Dark);
    assert!(note.is_none());
    h.invoke(Role::CheckBox, "Draw a pointer at each click");
    let (back, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert!(!back.show_cursor && back.appearance == Appearance::Dark, "both changes are in the file");
}

#[test]
fn the_key_choices_are_off_until_a_mode_that_uses_a_key_is_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    assert!(h.node(h.find(Role::RadioButton, "Shift")).is_disabled());
    h.invoke(Role::RadioButton, "only when I hold a key while I click");
    assert!(!h.node(h.find(Role::RadioButton, "Shift")).is_disabled());
    h.invoke(Role::RadioButton, "Shift");
    assert_eq!(h.app.settings.capture_mode, ModeChoice::WithKey);
    assert_eq!(h.app.settings.capture_key, KeyChoice::Shift);
}

#[test]
fn what_is_chosen_reaches_the_next_capture() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    let seen: Rc<RefCell<Option<AppSettings>>> = Rc::default();
    let state = Rc::new(RefCell::new(FakeState::default()));
    let (record, fake) = (Rc::clone(&seen), Rc::clone(&state));
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_capture(
        PathBuf::new(),
        Box::new(move |_, settings, _| {
            *record.borrow_mut() = Some(settings.clone());
            Ok(Box::new(FakeCapture(Rc::clone(&fake))) as Box<dyn CaptureControl>)
        }),
        "the whole screen",
        Box::new(|_| false),
    );
    h.settle();
    h.press("Settings...");
    h.invoke(Role::RadioButton, "never. Only the capture now hotkey makes a step");
    h.invoke(Role::CheckBox, "Draw a circle round each click");
    h.invoke(Role::RadioButton, "French");
    h.invoke(Role::Button, "Back to guides");
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    let got = seen.borrow().clone().expect("the starter was given the settings");
    assert_eq!(got.capture_mode, ModeChoice::HotkeyOnly);
    assert!(!got.mark_clicked_area);
    assert_eq!(got.title_language.code(), "fr");
    assert_eq!(got.builder_settings().mode, openstage_express_core::CaptureMode::HotkeyOnly);
}

#[test]
fn choosing_a_guides_folder_lists_the_guides_there_and_remembers_it() {
    let finished = one_captured_step();
    let guide_folder = finished.folder.path().to_path_buf();
    let library = guide_folder.parent().unwrap().to_path_buf();
    drop(finished);
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), Some(library.clone()));
    h.find(Role::Button, "How to submit an assignment, 5 steps, example guide");
    h.press("Settings...");
    h.invoke(Role::Button, "Choose guides folder...");
    assert!(h.status().starts_with("Guides are now kept in "), "{}", h.status());
    h.find(Role::Label, &format!("Guides folder: {}", library.display()));
    h.invoke(Role::Button, "Back to guides");
    h.find(Role::Button, "Captured guide, 1 step");
    let (back, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert_eq!(back.guides_folder.as_deref(), Some(library.to_str().unwrap()));
}

#[test]
fn choosing_an_exports_folder_is_remembered_and_cancelling_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("my exports");
    let mut h = settings_harness(dir.path(), Some(elsewhere.clone()));
    h.press("Settings...");
    h.invoke(Role::Button, "Choose exports folder...");
    assert_eq!(h.app.export.folder, elsewhere);
    let (back, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert_eq!(back.exports_folder.as_deref(), Some(elsewhere.to_str().unwrap()));
    let mut h2 = settings_harness(dir.path(), None);
    h2.press("Settings...");
    let before = h2.app.export.folder.clone();
    h2.invoke(Role::Button, "Choose exports folder...");
    assert_eq!(h2.app.export.folder, before);
}

#[test]
fn the_export_screens_choices_are_remembered_in_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.app.screen = Screen::Editor;
    h.app.editor = Some(super::editor_state::EditorState::new(openstage_express_export::demo::demo()));
    h.settle();
    h.invoke(Role::Button, "Export");
    h.invoke(Role::CheckBox, "Markdown");
    h.invoke(Role::CheckBox, "Open the folder when it is done");
    let (back, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert!(!back.open_folder_after_export);
    assert!(back.export_formats.iter().any(|f| f == "markdown"), "{:?}", back.export_formats);
}

#[test]
fn a_note_about_the_settings_file_is_shown_on_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::new(Screen::Home);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_settings(
        AppSettings::default(),
        None,
        Some("The settings file is damaged, so the usual settings are used.".to_string()),
    );
    h.settle();
    h.press("Settings...");
    h.find(Role::Label, "The settings file is damaged, so the usual settings are used.");
    drop(dir);
}

// ---- the About screen and the icon

#[test]
fn about_opens_from_home_and_shows_the_licence_and_the_credits() {
    let mut h = Harness::new(Screen::Home);
    h.press("About and licences");
    assert_eq!(h.app.screen, Screen::About);
    h.find(Role::Heading, "About OpenStage Capture Express");
    h.find(Role::Heading, "Licence and notices");
    h.find(Role::Heading, "Programs and libraries this one is built from");
    assert!(h.has(Role::Label, &format!("Version {}.", super::about::version())));
    let text: Vec<String> = h.order.iter().filter_map(|id| h.name(*id)).collect();
    assert!(text.iter().any(|t| t.contains("Apache License, Version 2.0")), "the licence is on the screen");
    assert!(text.iter().any(|t| t.starts_with("Roboto")), "the bundled font is credited");
    assert!(text.iter().any(|t| t.starts_with("egui ")), "the libraries are listed");
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
}

#[test]
fn the_window_has_an_icon_from_the_icon_pack() {
    let icon = super::window_icon().expect("the icon decodes");
    assert_eq!((icon.width, icon.height), (256, 256));
    assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    assert!(icon.rgba.chunks(4).any(|p| p[3] == 255), "it is not blank");
}

// ---- marks

fn the_editor(h: &Harness) -> &super::editor_state::EditorState {
    h.app.editor.as_ref().expect("the editor is open")
}

fn the_selected_mark(h: &Harness) -> openstage_express_core::model::Annotation {
    the_editor(h).selected_mark().expect("a mark is chosen")
}

#[test]
fn the_marks_section_offers_every_tool_and_lists_the_marks_the_step_has() {
    let mut h = Harness::new(Screen::Editor);
    h.find(Role::Heading, "Marks");
    assert_eq!(h.mark_rows(), ["Mark 1: Click marker, at 110, 170", "Mark 2: Pointer, at 110, 170"]);
    // Every kind of mark is one item of the section's Add a mark menu, not a button of its own.
    let opener = h.find(Role::Button, "Add a mark");
    assert_eq!(h.node(opener).has_popup(), Some(accesskit::HasPopup::Menu));
    h.invoke(Role::Button, "Add a mark");
    h.find(Role::Menu, "Add a mark");
    for tool in openstage_express_core::marks::Tool::ALL {
        h.find(Role::MenuItem, &format!("Add {}", tool.name()));
    }
    assert_eq!(h.focused_words().as_deref(), Some("Add rectangle"), "opened from the keyboard: on its first item");
    h.key(Key::Escape, NO_MODS);
    assert!(!h.has(Role::MenuItem, "Add rectangle"), "Escape closes it");
    assert_eq!(h.focused_words().as_deref(), Some("Add a mark"), "and gives the keyboard back to its button");
}

#[test]
fn adding_a_mark_chooses_it_says_so_and_is_one_undo() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add rectangle");
    assert!(h.status().starts_with("Added a rectangle: Rectangle"), "{}", h.status());
    assert_eq!(h.mark_rows().len(), 3);
    let row = h.mark_rows()[2].clone();
    assert_eq!(h.node(h.find(Role::ListBoxOption, &row)).is_selected(), Some(true));
    assert_eq!(the_selected_mark(&h).kind, openstage_express_core::model::AnnotationKind::Rect);
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.mark_rows().len(), 2, "one undo takes the whole mark away");
    assert!(the_editor(&h).selected_mark().is_none(), "and nothing is chosen that is not there");
}

#[test]
fn the_buttons_move_and_resize_the_chosen_mark_and_each_is_one_undo() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add rectangle");
    let start = the_selected_mark(&h);
    h.invoke(Role::Button, "Move right");
    h.invoke(Role::Button, "Move down");
    let moved = the_selected_mark(&h);
    assert_eq!((moved.x, moved.y), (start.x + 10, start.y + 10));
    assert!(h.status().starts_with("Moved. Rectangle"), "{}", h.status());
    h.invoke(Role::Button, "Wider");
    h.invoke(Role::Button, "Taller");
    let grown = the_selected_mark(&h);
    assert_eq!((grown.width, grown.height), (Some(start.width.unwrap() + 10), Some(start.height.unwrap() + 10)));
    assert!(h.status().starts_with("Resized. Rectangle"), "{}", h.status());
    h.invoke(Role::Button, "Undo");
    assert_eq!(the_selected_mark(&h).height, start.height, "undo takes back one change at a time");
}

#[test]
fn colour_and_line_width_are_chosen_from_lists_and_applied() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add arrow");
    h.invoke(Role::RadioButton, "Red");
    h.invoke(Role::RadioButton, "8 pixels");
    let mark = the_selected_mark(&h);
    assert_eq!(mark.stroke.as_deref(), Some("#E5484D"));
    assert_eq!(mark.stroke_width, Some(8));
    assert!(h.status().contains("8 pixels wide"), "{}", h.status());
}

#[test]
fn a_blur_has_no_colour_to_choose_and_a_text_mark_has_a_box_for_its_words() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add blur");
    assert!(!h.has(Role::RadioButton, "Red"), "a blur has no colour");
    h.press("Add text");
    h.find(Role::TextInput, "Words in the text mark");
    h.press("Add step number");
    h.find(Role::Button, "Number up");
    assert!(h.node(h.find(Role::Button, "Number down")).is_disabled(), "step numbers start at 1");
    h.invoke(Role::Button, "Number up");
    assert_eq!(the_selected_mark(&h).number, Some(2));
}

#[test]
fn deleting_a_mark_by_its_button_or_by_the_delete_key_and_undo_brings_it_back() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add oval");
    h.invoke(Role::Button, "Delete mark");
    assert!(h.status().starts_with("Deleted: Oval"), "{}", h.status());
    assert_eq!(h.mark_rows().len(), 2);
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.mark_rows().len(), 3);
    // The Delete key, with the keyboard on a row of the marks list.
    let row = h.mark_rows()[2].clone();
    h.invoke(Role::ListBoxOption, &row);
    h.key(Key::Delete, NO_MODS);
    assert_eq!(h.mark_rows().len(), 2, "{:?}", h.mark_rows());
}

#[test]
fn up_and_down_in_the_marks_list_choose_the_mark_above_or_below() {
    let mut h = Harness::new(Screen::Editor);
    let first = h.mark_rows()[0].clone();
    h.invoke(Role::ListBoxOption, &first);
    assert_eq!(the_editor(&h).selected_mark_id(), Some("a1"));
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(the_editor(&h).selected_mark_id(), Some("a2"));
    h.key(Key::ArrowUp, NO_MODS);
    assert_eq!(the_editor(&h).selected_mark_id(), Some("a1"));
    assert_eq!(h.focused_words().as_deref(), Some(first.as_str()), "the keyboard goes with the choice");
}

#[test]
fn marks_are_available_only_when_the_step_has_a_picture() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::Button, "Add a step");
    h.settle();
    h.find(Role::Label, "Marks need a picture.");
    assert!(!h.has(Role::Button, "Add rectangle"));
}

#[test]
fn every_control_the_marks_section_shows_has_a_name_and_a_keyboard_route() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add arrow");
    for id in &h.order {
        let node = h.node(*id);
        if egui::accessibility::is_input(node.role()) {
            assert!(h.name(*id).is_some_and(|w| !w.trim().is_empty()), "unnamed {:?}\n{}", node.role(), h.dump());
            assert!(node.supports_action(Action::Focus) || node.is_disabled(), "{:?} {:?}", node.role(), h.name(*id));
        }
    }
}

#[test]
fn dragging_a_mark_with_the_mouse_moves_it_by_what_the_pointer_moved_and_is_one_undo() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add rectangle");
    let before = the_selected_mark(&h);
    let image =
        h.order.iter().copied().find(|id| h.node(*id).role() == Role::Image).expect("the picture is in the tree");
    let b = h.node(image).bounds().expect("the picture has a place");
    let (picture_w, _) = the_editor(&h).picture_size().unwrap();
    let scale = (b.x1 - b.x0) as f32 / picture_w as f32;
    let at = |x: i32, y: i32| Pos2::new(b.x0 as f32 + x as f32 * scale, b.y0 as f32 + y as f32 * scale);
    let (cx, cy) = (before.x + before.width.unwrap() / 2, before.y + before.height.unwrap() / 2);
    let button = |pos: Pos2, pressed: bool| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: NO_MODS,
    };
    h.events.push(Event::PointerMoved(at(cx, cy)));
    h.frame();
    h.events.push(button(at(cx, cy), true));
    h.frame();
    h.events.push(Event::PointerMoved(at(cx + 80, cy + 40)));
    h.frame();
    h.frame();
    assert!(the_editor(&h).is_dragging());
    let shown = the_selected_mark(&h);
    assert!(shown.x > before.x + 60, "the mark follows the pointer while it is down: {} to {}", before.x, shown.x);
    h.events.push(button(at(cx + 80, cy + 40), false));
    h.frame();
    h.settle();
    assert!(!the_editor(&h).is_dragging());
    let after = the_selected_mark(&h);
    assert!(
        (after.x - (before.x + 80)).abs() <= 3 && (after.y - (before.y + 40)).abs() <= 3,
        "{before:?} then {after:?}"
    );
    assert!(h.status().starts_with("Moved. Rectangle"), "{}", h.status());
    h.invoke(Role::Button, "Undo");
    let undone = the_selected_mark(&h);
    assert_eq!((undone.x, undone.y), (before.x, before.y), "the whole drag is one undo");
}

#[test]
fn a_click_on_empty_picture_with_the_mouse_chooses_no_mark() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add rectangle");
    let image = h.order.iter().copied().find(|id| h.node(*id).role() == Role::Image).unwrap();
    let b = h.node(image).bounds().unwrap();
    let corner = Pos2::new(b.x1 as f32 - 3.0, b.y1 as f32 - 3.0);
    h.events.push(Event::PointerMoved(corner));
    h.frame();
    h.events.push(Event::PointerButton {
        pos: corner,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: NO_MODS,
    });
    h.frame();
    h.events.push(Event::PointerButton {
        pos: corner,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: NO_MODS,
    });
    h.frame();
    h.settle();
    assert!(the_editor(&h).selected_mark().is_none());
}

#[test]
fn the_guide_is_renamed_in_the_editor_and_home_lists_it_by_the_new_name() {
    let finished = one_captured_step();
    let folder_path = finished.folder.path().to_path_buf();
    let library = folder_path.parent().unwrap().to_path_buf();
    drop(finished);
    let mut h = Harness::new(Screen::Home);
    h.with_capture(library, super::capture::cannot_capture());
    h.invoke(Role::Button, "Captured guide, 1 step");
    h.focus_on(Role::TextInput, "Guide title");
    h.key(Key::A, ctrl());
    h.type_text("Saving a file");
    h.key(Key::Tab, NO_MODS);
    assert!(h.status().starts_with("The guide is now called Saving a file."), "{}", h.status());
    h.find(Role::Heading, "Saving a file");
    h.invoke(Role::Button, "Back to guides");
    h.find(Role::Button, "Saving a file, 1 step");
    let saved = std::fs::read_to_string(folder_path.join("guide.json")).unwrap();
    assert!(saved.contains("\"title\": \"Saving a file\""), "{saved}");
}

#[test]
fn duplicate_step_makes_a_copy_and_says_so() {
    let mut h = Harness::new(Screen::Editor);
    let before = h.rows().len();
    h.press("Duplicate step");
    assert_eq!(h.rows().len(), before + 1);
    assert!(h.status().starts_with("Duplicated. The copy is"), "{}", h.status());
}

// ---- choosing what to capture: the screen, one window, or an area

use super::capture::{Desktop, DisplayRow, WindowRow};
use crate::target::TargetKind;
use openstage_express_core::capture::Picture;

/// A desktop of made-up windows and displays that takes no pictures. `snapshots` records which displays were looked at.
struct FakeDesktop {
    windows: Vec<WindowRow>,
    displays: Vec<DisplayRow>,
    snapshots: Rc<RefCell<Vec<u32>>>,
}

fn window_row(handle: isize, title: &str, process: &str) -> WindowRow {
    WindowRow {
        handle,
        title: title.into(),
        process: process.into(),
        words: format!("{process}: {title} (800 by 600)"),
    }
}

fn display_row(number: u32) -> DisplayRow {
    DisplayRow { number, width: 400, height: 300, words: format!("Display {number}, 400 by 300") }
}

impl Desktop for FakeDesktop {
    fn windows(&self) -> Result<Vec<WindowRow>, String> {
        Ok(self.windows.clone())
    }

    fn displays(&self) -> Result<Vec<DisplayRow>, String> {
        Ok(self.displays.clone())
    }

    fn snapshot(&self, display: u32) -> Result<Picture, String> {
        self.snapshots.borrow_mut().push(display);
        let shade = display as u8 * 40;
        Picture::new(400, 300, vec![shade; 400 * 300 * 4]).ok_or_else(|| "no picture".to_string())
    }
}

type Asked = Rc<RefCell<Vec<crate::target::Target>>>;
type Looked = Rc<RefCell<Vec<u32>>>;

/// A window on the capture bar with a made-up desktop, settings saved in `dir`, and a starter that records what it was asked to
/// capture.
fn choosing_harness(dir: &std::path::Path, windows: Vec<WindowRow>, displays: u32) -> (Harness, Asked, Looked) {
    let asked: Asked = Rc::default();
    let looked: Looked = Rc::default();
    let state = Rc::new(RefCell::new(FakeState::default()));
    let (record, fake) = (Rc::clone(&asked), Rc::clone(&state));
    let mut h = Harness::new(Screen::Home);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app
        .with_capture(
            PathBuf::new(),
            Box::new(move |_, _, target| {
                record.borrow_mut().push(target.clone());
                Ok(Box::new(FakeCapture(Rc::clone(&fake))) as Box<dyn CaptureControl>)
            }),
            "the whole screen",
            Box::new(|_| false),
        )
        .with_desktop(Box::new(FakeDesktop {
            windows,
            displays: (1..=displays).map(display_row).collect(),
            snapshots: Rc::clone(&looked),
        }))
        .with_settings(AppSettings::default(), Some(dir.join("settings.json")), None);
    h.settle();
    h.invoke(Role::Button, "Start capturing");
    (h, asked, looked)
}

#[test]
fn the_ready_bar_offers_the_screen_a_window_or_an_area() {
    let dir = tempfile::tempdir().unwrap();
    let (h, _, _) = choosing_harness(dir.path(), vec![], 1);
    for kind in TargetKind::ALL {
        h.find(Role::RadioButton, kind.name());
    }
    assert_eq!(h.node(h.find(Role::RadioButton, "The whole screen")).toggled(), Some(accesskit::Toggled::True));
    assert!(!h.has(Role::Button, "Choose window..."), "nothing to choose for the whole screen");
    assert!(!h.node(h.find(Role::Button, "Start")).is_disabled());
}

#[test]
fn choosing_one_window_needs_a_window_chosen_before_start_and_remembers_the_kind() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, asked, _) = choosing_harness(dir.path(), vec![window_row(7, "Untitled", "notepad.exe")], 1);
    h.invoke(Role::RadioButton, "One window");
    assert_eq!(h.app.target.kind, TargetKind::Window);
    h.find(Role::Button, "Choose window...");
    assert!(h.node(h.find(Role::Button, "Start")).is_disabled(), "no window yet");
    h.find(Role::Label, "Captures no window yet. Choose one first.");
    h.app.hotkey(super::capture::HotkeyAction::StartOrFinish);
    h.settle();
    assert_eq!(h.status(), "Choose the window to capture first.");
    assert!(asked.borrow().is_empty(), "nothing was started");
    let (saved, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert_eq!(saved.capture_target, TargetKind::Window, "the kind is remembered");
}

#[test]
fn the_list_of_windows_is_read_out_and_choosing_one_returns_to_the_bar_ready_to_start() {
    let dir = tempfile::tempdir().unwrap();
    let rows = vec![window_row(7, "Untitled", "notepad.exe"), window_row(9, "Inbox", "mail.exe")];
    let (mut h, asked, _) = choosing_harness(dir.path(), rows, 1);
    h.invoke(Role::RadioButton, "One window");
    h.invoke(Role::Button, "Choose window...");
    assert_eq!(h.app.screen, Screen::ChooseWindow);
    assert_eq!(h.app.window_mode(), WindowMode::Tall, "the strip is made taller for the list");
    h.find(Role::Heading, "Choose a window");
    assert_eq!(h.mark_rows().len(), 0);
    h.find(Role::ListBoxOption, "notepad.exe: Untitled (800 by 600)");
    h.find(Role::ListBoxOption, "mail.exe: Inbox (800 by 600)");
    assert!(h.status().starts_with("Choose a window. 2 windows are open."), "{}", h.status());
    h.key(Key::ArrowDown, NO_MODS);
    h.invoke(Role::Button, "Use this window");
    assert_eq!(h.app.screen, Screen::Bar);
    assert_eq!(h.app.window_mode(), WindowMode::Bar);
    h.find(Role::Label, "Captures the window \"Inbox\" of mail.exe.");
    assert!(!h.node(h.find(Role::Button, "Start")).is_disabled());
    h.invoke(Role::Button, "Start");
    let target = asked.borrow()[0].clone();
    assert_eq!(target.kind, TargetKind::Window);
    assert_eq!(target.window.map(|w| w.handle), Some(9), "the capture was asked for the window that was chosen");
}

#[test]
fn an_empty_list_of_windows_says_so_and_back_returns_to_the_bar() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, _) = choosing_harness(dir.path(), vec![], 1);
    h.invoke(Role::RadioButton, "One window");
    h.invoke(Role::Button, "Choose window...");
    h.find(
        Role::Label,
        "No window is open that can be captured. Open the program you want to explain, then refresh the list.",
    );
    assert!(h.node(h.find(Role::Button, "Use this window")).is_disabled());
    h.invoke(Role::Button, "Refresh the list");
    h.invoke(Role::Button, "Back");
    assert_eq!(h.app.screen, Screen::Bar);
}

#[test]
fn drawing_an_area_shows_a_picture_of_the_display_and_the_numbers_can_be_typed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, asked, looked) = choosing_harness(dir.path(), vec![], 1);
    h.invoke(Role::RadioButton, "An area I draw");
    assert!(h.node(h.find(Role::Button, "Start")).is_disabled());
    h.invoke(Role::Button, "Draw the area...");
    assert_eq!(h.app.screen, Screen::ChooseArea);
    assert_eq!(h.app.window_mode(), WindowMode::Normal, "the whole window, to see the picture");
    assert_eq!(*looked.borrow(), [1]);
    h.find(Role::Heading, "Draw the area to capture");
    h.find(Role::Label, "The area is the whole display, 400 by 300.");
    h.find(Role::Image, "A picture of the display. The area is the whole display, 400 by 300.");
    // Type the four numbers, as a keyboard user would.
    for (name, value) in
        [("Left, in pixels", "50"), ("Top, in pixels", "40"), ("Width, in pixels", "200"), ("Height, in pixels", "150")]
    {
        h.focus_on(Role::TextInput, name);
        h.key(Key::A, ctrl());
        h.type_text(value);
        h.key(Key::Tab, NO_MODS);
    }
    h.find(Role::Label, "The area is 200 by 150, 50 pixels from the left and 40 from the top.");
    h.invoke(Role::Button, "Use this area");
    assert_eq!(h.app.screen, Screen::Bar);
    h.find(Role::Label, "Captures an area of Display 1: 200 by 150, 50 pixels from the left and 40 from the top.");
    h.invoke(Role::Button, "Start");
    let target = asked.borrow()[0].clone();
    let area = target.area.expect("the area went to the capture");
    assert_eq!((area.display, area.x, area.y, area.width, area.height), (1, 50, 40, 200, 150));
    let (saved, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert_eq!(saved.last_area, Some(area), "the last area is remembered");
}

#[test]
fn numbers_that_cannot_be_used_are_refused_in_words_and_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, _) = choosing_harness(dir.path(), vec![], 1);
    h.invoke(Role::RadioButton, "An area I draw");
    h.invoke(Role::Button, "Draw the area...");
    h.focus_on(Role::TextInput, "Width, in pixels");
    h.key(Key::A, ctrl());
    h.type_text("900");
    h.key(Key::Tab, NO_MODS);
    h.find(Role::Label, "The width can be at most 400 pixels, because the area starts 0 pixels from the left and the display is 400 pixels wide.");
    h.find(Role::Label, "The area is the whole display, 400 by 300.");
    h.focus_on(Role::TextInput, "Height, in pixels");
    h.key(Key::A, ctrl());
    h.type_text("tall");
    h.key(Key::Tab, NO_MODS);
    h.find(Role::Label, "Each box needs a whole number of pixels, such as 640.");
}

#[test]
fn the_buttons_move_and_resize_the_area_and_the_whole_display_button_resets_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, _) = choosing_harness(dir.path(), vec![], 1);
    h.invoke(Role::RadioButton, "An area I draw");
    h.invoke(Role::Button, "Draw the area...");
    h.invoke(Role::Button, "Narrower");
    h.invoke(Role::Button, "Shorter");
    h.find(Role::Label, "The area is 390 by 290, 0 pixels from the left and 0 from the top.");
    h.invoke(Role::Button, "Move right");
    h.invoke(Role::Button, "Move down");
    h.find(Role::Label, "The area is 390 by 290, 10 pixels from the left and 10 from the top.");
    h.invoke(Role::Button, "Use the whole display");
    h.find(Role::Label, "The area is the whole display, 400 by 300.");
}

#[test]
fn a_second_display_can_be_chosen_and_its_picture_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, looked) = choosing_harness(dir.path(), vec![], 2);
    h.invoke(Role::RadioButton, "An area I draw");
    h.invoke(Role::Button, "Draw the area...");
    h.find(Role::RadioButton, "Display 1, 400 by 300");
    h.invoke(Role::RadioButton, "Display 2, 400 by 300");
    assert_eq!(*looked.borrow(), [1, 2]);
    h.invoke(Role::Button, "Use this area");
    assert_eq!(h.app.target.area.map(|a| a.display), Some(2));
}

#[test]
fn dragging_on_the_picture_with_the_mouse_draws_a_new_area() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, _) = choosing_harness(dir.path(), vec![], 1);
    h.invoke(Role::RadioButton, "An area I draw");
    h.invoke(Role::Button, "Draw the area...");
    for _ in 0..10 {
        h.invoke(Role::Button, "Narrower"); // the area no longer covers the right of the picture: it is now 300 wide
    }
    let image = h.order.iter().copied().find(|id| h.node(*id).role() == Role::Image).expect("the picture");
    let b = h.node(image).bounds().unwrap();
    let scale = (b.x1 - b.x0) as f32 / 400.0;
    let at = |x: f32, y: f32| Pos2::new(b.x0 as f32 + x * scale, b.y0 as f32 + y * scale);
    let press = |pos: Pos2, down: bool| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: NO_MODS,
    };
    // Press on empty picture (the strip the area no longer covers), drag, let go.
    h.events.push(Event::PointerMoved(at(360.0, 60.0)));
    h.frame();
    h.events.push(press(at(360.0, 60.0), true));
    h.frame();
    h.events.push(Event::PointerMoved(at(160.0, 200.0)));
    h.frame();
    h.frame();
    h.events.push(press(at(160.0, 200.0), false));
    h.frame();
    h.settle();
    let area = h.app.target.clone();
    let _ = area;
    h.invoke(Role::Button, "Use this area");
    let chosen = h.app.target.area.expect("an area was chosen");
    assert!((chosen.x as i32 - 160).abs() <= 3 && (chosen.y as i32 - 60).abs() <= 3, "{chosen:?}");
    assert!((chosen.width as i32 - 200).abs() <= 3 && (chosen.height as i32 - 140).abs() <= 3, "{chosen:?}");
}

#[test]
fn back_from_drawing_the_area_returns_to_the_bar_without_choosing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _, _) = choosing_harness(dir.path(), vec![], 1);
    h.invoke(Role::RadioButton, "An area I draw");
    h.invoke(Role::Button, "Draw the area...");
    h.invoke(Role::Button, "Back");
    assert_eq!(h.app.screen, Screen::Bar);
    assert!(h.app.target.area.is_none());
}

// ---- changing the hotkeys, and the cue sounds

use openstage_express_core::cues::Cue;
use openstage_express_core::hotkey::HotkeySet;
#[cfg(not(target_os = "macos"))]
use openstage_express_core::hotkey::KeyCombo;

/// Writes down every sound it is asked to play. Nothing is ever played from a test.
struct RecordedCues(Rc<RefCell<Vec<Cue>>>);

impl super::capture::CuePlayer for RecordedCues {
    fn play(&self, cue: Cue) {
        self.0.borrow_mut().push(cue);
    }
}

/// The window, the stand-in capture that steers it, and what the sounds were asked to play.
type SoundHarness = (Harness, Rc<RefCell<FakeState>>, Rc<RefCell<Vec<Cue>>>);

/// A window with a stand-in capture and a recorder for the sounds, with the given sounds turned on.
fn sound_harness(sounds: crate::settings::SoundSettings) -> SoundHarness {
    let state = Rc::new(RefCell::new(FakeState::default()));
    let played: Rc<RefCell<Vec<Cue>>> = Rc::default();
    let mut h = Harness::new(Screen::Home);
    h.with_capture(std::path::PathBuf::new(), fake_starter(&state));
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_cues(Box::new(RecordedCues(Rc::clone(&played))));
    h.app.settings.sounds = sounds;
    h.settle();
    (h, state, played)
}

fn all_sounds() -> crate::settings::SoundSettings {
    crate::settings::SoundSettings { start_and_stop: true, step: true, problem: true }
}

/// Type `text` into the box named `name` and leave it with Tab, as a keyboard user would.
fn type_into(h: &mut Harness, name: &str, text: &str) {
    h.focus_on(Role::TextInput, name);
    h.key(Key::A, ctrl());
    h.type_text(text);
    h.key(Key::Tab, NO_MODS);
}

/// In Windows' words; the Mac's are in `mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words`.
#[cfg(not(target_os = "macos"))]
#[test]
fn every_hotkey_has_a_named_box_that_shows_its_keys_and_the_usual_ones_button() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    for (name, keys) in
        [("Start or finish", "Ctrl+Shift+F7"), ("Pause or resume", "Ctrl+Shift+F8"), ("Capture now", "Ctrl+Shift+F9")]
    {
        let id = h.find(Role::TextInput, name);
        assert_eq!(h.node(id).value(), Some(keys), "{name}");
    }
    h.find(Role::Button, "Use the usual hotkeys");
    h.find(Role::Heading, "Sounds");
}

/// In Windows' words; the Mac's are in `mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words`.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_hotkey_is_changed_by_typing_it_and_the_change_is_saved_said_and_handed_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    type_into(&mut h, "Capture now", "alt + shift + k");
    assert_eq!(h.app.settings.hotkeys.capture_now.describe(), "Alt+Shift+K");
    assert_eq!(
        h.app.settings.hotkeys.start_or_finish,
        HotkeySet::default().start_or_finish,
        "the others are left alone"
    );
    assert_eq!(
        h.status(),
        "Saved. Hotkeys: Ctrl+Shift+F7 start or finish, Ctrl+Shift+F8 pause or resume, Alt+Shift+K capture now."
    );
    let id = h.find(Role::TextInput, "Capture now");
    assert_eq!(h.node(id).value(), Some("Alt+Shift+K"), "what was typed is tidied into the usual way of writing it");
    // Whoever listens for the keys is told once, and the file has the change.
    let told = h.app.take_hotkey_change().expect("the listener is told");
    assert_eq!(told.capture_now.describe(), "Alt+Shift+K");
    assert!(h.app.take_hotkey_change().is_none(), "only once");
    let (back, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert_eq!(back.hotkeys, told);
    h.find(
        Role::Label,
        "Hotkeys: Ctrl+Shift+F7 start or finish, Ctrl+Shift+F8 pause or resume, Alt+Shift+K capture now.",
    );
}

/// In Windows' words; the Mac's are in `mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words`.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_hotkey_that_is_not_allowed_is_refused_in_words_and_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    type_into(&mut h, "Capture now", "Ctrl+Alt+K");
    assert!(h.status().starts_with("Capture now was not changed."), "{}", h.status());
    assert!(h.status().contains("AltGr"), "{}", h.status());
    assert_eq!(h.app.settings.hotkeys, HotkeySet::default());
    assert!(h.app.take_hotkey_change().is_none(), "the listener is not troubled");
    assert!(!dir.path().join("settings.json").exists(), "nothing was saved");
    // What was typed stays in the box to be fixed, and the reason is on the screen next to it.
    let id = h.find(Role::TextInput, "Capture now");
    assert_eq!(h.node(id).value(), Some("Ctrl+Alt+K"));
    let reason = h.status().replace("Capture now was not changed. ", "");
    assert!(h.has(Role::Label, &reason), "the reason is shown beside the box");
    // A key that cannot be read is also said.
    type_into(&mut h, "Pause or resume", "banana");
    assert!(h.status().starts_with("Pause or resume was not changed."), "{}", h.status());
    assert!(h.status().contains("not a key Express can use"), "{}", h.status());
    // And one that another hotkey already has.
    type_into(&mut h, "Pause or resume", "ctrl+shift+f7");
    assert!(h.status().contains("already the hotkey to start or finish"), "{}", h.status());
    assert_eq!(h.app.settings.hotkeys, HotkeySet::default());
}

/// In Windows' words; the Mac's are in `mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words`.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_good_key_after_a_refused_one_works_and_the_refusal_goes() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    type_into(&mut h, "Capture now", "F7");
    let refusal = h.status().replace("Capture now was not changed. ", "");
    assert!(h.has(Role::Label, &refusal));
    type_into(&mut h, "Capture now", "Ctrl+Shift+Q");
    assert_eq!(h.app.settings.hotkeys.capture_now.describe(), "Ctrl+Shift+Q");
    assert!(!h.has(Role::Label, &refusal), "the old refusal is gone");
}

/// In Windows' words; the Mac's are in `mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words`.
#[cfg(not(target_os = "macos"))]
#[test]
fn leaving_a_box_without_changing_it_changes_nothing_and_says_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    let before = h.status();
    h.focus_on(Role::TextInput, "Start or finish");
    h.key(Key::Tab, NO_MODS);
    assert!(h.app.take_hotkey_change().is_none());
    assert_eq!(h.status(), before);
    assert!(!dir.path().join("settings.json").exists());
    // Writing the same key in other words is tidied but is not a change.
    type_into(&mut h, "Start or finish", "SHIFT+ctrl+f7");
    assert!(h.app.take_hotkey_change().is_none());
    let id = h.find(Role::TextInput, "Start or finish");
    assert_eq!(h.node(id).value(), Some("Ctrl+Shift+F7"));
}

/// In Windows' words; the Mac's are in `mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words`.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_usual_hotkeys_button_puts_every_box_and_key_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    type_into(&mut h, "Capture now", "Alt+Shift+K");
    type_into(&mut h, "Start or finish", "Ctrl+Shift+F1");
    let _ = h.app.take_hotkey_change();
    // A refused try is left in a box too.
    type_into(&mut h, "Pause or resume", "q");
    h.invoke(Role::Button, "Use the usual hotkeys");
    assert_eq!(h.app.settings.hotkeys, HotkeySet::default());
    assert_eq!(h.app.take_hotkey_change(), Some(HotkeySet::default()));
    for (name, keys) in
        [("Start or finish", "Ctrl+Shift+F7"), ("Pause or resume", "Ctrl+Shift+F8"), ("Capture now", "Ctrl+Shift+F9")]
    {
        h.settle();
        let id = h.find(Role::TextInput, name);
        assert_eq!(h.node(id).value(), Some(keys), "{name}");
    }
    assert!(h.status().starts_with("Saved. Hotkeys: Ctrl+Shift+F7"), "{}", h.status());
    // With the usual keys already in use the button still clears a refused try, without troubling the listener.
    type_into(&mut h, "Capture now", "x");
    h.invoke(Role::Button, "Use the usual hotkeys");
    h.settle();
    assert!(h.app.take_hotkey_change().is_none());
    let id = h.find(Role::TextInput, "Capture now");
    assert_eq!(h.node(id).value(), Some("Ctrl+Shift+F9"));
}

/// In Windows' words; the Mac's are in `mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words`.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_bar_names_the_hotkeys_that_are_set_now_and_leaves_out_one_that_could_not_be_set() {
    let (mut h, _state, _) = sound_harness(Default::default());
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    let chosen = KeyCombo::parse("Alt+Shift+K").unwrap();
    let usual = HotkeySet::default().entries();
    h.app.set_hotkeys_working(&[usual[0], (HotkeyAction::CaptureNow, chosen)]);
    h.settle();
    h.find(Role::Label, "Hotkeys: Ctrl+Shift+F7 start or finish, Alt+Shift+K capture now.");
    h.app.set_hotkeys_working(&[]);
    h.settle();
    assert!(!h.has(Role::Label, "Hotkeys: Ctrl+Shift+F7 start or finish, Alt+Shift+K capture now."));
}

/// The hotkeys on a Mac: Command where Windows has Ctrl, written in the Mac's words and order, and the Mac's own rules.
#[cfg(target_os = "macos")]
#[test]
fn mac_hotkeys_are_shown_typed_and_refused_in_the_macs_words() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = settings_harness(dir.path(), None);
    h.press("Settings...");
    for (name, keys) in
        [("Start or finish", "Shift+Cmd+F7"), ("Pause or resume", "Shift+Cmd+F8"), ("Capture now", "Shift+Cmd+F9")]
    {
        let id = h.find(Role::TextInput, name);
        assert_eq!(h.node(id).value(), Some(keys), "{name}");
    }
    // Typed in any order and either system's words, tidied into the Mac's.
    type_into(&mut h, "Capture now", "command + shift + k");
    assert_eq!(h.app.settings.hotkeys.capture_now.describe(), "Shift+Cmd+K");
    assert_eq!(
        h.status(),
        "Saved. Hotkeys: Shift+Cmd+F7 start or finish, Shift+Cmd+F8 pause or resume, Shift+Cmd+K capture now."
    );
    let id = h.find(Role::TextInput, "Capture now");
    assert_eq!(h.node(id).value(), Some("Shift+Cmd+K"));
    assert!(h.app.take_hotkey_change().is_some(), "the listener is told");
    // Option with a letter types a character on a Mac, and Cmd+Q quits a program: both are refused, and nothing changes.
    type_into(&mut h, "Pause or resume", "Option+Shift+K");
    assert!(h.status().starts_with("Pause or resume was not changed."), "{}", h.status());
    assert!(h.status().contains("types a character"), "{}", h.status());
    type_into(&mut h, "Pause or resume", "Cmd+Q");
    assert!(h.status().contains("quit a program"), "{}", h.status());
    type_into(&mut h, "Pause or resume", "Control+Option+F8");
    assert!(h.status().contains("VoiceOver"), "{}", h.status());
    assert!(h.app.take_hotkey_change().is_none(), "the listener is not troubled by a refusal");
    assert_eq!(h.app.settings.hotkeys.pause_or_resume, HotkeySet::default().pause_or_resume);
}

#[test]
fn every_sound_is_off_until_turned_on_so_nothing_is_played() {
    let (mut h, state, played) = sound_harness(Default::default());
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    state.borrow_mut().step_to = Some(1);
    h.settle();
    state.borrow_mut().trouble = true;
    h.settle();
    h.invoke(Role::Button, "Pause");
    h.invoke(Role::Button, "Resume");
    h.invoke(Role::Button, "Finish");
    assert!(played.borrow().is_empty(), "{:?}", played.borrow());
}

#[test]
fn with_the_sounds_on_each_event_plays_its_own() {
    let (mut h, state, played) = sound_harness(all_sounds());
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    assert_eq!(*played.borrow(), [Cue::Start], "starting");
    state.borrow_mut().step_to = Some(1);
    h.settle();
    assert_eq!(*played.borrow(), [Cue::Start, Cue::Step], "a step was captured");
    h.settle();
    assert_eq!(played.borrow().len(), 2, "a step is heard once, not every frame");
    state.borrow_mut().trouble = true;
    h.settle();
    assert_eq!(played.borrow().last(), Some(&Cue::Error), "something went wrong");
    h.settle();
    assert_eq!(played.borrow().iter().filter(|c| **c == Cue::Error).count(), 1, "and is heard once");
    h.invoke(Role::Button, "Pause");
    h.invoke(Role::Button, "Resume");
    h.invoke(Role::Button, "Finish");
    assert_eq!(
        *played.borrow(),
        [Cue::Start, Cue::Step, Cue::Error, Cue::Stop, Cue::Start, Cue::Stop],
        "pausing and finishing stop, resuming starts"
    );
}

#[test]
fn the_hotkeys_make_the_same_sounds_as_the_buttons_and_a_key_that_does_nothing_makes_none() {
    let (mut h, _state, played) = sound_harness(all_sounds());
    h.app.hotkey(HotkeyAction::PauseOrResume);
    h.app.hotkey(HotkeyAction::CaptureNow);
    assert!(played.borrow().is_empty(), "before a capture the pause key does nothing, so it is silent");
    h.app.hotkey(HotkeyAction::StartOrFinish);
    h.app.hotkey(HotkeyAction::PauseOrResume);
    h.app.hotkey(HotkeyAction::PauseOrResume);
    h.app.hotkey(HotkeyAction::StartOrFinish);
    assert_eq!(*played.borrow(), [Cue::Start, Cue::Stop, Cue::Start, Cue::Stop]);
}

#[test]
fn each_sound_setting_turns_on_only_its_own_cues() {
    for (sounds, expect) in [
        (crate::settings::SoundSettings { start_and_stop: true, ..Default::default() }, vec![Cue::Start, Cue::Stop]),
        (crate::settings::SoundSettings { step: true, ..Default::default() }, vec![Cue::Step]),
        (crate::settings::SoundSettings { problem: true, ..Default::default() }, vec![Cue::Error]),
    ] {
        let (mut h, state, played) = sound_harness(sounds);
        h.invoke(Role::Button, "Start capturing");
        h.invoke(Role::Button, "Start");
        state.borrow_mut().step_to = Some(1);
        h.settle();
        state.borrow_mut().trouble = true;
        h.settle();
        h.invoke(Role::Button, "Finish");
        let mut got = played.borrow().clone();
        got.dedup();
        assert_eq!(got, expect, "{sounds:?}");
    }
}

#[test]
fn a_capture_that_cannot_start_or_that_fails_plays_the_problem_sound() {
    let played: Rc<RefCell<Vec<Cue>>> = Rc::default();
    let mut h = Harness::new(Screen::Home);
    h.with_capture(std::path::PathBuf::new(), Box::new(|_, _, _| Err("No.".to_string())));
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_cues(Box::new(RecordedCues(Rc::clone(&played))));
    h.app.settings.sounds.problem = true;
    h.settle();
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    assert_eq!(*played.borrow(), [Cue::Error]);

    let (mut h, state, played) = sound_harness(crate::settings::SoundSettings { problem: true, ..Default::default() });
    h.invoke(Role::Button, "Start capturing");
    h.invoke(Role::Button, "Start");
    state.borrow_mut().outcome = Some(Outcome::Failed("The disk is full.".to_string()));
    h.settle();
    assert_eq!(*played.borrow(), [Cue::Error]);
    assert!(h.status().starts_with("Capturing stopped."), "{}", h.status());
}

#[test]
fn the_sound_check_boxes_are_in_settings_and_the_hear_buttons_play_even_when_a_sound_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let played: Rc<RefCell<Vec<Cue>>> = Rc::default();
    let mut h = settings_harness(dir.path(), None);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_cues(Box::new(RecordedCues(Rc::clone(&played))));
    h.press("Settings...");
    for check in [
        "When capturing starts or resumes, and when it pauses or finishes",
        "When a step is captured",
        "When something goes wrong or needs a look",
    ] {
        let id = h.find(Role::CheckBox, check);
        assert_eq!(h.node(id).toggled(), Some(accesskit::Toggled::False), "{check} starts off");
    }
    for (cue, words) in [
        (Cue::Start, "Hear the start sound"),
        (Cue::Stop, "Hear the stop sound"),
        (Cue::Step, "Hear the step sound"),
        (Cue::Error, "Hear the problem sound"),
    ] {
        h.invoke(Role::Button, words);
        assert_eq!(played.borrow().last(), Some(&cue), "{words}");
        assert_eq!(h.status(), format!("Played the {} sound.", cue.name()));
    }
    assert_eq!(played.borrow().len(), 4);
    // Turning one on is saved like any setting.
    h.invoke(Role::CheckBox, "When a step is captured");
    assert!(h.app.settings.sounds.step);
    let (back, _) = crate::settings::load(&dir.path().join("settings.json"));
    assert!(back.sounds.step && !back.sounds.start_and_stop && !back.sounds.problem);
}

// ---- drawing a new mark by dragging on the picture

use openstage_express_core::marks::Tool;
use openstage_express_core::model::AnnotationKind;

const SHAPES_HEADING: &str = "Draw a shape with the mouse";

impl Harness {
    /// Every node that is named `words` and can be pressed.
    fn pressable_named(&self, words: &str) -> Vec<NodeId> {
        self.order
            .iter()
            .copied()
            .filter(|id| {
                self.name(*id).is_some_and(|w| w.trim_end() == words) && self.nodes[id].supports_action(Action::Click)
            })
            .collect()
    }

    /// Press the one control named `words`, whatever its role (a heading that folds open, for example).
    fn invoke_named(&mut self, words: &str) {
        let found = self.pressable_named(words);
        assert_eq!(found.len(), 1, "expected one pressable {words:?}, found {}.\n{}", found.len(), self.dump());
        self.events.push(Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: found[0],
            data: None,
        }));
        self.settle();
    }
}

/// Where a point of the picture is on the screen, for the mouse.
fn picture_mapper(h: &Harness) -> impl Fn(i32, i32) -> Pos2 {
    let image =
        h.order.iter().copied().find(|id| h.node(*id).role() == Role::Image).expect("the picture is in the tree");
    let b = h.node(image).bounds().expect("the picture has a place");
    let (picture_w, _) = the_editor(h).picture_size().unwrap();
    let scale = (b.x1 - b.x0) as f32 / picture_w as f32;
    move |x, y| Pos2::new(b.x0 as f32 + x as f32 * scale, b.y0 as f32 + y as f32 * scale)
}

fn primary(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: NO_MODS }
}

/// Press at `from` and move to `to`, leaving the button down.
fn press_and_move(h: &mut Harness, from: Pos2, to: Pos2) {
    h.events.push(Event::PointerMoved(from));
    h.frame();
    h.events.push(primary(from, true));
    h.frame();
    h.events.push(Event::PointerMoved(to));
    h.frame();
    h.frame();
}

fn let_go(h: &mut Harness, at: Pos2) {
    h.events.push(primary(at, false));
    h.frame();
    h.settle();
}

/// A window on the editor with the folded choices opened and `tool` chosen.
fn drawing_harness(tool_choice: &str) -> Harness {
    let mut h = Harness::new(Screen::Editor);
    h.invoke_named(SHAPES_HEADING);
    h.invoke(Role::RadioButton, tool_choice);
    h
}

#[test]
fn the_shapes_to_draw_are_folded_behind_one_heading_and_unfold_to_ten_choices() {
    let mut h = Harness::new(Screen::Editor);
    assert!(
        !h.has(Role::RadioButton, "Draw a rectangle"),
        "folded away to begin with, so the keyboard passes one stop"
    );
    h.invoke_named(SHAPES_HEADING);
    let none = h.find(Role::RadioButton, "Do not draw (pick and move marks)");
    assert_eq!(h.node(none).toggled(), Some(accesskit::Toggled::True), "no shape is chosen to begin with");
    for name in [
        "Draw a rectangle",
        "Draw an oval",
        "Draw a line",
        "Draw an arrow",
        "Draw a text",
        "Draw a step number",
        "Draw a highlight",
        "Draw a blur",
        "Draw a spotlight",
    ] {
        let id = h.find(Role::RadioButton, name);
        assert_eq!(h.node(id).toggled(), Some(accesskit::Toggled::False), "{name}");
    }
}

#[test]
fn a_step_without_a_picture_offers_no_drawing() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::Button, "Add a step");
    h.find(Role::Label, "Marks need a picture.");
    assert!(h.pressable_named(SHAPES_HEADING).is_empty());
}

#[test]
fn choosing_a_shape_says_how_to_use_it_and_choosing_none_turns_it_off() {
    let mut h = drawing_harness("Draw an oval");
    assert_eq!(the_editor(&h).drawing_tool(), Some(Tool::Oval));
    assert_eq!(h.status(), "Drag on the picture to draw an oval. Press Escape to stop.");
    let oval = h.find(Role::RadioButton, "Draw an oval");
    assert_eq!(h.node(oval).toggled(), Some(accesskit::Toggled::True));
    h.invoke(Role::RadioButton, "Draw an arrow");
    assert_eq!(the_editor(&h).drawing_tool(), Some(Tool::Arrow), "choosing another replaces it");
    h.invoke(Role::RadioButton, "Do not draw (pick and move marks)");
    assert_eq!(the_editor(&h).drawing_tool(), None);
    assert_eq!(h.status(), "Drawing with the mouse is off.");
}

#[test]
fn dragging_with_a_shape_chosen_draws_it_is_shown_while_dragging_and_is_one_change_and_one_undo() {
    let mut h = drawing_harness("Draw an oval");
    let before = h.mark_rows().len();
    let at = picture_mapper(&h);
    press_and_move(&mut h, at(200, 150), at(500, 400));
    assert!(the_editor(&h).is_drawing());
    let preview = the_editor(&h).mark_being_drawn().expect("the shape is shown as it will be");
    assert_eq!(preview.kind, AnnotationKind::Oval);
    assert_eq!(h.mark_rows().len(), before, "it is not in the guide until the mouse is let go");
    let_go(&mut h, at(500, 400));
    assert!(!the_editor(&h).is_drawing());
    assert_eq!(h.mark_rows().len(), before + 1);
    let mark = the_selected_mark(&h);
    assert_eq!(mark.kind, AnnotationKind::Oval);
    let near = |a: i32, b: i32| (a - b).abs() <= 3;
    assert!(
        near(mark.x, 200) && near(mark.y, 150) && near(mark.width.unwrap(), 300) && near(mark.height.unwrap(), 250),
        "{mark:?}"
    );
    assert!(h.status().starts_with("Drew an oval: Oval, "), "{}", h.status());
    assert_eq!(the_editor(&h).drawing_tool(), None, "a shape is chosen for one drawing");
    let none = h.find(Role::RadioButton, "Do not draw (pick and move marks)");
    assert_eq!(h.node(none).toggled(), Some(accesskit::Toggled::True));
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.mark_rows().len(), before, "the whole drawing is one undo");
}

#[test]
fn a_press_without_a_drag_places_the_usual_shape_where_it_was_pressed() {
    let mut h = drawing_harness("Draw a rectangle");
    let before = h.mark_rows().len();
    let at = picture_mapper(&h);
    press_and_move(&mut h, at(800, 500), at(800, 500));
    let_go(&mut h, at(800, 500));
    assert_eq!(h.mark_rows().len(), before + 1);
    let mark = the_selected_mark(&h);
    let (cx, cy) = (mark.x + mark.width.unwrap() / 2, mark.y + mark.height.unwrap() / 2);
    assert!((cx - 800).abs() <= 3 && (cy - 500).abs() <= 3, "centred where it was pressed: {mark:?}");
    assert!(h.status().starts_with("Placed a rectangle: Rectangle"), "{}", h.status());
}

#[test]
fn escape_stops_a_drawing_in_progress_and_then_turns_the_shape_off() {
    let mut h = drawing_harness("Draw a line");
    let before = h.mark_rows().len();
    let at = picture_mapper(&h);
    press_and_move(&mut h, at(100, 100), at(600, 300));
    assert!(the_editor(&h).is_drawing());
    h.key(Key::Escape, NO_MODS);
    assert!(!the_editor(&h).is_drawing());
    assert_eq!(the_editor(&h).drawing_tool(), Some(Tool::Line), "the shape is still chosen for another try");
    assert_eq!(h.status(), "Cancelled. Nothing was drawn.");
    let_go(&mut h, at(600, 300));
    assert_eq!(h.mark_rows().len(), before, "letting go after Escape adds nothing");
    h.key(Key::Escape, NO_MODS);
    assert_eq!(the_editor(&h).drawing_tool(), None);
    assert_eq!(h.status(), "Drawing with the mouse is off.");
}

#[test]
fn with_no_shape_chosen_a_drag_on_empty_picture_draws_nothing() {
    let mut h = Harness::new(Screen::Editor);
    let before = h.mark_rows().len();
    let at = picture_mapper(&h);
    press_and_move(&mut h, at(1700, 1000), at(1500, 900));
    assert!(!the_editor(&h).is_drawing());
    let_go(&mut h, at(1500, 900));
    assert_eq!(h.mark_rows().len(), before);
}

#[test]
fn a_dragged_step_number_takes_the_next_number_and_a_drag_outside_the_picture_stays_on_it() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add step number");
    h.press("Add step number");
    h.invoke_named(SHAPES_HEADING);
    h.invoke(Role::RadioButton, "Draw a step number");
    let at = picture_mapper(&h);
    press_and_move(&mut h, at(300, 300), at(360, 350));
    let_go(&mut h, at(360, 350));
    let mark = the_selected_mark(&h);
    assert_eq!(mark.kind, AnnotationKind::Number);
    assert_eq!(mark.number, Some(3), "after the two there already were");
    assert!(mark.size.is_some_and(|s| (57..=63).contains(&s)), "{mark:?}");
    assert!(h.status().starts_with("Drew a step number: Step number 3"), "{}", h.status());
}

#[test]
fn a_drawing_in_progress_is_dropped_when_another_step_is_chosen_or_a_change_is_undone() {
    let mut e = super::editor_state::EditorState::new(openstage_express_export::demo::demo());
    e.choose_drawing_tool(Some(Tool::Rectangle));
    assert!(e.begin_draw(50, 50));
    e.draw_to(400, 300);
    assert!(e.is_drawing() && e.mark_being_drawn().is_some());
    let marks_before = e.marks().len();
    e.select("step-2");
    assert!(!e.is_drawing(), "another step was chosen");
    assert!(e.mark_being_drawn().is_none());
    assert_eq!(e.drawing_tool(), Some(Tool::Rectangle), "the shape stays chosen");
    assert!(e.begin_draw(10, 10));
    e.undo();
    assert!(!e.is_drawing(), "an undo cannot happen under a drawing");
    e.select("step-1");
    assert_eq!(e.marks().len(), marks_before, "nothing was added by any of it");
    assert!(e.end_draw().is_none(), "nothing is being drawn");
}

#[test]
fn drawing_needs_a_chosen_shape_and_a_picture() {
    let mut e = super::editor_state::EditorState::new(openstage_express_export::demo::demo());
    assert!(!e.begin_draw(10, 10), "no shape is chosen");
    assert!(e.cancel_draw().is_none(), "and so there is nothing to stop");
    assert!(e.choose_drawing_tool(None).is_none(), "choosing none when none is chosen says nothing");
    e.choose_drawing_tool(Some(Tool::Blur));
    assert!(e.choose_drawing_tool(Some(Tool::Blur)).is_none(), "nor does choosing the same shape again");
    assert!(e.begin_draw(10, 10));
    assert_eq!(e.cancel_draw().as_deref(), Some("Cancelled. Nothing was drawn."));
}

#[test]
fn a_shape_being_drawn_is_in_the_picture_until_it_is_cancelled() {
    let mut e = super::editor_state::EditorState::new(openstage_express_export::demo::demo());
    let ctx = egui::Context::default();
    let plain = e.texture(&ctx).expect("the step has a picture");
    assert_eq!(e.texture(&ctx).unwrap().id(), plain.id(), "the picture is kept while nothing changes");
    e.choose_drawing_tool(Some(Tool::Rectangle));
    assert!(e.begin_draw(50, 50));
    e.draw_to(400, 300);
    let during = e.texture(&ctx).unwrap();
    assert_ne!(during.id(), plain.id(), "the shape is drawn into the picture while it is being drawn");
    e.draw_to(500, 350);
    assert_ne!(e.texture(&ctx).unwrap().id(), during.id(), "and follows the pointer");
    assert!(e.cancel_draw().is_some());
    let after = e.texture(&ctx).unwrap();
    assert_ne!(after.id(), during.id(), "the picture is made again without the shape once it is cancelled");
    assert_eq!(e.marks().len(), openstage_express_export::demo::demo().document.guide.steps[0].annotations.len());
}

// ---- renaming and deleting guides from Home, and the Trash

use openstage_express_core::GuideFolder;

/// A guides folder holding one real guide for each title (each the example guide under that title).
fn guides_dir(titles: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for title in titles {
        let mut doc = openstage_express_export::demo::demo().document;
        doc.guide.title = title.to_string();
        drop(GuideFolder::create(dir.path(), &doc).unwrap());
    }
    dir
}

/// Where the window was asked to show a folder.
type Shown = Rc<RefCell<Vec<PathBuf>>>;

/// Home over the guides in `dir`, where the process numbers `running` are other copies of Express that are running.
fn home_over(dir: &std::path::Path, running: &'static [u32]) -> (Harness, Shown) {
    let shown: Shown = Rc::default();
    let record = Rc::clone(&shown);
    let mut h = Harness::new(Screen::Home);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app
        .with_capture(
            dir.to_path_buf(),
            super::capture::cannot_capture(),
            "the whole screen",
            Box::new(move |pid| running.contains(&pid)),
        )
        .with_system(
            dir.join("exports"),
            false,
            Box::new(|_| None),
            Box::new(move |folder| record.borrow_mut().push(folder.to_path_buf())),
        );
    h.settle();
    (h, shown)
}

fn lock_held_by(guide: &std::path::Path, pid: u32) {
    std::fs::write(guide.join("guide.lock"), format!("{{\"pid\": {pid}, \"startedAt\": \"2026-11-01T09:00:00Z\"}}"))
        .unwrap();
}

#[test]
fn a_guide_on_disk_has_rename_and_delete_buttons_named_for_it_and_the_example_has_none() {
    let h = Harness::new(Screen::Home);
    assert!(!h.has(Role::Button, "Rename How to submit an assignment"));
    assert!(!h.has(Role::Button, "Delete How to submit an assignment"), "the example is not a guide on disk");
    let dir = guides_dir(&["Alpha", "Beta"]);
    let (h, _) = home_over(dir.path(), &[]);
    for title in ["Alpha", "Beta"] {
        h.find(Role::Button, &format!("{title}, 5 steps"));
        h.find(Role::Button, &format!("Rename {title}"));
        h.find(Role::Button, &format!("Delete {title}"));
    }
    let mut h = h;
    assert!(h.usable_in_menu("Trash..."), "the Trash is in the File menu");
}

#[test]
fn renaming_opens_a_box_with_the_name_and_enter_saves_it() {
    let dir = guides_dir(&["Alpha", "Beta"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Rename Alpha");
    h.find(Role::Heading, "Rename \"Alpha\"");
    let id = h.find(Role::TextInput, "New name for Alpha");
    assert_eq!(h.node(id).value(), Some("Alpha"));
    assert_eq!(h.focused_words().as_deref(), Some("New name for Alpha"), "the keyboard is in the box");
    assert!(h.status().starts_with("Renaming Alpha."), "{}", h.status());
    h.key(Key::A, ctrl());
    h.type_text("Alpha two");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.status(), "Renamed to Alpha two.");
    assert!(!h.has(Role::TextInput, "New name for Alpha"), "the box has gone");
    h.find(Role::Button, "Alpha two, 5 steps");
    assert!(!h.has(Role::Button, "Alpha, 5 steps"));
    h.find(Role::Button, "Rename Alpha two");
    assert!(dir.path().join("Alpha.osguide").is_dir(), "the folder keeps its name, as when the editor renames a guide");
    assert!(dir.path().join("Alpha.osguide").join("guide.json").is_file());
    assert!(!dir.path().join("Alpha.osguide").join("guide.lock").exists());
}

#[test]
fn the_save_button_saves_and_cancel_and_escape_leave_the_name_alone() {
    let dir = guides_dir(&["Alpha"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Rename Alpha");
    h.key(Key::A, ctrl());
    h.type_text("Typed but not kept");
    h.invoke(Role::Button, "Cancel");
    assert_eq!(h.status(), "Cancelled. The name was not changed.");
    h.find(Role::Button, "Alpha, 5 steps");
    assert!(!h.has(Role::TextInput, "New name for Alpha"));
    h.invoke(Role::Button, "Rename Alpha");
    h.key(Key::A, ctrl());
    h.type_text("Typed but not kept either");
    h.key(Key::Escape, NO_MODS);
    assert_eq!(h.status(), "Cancelled. The name was not changed.");
    h.find(Role::Button, "Alpha, 5 steps");
    h.invoke(Role::Button, "Rename Alpha");
    h.key(Key::A, ctrl());
    h.type_text("  Saved by the button  ");
    h.invoke(Role::Button, "Save name");
    assert_eq!(h.status(), "Renamed to Saved by the button.");
    h.find(Role::Button, "Saved by the button, 5 steps");
}

#[test]
fn a_name_that_is_empty_is_refused_in_words_and_the_box_stays_to_be_fixed() {
    let dir = guides_dir(&["Alpha"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Rename Alpha");
    h.key(Key::A, ctrl());
    h.key(Key::Backspace, NO_MODS);
    h.invoke(Role::Button, "Save name");
    assert!(h.status().starts_with("Alpha was not renamed. A guide needs a name."), "{}", h.status());
    h.find(Role::TextInput, "New name for Alpha");
    h.find(Role::Button, "Alpha, 5 steps");
}

#[test]
fn a_guide_another_copy_has_open_is_not_renamed_or_moved_and_the_reason_is_said() {
    let dir = guides_dir(&["Busy"]);
    lock_held_by(&dir.path().join("Busy.osguide"), 4242);
    let (mut h, _) = home_over(dir.path(), &[4242]);
    h.invoke(Role::Button, "Rename Busy");
    h.key(Key::A, ctrl());
    h.type_text("Other");
    h.invoke(Role::Button, "Save name");
    assert!(
        h.status().contains("Busy was not renamed. It is open in another copy of Express (process 4242)"),
        "{}",
        h.status()
    );
    h.invoke(Role::Button, "Cancel");
    h.invoke(Role::Button, "Delete Busy");
    h.invoke(Role::Button, "Move to the Trash");
    assert!(
        h.status().contains("Busy was not moved. It is open in another copy of Express (process 4242)"),
        "{}",
        h.status()
    );
    h.find(Role::Button, "Busy, 5 steps");
    assert!(dir.path().join("Busy.osguide").join("guide.json").is_file());
    assert!(dir.path().join("Busy.osguide").join("guide.lock").exists(), "the other copy's lock is left alone");
}

#[test]
fn delete_asks_first_with_keep_it_ready_and_then_moves_the_guide_to_the_trash() {
    let dir = guides_dir(&["Alpha", "Beta"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Delete Alpha");
    h.find(Role::Heading, "Move \"Alpha\" to the Trash?");
    assert_eq!(h.focused_words().as_deref(), Some("Keep it"), "Enter by accident keeps the guide");
    assert!(h.status().starts_with("Move Alpha to the Trash?"), "{}", h.status());
    assert!(dir.path().join("Alpha.osguide").is_dir(), "nothing has moved yet");
    h.invoke(Role::Button, "Move to the Trash");
    assert_eq!(h.status(), "Moved Alpha to the Trash. Open the Trash to bring it back.");
    assert!(!h.has(Role::Button, "Alpha, 5 steps"));
    h.find(Role::Button, "Beta, 5 steps");
    assert!(!h.has(Role::Heading, "Move \"Alpha\" to the Trash?"), "the question has gone");
    assert!(!dir.path().join("Alpha.osguide").exists());
    assert!(dir.path().join("Trash").join("Alpha.osguide").join("guide.json").is_file(), "all of it is in the Trash");
    assert!(dir.path().join("Trash").join("Alpha.osguide").join("images").is_dir());
}

#[test]
fn keep_it_and_escape_both_leave_the_guide_where_it_is() {
    let dir = guides_dir(&["Alpha"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Delete Alpha");
    h.invoke(Role::Button, "Keep it");
    assert_eq!(h.status(), "Kept Alpha.");
    assert!(!h.has(Role::Button, "Move to the Trash"));
    h.invoke(Role::Button, "Delete Alpha");
    h.key(Key::Escape, NO_MODS);
    assert_eq!(h.status(), "Kept Alpha.");
    assert!(dir.path().join("Alpha.osguide").is_dir() && !dir.path().join("Trash").exists());
    // One question at a time: asking to delete drops a rename that was open, and the other way round.
    h.invoke(Role::Button, "Rename Alpha");
    h.invoke(Role::Button, "Delete Alpha");
    assert!(!h.has(Role::TextInput, "New name for Alpha"));
    h.find(Role::Heading, "Move \"Alpha\" to the Trash?");
    h.invoke(Role::Button, "Rename Alpha");
    assert!(!h.has(Role::Button, "Move to the Trash"));
}

#[test]
fn the_trash_lists_what_was_deleted_and_restore_brings_it_back_whole() {
    let dir = guides_dir(&["Alpha", "Beta"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    h.press("Trash...");
    assert_eq!(h.app.screen, Screen::Trash);
    h.find(Role::Heading, "Trash");
    h.find(Role::Label, "The Trash is empty.");
    assert_eq!(h.status(), "The Trash is empty.");
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
    h.invoke(Role::Button, "Delete Alpha");
    h.invoke(Role::Button, "Move to the Trash");
    h.press("Trash...");
    assert_eq!(h.status(), "The Trash has 1 guide. Restore brings one back.");
    h.find(Role::Label, "Alpha");
    h.find(Role::Button, "Restore Alpha");
    assert!(!h.has(Role::Label, "The Trash is empty."));
    h.invoke(Role::Button, "Restore Alpha");
    assert_eq!(h.status(), "Brought Alpha back to your guides.");
    h.find(Role::Label, "The Trash is empty.");
    assert!(dir.path().join("Alpha.osguide").join("guide.json").is_file());
    assert!(!dir.path().join("Trash").join("Alpha.osguide").exists());
    h.invoke(Role::Button, "Back to guides");
    h.find(Role::Button, "Alpha, 5 steps");
    h.invoke(Role::Button, "Alpha, 5 steps");
    assert_eq!(h.app.screen, Screen::Editor, "and it opens, with its steps");
}

#[test]
fn show_the_trash_folder_opens_it_or_the_guides_folder_until_something_has_been_deleted() {
    let dir = guides_dir(&["Alpha"]);
    let (mut h, shown) = home_over(dir.path(), &[]);
    h.press("Trash...");
    h.invoke(Role::Button, "Show the Trash folder");
    assert_eq!(*shown.borrow(), [dir.path().to_path_buf()], "there is no Trash folder yet");
    h.invoke(Role::Button, "Back to guides");
    h.invoke(Role::Button, "Delete Alpha");
    h.invoke(Role::Button, "Move to the Trash");
    h.press("Trash...");
    h.invoke(Role::Button, "Show the Trash folder");
    assert_eq!(shown.borrow().last(), Some(&dir.path().join("Trash")));
    assert_eq!(h.status(), "Showing the Trash folder in Explorer.");
}

#[test]
fn deleting_the_last_guide_brings_the_example_back_to_the_list() {
    let dir = guides_dir(&["Only one"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    assert!(!h.app.home.shows_example());
    h.invoke(Role::Button, "Delete Only one");
    h.invoke(Role::Button, "Move to the Trash");
    assert!(h.app.home.shows_example());
    h.find(Role::Button, "How to submit an assignment, 5 steps, example guide");
    assert!(!h.has(Role::Button, "Delete How to submit an assignment"));
}

#[test]
fn the_rename_and_delete_buttons_follow_their_guide_in_the_tab_order() {
    let dir = guides_dir(&["Alpha"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    let mut seen = Vec::new();
    for _ in 0..10 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    let card = seen.iter().position(|w| w == "Alpha, 5 steps").expect("the card is reached");
    assert_eq!(seen[card + 1], "Rename Alpha");
    assert_eq!(seen[card + 2], "Delete Alpha");
}

#[test]
fn every_control_on_home_and_the_trash_has_a_name_and_a_keyboard_route() {
    let dir = guides_dir(&["Alpha"]);
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Rename Alpha");
    for stage in 0..3 {
        for id in &h.order {
            let node = h.node(*id);
            if egui::accessibility::is_input(node.role()) {
                assert!(h.name(*id).is_some_and(|w| !w.trim().is_empty()), "unnamed {:?}\n{}", node.role(), h.dump());
                assert!(
                    node.supports_action(Action::Focus) || node.is_disabled(),
                    "{:?} {:?}",
                    node.role(),
                    h.name(*id)
                );
            }
        }
        match stage {
            0 => {
                h.invoke(Role::Button, "Cancel");
                h.invoke(Role::Button, "Delete Alpha");
            }
            1 => {
                h.invoke(Role::Button, "Keep it");
                h.invoke(Role::Button, "Delete Alpha");
                h.invoke(Role::Button, "Move to the Trash");
                h.press("Trash...");
            }
            _ => {}
        }
    }
}

// ---- choosing several steps at once

/// Ctrl held, as on Windows.
fn ctrl_held() -> Modifiers {
    Modifiers { ctrl: true, command: true, ..Modifiers::NONE }
}

fn shift_held() -> Modifiers {
    Modifiers::SHIFT
}

fn chosen(h: &Harness) -> Vec<String> {
    h.selected_rows()
}

/// Click a row with `held` down.
fn click_row_with(h: &mut Harness, held: Modifiers, row: &str) {
    h.held = held;
    h.invoke(Role::ListBoxOption, row);
    h.held = Modifiers::NONE;
}

/// The step rows of the example guide, in list order: 1, 2, 2.1, 3, a skipped one, a note, 4.
fn example_rows(h: &Harness) -> Vec<String> {
    let rows = h.rows();
    assert_eq!(rows.len(), 7, "{rows:?}");
    rows
}

#[test]
fn ctrl_click_adds_a_step_to_the_chosen_ones_and_takes_it_out_again() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    assert_eq!(chosen(&h), [rows[0].clone()]);
    click_row_with(&mut h, ctrl_held(), &rows[2]);
    click_row_with(&mut h, ctrl_held(), &rows[3]);
    assert_eq!(chosen(&h), [rows[0].clone(), rows[2].clone(), rows[3].clone()], "in the order of the list");
    assert!(h.status().starts_with("3 steps chosen."), "{}", h.status());
    assert_eq!(the_editor(&h).selected_id(), Some("step-1"), "the picture stays on the step that was chosen first");
    click_row_with(&mut h, ctrl_held(), &rows[2]);
    assert_eq!(chosen(&h), [rows[0].clone(), rows[3].clone()]);
    // Taking out the step the picture is on moves the picture to another chosen step.
    click_row_with(&mut h, ctrl_held(), &rows[0]);
    assert_eq!(chosen(&h), [rows[3].clone()]);
    assert_eq!(h.status(), rows[3], "one step left: it is said, as any step chosen is");
    h.find(Role::TextInput, "Title");
    // The last chosen step cannot be taken out: one is always chosen.
    click_row_with(&mut h, ctrl_held(), &rows[3]);
    assert_eq!(chosen(&h), [rows[3].clone()]);
}

#[test]
fn shift_click_chooses_the_run_from_where_it_started() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[1]);
    click_row_with(&mut h, shift_held(), &rows[4]);
    assert_eq!(chosen(&h), rows[1..=4].to_vec());
    assert_eq!(the_editor(&h).selected_id(), the_editor(&h).chosen_ids().last().map(String::as_str));
    // Shift+click again from the same start: the run follows, backwards too.
    click_row_with(&mut h, shift_held(), &rows[0]);
    assert_eq!(chosen(&h), rows[0..=1].to_vec(), "from the first-chosen step up to this one");
    // A plain click chooses just that step again.
    h.invoke(Role::ListBoxOption, &rows[5]);
    assert_eq!(chosen(&h), [rows[5].clone()]);
    // Ctrl+click starts a new run from the step clicked.
    click_row_with(&mut h, ctrl_held(), &rows[2]);
    click_row_with(&mut h, shift_held(), &rows[3]);
    assert_eq!(
        chosen(&h),
        rows[2..=3].to_vec(),
        "the run starts at the Ctrl+clicked step, and the steps before it are let go"
    );
}

#[test]
fn shift_up_and_down_lengthen_and_shorten_a_run_and_ctrl_a_chooses_every_step() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.focus_on(Role::ListBoxOption, &rows[0]);
    h.key(Key::ArrowDown, Modifiers::SHIFT);
    h.key(Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(chosen(&h), rows[0..=2].to_vec());
    assert_eq!(h.focused_words().as_deref(), Some(rows[2].as_str()), "the keyboard goes with the end of the run");
    h.key(Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(chosen(&h), rows[0..=1].to_vec(), "Shift+Up shortens it again");
    // A plain Down chooses just the next step.
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(chosen(&h), [rows[2].clone()]);
    // At the ends nothing more happens.
    h.focus_on(Role::ListBoxOption, &rows[2]);
    h.key(Key::A, ctrl());
    assert_eq!(chosen(&h).len(), 7);
    assert!(h.status().starts_with("All 7 steps chosen."), "{}", h.status());
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(chosen(&h).len(), 1, "a plain arrow goes back to one step");
}

#[test]
fn shift_up_on_the_first_step_and_shift_down_on_the_last_choose_nothing_more() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.focus_on(Role::ListBoxOption, &rows[0]);
    h.key(Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(chosen(&h), [rows[0].clone()]);
    h.invoke(Role::ListBoxOption, &rows[6]);
    h.focus_on(Role::ListBoxOption, &rows[6]);
    h.key(Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(chosen(&h), [rows[6].clone()]);
}

#[test]
fn the_choose_all_button_is_a_way_to_choose_several_without_keys_or_the_mouse() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.press("Choose all steps");
    assert_eq!(chosen(&h), rows);
    assert!(!h.usable_in_menu("Choose all steps"), "everything is chosen already");
    h.find(Role::Heading, "Several steps chosen");
    h.find(Role::Label, "7 steps are chosen:");
    h.invoke(Role::Button, "Choose just one step: 1. Click \"Assignments\"");
    assert_eq!(chosen(&h), [rows[0].clone()]);
    assert_eq!(h.focused_words().as_deref(), Some(rows[0].as_str()), "the keyboard is back on the list");
    assert!(h.usable_in_menu("Choose all steps"));
}

#[test]
fn with_several_chosen_the_details_of_one_step_give_way_to_what_can_be_done_to_all() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.find(Role::TextInput, "Title");
    click_row_with(&mut h, shift_held(), &rows[1]);
    assert!(!h.has(Role::TextInput, "Title"), "one step's title box is not shown over two steps");
    assert!(!h.has(Role::CheckBox, "Skip in export"));
    h.find(Role::Heading, "Several steps chosen");
    h.find(Role::Label, "2 steps are chosen:");
    h.find(Role::Label, &rows[0]);
    h.find(Role::Label, &rows[1]);
    for words in ["Skip these steps in export", "Delete these steps"] {
        assert!(!h.node(h.find(Role::Button, words)).is_disabled(), "{words}");
    }
    assert!(h.node(h.find(Role::Button, "Put these steps back in export")).is_disabled(), "none is skipped");
    assert!(
        h.usable_in_menu("Duplicate step"),
        "the menus' Duplicate step works on every chosen step, as Duplicate these steps does"
    );
    // The guide's own title box stays.
    h.find(Role::TextInput, "Guide title");
}

#[test]
fn skipping_several_steps_is_one_change_and_one_undo_and_the_buttons_follow_what_is_skipped() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[0]);
    click_row_with(&mut h, shift_held(), &rows[1]);
    h.invoke(Role::Button, "Skip these steps in export");
    assert_eq!(h.status(), "2 steps will be left out of exports. Undo brings them back.");
    let after = h.rows();
    assert!(after[0].ends_with("(skipped)") && after[1].ends_with("(skipped)"), "{after:?}");
    assert!(after[2].ends_with("(skipped)"), "the step inside a skipped step is left out with it: {after:?}");
    assert!(h.node(h.find(Role::Button, "Skip these steps in export")).is_disabled(), "all of them are skipped now");
    assert!(!h.node(h.find(Role::Button, "Put these steps back in export")).is_disabled());
    h.invoke(Role::Button, "Put these steps back in export");
    assert_eq!(h.status(), "2 steps will be in exports.");
    assert!(!h.rows()[0].ends_with("(skipped)"));
    // Both are enabled when the chosen steps are a mixture.
    h.invoke(Role::ListBoxOption, &rows[3]);
    click_row_with(&mut h, shift_held(), &rows[4]);
    assert!(!h.node(h.find(Role::Button, "Skip these steps in export")).is_disabled());
    assert!(!h.node(h.find(Role::Button, "Put these steps back in export")).is_disabled());
    // One undo takes back the whole of a skip.
    h.invoke(Role::Button, "Skip these steps in export");
    let skipped_now = h.rows().iter().filter(|r| r.ends_with("(skipped)")).count();
    assert!(skipped_now >= 2);
    h.invoke(Role::Button, "Undo");
    let skipped_after_undo = h.rows().iter().filter(|r| r.ends_with("(skipped)")).count();
    assert_eq!(skipped_after_undo, 1, "only the step that was skipped before is still skipped: {:?}", h.rows());
}

#[test]
fn deleting_several_steps_is_one_change_and_one_undo_and_the_keyboard_goes_to_the_next_step() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[1]);
    click_row_with(&mut h, shift_held(), &rows[3]);
    assert_eq!(chosen(&h).len(), 3);
    h.invoke(Role::Button, "Delete these steps");
    assert_eq!(h.status(), "Deleted 3 steps. Undo brings them back.");
    let left = h.rows();
    assert_eq!(left.len(), 4, "{left:?}");
    assert_eq!(chosen(&h), [rows[4].clone()], "the step after the last one deleted is chosen");
    h.find(Role::TextInput, "Title");
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.rows(), rows, "one undo brings all three back, in their places");
}

#[test]
fn deleting_the_last_steps_leaves_the_step_before_and_the_delete_key_deletes_every_chosen_step() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[5]);
    click_row_with(&mut h, shift_held(), &rows[6]);
    h.key(Key::Delete, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(h.status(), "Deleted 2 steps. Undo brings them back.");
    assert_eq!(h.rows().len(), 5);
    assert_eq!(chosen(&h), [rows[4].clone()], "nothing was left after them, so the one before is chosen");
    // With one step chosen the same key deletes that one, as before.
    h.key(Key::Delete, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(h.status().starts_with("Deleted "), "{}", h.status());
    assert_eq!(h.rows().len(), 4);
}

#[test]
fn alt_up_and_alt_down_move_all_the_chosen_steps_together_and_one_undo_takes_each_move_back() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[0]);
    click_row_with(&mut h, shift_held(), &rows[1]);
    h.key(Key::ArrowDown, Modifiers::ALT);
    assert_eq!(h.status(), "Moved 2 steps down.");
    let moved = h.rows();
    assert_eq!(
        moved,
        [
            "1. Select \"Course\"",
            "2. Click \"Assignments\"",
            "3. Click \"New assignment\"",
            "3.1. Type \"Week 3 reflection\"",
            "Click \"Debug\" (skipped)",
            "Note: Tip",
            "4. Click \"Submit\"",
        ],
        "the two steps passed the step below them, as a block, and 3.1 went with its parent"
    );
    assert_eq!(chosen(&h).len(), 2, "and the choice is kept");
    h.key(Key::ArrowUp, Modifiers::ALT);
    assert_eq!(h.status(), "Moved 2 steps up.");
    assert_eq!(h.rows(), rows);
    h.key(Key::ArrowUp, Modifiers::ALT);
    assert_eq!(h.status(), "Cannot move these steps up any further.");
    assert_eq!(h.rows(), rows, "they are first already");
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.rows(), moved, "the failed move left nothing to undo; this undoes the move up");
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.rows(), rows);
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled());
}

#[test]
fn the_buttons_for_several_chosen_steps_move_and_copy_them_and_keep_the_keyboard_on_the_button() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[3]);
    click_row_with(&mut h, shift_held(), &rows[4]);
    for words in ["Move these steps up", "Move these steps down", "Duplicate these steps", "Delete these steps"] {
        assert!(!h.node(h.find(Role::Button, words)).is_disabled(), "{words}");
    }
    h.invoke(Role::Button, "Move these steps down");
    assert_eq!(h.status(), "Moved 2 steps down.");
    assert_eq!(
        h.rows()[3..6],
        [rows[5].clone(), rows[3].clone(), rows[4].clone()][..],
        "past the note: {:?}",
        h.rows()
    );
    h.invoke(Role::Button, "Move these steps down");
    assert_eq!(h.status(), "Moved 2 steps down.", "and then past the last step");
    // With the keyboard on the button, a press at the end says so and leaves the keyboard where it is.
    h.focus_on(Role::Button, "Move these steps down");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.status(), "Cannot move these steps down any further.", "they are last");
    assert_eq!(h.focused_words().as_deref(), Some("Move these steps down"), "the keyboard stays on the button");
    h.invoke(Role::Button, "Move these steps up");
    h.invoke(Role::Button, "Move these steps up");
    assert_eq!(h.rows(), rows);
    // Copying puts the copies after the pair, chooses them, and one undo takes them all away.
    h.focus_on(Role::Button, "Duplicate these steps");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.status(), "Duplicated 2 steps. The copies are chosen. Undo takes them all away.");
    assert_eq!(h.rows().len(), 9);
    assert_eq!(h.rows()[3..5], [rows[3].clone(), rows[4].clone()][..], "the originals are where they were");
    assert_eq!(
        chosen(&h),
        ["4. Select \"Course\"", "Click \"Debug\" (skipped)"],
        "the copies are chosen: {:?}",
        h.rows()
    );
    assert_eq!(h.focused_words().as_deref(), Some("Duplicate these steps"));
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.rows(), rows, "one undo takes both copies away");
}

#[test]
fn steps_that_are_apart_each_move_and_a_family_chosen_whole_is_copied_once() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[0]);
    click_row_with(&mut h, ctrl_held(), &rows[3]);
    h.invoke(Role::Button, "Move these steps up");
    assert_eq!(h.status(), "Moved 2 steps up.", "the first stays, the other moves");
    assert_eq!(h.rows()[0], "1. Click \"Assignments\"");
    assert_eq!(h.rows()[1], "2. Select \"Course\"");
    h.invoke(Role::Button, "Undo");
    // A step chosen with its own substep: the copy carries its own substep, so there is one copy, not two.
    h.invoke(Role::ListBoxOption, &rows[1]);
    click_row_with(&mut h, shift_held(), &rows[2]);
    h.invoke(Role::Button, "Duplicate these steps");
    assert_eq!(h.status(), "Duplicated 1 step. The copies are chosen. Undo takes them all away.");
    assert_eq!(h.rows().len(), 9, "the step and its substep came again once");
}

#[test]
fn a_single_step_has_move_buttons_that_do_what_alt_up_and_alt_down_do() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::Button, "Move step up");
    assert_eq!(h.status(), "Cannot move up any further.");
    assert_eq!(h.rows(), rows);
    h.invoke(Role::Button, "Move step down");
    assert_eq!(h.status(), "Moved down. Now 2. Click \"Assignments\".");
    assert_eq!(
        h.rows()[2],
        "2. Click \"Assignments\"",
        "it passed the step below it and that step's substep: {:?}",
        h.rows()
    );
    h.focus_on(Role::Button, "Move step up");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.rows(), rows);
    assert_eq!(h.focused_words().as_deref(), Some("Move step up"), "the keyboard stays on the button");
    // They give way to the buttons for several when several are chosen.
    h.press("Choose all steps");
    assert!(!h.has(Role::Button, "Move step up") && h.has(Role::Button, "Move these steps up"));
}

#[test]
fn adding_a_step_or_undoing_goes_back_to_one_chosen_step() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.press("Choose all steps");
    h.invoke(Role::Button, "Add a step");
    assert_eq!(chosen(&h).len(), 1, "only the new step is chosen");
    assert_eq!(h.rows().len(), 8);
    h.press("Choose all steps");
    h.invoke(Role::Button, "Undo");
    assert_eq!(chosen(&h).len(), 1);
    assert_eq!(h.rows(), rows);
}

#[test]
fn with_several_steps_chosen_the_mouse_does_not_pick_up_a_mark() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    let at = picture_mapper(&h);
    let mark = the_editor(&h).marks()[0].clone();
    let (mx, my) = (mark.x, mark.y);
    // With one step chosen, pressing on its mark picks it up.
    press_and_move(&mut h, at(mx, my), at(mx + 5, my + 5));
    assert!(the_editor(&h).is_dragging(), "a mark is picked up when one step is chosen");
    let_go(&mut h, at(mx + 5, my + 5));
    // Ctrl+click adds a second step and leaves the picture on the first, whose mark this is.
    click_row_with(&mut h, ctrl_held(), &rows[1]);
    assert_eq!(the_editor(&h).selected_id(), Some("step-1"));
    assert_eq!(the_editor(&h).chosen_count(), 2);
    let at = picture_mapper(&h);
    press_and_move(&mut h, at(mx, my), at(mx + 5, my + 5));
    assert!(!the_editor(&h).is_dragging(), "the picture is only shown when several steps are chosen");
    let_go(&mut h, at(mx + 5, my + 5));
}

#[test]
fn the_steps_list_is_still_one_stop_for_the_tab_key_and_every_control_has_a_name() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Choose all steps");
    let mut stops = Vec::new();
    for _ in 0..8 {
        h.key(Key::Tab, NO_MODS);
        stops.push(h.focused_words().unwrap_or_default());
    }
    let in_the_list =
        stops.iter().filter(|w| w.starts_with("1. ") || w.starts_with("2. ") || w.starts_with("3. ")).count();
    assert!(in_the_list <= 1, "the list is a single stop even with every step chosen: {stops:?}");
    for id in &h.order {
        let node = h.node(*id);
        if egui::accessibility::is_input(node.role()) {
            assert!(h.name(*id).is_some_and(|w| !w.trim().is_empty()), "unnamed {:?}\n{}", node.role(), h.dump());
        }
    }
}

#[test]
fn which_step_a_run_starts_from_follows_the_last_plain_choice_or_ctrl_click() {
    let mut e = super::editor_state::EditorState::new(openstage_express_export::demo::demo());
    let ids: Vec<String> = e.rows().into_iter().map(|r| r.id).collect();
    e.select(&ids[1]);
    assert_eq!(e.chosen_ids(), [ids[1].clone()]);
    e.choose_run_to(&ids[3]);
    assert_eq!(e.chosen_ids(), ids[1..=3].to_vec());
    assert_eq!(e.selected_id(), Some(ids[3].as_str()), "the end that moved is the selected one");
    // Back past the start: the run is from the start to the new end, whichever side.
    e.choose_run_to(&ids[0]);
    assert_eq!(e.chosen_ids(), ids[0..=1].to_vec());
    // Ctrl+click moves the start.
    e.toggle_chosen(&ids[5]);
    e.choose_run_to(&ids[6]);
    assert_eq!(e.chosen_ids(), ids[5..=6].to_vec());
    assert!(e.is_chosen(&ids[5]) && !e.is_chosen(&ids[0]));
    assert_eq!(e.chosen_count(), 2);
    // A step that is not there changes nothing.
    assert!(e.toggle_chosen("step-99").is_none());
    assert!(e.choose_run_to("step-99").is_none());
    assert_eq!(e.chosen_count(), 2);
    // Doing a bulk change to one chosen step is the ordinary single change.
    e.select(&ids[2]);
    assert!(e.skip_chosen(true).is_none(), "one step is not several");
}

// ---- sorting the guides on Home

/// A guides folder with one real guide for each title, each saying it was last changed at the time given.
fn guides_dir_dated(guides: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = guides_dir(&guides.iter().map(|(title, _)| *title).collect::<Vec<_>>());
    for (title, updated) in guides {
        let file = dir.path().join(format!("{title}.osguide")).join("guide.json");
        let mut json: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        json["updatedAt"] = serde_json::Value::String(updated.to_string());
        std::fs::write(&file, serde_json::to_vec_pretty(&json).unwrap()).unwrap();
    }
    dir
}

/// The guides in the order Home shows them (the cards, from the top).
fn card_order(h: &Harness) -> Vec<String> {
    h.order
        .iter()
        .filter(|id| h.node(**id).role() == Role::Button)
        .filter_map(|id| h.name(*id))
        .filter_map(|name| name.strip_suffix(", 5 steps").map(str::to_string))
        .collect()
}

/// Banana is the newest, Apple the oldest, and cherry is between; so each order gives a different list.
fn three_guides() -> tempfile::TempDir {
    guides_dir_dated(&[
        ("banana", "2026-01-03T10:00:00Z"),
        ("Apple", "2026-01-01T10:00:00Z"),
        ("cherry", "2026-01-02T10:00:00Z"),
    ])
}

#[test]
fn the_sort_button_is_there_when_there_are_two_or_more_guides_and_says_what_it_does() {
    let h = Harness::new(Screen::Home);
    assert!(h.pressable_named("Sort: newest first. Press to change the order.").is_empty(), "the example is one guide");
    let dir = guides_dir(&["Only"]);
    let (h, _) = home_over(dir.path(), &[]);
    assert!(h.pressable_named("Sort: newest first. Press to change the order.").is_empty(), "one guide has no order");
    let dir = three_guides();
    let (h, _) = home_over(dir.path(), &[]);
    h.find(Role::Button, "Sort: newest first. Press to change the order.");
}

#[test]
fn each_press_goes_to_the_next_order_says_so_and_the_cards_follow() {
    let dir = three_guides();
    let (mut h, _) = home_over(dir.path(), &[]);
    assert_eq!(card_order(&h), ["banana", "cherry", "Apple"], "newest first to begin with");
    h.invoke(Role::Button, "Sort: newest first. Press to change the order.");
    assert_eq!(h.status(), "Sorted by oldest first.");
    assert_eq!(card_order(&h), ["Apple", "cherry", "banana"]);
    h.invoke(Role::Button, "Sort: oldest first. Press to change the order.");
    assert_eq!(h.status(), "Sorted by name, A to Z.");
    assert_eq!(card_order(&h), ["Apple", "banana", "cherry"], "capitals do not matter: Apple is before banana");
    h.invoke(Role::Button, "Sort: name, A to Z. Press to change the order.");
    assert_eq!(h.status(), "Sorted by name, Z to A.");
    assert_eq!(card_order(&h), ["cherry", "banana", "Apple"]);
    h.invoke(Role::Button, "Sort: name, Z to A. Press to change the order.");
    assert_eq!(h.status(), "Sorted by newest first.");
    assert_eq!(card_order(&h), ["banana", "cherry", "Apple"], "and round again");
}

#[test]
fn the_order_is_remembered_in_the_settings_and_used_when_the_program_opens() {
    let dir = three_guides();
    let settings_dir = tempfile::tempdir().unwrap();
    let path = settings_dir.path().join("settings.json");
    let (mut h, _) = home_over(dir.path(), &[]);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_settings(AppSettings::default(), Some(path.clone()), None);
    h.settle();
    h.invoke(Role::Button, "Sort: newest first. Press to change the order.");
    h.invoke(Role::Button, "Sort: oldest first. Press to change the order.");
    assert_eq!(crate::settings::load(&path).0.home_sort, crate::settings::HomeSort::NameAz);
    // A new run: the guides are looked at first, and then the settings are given, as the program does.
    let (mut again, _) = home_over(dir.path(), &[]);
    assert_eq!(card_order(&again), ["banana", "cherry", "Apple"], "before the settings are known, the usual order");
    let (settings, note) = crate::settings::load(&path);
    assert!(note.is_none());
    let app = std::mem::replace(&mut again.app, App::new(Screen::Home));
    again.app = app.with_settings(settings, Some(path), None);
    again.settle();
    assert_eq!(card_order(&again), ["Apple", "banana", "cherry"]);
    again.find(Role::Button, "Sort: name, A to Z. Press to change the order.");
}

#[test]
fn searching_keeps_the_order_and_a_renamed_guide_moves_to_where_its_new_time_puts_it() {
    let dir = three_guides();
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Sort: newest first. Press to change the order.");
    h.invoke(Role::Button, "Sort: oldest first. Press to change the order.");
    h.invoke(Role::Button, "Sort: name, A to Z. Press to change the order.");
    assert_eq!(card_order(&h), ["cherry", "banana", "Apple"]);
    h.focus_on(Role::TextInput, "Search");
    h.type_text("an");
    assert_eq!(card_order(&h), ["banana"]);
    h.key(Key::A, ctrl());
    h.key(Key::Backspace, NO_MODS);
    assert_eq!(card_order(&h), ["cherry", "banana", "Apple"]);
    // Renaming changes when the guide was last changed: under name order it goes by its new name.
    h.invoke(Role::Button, "Rename Apple");
    h.key(Key::A, ctrl());
    h.type_text("Zebra");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(card_order(&h), ["Zebra", "cherry", "banana"], "Z to A, so Zebra is first");
    h.invoke(Role::Button, "Sort: name, Z to A. Press to change the order.");
    assert_eq!(
        card_order(&h),
        ["Zebra", "banana", "cherry"],
        "newest first: Zebra was just changed, then banana, then cherry"
    );
}

#[test]
fn a_restored_guide_takes_its_place_in_the_order_and_an_empty_list_keeps_the_choice() {
    let dir = three_guides();
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Sort: newest first. Press to change the order.");
    h.invoke(Role::Button, "Sort: oldest first. Press to change the order.");
    assert_eq!(card_order(&h), ["Apple", "banana", "cherry"]);
    h.invoke(Role::Button, "Delete banana");
    h.invoke(Role::Button, "Move to the Trash");
    assert_eq!(card_order(&h), ["Apple", "cherry"]);
    h.press("Trash...");
    h.invoke(Role::Button, "Restore banana");
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(card_order(&h), ["Apple", "banana", "cherry"], "back between the two, by name");
    for title in ["Apple", "banana", "cherry"] {
        h.invoke(Role::Button, &format!("Delete {title}"));
        h.invoke(Role::Button, "Move to the Trash");
    }
    assert!(h.app.home.shows_example());
    assert_eq!(h.app.home.sort, crate::settings::HomeSort::NameAz, "the choice is not lost when the list is empty");
    h.press("Trash...");
    h.invoke(Role::Button, "Restore cherry");
    h.invoke(Role::Button, "Restore banana");
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(card_order(&h), ["banana", "cherry"], "and is used again when guides come back");
}

#[test]
fn the_sort_button_is_one_tab_stop_before_the_first_card() {
    let dir = three_guides();
    let (mut h, _) = home_over(dir.path(), &[]);
    let mut seen = Vec::new();
    for _ in 0..9 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    let sort = seen.iter().position(|w| w.starts_with("Sort: ")).expect("the sort button is reached");
    assert_eq!(seen[sort - 1], "Search", "right after the search box");
    assert_eq!(seen[sort + 1], "banana, 5 steps", "then the first card");
}

// ---- deleted steps: the list, and putting them back

/// The Deleted steps button in the steps list, if it is there (its name has the count in it).
fn deleted_button(h: &Harness) -> Option<String> {
    h.order
        .iter()
        .filter(|id| h.node(**id).role() == Role::Button)
        .filter_map(|id| h.name(*id))
        .find(|name| name.starts_with("Deleted steps ("))
}

/// The Restore buttons on the Deleted steps screen, as a screen reader names them.
fn restore_buttons(h: &Harness) -> Vec<String> {
    h.order
        .iter()
        .filter(|id| h.node(**id).role() == Role::Button)
        .filter_map(|id| h.name(*id))
        .filter(|name| name.starts_with("Restore ") && !name.starts_with("Restore all"))
        .collect()
}

#[test]
fn a_guide_that_has_lost_nothing_has_no_deleted_steps_button_and_the_first_delete_brings_it() {
    let mut h = Harness::new(Screen::Editor);
    assert_eq!(deleted_button(&h), None);
    h.press("Delete step");
    assert_eq!(deleted_button(&h).as_deref(), Some("Deleted steps (1)"));
    h.invoke(Role::Button, "Undo");
    assert_eq!(deleted_button(&h), None, "undo brought the step back, so nothing is deleted");
}

#[test]
fn the_delete_step_button_deletes_the_chosen_step_and_leaves_the_keyboard_on_the_list() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Delete step");
    assert!(h.status().starts_with("Deleted 1. Click \"Assignments\". Undo brings it back"), "{}", h.status());
    assert_eq!(h.rows().len(), 6);
    assert_eq!(chosen(&h), ["1. Click \"New assignment\""], "the step that took its place is chosen");
    assert_eq!(h.focused_words().as_deref(), Some("1. Click \"New assignment\""), "and has the keyboard");
    // With several steps chosen the menus' Delete step deletes them all (as Ctrl+Shift+Delete and Delete these steps do).
    h.press("Choose all steps");
    assert!(h.usable_in_menu("Delete step"));
}

#[test]
fn the_deleted_steps_screen_lists_each_step_with_a_restore_button_named_for_it() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Delete step");
    h.press("Delete step");
    assert_eq!(deleted_button(&h).as_deref(), Some("Deleted steps (2)"));
    h.invoke(Role::Button, "Deleted steps (2)");
    assert_eq!(h.app.screen, Screen::DeletedSteps);
    assert_eq!(h.status(), "Deleted steps. 2 can be put back. Restore puts a step back where it was.");
    assert_eq!(h.node(h.find(Role::Heading, "Deleted steps")).level(), Some(1));
    h.find(Role::Button, "Back to the steps");
    h.find(Role::Button, "Restore all 2 steps");
    let mut buttons = restore_buttons(&h);
    buttons.sort();
    assert_eq!(buttons, ["Restore Click \"Assignments\"", "Restore Click \"New assignment\""]);
    assert!(!h.has(Role::Label, "No steps are deleted."));
}

#[test]
fn restoring_puts_the_step_back_where_it_was_says_so_and_moves_the_keyboard_on() {
    // The example guide with its second step and its note deleted. The second step had a substep, which moved up when it was deleted
    // and stays where it is.
    let mut h = Harness::new(Screen::DeletedSteps);
    assert_eq!(restore_buttons(&h).len(), 2);
    h.invoke(Role::Button, "Restore Note: Tip");
    assert_eq!(h.status(), "Restored Note: Tip. Undo deletes it again.");
    assert_eq!(restore_buttons(&h), ["Restore Click \"New assignment\""]);
    assert!(!h.has(Role::Button, "Restore all 1 step"), "one step needs no Restore all");
    assert_eq!(
        h.focused_words().as_deref(),
        Some("Restore Click \"New assignment\""),
        "the button that was pressed is gone, so the keyboard goes to the one that is left"
    );
    h.invoke(Role::Button, "Restore Click \"New assignment\"");
    assert_eq!(h.status(), "Restored 2. Click \"New assignment\". Undo deletes it again.");
    h.find(Role::Label, "No steps are deleted.");
    assert_eq!(
        h.focused_words().as_deref(),
        Some("Back to the steps"),
        "nothing is left, so the keyboard goes to Back"
    );
    h.invoke(Role::Button, "Back to the steps");
    assert_eq!(h.app.screen, Screen::Editor);
    assert_eq!(h.status(), "Back at the guide.");
    assert_eq!(
        h.rows(),
        [
            "1. Click \"Assignments\"",
            "2. Click \"New assignment\"",
            "3. Type \"Week 3 reflection\"",
            "4. Select \"Course\"",
            "Click \"Debug\" (skipped)",
            "Note: Tip",
            "5. Click \"Submit\"",
        ],
        "both are where they were; the substep stays at the top level"
    );
    assert_eq!(chosen(&h), ["2. Click \"New assignment\""], "the step put back last is the chosen one");
    assert_eq!(h.focused_words().as_deref(), Some("2. Click \"New assignment\""), "and has the keyboard");
    assert_eq!(deleted_button(&h), None);
}

#[test]
fn restore_all_puts_every_step_back_in_its_old_place_as_one_change_and_one_undo_takes_them_away() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.invoke(Role::ListBoxOption, &rows[3]);
    click_row_with(&mut h, shift_held(), &rows[5]);
    h.invoke(Role::Button, "Delete these steps");
    assert_eq!(h.rows().len(), 4);
    h.invoke(Role::Button, "Deleted steps (3)");
    h.invoke(Role::Button, "Restore all 3 steps");
    assert_eq!(h.status(), "Restored 3 steps. Undo deletes them again.");
    h.find(Role::Label, "No steps are deleted.");
    assert_eq!(h.focused_words().as_deref(), Some("Back to the steps"));
    h.invoke(Role::Button, "Back to the steps");
    assert_eq!(h.rows(), rows, "three steps that were next to each other come back in the same order");
    assert_eq!(chosen(&h), [rows[3].clone()], "the first of them is the chosen one");
    h.invoke(Role::Button, "Undo");
    assert_eq!(h.rows().len(), 4, "one undo takes all three away again");
    assert_eq!(deleted_button(&h).as_deref(), Some("Deleted steps (3)"));
    h.invoke(Role::Button, "Redo");
    assert_eq!(h.rows(), rows);
}

#[test]
fn leaving_the_deleted_steps_screen_without_restoring_changes_nothing() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Delete step");
    let rows = h.rows();
    h.invoke(Role::Button, "Deleted steps (1)");
    h.invoke(Role::Button, "Back to the steps");
    assert_eq!(h.app.screen, Screen::Editor);
    assert_eq!(h.rows(), rows);
    assert_eq!(deleted_button(&h).as_deref(), Some("Deleted steps (1)"), "it is still there to bring back");
    assert_eq!(h.focused_words().as_deref(), Some(rows[0].as_str()), "the keyboard is back on the list");
}

#[test]
fn the_deleted_steps_screen_with_no_guide_open_goes_home() {
    let mut h = Harness::new(Screen::DeletedSteps);
    h.app.editor = None;
    h.settle();
    assert_eq!(h.app.screen, Screen::Home);
}

#[test]
fn tab_on_the_deleted_steps_screen_goes_to_back_then_restore_all_then_each_restore() {
    let mut h = Harness::new(Screen::DeletedSteps);
    let mut seen = Vec::new();
    for _ in 0..6 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    // After the navy bar's Search and the menu bar, which every screen has.
    assert_eq!(&seen[..4], ["Search for a command", "File", "Back to the steps", "Restore all 2 steps"], "{seen:?}");
    let mut restores = seen[4..].to_vec();
    restores.sort();
    assert_eq!(restores, ["Restore Click \"New assignment\"", "Restore Note: Tip"], "{seen:?}");
    h.key(Key::Tab, NO_MODS);
    assert_ne!(h.focused_words().as_deref(), Some("Restore Note: Tip"), "Tab goes on round");
}

#[test]
fn the_deleted_steps_button_is_one_more_tab_stop_after_choose_all_steps() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Delete step");
    // The keyboard is on the list after the delete; go once round the window from there.
    let mut seen = vec![h.focused_words().unwrap_or_default()];
    for _ in 0..40 {
        h.key(Key::Tab, NO_MODS);
        let words = h.focused_words().unwrap_or_default();
        if words == seen[0] {
            break;
        }
        seen.push(words);
    }
    assert_eq!(seen[0], "1. Click \"New assignment\"");
    assert_eq!(seen[1], "Deleted steps (1)", "one more stop, right after the list: {seen:?}");
    assert_eq!(seen[2], "Guide", "then the details: {seen:?}");
    // Round the window and back to the list: the pane's Add and "..." (which holds Duplicate, Delete and Choose all steps) come
    // just before it.
    assert_eq!(&seen[seen.len() - 2..], ["Add a step", "More for the steps"], "{seen:?}");
}

/// A real guide folder named `title` in `parent`, with a plain picture file for every step that has one.
fn guide_with_pictures(parent: &std::path::Path, title: &str) -> std::path::PathBuf {
    let mut doc = openstage_express_export::demo::demo().document;
    doc.guide.title = title.to_string();
    let folder = GuideFolder::create(parent, &doc).unwrap();
    for (n, image) in doc.guide.steps.iter().filter_map(|s| s.image.as_ref()).enumerate() {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, image.width, image.height);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            // A grey of its own for each picture, so one cannot be mistaken for another.
            writer
                .write_image_data(&vec![(60 + 20 * n) as u8; image.width as usize * image.height as usize * 3])
                .unwrap();
        }
        std::fs::write(folder.path().join(&image.file), bytes).unwrap();
    }
    let path = folder.path().to_path_buf();
    drop(folder);
    path
}

/// The ids of the steps saved in a guide folder, in order, and how many are in its trash.
fn saved_steps(guide: &std::path::Path) -> (Vec<String>, usize) {
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(guide.join(name)).unwrap()).unwrap()
    };
    let steps =
        read("guide.json")["steps"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
    let trashed = std::fs::read(guide.join("trash/trash.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .map_or(0, |v| v["entries"].as_array().map_or(0, Vec::len));
    (steps, trashed)
}

#[test]
fn a_deleted_step_and_its_picture_are_kept_in_the_guides_trash_on_disk_and_restoring_moves_them_back() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    assert_eq!(h.app.screen, Screen::Editor);
    let (before, none) = saved_steps(&guide);
    assert_eq!((before.len(), none), (7, 0));
    let picture = guide.join("images/step-0001.png");
    assert!(picture.is_file());

    h.press("Delete step");
    let (after_delete, kept) = saved_steps(&guide);
    assert_eq!((after_delete.len(), kept), (6, 1), "the guide on disk no longer has the step, and its trash has it");
    assert!(!picture.exists(), "the picture left images");
    assert!(guide.join("trash/step-0001.png").is_file(), "and is kept in the guide's trash");

    h.invoke(Role::Button, "Deleted steps (1)");
    h.invoke(Role::Button, "Restore Click \"Assignments\"");
    let (after_restore, kept) = saved_steps(&guide);
    assert_eq!((after_restore, kept), (before, 0), "the same steps in the same order, and nothing in the trash");
    assert!(picture.is_file(), "the picture is back in images");
    assert!(!guide.join("trash/step-0001.png").exists());
}

#[test]
fn a_step_deleted_in_one_visit_can_be_restored_in_the_next_one() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    h.press("Delete step");
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
    h.invoke(Role::Button, "Alpha, 4 steps");
    assert_eq!(deleted_button(&h).as_deref(), Some("Deleted steps (1)"), "the deleted step was kept with the guide");
    assert!(
        h.node(h.find(Role::Button, "Undo")).is_disabled(),
        "there is no undo in a new visit, but the list still works"
    );
    h.invoke(Role::Button, "Deleted steps (1)");
    h.invoke(Role::Button, "Restore Click \"Assignments\"");
    h.invoke(Role::Button, "Back to the steps");
    assert_eq!(h.rows().len(), 7);
    assert_eq!(h.rows()[0], "1. Click \"Assignments\"");
    assert!(guide.join("images/step-0001.png").is_file());
}

#[test]
fn the_dev_switches_for_the_deleted_steps_are_read() {
    use super::DevOptions;
    let words = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let options = DevOptions::parse(&words(&["--screen", "deleted"])).unwrap();
    assert_eq!(options.screen, Some(Screen::DeletedSteps));
    let options = DevOptions::parse(&words(&["--screen", "editor", "--delete-steps"])).unwrap();
    assert!(options.delete_steps);
    let mut app = App::new(Screen::Editor);
    assert_eq!(app.editor.as_ref().unwrap().deleted_count(), 0, "the example guide starts with nothing deleted");
    app.delete_demo_steps();
    assert_eq!(app.editor.as_ref().unwrap().deleted_count(), 2);
}

#[test]
fn restoring_the_last_button_of_several_leaves_the_keyboard_on_the_new_last_one() {
    let mut h = Harness::new(Screen::Editor);
    for _ in 0..3 {
        h.press("Delete step");
    }
    h.invoke(Role::Button, "Deleted steps (3)");
    let buttons = restore_buttons(&h);
    assert_eq!(buttons.len(), 3, "{buttons:?}");
    h.invoke(Role::Button, &buttons[2]);
    let left = restore_buttons(&h);
    assert_eq!(left.len(), 2);
    assert_eq!(
        h.focused_words().as_deref(),
        Some(left[1].as_str()),
        "the one pressed was last, so the keyboard goes to the new last one"
    );
}

// ---- emptying the trash of deleted steps (the one thing that cannot be undone)

/// The names of the PNG files in a folder, sorted.
fn pngs_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    names.retain(|n| n.ends_with(".png"));
    names.sort();
    names
}

#[test]
fn empty_the_trash_asks_first_with_keep_them_ready_and_deletes_nothing_until_told() {
    let mut h = Harness::new(Screen::DeletedSteps);
    h.invoke(Role::Button, "Empty the trash");
    assert!(h.status().starts_with("Empty the trash for good? This deletes 2 steps for good"), "{}", h.status());
    assert_eq!(h.node(h.find(Role::Heading, "Empty the trash for good?")).level(), Some(2));
    assert_eq!(h.focused_words().as_deref(), Some("Keep them"), "Enter by accident keeps the steps");
    h.find(Role::Button, "Empty the trash for good");
    assert!(restore_buttons(&h).is_empty() && !h.has(Role::Button, "Restore all 2 steps"), "one question at a time");
    assert_eq!(h.app.editor.as_ref().unwrap().deleted_count(), 2, "nothing is deleted by asking");
    // Answering Keep them, with the button and then with Escape: the steps are still there and the keyboard is back on the button.
    h.invoke(Role::Button, "Keep them");
    assert_eq!(h.status(), "Kept the deleted steps. Nothing was deleted.");
    assert_eq!(restore_buttons(&h).len(), 2);
    assert_eq!(h.focused_words().as_deref(), Some("Empty the trash"));
    h.invoke(Role::Button, "Empty the trash");
    h.key(Key::Escape, NO_MODS);
    assert_eq!(h.status(), "Kept the deleted steps. Nothing was deleted.");
    assert_eq!(restore_buttons(&h).len(), 2);
    assert_eq!(h.app.editor.as_ref().unwrap().deleted_count(), 2);
}

#[test]
fn tab_goes_through_the_question_and_empty_the_trash_is_the_last_stop_of_the_list() {
    let mut h = Harness::new(Screen::DeletedSteps);
    let mut list = Vec::new();
    for _ in 0..7 {
        h.key(Key::Tab, NO_MODS);
        list.push(h.focused_words().unwrap_or_default());
    }
    assert_eq!(&list[..2], ["Search for a command", "File"], "the navy bar and the menus first: {list:?}");
    assert_eq!(list[2], "Back to the steps");
    assert_eq!(list[3], "Restore all 2 steps");
    assert_eq!(list[6], "Empty the trash", "after every Restore button: {list:?}");
    h.invoke(Role::Button, "Empty the trash");
    let mut question = vec![h.focused_words().unwrap_or_default()];
    for _ in 0..2 {
        h.key(Key::Tab, NO_MODS);
        question.push(h.focused_words().unwrap_or_default());
    }
    question.sort();
    assert_eq!(
        question,
        ["Empty the trash for good", "Keep them", "Search for a command"],
        "then on round to the navy bar"
    );
}

#[test]
fn leaving_while_asked_drops_the_question_and_nothing_is_deleted() {
    let mut h = Harness::new(Screen::DeletedSteps);
    h.invoke(Role::Button, "Empty the trash");
    h.invoke(Role::Button, "Back to the steps");
    assert_eq!(h.app.screen, Screen::Editor);
    assert_eq!(deleted_button(&h).as_deref(), Some("Deleted steps (2)"));
    h.invoke(Role::Button, "Deleted steps (2)");
    assert!(!h.has(Role::Heading, "Empty the trash for good?"), "it asks again, from the start");
    assert_eq!(restore_buttons(&h).len(), 2);
}

#[test]
fn emptying_the_trash_of_the_example_guide_deletes_the_steps_and_clears_undo() {
    let mut h = Harness::new(Screen::DeletedSteps);
    h.invoke(Role::Button, "Empty the trash");
    h.invoke(Role::Button, "Empty the trash for good");
    assert_eq!(h.status(), "Emptied the trash: 2 steps deleted for good. Undo cannot go back past this.");
    h.find(Role::Label, "No steps are deleted.");
    assert!(!h.has(Role::Button, "Empty the trash"), "nothing is left to empty");
    assert_eq!(h.focused_words().as_deref(), Some("Back to the steps"));
    h.invoke(Role::Button, "Back to the steps");
    assert_eq!(h.rows().len(), 5);
    assert_eq!(deleted_button(&h), None);
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled(), "undo cannot go back past an empty trash");
    assert!(h.node(h.find(Role::Button, "Redo")).is_disabled());
}

#[test]
fn emptying_the_trash_of_a_real_guide_deletes_the_pictures_nothing_uses_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    let all = pngs_in(&guide.join("images"));
    assert_eq!(all.len(), 6);
    h.press("Delete step");
    h.press("Delete step");
    assert_eq!((pngs_in(&guide.join("images")).len(), pngs_in(&guide.join("trash")).len()), (4, 2));
    h.invoke(Role::Button, "Deleted steps (2)");
    h.invoke(Role::Button, "Empty the trash");
    assert_eq!((pngs_in(&guide.join("trash")).len(), saved_steps(&guide).1), (2, 2), "asking deletes nothing");
    h.invoke(Role::Button, "Empty the trash for good");
    assert_eq!(
        h.status(),
        "Emptied the trash: 2 steps and 2 pictures deleted for good. Undo cannot go back past this."
    );
    assert!(pngs_in(&guide.join("trash")).is_empty(), "the pictures of the deleted steps are gone");
    assert_eq!(pngs_in(&guide.join("images")).len(), 4, "the pictures of the steps that are left are kept");
    let (steps, kept) = saved_steps(&guide);
    assert_eq!((steps.len(), kept), (5, 0), "the guide on disk has five steps and nothing in its trash");
    h.invoke(Role::Button, "Back to the steps");
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled());
    assert_eq!(h.rows().len(), 5);
}

#[test]
fn a_picture_a_step_that_is_left_still_uses_is_not_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    // The copy shares the picture of the first step; deleting the copy leaves the picture in use.
    h.press("Duplicate step");
    h.press("Delete step");
    h.invoke(Role::Button, "Deleted steps (1)");
    h.invoke(Role::Button, "Empty the trash");
    h.invoke(Role::Button, "Empty the trash for good");
    assert_eq!(h.status(), "Emptied the trash: 1 step deleted for good. Undo cannot go back past this.");
    assert!(guide.join("images/step-0001.png").is_file(), "the first step still shows it");
    assert_eq!(saved_steps(&guide).0.len(), 7);
}

#[test]
fn if_the_guide_cannot_be_saved_the_trash_is_not_emptied_and_the_steps_can_still_be_brought_back() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    h.press("Delete step");
    // A folder where the trash file should be: saving the trash fails, as a locked or full disk would.
    let trash_file = guide.join("trash/trash.json");
    std::fs::remove_file(&trash_file).unwrap();
    std::fs::create_dir(&trash_file).unwrap();
    h.invoke(Role::Button, "Deleted steps (1)");
    h.invoke(Role::Button, "Empty the trash");
    h.invoke(Role::Button, "Empty the trash for good");
    assert!(
        h.status().starts_with("The trash was not emptied, and the steps are still there to bring back."),
        "{}",
        h.status()
    );
    assert_eq!(restore_buttons(&h), ["Restore Click \"Assignments\""]);
    assert!(guide.join("trash/step-0001.png").is_file(), "the picture was not touched");
    h.invoke(Role::Button, "Back to the steps");
    assert!(!h.node(h.find(Role::Button, "Undo")).is_disabled(), "and undo still works");
}

/// A picture another program is holding open cannot be deleted: the steps are gone, the picture is left and the words say so.
#[cfg(windows)]
#[test]
fn a_picture_that_cannot_be_deleted_is_said_in_words_and_the_steps_are_gone() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    h.press("Delete step");
    let stuck = guide.join("trash/step-0001.png");
    let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&stuck).unwrap();
    h.invoke(Role::Button, "Deleted steps (1)");
    h.invoke(Role::Button, "Empty the trash");
    h.invoke(Role::Button, "Empty the trash for good");
    drop(held);
    assert!(h.status().starts_with("Deleted for good: 1 step. A picture could not be removed"), "{}", h.status());
    h.find(Role::Label, "No steps are deleted.");
    assert!(stuck.is_file(), "the picture is still in the folder");
    assert_eq!(saved_steps(&guide).1, 0, "but the guide no longer has the step in its trash");
}

#[test]
fn the_dev_switch_that_draws_the_question_is_read() {
    use super::DevOptions;
    let words = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(DevOptions::parse(&words(&["--screen", "deleted", "--ask-to-empty"])).unwrap().ask_to_empty);
    let mut h = Harness::new(Screen::DeletedSteps);
    assert!(!h.has(Role::Heading, "Empty the trash for good?"));
    h.app.ask_to_empty_demo();
    h.settle();
    h.find(Role::Heading, "Empty the trash for good?");
}

#[test]
fn one_step_with_its_own_picture_is_said_in_the_singular() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    h.press("Delete step");
    h.invoke(Role::Button, "Deleted steps (1)");
    h.invoke(Role::Button, "Empty the trash");
    h.invoke(Role::Button, "Empty the trash for good");
    assert_eq!(h.status(), "Emptied the trash: 1 step and 1 picture deleted for good. Undo cannot go back past this.");
    assert!(!guide.join("images/step-0001.png").exists() && !guide.join("trash/step-0001.png").exists());
}

// ---- moving and zooming the focused crop

type Crop = openstage_express_core::model::Rect;

/// The crop kept for the selected step.
fn crop_of(h: &Harness) -> Crop {
    the_editor(h).selected_step().unwrap().focus.clone().expect("the step has a crop")
}

const CROP_BUTTONS: [&str; 7] = [
    "Move crop left",
    "Move crop right",
    "Move crop up",
    "Move crop down",
    "Zoom crop in",
    "Zoom crop out",
    "Reset crop",
];

#[test]
fn a_focused_step_says_where_its_crop_is_and_has_buttons_to_move_and_zoom_it() {
    let mut h = Harness::new(Screen::Editor);
    for words in CROP_BUTTONS {
        assert!(!h.node(h.find(Role::Button, words)).is_disabled(), "{words}");
    }
    let (w, picture_h) = the_editor(&h).picture_size().unwrap();
    let crop = crop_of(&h);
    let words = the_editor(&h).crop_words().unwrap();
    assert!(words.starts_with("The crop shows 67 percent of the picture across: "), "{words}");
    assert!(words.contains(&format!("{} by {} of {w} by {picture_h} pixels", crop.width, crop.height)), "{words}");
    h.find(Role::Label, &words);
    // With the focused view off there is no crop, so no buttons for it; with it on again they come back.
    h.invoke(Role::CheckBox, "Focused view");
    for words in CROP_BUTTONS {
        assert!(!h.has(Role::Button, words), "{words} is not shown without a crop");
    }
    h.invoke(Role::CheckBox, "Focused view");
    assert!(h.has(Role::Button, "Move crop left"));
}

#[test]
fn the_move_buttons_move_the_crop_a_tenth_of_its_size_stop_at_the_edges_and_say_so() {
    let mut h = Harness::new(Screen::Editor);
    let (picture_w, picture_h) = the_editor(&h).picture_size().unwrap();
    let start = crop_of(&h);
    assert_eq!(
        (start.x, start.y),
        (0, 0),
        "the example's click is near the top left, so the crop starts in the corner"
    );
    h.invoke(Role::Button, "Move crop left");
    assert_eq!(h.status(), "The crop is already at the left edge of the picture.");
    h.invoke(Role::Button, "Move crop up");
    assert_eq!(h.status(), "The crop is already at the top edge of the picture.");
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled(), "nothing moved, so there is nothing to undo");
    h.invoke(Role::Button, "Move crop right");
    assert!(h.status().starts_with("Moved the crop right. The crop shows 67 percent"), "{}", h.status());
    let moved = crop_of(&h);
    assert_eq!((moved.x, moved.y, moved.width, moved.height), (start.width / 10, 0, start.width, start.height));
    h.invoke(Role::Button, "Move crop down");
    assert!(h.status().starts_with("Moved the crop down."), "{}", h.status());
    assert_eq!(crop_of(&h).y, start.height / 10);
    h.invoke(Role::Button, "Undo");
    h.invoke(Role::Button, "Undo");
    assert_eq!(crop_of(&h), start, "each move was one change");
    for _ in 0..30 {
        h.invoke(Role::Button, "Move crop right");
    }
    assert_eq!(crop_of(&h).x + start.width, picture_w as i32, "stopped at the right edge");
    assert_eq!(h.status(), "The crop is already at the right edge of the picture.");
    for _ in 0..30 {
        h.invoke(Role::Button, "Move crop down");
    }
    assert_eq!(crop_of(&h).y + start.height, picture_h as i32, "stopped at the bottom edge");
    assert_eq!(h.status(), "The crop is already at the bottom edge of the picture.");
    h.invoke(Role::Button, "Move crop left");
    assert!(h.status().starts_with("Moved the crop left."), "it can come back from an edge");
}

#[test]
fn zooming_keeps_the_middle_of_the_crop_and_stops_at_the_whole_picture_and_at_eight_times() {
    let mut h = Harness::new(Screen::Editor);
    let (picture_w, picture_h) = the_editor(&h).picture_size().unwrap();
    for _ in 0..3 {
        h.invoke(Role::Button, "Move crop right");
        h.invoke(Role::Button, "Move crop down");
    }
    let before = crop_of(&h);
    h.invoke(Role::Button, "Zoom crop in");
    assert!(h.status().starts_with("Zoomed in. The crop shows"), "{}", h.status());
    let closer = crop_of(&h);
    assert!(
        closer.width < before.width && closer.height < before.height,
        "closer shows less: {before:?} then {closer:?}"
    );
    let centre = |r: &Crop| (r.x + r.width / 2, r.y + r.height / 2);
    let (a, b) = (centre(&before), centre(&closer));
    assert!((a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 2, "the middle stays: {a:?} then {b:?}");
    h.invoke(Role::Button, "Zoom crop out");
    assert!(h.status().starts_with("Zoomed out. The crop shows"), "{}", h.status());
    for _ in 0..30 {
        h.invoke(Role::Button, "Zoom crop in");
    }
    assert_eq!(h.status(), "The crop is already as close as it goes: eight times closer than the whole picture.");
    assert_eq!(crop_of(&h).width, picture_w as i32 * 100 / 800);
    for _ in 0..30 {
        h.invoke(Role::Button, "Zoom crop out");
    }
    assert_eq!(h.status(), "The crop already shows the whole picture.");
    let whole = crop_of(&h);
    assert_eq!((whole.x, whole.y, whole.width, whole.height), (0, 0, picture_w as i32, picture_h as i32));
}

#[test]
fn reset_crop_goes_back_to_the_usual_crop_around_the_click_and_says_when_it_already_is() {
    let mut h = Harness::new(Screen::Editor);
    let start = crop_of(&h);
    h.invoke(Role::Button, "Reset crop");
    assert_eq!(h.status(), "The crop is already the usual one around the click.");
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled(), "nothing changed, so nothing was recorded");
    for _ in 0..3 {
        h.invoke(Role::Button, "Move crop right");
    }
    h.invoke(Role::Button, "Zoom crop in");
    h.invoke(Role::Button, "Reset crop");
    assert!(h.status().starts_with("The crop is back to the usual one around the click."), "{}", h.status());
    assert_eq!(crop_of(&h), start);
    h.invoke(Role::Button, "Undo");
    assert_ne!(crop_of(&h), start, "the reset was one change");
}

#[test]
fn the_crop_buttons_come_in_order_after_the_focused_view_box_and_the_keyboard_stays_on_one() {
    let mut h = Harness::new(Screen::Editor);
    h.focus_on(Role::CheckBox, "Focused view");
    let mut seen = Vec::new();
    for _ in 0..8 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    assert_eq!(seen[..7], CROP_BUTTONS, "{seen:?}");
    assert_eq!(seen[7], "Skip in export");
    h.focus_on(Role::Button, "Move crop left");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.status(), "The crop is already at the left edge of the picture.");
    assert_eq!(
        h.focused_words().as_deref(),
        Some("Move crop left"),
        "a press at an edge leaves the keyboard where it is"
    );
}

#[test]
fn dragging_the_picture_moves_the_crop_with_the_pointer_and_is_one_undo() {
    let mut h = Harness::new(Screen::Editor);
    let start = crop_of(&h);
    let (picture_w, picture_h) = the_editor(&h).picture_size().unwrap();
    let at = picture_mapper(&h);
    // A place on the lower right of the picture, away from the marks round the click.
    let (x, y) = (picture_w as i32 * 3 / 4, picture_h as i32 * 3 / 4);
    press_and_move(&mut h, at(x, y), at(x + 120, y + 70));
    assert!(the_editor(&h).is_moving_crop());
    let shown = the_editor(&h).crop().unwrap();
    assert!((shown.x - 120).abs() <= 3 && (shown.y - 70).abs() <= 3, "the crop follows the pointer: {shown:?}");
    assert_eq!(crop_of(&h), start, "nothing is kept until the mouse is let go");
    let_go(&mut h, at(x + 120, y + 70));
    assert!(!the_editor(&h).is_moving_crop());
    assert!(h.status().starts_with("Moved the crop. The crop shows"), "{}", h.status());
    let kept = crop_of(&h);
    assert!((kept.x - 120).abs() <= 3 && (kept.y - 70).abs() <= 3 && kept.width == start.width, "{kept:?}");
    h.invoke(Role::Button, "Undo");
    assert_eq!(crop_of(&h), start, "the whole drag is one undo");
}

#[test]
fn a_press_on_the_picture_that_does_not_move_leaves_the_crop_alone() {
    let mut h = Harness::new(Screen::Editor);
    let start = crop_of(&h);
    let (picture_w, picture_h) = the_editor(&h).picture_size().unwrap();
    let at = picture_mapper(&h);
    let spot = at(picture_w as i32 * 3 / 4, picture_h as i32 * 3 / 4);
    press_and_move(&mut h, spot, spot);
    let_go(&mut h, spot);
    assert_eq!(crop_of(&h), start);
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled(), "a click is not a change");
}

#[test]
fn a_drag_that_starts_on_a_mark_moves_the_mark_and_with_space_held_it_moves_the_crop() {
    let mut h = Harness::new(Screen::Editor);
    h.press("Add rectangle");
    let mark = the_selected_mark(&h);
    let (cx, cy) = (mark.x + mark.width.unwrap() / 2, mark.y + mark.height.unwrap() / 2);
    let at = picture_mapper(&h);
    let start = crop_of(&h);
    press_and_move(&mut h, at(cx, cy), at(cx + 60, cy + 30));
    assert!(
        the_editor(&h).is_dragging() && !the_editor(&h).is_moving_crop(),
        "the mark under the pointer is picked up"
    );
    let_go(&mut h, at(cx + 60, cy + 30));
    assert_eq!(crop_of(&h), start, "the crop did not move");
    // The same drag with Space held moves the crop instead of the mark.
    let mark_after = the_selected_mark(&h);
    let (cx, cy) = (mark_after.x + mark_after.width.unwrap() / 2, mark_after.y + mark_after.height.unwrap() / 2);
    h.events.push(Event::Key {
        key: Key::Space,
        physical_key: Some(Key::Space),
        pressed: true,
        repeat: false,
        modifiers: NO_MODS,
    });
    h.frame();
    press_and_move(&mut h, at(cx, cy), at(cx + 90, cy + 40));
    assert!(the_editor(&h).is_moving_crop() && !the_editor(&h).is_dragging(), "Space moves the crop even over a mark");
    let_go(&mut h, at(cx + 90, cy + 40));
    h.events.push(Event::Key {
        key: Key::Space,
        physical_key: Some(Key::Space),
        pressed: false,
        repeat: false,
        modifiers: NO_MODS,
    });
    h.settle();
    assert_ne!(crop_of(&h), start);
    let after = the_selected_mark(&h);
    assert_eq!((after.x, after.y), (mark_after.x, mark_after.y), "the mark stayed where it was");
}

#[test]
fn with_the_focused_view_off_dragging_the_picture_moves_nothing() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::CheckBox, "Focused view");
    let (picture_w, picture_h) = the_editor(&h).picture_size().unwrap();
    let at = picture_mapper(&h);
    let (x, y) = (picture_w as i32 * 3 / 4, picture_h as i32 * 3 / 4);
    press_and_move(&mut h, at(x, y), at(x + 100, y + 50));
    assert!(!the_editor(&h).is_moving_crop());
    let_go(&mut h, at(x + 100, y + 50));
    assert!(the_editor(&h).selected_step().unwrap().focus.is_none(), "still the whole picture");
}

// ---- a copy as one file: saving it from Export, and opening it from Home

use openstage_express_export::share::{make_copy, read_copy, CopyOptions};

/// The run folder's `copy` folder under an exports folder, where the one file is put.
fn the_copy_folder(exports: &std::path::Path, title: &str) -> PathBuf {
    let runs: Vec<_> = std::fs::read_dir(exports.join(title)).unwrap().flatten().collect();
    assert_eq!(runs.len(), 1, "one new folder for this run");
    runs[0].path().join("copy")
}

/// A copy of the example guide, saved as a file in `dir`.
fn a_copy_file(dir: &std::path::Path, include_originals: bool) -> PathBuf {
    let d = openstage_express_export::demo::demo();
    let made = make_copy(
        &d.document.guide,
        &d.pictures,
        &openstage_capture_render::BlockText,
        &CopyOptions { include_originals },
    )
    .unwrap();
    let path = dir.join(&made.file_name);
    std::fs::write(&path, &made.zip).unwrap();
    path
}

#[test]
fn the_export_screen_offers_a_copy_as_one_file_with_the_originals_unticked_and_says_what_each_choice_means() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    assert_eq!(h.node(h.find(Role::Heading, "A copy as one file")).level(), Some(2));
    let tick = h.find(Role::CheckBox, "Include the original pictures");
    assert_eq!(
        h.node(tick).toggled(),
        Some(accesskit::Toggled::False),
        "off to begin with, so a blur cannot be undone"
    );
    let plain = |h: &Harness, start: &str| h.order.iter().filter_map(|id| h.name(*id)).any(|w| w.starts_with(start));
    assert!(plain(&h, "Each picture has its marks drawn into it, blur included"));
    h.invoke(Role::CheckBox, "Include the original pictures");
    assert!(plain(&h, "The original pictures are in the file, and the marks stay marks."));
    assert!(!plain(&h, "Each picture has its marks drawn into it"));
    h.find(Role::Button, "Save a copy as one file");
}

#[test]
fn saving_a_copy_makes_one_file_in_a_new_folder_with_the_marks_drawn_in_and_says_so_and_shows_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, opened) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::Button, "Save a copy as one file");
    wait_for_export(&mut h);
    let said = h.status();
    assert!(said.starts_with("Saved a copy as one file: "), "{said}");
    assert!(
        said.contains("How to submit an assignment.osguide.zip") && said.contains("6 steps and 5 pictures"),
        "{said}"
    );
    assert!(said.contains("The marks are drawn into the pictures and the originals are not in it."), "{said}");
    assert!(said.contains("1 skipped step was left out."), "{said}");
    let folder = the_copy_folder(dir.path(), "How to submit an assignment");
    let file = folder.join("How to submit an assignment.osguide.zip");
    let copy = read_copy(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(copy.guide.steps.len(), 6);
    assert!(copy.guide.steps.iter().all(|s| s.annotations.is_empty()), "the marks are in the pictures");
    assert_eq!(*opened.borrow(), [folder], "the folder was shown to the person");
}

#[test]
fn a_copy_with_the_originals_keeps_the_guide_as_it_is_and_says_a_blur_can_be_taken_away() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::CheckBox, "Include the original pictures");
    h.invoke(Role::Button, "Save a copy as one file");
    wait_for_export(&mut h);
    let said = h.status();
    assert!(
        said.contains("7 steps and 6 pictures") && said.contains("a blur can be taken away by whoever opens it"),
        "{said}"
    );
    assert!(!said.contains("skipped step"), "{said}");
    let file =
        the_copy_folder(dir.path(), "How to submit an assignment").join("How to submit an assignment.osguide.zip");
    let copy = read_copy(&std::fs::read(file).unwrap()).unwrap();
    // The guide as it is, except what a copy for someone else leaves out: the clicks, the controls and the program (the security
    // review of 2026-11-13).
    let mut want = openstage_express_export::demo::demo().document.guide;
    for step in &mut want.steps {
        (step.click, step.control, step.program) = (None, None, None);
    }
    assert_eq!(copy.guide, want);
}

#[test]
fn a_copy_of_a_real_guide_never_holds_a_deleted_step_or_its_picture_whichever_kind_is_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let guide = guide_with_pictures(dir.path(), "Alpha");
    let (mut h, _) = home_over(dir.path(), &[]);
    h.invoke(Role::Button, "Alpha, 5 steps");
    h.press("Delete step");
    let deleted_picture = std::fs::read(guide.join("trash/step-0001.png")).unwrap();
    for tick in [false, true] {
        if tick {
            // A run's folder is named from the time to the second, so wait for the next one.
            std::thread::sleep(Duration::from_millis(1100));
            h.invoke(Role::CheckBox, "Include the original pictures");
        }
        if h.app.screen != Screen::Export {
            h.invoke(Role::Button, "Export");
        }
        h.invoke(Role::Button, "Save a copy as one file");
        wait_for_export(&mut h);
        assert!(h.status().starts_with("Saved a copy as one file: "), "{}", h.status());
    }
    let mut checked = 0;
    for run in std::fs::read_dir(dir.path().join("exports").join("Alpha")).unwrap().flatten() {
        let file = run.path().join("copy").join("Alpha.osguide.zip");
        let files = openstage_express_export::zip::read(&std::fs::read(&file).unwrap(), &Default::default()).unwrap();
        assert!(
            files.iter().all(|(name, _)| !name.starts_with("trash/")),
            "no trash folder: {:?}",
            files.iter().map(|f| &f.0).collect::<Vec<_>>()
        );
        assert!(
            files.iter().all(|(_, bytes)| *bytes != deleted_picture),
            "the deleted step's picture is not in the copy"
        );
        let copy = read_copy(&std::fs::read(&file).unwrap()).unwrap();
        assert!(copy.guide.steps.iter().all(|s| s.title != "Click \"Assignments\""), "the deleted step is not in it");
        checked += 1;
    }
    assert_eq!(checked, 2, "one copy of each kind");
}

#[test]
fn a_copy_becomes_a_new_guide_of_the_persons_own_and_the_file_is_not_changed() {
    let dir = tempfile::tempdir().unwrap();
    let guides = tempfile::tempdir().unwrap();
    let file = a_copy_file(dir.path(), true);
    let before = std::fs::read(&file).unwrap();
    let first = crate::library::open_copy(&file, guides.path()).unwrap();
    assert_eq!((first.title.as_str(), first.steps), ("How to submit an assignment", 5));
    assert!(first.warnings.is_empty(), "{:?}", first.warnings);
    assert!(first.guide.ends_with("How to submit an assignment.osguide"));
    let opened = GuideFolder::open(&first.guide, &|_| false).unwrap();
    assert_ne!(opened.doc.guide.id, "g-demo", "a new id, so it is not taken for the guide it was copied from");
    assert_eq!(opened.doc.guide.steps.len(), 7);
    assert!(opened.problems.is_empty(), "{:?}", opened.problems);
    assert_eq!(std::fs::read_dir(first.guide.join("images")).unwrap().count(), 6);
    drop(opened);
    let second = crate::library::open_copy(&file, guides.path()).unwrap();
    assert!(second.guide.ends_with("How to submit an assignment (2).osguide"), "never over a guide that is there");
    assert_eq!(std::fs::read(&file).unwrap(), before, "the file is only read");
}

#[test]
fn the_open_a_copy_screen_takes_a_path_with_quotes_opens_the_copy_as_a_guide_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let guides = guides_dir(&["Alpha"]);
    let file = a_copy_file(dir.path(), true);
    let (mut h, _) = home_over(guides.path(), &[]);
    h.press("Open a copy...");
    assert_eq!(h.app.screen, Screen::OpenCopy);
    h.find(Role::Heading, "Open a copy");
    assert_eq!(h.focused_words().as_deref(), Some("File to open"), "the keyboard is in the box");
    assert!(h.node(h.find(Role::Button, "Open the copy")).is_disabled(), "nothing typed yet");
    h.type_text(&format!("  \"{}\"  ", file.display()));
    assert!(!h.node(h.find(Role::Button, "Open the copy")).is_disabled());
    h.invoke(Role::Button, "Open the copy");
    assert_eq!(h.app.screen, Screen::Editor);
    assert_eq!(
        h.status(),
        "Opened a copy of How to submit an assignment as a new guide of your own, with 5 steps. The file was not changed."
    );
    assert_eq!(h.rows().len(), 7);
    h.invoke(Role::Button, "Back to guides");
    h.find(Role::Button, "How to submit an assignment, 5 steps");
    h.find(Role::Button, "Alpha, 5 steps");
}

#[test]
fn enter_in_the_box_opens_the_copy_and_browse_fills_the_box_from_the_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let guides = guides_dir(&[]);
    let file = a_copy_file(dir.path(), false);
    let (mut h, _) = home_over(guides.path(), &[]);
    let chosen = file.clone();
    let answers = Rc::new(RefCell::new(vec![None, Some(chosen)]));
    let record = Rc::clone(&answers);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_file_chooser(Box::new(move |_, _| record.borrow_mut().remove(0)));
    h.settle();
    h.press("Open a copy...");
    h.invoke(Role::Button, "Browse...");
    assert_eq!(h.app.open_copy_path(), "", "cancelled, so nothing was filled in");
    h.invoke(Role::Button, "Browse...");
    assert_eq!(h.app.open_copy_path(), file.display().to_string());
    assert!(h.status().starts_with("Chosen: ") && h.status().ends_with("Press Open the copy."), "{}", h.status());
    h.focus_on(Role::TextInput, "File to open");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.app.screen, Screen::Editor, "Enter opened it");
    assert_eq!(h.rows().len(), 6, "a copy to share: the skipped step is not in it");
}

#[test]
fn a_file_that_is_not_a_copy_is_said_in_words_the_screen_stays_and_no_guide_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let guides = guides_dir(&[]);
    let text = dir.path().join("notes.zip");
    std::fs::write(&text, b"these are only words, not a zip file").unwrap();
    let hostile = dir.path().join("hostile.osguide.zip");
    let zip = openstage_express_export::zip::build(&[
        openstage_express_export::zip::ZipEntry::text("ab/cde", "{}"),
        openstage_express_export::zip::ZipEntry::text("guide.json", "{}"),
    ])
    .unwrap();
    let mut bad = zip.clone();
    for window in 0..bad.len().saturating_sub(5) {
        if &bad[window..window + 6] == b"ab/cde" {
            bad[window..window + 6].copy_from_slice(b"../cde");
        }
    }
    std::fs::write(&hostile, bad).unwrap();
    let (mut h, _) = home_over(guides.path(), &[]);
    h.press("Open a copy...");
    for (path, expected) in [
        (text.display().to_string(), "not a ZIP file"),
        (hostile.display().to_string(), "Express will not open this ZIP file"),
        (dir.path().join("missing.osguide.zip").display().to_string(), "could not be found or read"),
        (dir.path().display().to_string(), "is a folder, not a copy"),
    ] {
        h.focus_on(Role::TextInput, "File to open");
        h.key(Key::A, ctrl());
        h.type_text(&path);
        h.invoke(Role::Button, "Open the copy");
        assert_eq!(h.app.screen, Screen::OpenCopy, "stays on the screen for {path}");
        assert!(h.status().contains(expected), "{path}: {}", h.status());
        h.find(Role::Label, &h.status());
    }
    assert_eq!(std::fs::read_dir(guides.path()).unwrap().count(), 0, "no guide was made");
}

#[test]
fn the_open_a_copy_screen_reads_in_order_and_goes_back() {
    let guides = guides_dir(&[]);
    let (mut h, _) = home_over(guides.path(), &[]);
    h.press("Open a copy...");
    h.type_text("x");
    let mut seen = Vec::new();
    for _ in 0..6 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    assert!(
        ["Back to guides", "File to open", "Browse...", "Open the copy"].iter().all(|w| seen.iter().any(|s| s == w)),
        "{seen:?}"
    );
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
}

#[test]
fn the_dev_switch_for_the_open_a_copy_screen_is_read() {
    use super::DevOptions;
    let words = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(DevOptions::parse(&words(&["--screen", "open-copy"])).unwrap().screen, Some(Screen::OpenCopy));
}

// ---- the focused view for the whole guide

#[test]
fn the_details_say_how_many_steps_have_the_focused_view_and_a_press_turns_it_on_or_off_for_all_of_them() {
    let mut h = Harness::new(Screen::Editor);
    let said = |h: &Harness, start: &str| h.order.iter().filter_map(|id| h.name(*id)).any(|w| w.starts_with(start));
    assert!(said(&h, "Focused view: 6 of 6 steps with a picture. New steps start with the focused view on."));
    assert!(h.has(Role::CheckBox, "Focused view"));
    h.invoke(Role::Button, "Focused view off for every step");
    assert_eq!(
        h.status(),
        "Focused view turned off for 6 steps. They show the whole picture. Undo brings the crops back. New steps will start without it."
    );
    assert!(said(&h, "Focused view: 0 of 6 steps with a picture. New steps start with the focused view off."));
    assert!(!h.has(Role::Button, "Move crop left"), "this step shows its whole picture now, so it has no crop to move");
    assert!(the_editor(&h).selected_step().unwrap().focus.is_none());
    h.invoke(Role::Button, "Focused view on for every step");
    assert_eq!(h.status(), "Focused view turned on for 6 steps. New steps will start with it.");
    assert!(h.has(Role::Button, "Move crop left"), "and its crop is back");
    h.invoke(Role::Button, "Undo");
    assert!(said(&h, "Focused view: 0 of 6 steps"), "one undo took back the whole of turning it on");
    h.invoke(Role::Button, "Undo");
    assert!(said(&h, "Focused view: 6 of 6 steps"), "and the whole of turning it off");
}

#[test]
fn the_buttons_for_the_whole_guide_keep_the_keyboard_and_keep_a_crop_set_by_hand() {
    let mut h = Harness::new(Screen::Editor);
    h.invoke(Role::Button, "Move crop right");
    let by_hand = crop_of(&h);
    // With the keyboard on the button, a press that changes nothing says so and leaves the keyboard where it is.
    h.focus_on(Role::Button, "Focused view on for every step");
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.status(), "Every step that can have the focused view already has it.");
    assert_eq!(h.focused_words().as_deref(), Some("Focused view on for every step"));
    assert_eq!(crop_of(&h), by_hand, "the crop set by hand is kept");
    h.focus_on(Role::Button, "Focused view off for every step");
    h.key(Key::Enter, NO_MODS);
    h.key(Key::Enter, NO_MODS);
    assert_eq!(h.status(), "No step has the focused view.");
    assert_eq!(h.focused_words().as_deref(), Some("Focused view off for every step"));
}

#[test]
fn the_buttons_for_the_whole_guide_come_after_the_guide_title_in_the_keyboard_order() {
    let mut h = Harness::new(Screen::Editor);
    h.focus_on(Role::TextInput, "Guide title");
    let mut seen = Vec::new();
    for _ in 0..4 {
        h.key(Key::Tab, NO_MODS);
        seen.push(h.focused_words().unwrap_or_default());
    }
    assert_eq!(seen, ["Focused view on for every step", "Focused view off for every step", "Step details", "Title"]);
}

// ---- The OpenStage suite's look (2026-11-11): the navy bar, the menus, the command search, the keys, sections ----

/// The words of every menu item under `parent` in the tree, in reading order.
fn menu_items_under(h: &Harness, parent: NodeId) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack: Vec<NodeId> = h.node(parent).children().iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if let Some(node) = h.nodes.get(&id) {
            if node.role() == Role::MenuItem {
                found.push(h.name(id).unwrap_or_default());
            }
            stack.extend(node.children().iter().rev());
        }
    }
    found
}

/// The command search's chosen result, by its words.
fn chosen_result(h: &Harness) -> Option<String> {
    h.order
        .iter()
        .copied()
        .find(|id| h.node(*id).is_selected() == Some(true) && h.node(*id).description().is_some())
        .and_then(|id| h.name(id))
}

#[test]
fn the_menu_bar_is_one_menu_bar_of_seven_titles_each_saying_it_has_a_closed_menu() {
    let h = Harness::new(Screen::Editor);
    let bar = h.find(Role::MenuBar, "Menus");
    let titles = menu_items_under(&h, bar);
    assert_eq!(titles, ["File", "Edit", "Step", "Marks", "View", "Tools", "Help"]);
    for title in &titles {
        let node = h.node(h.find(Role::MenuItem, title));
        assert_eq!(node.has_popup(), Some(accesskit::HasPopup::Menu), "{title}");
        assert_eq!(node.is_expanded(), Some(false), "{title} is closed");
    }
}

#[test]
fn f10_goes_to_the_menus_the_arrows_move_along_and_into_them_and_escape_goes_back_where_the_keyboard_was() {
    let mut h = Harness::new(Screen::Editor);
    h.focus_on(Role::TextInput, "Title");
    h.key(Key::F10, NO_MODS);
    assert_eq!(h.focused_words().as_deref(), Some("File"));
    h.key(Key::ArrowRight, NO_MODS);
    assert_eq!(h.focused_words().as_deref(), Some("Edit"));
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(h.node(h.find(Role::MenuItem, "Edit")).is_expanded(), Some(true));
    h.find(Role::Menu, "Edit");
    assert_eq!(h.focused_words().as_deref(), Some("Undo"), "the first item has the keyboard");
    assert!(h.node(h.find(Role::MenuItem, "Undo")).is_disabled(), "nothing to undo yet: there, read as unavailable");
    assert_eq!(
        h.node(h.find(Role::MenuItem, "Undo")).keyboard_shortcut(),
        Some(super::commands::keys_here("Ctrl+Z").as_str()),
        "Cmd+Z on a Mac"
    );
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(h.focused_words().as_deref(), Some("Redo"));
    h.key(Key::End, NO_MODS);
    assert_eq!(h.focused_words().as_deref(), Some("Deleted steps..."));
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(h.focused_words().as_deref(), Some("Undo"), "round to the top");
    h.type_text("c");
    assert_eq!(
        h.focused_words().as_deref(),
        Some("Choose all steps"),
        "a letter jumps to the next item starting with it"
    );
    h.key(Key::ArrowRight, NO_MODS);
    h.find(Role::Menu, "Step");
    assert_eq!(h.focused_words().as_deref(), Some("Add a step"), "Right opens the next menu");
    h.key(Key::Escape, NO_MODS);
    assert!(!h.has(Role::Menu, "Step"));
    assert_eq!(h.focused_words().as_deref(), Some("Step"), "Escape closes the menu and the keyboard is on its title");
    h.key(Key::Escape, NO_MODS);
    assert_eq!(h.focused_words().as_deref(), Some("Title"), "and again: back where it was before F10");
}

#[test]
fn a_command_chosen_in_a_menu_is_done_and_the_keyboard_goes_back_where_it_was() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.focus_on(Role::ListBoxOption, &rows[0]);
    h.key(Key::F10, NO_MODS);
    for _ in 0..2 {
        h.key(Key::ArrowRight, NO_MODS);
    }
    h.key(Key::Enter, NO_MODS);
    h.find(Role::Menu, "Step");
    // Down to Move step down, and Enter.
    for _ in 0..4 {
        h.key(Key::ArrowDown, NO_MODS);
    }
    assert_eq!(h.focused_words().as_deref(), Some("Move step down"));
    h.key(Key::Enter, NO_MODS);
    assert!(!h.has(Role::Menu, "Step"), "the menu closes");
    assert!(
        !h.rows()[0].contains("Assignments"),
        "the step moved down, past the next step and its substep: {:?}",
        h.rows()
    );
    assert!(h.status().starts_with("Moved"), "{}", h.status());
    assert!(h.focused_words().unwrap_or_default().contains("Assignments"), "the keyboard is back on the list");
    h.press("Undo");
    assert!(h.rows()[0].contains("Assignments"));
}

#[test]
fn a_command_that_cannot_be_used_now_does_nothing_and_stays_in_its_menu() {
    let mut h = Harness::new(Screen::Home);
    for words in ["Undo", "Add a step", "Export...", "Back to guides"] {
        assert!(!h.usable_in_menu(words), "{words} is not for Home");
    }
    let before = h.status();
    h.press("Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
    assert_eq!(h.status(), before, "nothing was done");
    for words in ["Start capturing", "Open a copy...", "Trash...", "Settings...", "About and licences", "Keyboard keys"]
    {
        assert!(h.usable_in_menu(words), "{words} works from Home");
    }
}

#[test]
fn ticked_items_say_whether_they_are_ticked_and_the_colours_are_one_of_three() {
    let mut h = Harness::new(Screen::Editor);
    let skip = h.open_menu_with("Skip in export").unwrap();
    assert_eq!(h.node(skip).role(), Role::MenuItemCheckBox);
    assert_eq!(h.node(skip).toggled(), Some(accesskit::Toggled::False));
    h.key(Key::Escape, NO_MODS);
    h.press("Skip in export");
    let skip = h.open_menu_with("Skip in export").unwrap();
    assert_eq!(h.node(skip).toggled(), Some(accesskit::Toggled::True), "the step is skipped now");
    h.key(Key::Escape, NO_MODS);
    h.press("Skip in export");
    assert!(!h.rows()[0].contains("(skipped)"));
    let dark = h.open_menu_with("Colours: dark").unwrap();
    assert_eq!(h.node(dark).role(), Role::MenuItemRadio);
    assert_eq!(h.node(dark).toggled(), Some(accesskit::Toggled::False));
    h.key(Key::Escape, NO_MODS);
    h.press("Colours: dark");
    assert_eq!(h.app.appearance(), crate::settings::Appearance::Dark);
    assert_eq!(h.status(), "Colours: dark.");
    let dark = h.open_menu_with("Colours: dark").unwrap();
    assert_eq!(h.node(dark).toggled(), Some(accesskit::Toggled::True));
    let windows = h.find(
        Role::MenuItemRadio,
        super::commands::on_this_system("Colours: follow Windows", "Colours: follow the Mac"),
    );
    assert_eq!(h.node(windows).toggled(), Some(accesskit::Toggled::False), "one of the three at a time");
}

#[test]
fn the_screens_that_were_buttons_on_home_open_from_the_menus() {
    let mut h = Harness::new(Screen::Home);
    h.press("Settings...");
    assert_eq!(h.app.screen, Screen::Settings);
    h.invoke(Role::Button, "Back to guides");
    h.press("About and licences");
    assert_eq!(h.app.screen, Screen::About);
    h.invoke(Role::Button, "Back to guides");
    h.press("Trash...");
    assert_eq!(h.app.screen, Screen::Trash);
    h.invoke(Role::Button, "Back to guides");
    h.press("Open a copy...");
    assert_eq!(h.app.screen, Screen::OpenCopy);
    h.press("Start capturing");
    assert_eq!(h.app.screen, Screen::Bar, "File > Start capturing opens the capture bar from the other screens too");
}

#[test]
fn leaving_an_open_guide_for_settings_saves_it_and_goes_back_to_the_guides_after() {
    let mut h = Harness::new(Screen::Editor);
    h.key(Key::ArrowDown, Modifiers::ALT);
    h.press("Settings...");
    assert_eq!(h.app.screen, Screen::Settings);
    h.invoke(Role::Button, "Back to guides");
    assert_eq!(h.app.screen, Screen::Home);
    h.invoke(Role::Button, "How to submit an assignment, 5 steps, example guide");
    assert!(h.rows()[0].starts_with("1. Click \"New assignment\""), "the change is still there: {:?}", h.rows());
}

#[test]
fn the_navy_bar_names_the_guide_as_the_editors_first_heading_and_says_it_is_an_example() {
    let h = Harness::new(Screen::Editor);
    let title = h.find(Role::Heading, "How to submit an assignment");
    assert_eq!(h.node(title).level(), Some(1));
    h.find(Role::Label, "Example, not saved");
    assert!(h.node(h.find(Role::Button, "Undo")).is_disabled(), "nothing to undo yet");
    h.find(Role::Button, "Export");
    let search = h.node(h.find(Role::Button, "Search for a command"));
    assert_eq!(search.keyboard_shortcut(), Some(super::commands::keys_here("Ctrl+K").as_str()));
    assert_eq!(search.has_popup(), Some(accesskit::HasPopup::Dialog));
}

#[test]
fn ctrl_k_finds_a_command_by_its_words_and_enter_does_it() {
    let mut h = Harness::new(Screen::Editor);
    let rows = example_rows(&h);
    h.focus_on(Role::ListBoxOption, &rows[0]);
    h.key(Key::K, ctrl());
    h.find(Role::Dialog, "Search for a command");
    assert_eq!(h.focused_words().as_deref(), Some("Search for a command"), "the keyboard is in the box");
    let listed = h.order.iter().filter(|id| h.node(**id).description().is_some_and(|d| d.ends_with(" menu"))).count();
    assert!(listed > 30, "nothing typed lists every command: {listed}");
    h.type_text("move step d");
    assert_eq!(chosen_result(&h).as_deref(), Some("Move step down"));
    let chosen = h
        .order
        .iter()
        .copied()
        .find(|id| h.name(*id).as_deref() == Some("Move step down") && h.node(*id).role() == Role::ListBoxOption)
        .unwrap();
    assert_eq!(h.node(chosen).description(), Some("Step menu"));
    // The Mac calls the Alt key Option.
    assert_eq!(
        h.node(chosen).keyboard_shortcut(),
        Some(if cfg!(target_os = "macos") { "Option+Down" } else { "Alt+Down" })
    );
    let field = h.find(Role::TextInput, "Search for a command");
    assert_eq!(h.node(field).active_descendant(), Some(chosen), "a screen reader is told which one is chosen");
    h.key(Key::Enter, NO_MODS);
    assert!(!h.has(Role::Dialog, "Search for a command"), "it closes");
    assert!(!h.rows()[0].contains("Assignments"), "and the command was done: {:?}", h.rows());
}

#[test]
fn the_command_search_chooses_with_up_and_down_and_escape_closes_it_and_gives_the_keyboard_back() {
    let mut h = Harness::new(Screen::Editor);
    h.focus_on(Role::TextInput, "Title");
    h.invoke(Role::Button, "Search for a command");
    h.find(Role::Dialog, "Search for a command");
    h.type_text("colours");
    assert_eq!(
        chosen_result(&h).as_deref(),
        Some(super::commands::on_this_system("Colours: follow Windows", "Colours: follow the Mac"))
    );
    h.key(Key::ArrowDown, NO_MODS);
    assert_eq!(chosen_result(&h).as_deref(), Some("Colours: light"));
    h.key(Key::ArrowUp, NO_MODS);
    h.key(Key::ArrowUp, NO_MODS);
    assert_eq!(chosen_result(&h).as_deref(), Some("Colours: dark"), "Up from the top goes round to the bottom");
    h.type_text("zzz");
    h.find(Role::Label, "No command matches what you typed.");
    h.key(Key::Enter, NO_MODS);
    h.find(Role::Dialog, "Search for a command");
    h.key(Key::Escape, NO_MODS);
    assert!(!h.has(Role::Dialog, "Search for a command"));
    assert_eq!(h.focused_words().as_deref(), Some("Title"), "the keyboard is back where it was");
}

#[test]
fn a_command_that_cannot_be_used_is_listed_in_the_search_but_enter_does_nothing() {
    let mut h = Harness::new(Screen::Home);
    h.key(Key::K, ctrl());
    h.type_text("undo");
    let undo = h
        .order
        .iter()
        .copied()
        .find(|id| h.node(*id).role() == Role::ListBoxOption && h.name(*id).as_deref() == Some("Undo"))
        .unwrap();
    assert!(h.node(undo).is_disabled());
    h.key(Key::Enter, NO_MODS);
    h.find(Role::Dialog, "Search for a command");
    assert_eq!(h.app.screen, Screen::Home);
}

#[test]
fn ctrl_slash_lists_the_keys_in_groups_and_escape_closes_the_list() {
    let mut h = Harness::new(Screen::Editor);
    h.focus_on(Role::TextInput, "Title");
    h.key(Key::Slash, ctrl());
    h.find(Role::Dialog, "Keyboard keys");
    for group in [
        "Everywhere",
        "The steps list",
        "Working with steps",
        "Marks and the picture",
        super::commands::on_this_system("Capturing (anywhere in Windows)", "Capturing (anywhere on the Mac)"),
    ] {
        h.find(Role::Heading, group);
    }
    for keys in ["Ctrl+K", "F10", "Alt+Up, Alt+Down", "Ctrl+Shift+Delete"] {
        // In the Mac's words on a Mac: Cmd+K, Option+Up, Shift+Cmd+Delete.
        let keys = super::commands::keys_here(keys);
        assert!(h.has(Role::Label, &keys), "{keys} is listed");
    }
    h.invoke(Role::Button, "Close");
    assert!(!h.has(Role::Dialog, "Keyboard keys"));
    assert_eq!(h.focused_words().as_deref(), Some("Title"));
    h.press("Keyboard keys");
    h.find(Role::Dialog, "Keyboard keys");
    h.key(Key::Escape, NO_MODS);
    assert!(!h.has(Role::Dialog, "Keyboard keys"));
}

#[test]
fn a_section_of_the_details_is_a_heading_with_a_button_that_opens_and_closes_it() {
    let mut h = Harness::new(Screen::Editor);
    let heading = h.find(Role::Heading, "Step details");
    assert_eq!(h.node(heading).level(), Some(2));
    let button = h.find(Role::Button, "Step details");
    assert_eq!(h.node(button).is_expanded(), Some(true));
    assert!(h.node(heading).children().contains(&button), "the button is inside the heading");
    h.find(Role::TextInput, "Title");
    h.invoke(Role::Button, "Step details");
    assert_eq!(h.node(h.find(Role::Button, "Step details")).is_expanded(), Some(false));
    assert!(!h.has(Role::TextInput, "Title"), "closed: only its heading is left");
    h.find(Role::TextInput, "Guide title");
    h.invoke(Role::Button, "Step details");
    h.find(Role::TextInput, "Title");
}

#[test]
fn the_menus_and_the_navy_bar_fit_the_smallest_window_in_both_colour_schemes() {
    for dark in [true, false] {
        for screen in [Screen::Home, Screen::Editor, Screen::Export, Screen::Settings] {
            let h = Harness::sized(screen, egui::vec2(900.0, 560.0), 1.0, dark);
            let mut must =
                vec![(Role::MenuItem, "File"), (Role::MenuItem, "Help"), (Role::Button, "Search for a command")];
            if screen == Screen::Editor {
                must.extend([
                    (Role::Button, "Back to guides"),
                    (Role::Button, "Undo"),
                    (Role::Button, "Redo"),
                    (Role::Button, "Export"),
                ]);
            }
            if screen == Screen::Home {
                must.push((Role::Button, "Start capturing"));
            }
            for (role, words) in must {
                let b = h.node(h.find(role, words)).bounds().unwrap_or_else(|| {
                    panic!(
                        "{screen:?}: {words:?} has no place
{}",
                        h.dump()
                    )
                });
                assert!(b.x0 >= 0.0 && b.x1 <= 900.5 && b.y1 <= 560.0, "{screen:?} dark={dark}: {words:?} at {b:?}");
            }
        }
    }
}

#[test]
fn the_capture_bar_keeps_its_own_few_controls_without_the_menus() {
    let mut h = Harness::new(Screen::Home);
    h.invoke(Role::Button, "Start capturing");
    assert_eq!(h.app.screen, Screen::Bar);
    assert!(!h.has(Role::MenuBar, "Menus"), "the strip has no menus");
    assert!(!h.has(Role::Button, "Search for a command"));
    h.key(Key::K, ctrl());
    assert!(!h.has(Role::Dialog, "Search for a command"), "nor the command search");
    let heading = h.find(Role::Heading, "Ready to capture");
    assert_eq!(h.node(heading).level(), Some(1));
    for words in ["Start", "Cancel"] {
        h.find(Role::Button, words);
    }
}

#[test]
fn the_picture_switches_open_a_menu_the_command_search_or_the_keys_and_a_wrong_menu_is_refused() {
    use super::DevOptions;
    let words = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let ok = DevOptions::parse(&words(&["--menu", "Edit", "--search", "export pdf", "--keys"])).unwrap();
    assert_eq!(ok.menu.as_deref(), Some("Edit"));
    assert_eq!(ok.search.as_deref(), Some("export pdf"));
    assert!(ok.keys);
    let error = DevOptions::parse(&words(&["--menu", "Format"])).unwrap_err();
    assert_eq!(error, "--menu is File, Edit, Step, Marks, View, Tools or Help, not \"Format\".");
    assert!(DevOptions::parse(&words(&["--search"])).is_err(), "--search needs its words");
}

/// Help > Check for updates (the review of 2026-11-13 asked every tool of the suite for it): it asks once, on a thread of its own, and
/// the About screen says the answer in words; the release page is offered, and only a page of Express's releases is ever handed on.
#[test]
fn check_for_updates_asks_once_and_the_about_screen_offers_the_release_page() {
    use super::commands::Command;
    use openstage_express_core::updates::{UpdateAnswer, UpdateState, RELEASES_PAGE};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let asked = Arc::new(AtomicUsize::new(0));
    let opened: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let mut h = Harness::new(Screen::Home);
    let count = asked.clone();
    let page = format!("{RELEASES_PAGE}/tag/v0.1.0-alpha.9");
    let answer = UpdateAnswer {
        state: UpdateState::Newer,
        message: "A newer version is published: 0.1.0 alpha 9.".into(),
        url: Some(page.clone()),
    };
    let record = opened.clone();
    h.app.use_updates(
        Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            answer.clone()
        }),
        Box::new(move |url| record.borrow_mut().push(url.to_string())),
    );
    assert!(Command::all().contains(&Command::CheckForUpdates), "it is in a menu");
    h.app.run_command(Command::CheckForUpdates);
    for _ in 0..200 {
        h.frame();
        if h.has(Role::Label, "A newer version is published: 0.1.0 alpha 9.") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.settle();
    assert_eq!(h.app.screen, Screen::About);
    assert_eq!(asked.load(Ordering::SeqCst), 1, "asked once");
    assert!(h.status().contains("A newer version is published"), "{}", h.status());
    h.invoke(Role::Button, "Open the release page");
    assert_eq!(*opened.borrow(), [page], "the release page, and nothing else");
    // An answer that offers a page that is not one of Express's releases offers no button at all.
    let mut h = Harness::new(Screen::Home);
    h.app.use_updates(
        Arc::new(|| UpdateAnswer {
            state: UpdateState::Error,
            message: "Odd.".into(),
            url: Some("https://example.org/".into()),
        }),
        Box::new(|_| panic!("nothing may be opened")),
    );
    h.app.run_command(Command::CheckForUpdates);
    for _ in 0..200 {
        h.frame();
        if h.has(Role::Label, "Odd.") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.settle();
    assert!(!h.has(Role::Button, "Open the release page"));
}

#[test]
fn the_about_screen_credits_the_icons_and_their_licences() {
    let mut h = Harness::new(Screen::Home);
    h.press("About and licences");
    let said: Vec<String> = h.order.iter().filter_map(|id| h.name(*id)).collect();
    for words in
        ["Lucide icons", "ISC License", "derived from the Feather project", "Copyright (c) 2013-present Cole Bemis"]
    {
        assert!(said.iter().any(|s| s.contains(words)), "the About screen says {words:?}");
    }
}

// ---- the Export screen's options for each format

/// The text of one part of a file the export made (a Word or PowerPoint file is a ZIP file of parts).
fn part_of(file: &std::path::Path, part: &str) -> String {
    use openstage_express_export::zip::{read, ReadLimits};
    let parts = read(&std::fs::read(file).unwrap(), &ReadLimits::default()).unwrap();
    let (_, bytes) = parts.into_iter().find(|(name, _)| name == part).unwrap_or_else(|| panic!("no part {part}"));
    String::from_utf8(bytes).unwrap()
}

/// The one run folder an export made inside `exports` for the example guide.
fn only_run(exports: &std::path::Path) -> PathBuf {
    let runs = files_in(&exports.join("How to submit an assignment"));
    assert_eq!(runs.len(), 1, "{runs:?}");
    runs.into_iter().next().unwrap()
}

/// The one file in a format's folder of a run.
fn only_file(run: &std::path::Path, format_folder: &str) -> PathBuf {
    let files = files_in(&run.join(format_folder));
    assert_eq!(files.len(), 1, "{files:?}");
    files.into_iter().next().unwrap()
}

#[test]
fn each_format_that_has_options_shows_them_only_while_it_is_chosen_and_names_each_for_its_format() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.app.export.can_pdf = true;
    h.invoke(Role::Button, "Export");
    // A web page and Word to begin with here; take Word away and put the PDF in: the PDF has options, the web page has none.
    h.invoke(Role::CheckBox, "Word document");
    h.invoke(Role::CheckBox, "PDF");
    h.find(Role::Heading, "Options for the PDF");
    for absent in
        ["Options for the animated GIF", "Options for the Word document", "Options for the PowerPoint presentation"]
    {
        assert!(!h.has(Role::Heading, absent), "{absent} shows before its format is chosen");
    }
    assert!(is_on(&h, Role::RadioButton, "PDF paper size A4"));
    assert!(is_on(&h, Role::RadioButton, "PDF paper turned: Upright (portrait)"));
    assert!(is_on(&h, Role::RadioButton, "PDF margin 20 millimetres"));
    assert!(is_on(&h, Role::CheckBox, "PDF: a contents list that links to each step"));
    assert!(is_on(&h, Role::CheckBox, "PDF: page numbers"));
    assert!(!is_on(&h, Role::CheckBox, "PDF: a cover page with the title and description"));
    assert_eq!(h.node(h.find(Role::TextInput, "PDF: the line at the top of every page")).value(), Some(""));
    h.invoke(Role::CheckBox, "Animated GIF");
    h.invoke(Role::CheckBox, "Word document");
    h.invoke(Role::CheckBox, "PowerPoint presentation");
    for heading in [
        "Options for the animated GIF",
        "Options for the PDF",
        "Options for the Word document",
        "Options for the PowerPoint presentation",
    ] {
        h.find(Role::Heading, heading);
    }
    // The same words on two formats are two controls, each named for its format.
    h.find(Role::CheckBox, "Word: page numbers");
    h.find(Role::CheckBox, "PDF: page numbers");
    assert!(is_on(&h, Role::RadioButton, "GIF: each step stays 3 seconds"));
    assert!(is_on(&h, Role::RadioButton, "GIF: 800 pixels across"));
    assert!(is_on(&h, Role::CheckBox, "GIF: play again and again"));
    assert!(!is_on(&h, Role::CheckBox, "GIF: start with a picture of the guide's title"));
    assert!(is_on(&h, Role::RadioButton, "Word margin 25 millimetres"));
    assert!(is_on(&h, Role::CheckBox, "PowerPoint: slide numbers"));
    assert!(is_on(&h, Role::CheckBox, "PowerPoint: the whole description of each step in its speaker notes"));
    assert!(!is_on(&h, Role::CheckBox, "PowerPoint: a slide that lists the steps"));
    // Un-choosing a format takes its options away.
    h.invoke(Role::CheckBox, "Animated GIF");
    assert!(!h.has(Role::Heading, "Options for the animated GIF"));
    // They sit under the formats and above the picture choices, in reading order.
    let at = |role: Role, words: &str| h.order.iter().position(|id| *id == h.find(role, words)).unwrap();
    let order = [
        at(Role::CheckBox, "PowerPoint presentation"),
        at(Role::Heading, "Options for the PDF"),
        at(Role::Heading, "Options for the Word document"),
        at(Role::Heading, "Options for the PowerPoint presentation"),
        at(Role::Heading, "How wide the pictures are"),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
}

#[test]
fn every_option_can_be_reached_and_changed_with_the_keyboard_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    h.invoke(Role::CheckBox, "PowerPoint presentation");
    h.focus_on(Role::Button, "Back to the guide");
    let mut seen = Vec::new();
    for _ in 0..140 {
        h.key(Key::Tab, NO_MODS);
        seen.extend(h.focused_words());
    }
    for name in [
        "Word paper size Legal",
        "Word margin 40 millimetres",
        "Word: start every step on a new page",
        "PowerPoint: a slide that lists the steps",
        "PowerPoint: the line at the foot of every slide",
    ] {
        assert!(seen.iter().any(|s| s == name), "the keyboard never reached {name:?}: {seen:?}");
    }
    h.focus_on(Role::RadioButton, "Word paper size Letter");
    h.key(Key::Space, NO_MODS);
    assert!(
        is_on(&h, Role::RadioButton, "Word paper size Letter") && !is_on(&h, Role::RadioButton, "Word paper size A4")
    );
    assert_eq!(h.focused_words().as_deref(), Some("Word paper size Letter"), "the keyboard stays where it was");
    h.focus_on(Role::CheckBox, "PowerPoint: a slide that lists the steps");
    h.key(Key::Space, NO_MODS);
    assert!(is_on(&h, Role::CheckBox, "PowerPoint: a slide that lists the steps"));
}

#[test]
fn the_options_chosen_on_the_screen_reach_the_word_file_the_presentation_and_the_gif() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, _) = export_harness(dir.path(), None);
    h.invoke(Role::Button, "Export");
    for name in ["Web page", "Animated GIF", "PowerPoint presentation"] {
        h.invoke(Role::CheckBox, name);
    }
    // Word is on to begin with (this computer pretends to have no PDF engine).
    h.invoke(Role::RadioButton, "Word paper size Letter");
    h.invoke(Role::RadioButton, "Word paper turned: On its side (landscape)");
    h.invoke(Role::CheckBox, "Word: page numbers");
    h.invoke(Role::CheckBox, "PowerPoint: a first slide with the title and description");
    h.invoke(Role::CheckBox, "PowerPoint: a slide that lists the steps");
    type_in_box(&mut h, "PowerPoint: the line at the foot of every slide", "  Team   guide ");
    h.invoke(Role::RadioButton, "GIF: each step stays 5 seconds");
    h.invoke(Role::RadioButton, "GIF: 640 pixels across");
    h.invoke(Role::CheckBox, "GIF: start with a picture of the guide's title");
    h.invoke(Role::CheckBox, "GIF: play again and again");
    h.invoke(Role::Button, "Export 3 formats");
    wait_for_export(&mut h);
    let said = h.status();
    assert!(said.starts_with("Exported 3 formats to "), "{said}");
    let run = only_run(dir.path());
    // Word: Letter paper on its side, and no page numbers.
    let word = only_file(&run, "word");
    let document = part_of(&word, "word/document.xml");
    assert!(document.contains("<w:pgSz w:w=\"15840\" w:h=\"12240\" w:orient=\"landscape\"/>"), "{document}");
    assert!(!document.contains("footerReference"), "page numbers were turned off");
    // PowerPoint: no cover slide, an agenda slide first, and the footer line, tidied.
    let deck = only_file(&run, "powerpoint");
    let first = part_of(&deck, "ppt/slides/slide1.xml");
    assert!(first.contains("<a:t>Contents</a:t>"), "the agenda comes first now there is no cover: {first}");
    assert!(first.contains("<a:t>Team guide</a:t>"), "the footer line, with its spaces tidied: {first}");
    // The GIF: every frame stays 5 seconds, there is a title card as well as the steps, and it does not loop.
    let gif = std::fs::read(only_file(&run, "gif")).unwrap();
    let delays: Vec<[u8; 2]> = gif.windows(6).filter(|w| w[..3] == [0x21, 0xF9, 0x04]).map(|w| [w[4], w[5]]).collect();
    let d = openstage_express_export::demo::demo();
    let frames = openstage_express_export::plan::plan(
        &d.document.guide,
        &d.pictures,
        &openstage_capture_render::BlockText,
        &openstage_express_export::ExportOptions::default(),
    )
    .steps
    .len();
    assert_eq!(delays.len(), frames + 1, "a frame for each step (a card when it has no picture) and one for the title");
    assert!(delays.iter().all(|d| *d == 500u16.to_le_bytes()), "5 seconds is 500 hundredths: {delays:?}");
    assert_eq!(u16::from_le_bytes([gif[6], gif[7]]), 640, "640 pixels across");
    assert!(!gif.windows(11).any(|w| w == b"NETSCAPE2.0"), "it plays once");
}

#[test]
fn the_options_chosen_are_kept_in_the_settings_and_are_there_the_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = picture_harness(dir.path(), AppSettings::default());
    h.invoke(Role::Button, "Export");
    for name in ["Animated GIF", "PowerPoint presentation"] {
        h.invoke(Role::CheckBox, name);
    }
    h.invoke(Role::RadioButton, "GIF: each step stays 8 seconds");
    h.invoke(Role::CheckBox, "PowerPoint: a slide that lists the steps");
    type_in_box(&mut h, "PowerPoint: the line at the foot of every slide", "Team");
    h.settle();
    let path = dir.path().join("settings.json");
    let kept = crate::settings::load(&path).0;
    assert_eq!(kept.export_options.gif.seconds, 8);
    assert!(kept.export_options.powerpoint.agenda_slide);
    assert_eq!(kept.export_options.powerpoint.footer_text, "Team");
    // Another run of the program, from the saved settings.
    let mut again = picture_harness(dir.path(), kept);
    again.invoke(Role::Button, "Export");
    assert!(is_on(&again, Role::RadioButton, "GIF: each step stays 8 seconds"));
    assert!(!is_on(&again, Role::RadioButton, "GIF: each step stays 3 seconds"));
    assert!(is_on(&again, Role::CheckBox, "PowerPoint: a slide that lists the steps"));
    assert_eq!(
        again.node(again.find(Role::TextInput, "PowerPoint: the line at the foot of every slide")).value(),
        Some("Team")
    );
}

// ---- the logo and the watermark

/// A PNG file of one colour in `folder`.
fn write_logo(folder: &std::path::Path, name: &str, colour: openstage_capture_render::Rgb) -> PathBuf {
    let mut canvas = openstage_capture_render::Canvas::new(60, 30);
    canvas.clear(colour);
    let path = folder.join(name);
    std::fs::write(&path, openstage_express_export::picture::encode_png(&canvas)).unwrap();
    path
}

/// The export screen over the example guide, with a stand-in for the picture dialog that answers with `chosen`.
fn logo_harness(dir: &std::path::Path, chosen: Option<PathBuf>) -> Harness {
    let (mut h, _) = export_harness(&dir.join("exports"), None);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_file_chooser(Box::new(move |_, kind| {
        assert_eq!(kind, crate::ui::app::FileKind::Picture, "the dialog asks for a picture");
        chosen.clone()
    }));
    h.app.screen = Screen::Editor;
    h.settle();
    h.invoke(Role::Button, "Export");
    h
}

#[test]
fn the_logo_card_offers_a_picture_a_watermark_and_a_powerpoint_logo_each_named_for_what_it_does() {
    let dir = tempfile::tempdir().unwrap();
    let h = logo_harness(dir.path(), None);
    h.find(Role::Heading, "A logo or watermark picture");
    h.find(Role::Label, "Logo picture: none chosen");
    assert!(h.node(h.find(Role::Button, "Take the picture away")).is_disabled(), "nothing to take away");
    assert!(!is_on(&h, Role::CheckBox, "Watermark: lay the picture over every picture"));
    for spot in crate::export_options::Spot::ALL {
        assert_eq!(
            is_on(&h, Role::RadioButton, &format!("Watermark place: {}", spot.name())),
            spot == crate::export_options::Spot::BottomRight,
            "{}",
            spot.name()
        );
    }
    assert!(is_on(&h, Role::RadioButton, "Watermark opacity 30 percent"));
    assert!(is_on(&h, Role::RadioButton, "Watermark width, as a share of the picture's width: 20 percent"));
    assert!(is_on(&h, Role::RadioButton, "Watermark room from the edge: 2 percent"));
    assert!(!is_on(&h, Role::CheckBox, "PowerPoint: put the picture in the corner of every slide"));
    assert_eq!(
        h.node(h.find(Role::TextInput, "PowerPoint: what a screen reader says for the logo")).value(),
        Some("Logo")
    );
    // The nine places are in reading order, row by row.
    let at = |words: &str| h.order.iter().position(|id| *id == h.find(Role::RadioButton, words)).unwrap();
    let places: Vec<usize> =
        crate::export_options::Spot::ALL.iter().map(|s| at(&format!("Watermark place: {}", s.name()))).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "{places:?}");
}

#[test]
fn a_chosen_picture_is_shown_and_can_be_taken_away_and_cancelling_the_dialog_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let logo = write_logo(dir.path(), "logo.png", openstage_capture_render::Rgb(255, 0, 255));
    let mut h = logo_harness(dir.path(), Some(logo.clone()));
    h.invoke(Role::Button, "Choose a picture...");
    h.find(Role::Label, &format!("Logo picture: {}", logo.display()));
    assert!(h.status().starts_with("Chosen: "), "{}", h.status());
    assert!(!h.node(h.find(Role::Button, "Take the picture away")).is_disabled());
    h.invoke(Role::Button, "Take the picture away");
    h.find(Role::Label, "Logo picture: none chosen");
    let mut cancelled = logo_harness(dir.path(), None);
    cancelled.invoke(Role::Button, "Choose a picture...");
    cancelled.find(Role::Label, "Logo picture: none chosen");
}

#[test]
fn a_watermark_chosen_on_the_screen_is_drawn_into_the_pictures_the_export_makes() {
    use openstage_express_export::picture::decode_png;
    let dir = tempfile::tempdir().unwrap();
    let logo = write_logo(dir.path(), "logo.png", openstage_capture_render::Rgb(255, 0, 255));
    let mut h = logo_harness(dir.path(), Some(logo));
    for name in ["Web page", "Word document"] {
        h.invoke(Role::CheckBox, name);
    }
    h.invoke(Role::CheckBox, "Pictures (PNG)");
    h.invoke(Role::Button, "Choose a picture...");
    h.invoke(Role::CheckBox, "Watermark: lay the picture over every picture");
    h.invoke(Role::RadioButton, "Watermark place: Top left");
    h.invoke(Role::RadioButton, "Watermark opacity 100 percent");
    h.invoke(Role::RadioButton, "Watermark room from the edge: 0 percent");
    h.invoke(Role::Button, "Export 1 format");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 1 format to "), "{}", h.status());
    let run = only_run(&dir.path().join("exports"));
    let first = files_in(&run.join("images")).remove(0);
    let picture = decode_png(&std::fs::read(first).unwrap()).unwrap();
    assert_eq!(&picture.bgra[..3], &[255, 0, 255], "the top left corner is the watermark");
    let last = picture.bgra.len() - 4;
    assert_ne!(&picture.bgra[last..last + 3], &[255, 0, 255], "and the far corner is not");
    // The choices are kept for next time.
    let kept = &h.app.settings.export_options;
    assert!(
        kept.watermark.on
            && kept.watermark.place == crate::export_options::Spot::TopLeft
            && kept.watermark.opacity == 100
    );
}

#[test]
fn a_watermark_with_no_usable_picture_stops_the_export_and_says_why_and_nothing_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = logo_harness(dir.path(), None);
    h.invoke(Role::CheckBox, "Watermark: lay the picture over every picture");
    h.invoke(Role::Button, "Export 2 formats");
    let said = h.status();
    assert!(
        said.starts_with(
            "Nothing was exported. The picture for the watermark or the PowerPoint logo cannot be used: No picture is chosen."
        ),
        "{said}"
    );
    assert!(!h.app.is_exporting());
    assert!(!dir.path().join("exports").join("How to submit an assignment").exists(), "no folder was made");
    // A file that is not a PNG, and one that is not there.
    let text = dir.path().join("logo.png");
    std::fs::write(&text, b"not a picture").unwrap();
    h.app.export.options.logo_file = text.display().to_string();
    h.invoke(Role::Button, "Export 2 formats");
    assert!(h.status().contains("is not a PNG file"), "{}", h.status());
    h.app.export.options.logo_file = dir.path().join("gone.png").display().to_string();
    h.invoke(Role::Button, "Export 2 formats");
    assert!(h.status().contains("could not be found"), "{}", h.status());
    // Turned off, the picture is not read at all: a bad file is no trouble.
    h.invoke(Role::CheckBox, "Watermark: lay the picture over every picture");
    h.invoke(Role::Button, "Export 2 formats");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 2 formats"), "{}", h.status());
}

#[test]
fn the_powerpoint_logo_puts_the_picture_on_every_slide_with_the_words_that_were_typed() {
    let dir = tempfile::tempdir().unwrap();
    let logo = write_logo(dir.path(), "logo.png", openstage_capture_render::Rgb(10, 20, 200));
    let mut h = logo_harness(dir.path(), Some(logo));
    for name in ["Web page", "Word document", "PowerPoint presentation"] {
        h.invoke(Role::CheckBox, name);
    }
    h.invoke(Role::Button, "Choose a picture...");
    h.invoke(Role::CheckBox, "PowerPoint: put the picture in the corner of every slide");
    type_in_box(&mut h, "PowerPoint: what a screen reader says for the logo", "The Acme logo");
    h.invoke(Role::Button, "Export 1 format");
    wait_for_export(&mut h);
    assert!(h.status().starts_with("Exported 1 format to "), "{}", h.status());
    let deck = only_file(&only_run(&dir.path().join("exports")), "powerpoint");
    let slide = part_of(&deck, "ppt/slides/slide2.xml");
    assert!(slide.contains("name=\"Logo\" descr=\"The Acme logo\""), "{slide}");
    let cover = part_of(&deck, "ppt/slides/slide1.xml");
    assert!(cover.contains("name=\"Logo\""), "the cover too");
}

// ---- export templates

/// The Export screen over the example guide with settings kept in `dir` (so templates are in `dir/Export templates`), and a stand-in
/// for the file dialog that answers with `chosen`.
fn template_harness(dir: &std::path::Path, chosen: Option<PathBuf>) -> Harness {
    let mut h = picture_harness(dir, AppSettings::default());
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_file_chooser(Box::new(move |_, kind| {
        assert_eq!(kind, crate::ui::app::FileKind::Template, "the dialog asks for a template");
        chosen.clone()
    }));
    h.app.screen = Screen::Editor;
    h.settle();
    h.invoke(Role::Button, "Export");
    h
}

const TEMPLATE_NAME_BOX: &str = "Name for a new template";
const SAVE_TEMPLATE: &str = "Save these choices as a template";

#[test]
fn the_template_card_says_there_are_none_and_will_not_save_without_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = template_harness(dir.path(), None);
    h.find(Role::Heading, "Export templates");
    h.find(Role::Label, "No template is saved yet.");
    assert!(h.node(h.find(Role::Button, SAVE_TEMPLATE)).is_disabled(), "no name, no template");
    h.find(Role::Button, "Use a template from a file...");
    assert!(!h.node(h.find(Role::Button, "Open the templates folder")).is_disabled());
    type_in_box(&mut h, TEMPLATE_NAME_BOX, "Handout");
    assert!(!h.node(h.find(Role::Button, SAVE_TEMPLATE)).is_disabled());
    type_in_box(&mut h, TEMPLATE_NAME_BOX, "   ");
    assert!(h.node(h.find(Role::Button, SAVE_TEMPLATE)).is_disabled(), "spaces are not a name");
    // The card is the first thing on the screen, above the formats.
    let at = |role: Role, words: &str| h.order.iter().position(|id| *id == h.find(role, words)).unwrap();
    assert!(at(Role::Heading, "Export templates") < at(Role::Heading, "Formats"));
}

#[test]
fn a_template_is_saved_in_its_folder_listed_and_used_to_bring_the_choices_back_but_not_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = template_harness(dir.path(), None);
    // Choose things: a GIF and Word as well, a narrower picture, Letter paper in Word, a line in the PowerPoint footer.
    h.invoke(Role::CheckBox, "Word document");
    h.invoke(Role::CheckBox, "Animated GIF");
    h.invoke(Role::CheckBox, "PowerPoint presentation");
    h.invoke(Role::RadioButton, "Picture width 800 pixels");
    h.invoke(Role::RadioButton, "Word paper size Letter");
    h.invoke(Role::RadioButton, "GIF: each step stays 8 seconds");
    type_in_box(&mut h, "PowerPoint: the line at the foot of every slide", "Team");
    type_in_box(&mut h, TEMPLATE_NAME_BOX, "  My   handout ");
    h.invoke(Role::Button, SAVE_TEMPLATE);
    let saved = dir.path().join("Export templates").join("My handout.osexport");
    assert!(
        saved.is_file(),
        "{:?}",
        std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.path()).collect::<Vec<_>>()
    );
    assert!(h.status().starts_with("Saved the template as My handout.osexport in "), "{}", h.status());
    h.find(Role::Button, "Use the template My handout");
    assert_eq!(h.node(h.find(Role::TextInput, TEMPLATE_NAME_BOX)).value(), Some(""), "the box is empty again");
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(text.contains("\"pictureWidth\": 800") && text.contains("\"footerText\": \"Team\""), "{text}");
    assert!(!text.contains("exports") && !text.contains("openFolder"), "the folder is not in it: {text}");
    // Change everything, then use the template: the choices are the saved ones again.
    h.invoke(Role::CheckBox, "Animated GIF");
    h.invoke(Role::CheckBox, "PowerPoint presentation");
    h.invoke(Role::RadioButton, "Picture width 1920 pixels");
    h.invoke(Role::RadioButton, "Word paper size A4");
    h.invoke(Role::CheckBox, "Word document");
    let folder_before = h.app.export.folder.clone();
    h.app.export.open_after = false;
    h.invoke(Role::Button, "Use the template My handout");
    assert!(h.status().starts_with("Using the template My handout."), "{}", h.status());
    assert!(is_on(&h, Role::RadioButton, "Picture width 800 pixels"));
    assert!(is_on(&h, Role::RadioButton, "Word paper size Letter"));
    assert!(is_on(&h, Role::RadioButton, "GIF: each step stays 8 seconds"));
    assert!(is_on(&h, Role::CheckBox, "Animated GIF") && is_on(&h, Role::CheckBox, "PowerPoint presentation"));
    assert!(is_on(&h, Role::CheckBox, "Word document"));
    assert_eq!(
        h.node(h.find(Role::TextInput, "PowerPoint: the line at the foot of every slide")).value(),
        Some("Team")
    );
    assert_eq!(h.app.export.folder, folder_before, "where exports go is not the template's");
    assert!(!h.app.export.open_after, "nor is whether to open the folder");
    // A second template with the same name does not replace the first.
    type_in_box(&mut h, TEMPLATE_NAME_BOX, "My handout");
    h.invoke(Role::Button, SAVE_TEMPLATE);
    assert!(dir.path().join("Export templates").join("My handout (2).osexport").is_file());
    h.find(Role::Button, "Use the template My handout (2)");
}

#[test]
fn a_template_chosen_from_a_file_is_used_and_one_that_cannot_be_read_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    // Make a template with one app, then use it from its file with another, as if it had been sent.
    let mut maker = template_harness(dir.path(), None);
    maker.invoke(Role::RadioButton, "Picture width 640 pixels");
    type_in_box(&mut maker, TEMPLATE_NAME_BOX, "Sent");
    maker.invoke(Role::Button, SAVE_TEMPLATE);
    let file = dir.path().join("Export templates").join("Sent.osexport");
    let other = tempfile::tempdir().unwrap();
    let mut h = template_harness(other.path(), Some(file));
    assert!(is_on(&h, Role::RadioButton, "Picture width 1280 pixels"));
    h.invoke(Role::Button, "Use a template from a file...");
    assert!(is_on(&h, Role::RadioButton, "Picture width 640 pixels"), "{}", h.status());
    assert!(h.status().starts_with("Using the template Sent."), "{}", h.status());
    // Something that is not a template: refused in words, nothing changed.
    let junk = other.path().join("junk.osexport");
    std::fs::write(&junk, "{ not json").unwrap();
    let mut bad = template_harness(other.path(), Some(junk));
    bad.invoke(Role::RadioButton, "Picture width 1600 pixels");
    bad.invoke(Role::Button, "Use a template from a file...");
    assert!(bad.status().starts_with("The template was not used. That file is not a template"), "{}", bad.status());
    assert!(is_on(&bad, Role::RadioButton, "Picture width 1600 pixels"), "nothing changed");
    // Cancelling the dialog does nothing at all.
    let mut cancelled = template_harness(other.path(), None);
    cancelled.invoke(Role::RadioButton, "Picture width 1600 pixels");
    cancelled.invoke(Role::Button, "Use a template from a file...");
    assert!(is_on(&cancelled, Role::RadioButton, "Picture width 1600 pixels"));
}

#[test]
fn a_templates_logo_goes_with_it_to_another_computer_and_a_pdf_is_left_out_where_none_can_be_made() {
    let dir = tempfile::tempdir().unwrap();
    let logo = write_logo(dir.path(), "mine.png", openstage_capture_render::Rgb(5, 6, 7));
    let mut maker = template_harness(dir.path(), None);
    maker.app.export.can_pdf = true;
    maker.invoke(Role::CheckBox, "PDF");
    maker.app.export.options.logo_file = logo.display().to_string();
    maker.app.export.options.watermark.on = true;
    maker.app.export.options.watermark.place = crate::export_options::Spot::Centre;
    type_in_box(&mut maker, TEMPLATE_NAME_BOX, "Branded");
    maker.invoke(Role::Button, SAVE_TEMPLATE);
    let file = dir.path().join("Export templates").join("Branded.osexport");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"logoPng\": \""), "the picture is inside the template");
    assert!(
        !text.contains("mine.png") && !text.contains(&dir.path().display().to_string().replace('\\', "\\\\")),
        "and not its place on this computer: {text}"
    );
    // Another computer: no such picture, and no PDF engine.
    let other = tempfile::tempdir().unwrap();
    let mut h = template_harness(other.path(), Some(file));
    assert!(!h.app.export.can_pdf);
    h.invoke(Role::Button, "Use a template from a file...");
    let used = &h.app.export.options;
    assert!(used.watermark.on && used.watermark.place == crate::export_options::Spot::Centre);
    let extracted = PathBuf::from(&used.logo_file);
    assert!(extracted.starts_with(other.path().join("Export templates").join("pictures")), "{extracted:?}");
    assert_eq!(std::fs::read(&extracted).unwrap(), std::fs::read(&logo).unwrap());
    assert!(!h.app.export.selection.contains(crate::export_run::Format::Pdf), "no PDF engine here, so no PDF");
    assert!(h.app.export.selection.contains(crate::export_run::Format::Html));
    h.find(Role::Label, &format!("Logo picture: {}", extracted.display()));
}

#[test]
fn the_templates_folder_can_be_opened_and_is_made_if_it_is_not_there_yet() {
    let dir = tempfile::tempdir().unwrap();
    let opened: Opened = Rc::default();
    let mut h = Harness::new(Screen::Editor);
    let record = Rc::clone(&opened);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app
        .with_system(
            dir.path().join("exports"),
            false,
            Box::new(|_| None),
            Box::new(move |folder| record.borrow_mut().push(folder.to_path_buf())),
        )
        .with_settings(AppSettings::default(), Some(dir.path().join("settings.json")), None);
    h.app.screen = Screen::Editor;
    h.settle();
    h.invoke(Role::Button, "Export");
    assert!(!dir.path().join("Export templates").exists());
    h.invoke(Role::Button, "Open the templates folder");
    assert!(dir.path().join("Export templates").is_dir());
    assert_eq!(*opened.borrow(), [dir.path().join("Export templates")]);
}

// ---- the first run and the language of the program

/// The home screen with settings kept in `dir`, as the program is the first time (a settings file that is not there yet).
fn first_run_harness(dir: &std::path::Path, windows_language: &str) -> Harness {
    let mut h = Harness::new(Screen::Home);
    let app = std::mem::replace(&mut h.app, App::new(Screen::Home));
    h.app = app.with_settings(AppSettings::default(), Some(dir.join("settings.json")), None);
    h.app.start_first_run_if_new(windows_language);
    h.settle();
    h
}

#[test]
fn the_first_run_starts_on_the_welcome_page_in_the_language_windows_uses_and_start_goes_home_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = first_run_harness(dir.path(), "de-DE");
    assert_eq!(h.app.screen, Screen::Welcome);
    assert_eq!(h.app.settings.interface_language, crate::i18n::Lang::De, "Windows is set to German");
    h.find(Role::Heading, "Willkommen bei OpenStage Capture Express");
    for (words, on) in [
        ("Sprache des Programms: English", false),
        ("Sprache des Programms: Deutsch", true),
        ("Sprache des Programms: Fran\u{e7}ais", false),
    ] {
        assert_eq!(is_on(&h, Role::RadioButton, words), on, "{words}");
    }
    h.find(Role::Heading, "Was das Programm tut und nicht tut");
    h.find(Role::Heading, "Wo Ihre Anleitungen gespeichert werden");
    h.find(Role::Button, "Anderen Ordner w\u{e4}hlen...");
    h.find(Role::Button, "Zuerst die Beispielanleitung ansehen");
    assert!(h.status().starts_with("Willkommen."), "{}", h.status());
    h.invoke(Role::Button, "Starten");
    assert_eq!(h.app.screen, Screen::Home);
    assert!(h.app.settings.first_run_done);
    let kept = crate::settings::load(&dir.path().join("settings.json")).0;
    assert!(kept.first_run_done && kept.interface_language == crate::i18n::Lang::De, "what was chosen is kept");
    // Run again with the saved settings: no welcome.
    let mut again = Harness::new(Screen::Home);
    let app = std::mem::replace(&mut again.app, App::new(Screen::Home));
    again.app = app.with_settings(kept, Some(dir.path().join("settings.json")), None);
    again.app.start_first_run_if_new("fr-FR");
    assert_eq!(again.app.screen, Screen::Home);
}

#[test]
fn a_language_windows_uses_that_is_not_german_or_french_starts_the_program_in_english_and_nothing_is_forced() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = first_run_harness(dir.path(), "ja-JP");
    assert_eq!(h.app.settings.interface_language, crate::i18n::Lang::En);
    assert!(is_on(&h, Role::RadioButton, "Language of the program: English"));
    // The person can choose another, and it is kept at once.
    h.invoke(Role::RadioButton, "Language of the program: Fran\u{e7}ais");
    assert_eq!(h.app.settings.interface_language, crate::i18n::Lang::Fr);
    assert_eq!(crate::settings::load(&dir.path().join("settings.json")).0.interface_language, crate::i18n::Lang::Fr);
}

#[test]
fn the_welcome_page_can_open_the_example_guide_choose_colours_and_is_reachable_by_keyboard() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = first_run_harness(dir.path(), "en-US");
    h.invoke(Role::RadioButton, "Dark");
    assert_eq!(h.app.settings.appearance, Appearance::Dark);
    h.focus_on(Role::RadioButton, "Language of the program: English");
    let mut seen = Vec::new();
    for _ in 0..30 {
        h.key(Key::Tab, NO_MODS);
        seen.extend(h.focused_words());
    }
    for must in [
        "Language of the program: Deutsch",
        "Light",
        "Choose another folder...",
        "Start",
        "Look at the example guide first",
    ] {
        assert!(seen.iter().any(|s| s == must), "the keyboard never reached {must:?}: {seen:?}");
    }
    h.invoke(Role::Button, "Look at the example guide first");
    assert_eq!(h.app.screen, Screen::Editor);
    assert!(h.app.settings.first_run_done, "the page is not shown again");
}

#[test]
fn a_settings_file_from_before_there_was_a_welcome_page_does_not_bring_it_back_and_a_missing_one_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, br#"{"showCursor": false}"#).unwrap();
    let (old, _) = crate::settings::load(&path);
    assert!(old.first_run_done, "an existing settings file means the program has been used");
    assert_eq!(old.interface_language, crate::i18n::Lang::En);
    let (fresh, note) = crate::settings::load(&dir.path().join("nothing.json"));
    assert!(!fresh.first_run_done && note.is_none(), "no file: the first run");
    std::fs::write(&path, br#"{"firstRunDone": false, "interfaceLanguage": "de"}"#).unwrap();
    let (saved, _) = crate::settings::load(&path);
    assert!(!saved.first_run_done && saved.interface_language == crate::i18n::Lang::De);
    std::fs::write(&path, br#"{"interfaceLanguage": "klingon"}"#).unwrap();
    assert_eq!(
        crate::settings::load(&path).0.interface_language,
        crate::i18n::Lang::En,
        "an unknown language is English"
    );
}

#[test]
fn settings_offer_the_language_of_the_program_and_choosing_one_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = picture_harness(dir.path(), AppSettings { first_run_done: true, ..AppSettings::default() });
    h.app.screen = Screen::Settings;
    h.settle();
    h.find(Role::Heading, "Language of the program");
    assert!(is_on(&h, Role::RadioButton, "Language of the program: English"));
    h.invoke(Role::RadioButton, "Language of the program: Deutsch");
    assert_eq!(h.app.settings.interface_language, crate::i18n::Lang::De);
    assert_eq!(crate::settings::load(&dir.path().join("settings.json")).0.interface_language, crate::i18n::Lang::De);
    // The language is the thread's, so another test is not changed by this one.
    crate::i18n::set_language(crate::i18n::Lang::En);
}

// ---- the program in German and in French

/// Put the program in `lang` and say what every screen in `screens` shows, then return the texts the catalog did not have.
fn missing_words_on(lang: crate::i18n::Lang, screens: &[Screen]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let mut h = picture_harness(dir.path(), AppSettings { first_run_done: true, ..AppSettings::default() });
    h.app.settings.interface_language = lang;
    let _ = crate::i18n::take_missing();
    for screen in screens {
        h.app.screen = *screen;
        h.settle();
        h.settle();
    }
    let missing = crate::i18n::take_missing();
    crate::i18n::set_language(crate::i18n::Lang::En);
    missing
}

const EVERY_SCREEN: [Screen; 9] = [
    Screen::Home,
    Screen::Editor,
    Screen::Export,
    Screen::Settings,
    Screen::About,
    Screen::Trash,
    Screen::DeletedSteps,
    Screen::OpenCopy,
    Screen::Welcome,
];

#[test]
fn every_screen_in_french_and_in_german_is_in_the_catalog_with_no_english_left_in_what_it_says() {
    for lang in [crate::i18n::Lang::Fr, crate::i18n::Lang::De] {
        let missing = missing_words_on(lang, &EVERY_SCREEN);
        assert!(missing.is_empty(), "{lang:?}: {missing:#?}");
    }
}

#[test]
fn the_menus_the_command_search_and_the_keys_list_are_in_the_language_too() {
    for lang in [crate::i18n::Lang::Fr, crate::i18n::Lang::De] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = picture_harness(dir.path(), AppSettings { first_run_done: true, ..AppSettings::default() });
        h.app.settings.interface_language = lang;
        let _ = crate::i18n::take_missing();
        h.settle();
        for command in crate::ui::commands::MENUS.iter().flat_map(|m| m.items.iter().flatten()) {
            let _ = command.words();
            let _ = command.what_for();
            let _ = command.menu();
        }
        h.app.run_command(crate::ui::commands::Command::KeyboardKeys);
        h.settle();
        h.app.run_command(crate::ui::commands::Command::SearchCommands);
        h.settle();
        let missing = crate::i18n::take_missing();
        crate::i18n::set_language(crate::i18n::Lang::En);
        assert!(missing.is_empty(), "{lang:?}: {missing:#?}");
    }
}

#[test]
fn the_words_reach_what_a_screen_reader_reads_and_the_status_line_in_each_language() {
    use crate::i18n::Lang;
    for (lang, start, undo, added) in [
        (
            Lang::Fr,
            "D\u{e9}marrer la capture",
            "Annuler",
            "Une \u{e9}tape vide a \u{e9}t\u{e9} ajout\u{e9}e. Saisissez son titre.",
        ),
        (
            Lang::De,
            "Aufnahme starten",
            "R\u{fc}ckg\u{e4}ngig",
            "Ein leerer Schritt wurde hinzugef\u{fc}gt. Geben Sie seinen Titel ein.",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = picture_harness(dir.path(), AppSettings { first_run_done: true, ..AppSettings::default() });
        h.app.settings.interface_language = lang;
        h.app.screen = Screen::Home;
        h.settle();
        h.find(Role::Button, start);
        assert!(!h.has(Role::Button, "Start capturing"), "{lang:?}: the English name is gone");
        h.app.screen = Screen::Editor;
        h.settle();
        h.find(Role::Button, undo);
        h.app.run_command(crate::ui::commands::Command::AddStep);
        h.settle();
        assert_eq!(h.status(), added, "{lang:?}");
        crate::i18n::set_language(Lang::En);
    }
}

#[test]
fn english_stays_english_and_a_change_of_language_is_seen_at_once_and_given_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = picture_harness(dir.path(), AppSettings { first_run_done: true, ..AppSettings::default() });
    h.app.screen = Screen::Home;
    h.settle();
    h.find(Role::Button, "Start capturing");
    h.app.settings.interface_language = crate::i18n::Lang::De;
    h.settle();
    h.find(Role::Button, "Aufnahme starten");
    h.app.settings.interface_language = crate::i18n::Lang::En;
    h.settle();
    h.find(Role::Button, "Start capturing");
    assert!(crate::i18n::take_missing().is_empty());
}
