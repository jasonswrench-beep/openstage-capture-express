// SPDX-License-Identifier: Apache-2.0
//! The Settings screen (spec section 4.2): one plain page, with the less used choices folded under "Advanced". Every choice is a
//! radio button, a check box or a button, so it works the same by keyboard and with a screen reader. Each change is saved at once and
//! said in the status line.

use eframe::egui::{self, RichText};
use openstage_express_core::cues::Cue;
use openstage_express_core::hotkey::{HotkeyAction, HotkeySet};

use super::widgets::{self, palette};
use crate::i18n::{k, tr, tt};
use crate::settings::{
    AppSettings, Appearance, KeyChoice, ModeChoice, TitleLanguage, SCREENSHOT_DELAYS_MS, TYPING_DELAYS_MS,
};

/// What the screen shows besides the settings themselves.
pub struct SettingsInfo {
    pub guides_folder: String,
    pub exports_folder: String,
    /// The hotkeys in a sentence (empty if none could be set).
    pub hotkeys: String,
    /// Something to tell the person about the settings file (damaged, newer), if anything.
    pub note: Option<String>,
    /// For a picture of the lower part of the page: how far down to scroll it (`--scroll`). Never set when a person is using it.
    pub scroll: Option<f32>,
}

/// What the person asked for on this screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    Back,
    ChooseGuidesFolder,
    ChooseExportsFolder,
    /// Something was changed (the caller saves).
    Changed,
    /// A hotkey was changed (the caller saves, and has the hotkeys set again).
    HotkeysChanged,
    /// The person pressed a button to hear a cue sound (whether or not it is turned on).
    Hear(Cue),
}

/// The three boxes where hotkeys are typed, and what they say about the last try. The keys are typed as words (such as
/// `Ctrl+Shift+F7`) and used when the person leaves the box, with Tab or Enter.
#[derive(Debug, Default)]
pub struct HotkeyEdit {
    /// What is typed in each box, in the order of [`HotkeyAction::ALL`].
    texts: [String; 3],
    /// Why the last try in each box was not used, in words.
    problems: [Option<String>; 3],
    /// The keys the boxes were last filled from, to fill them again when they change another way (the usual keys button).
    filled_for: Option<HotkeySet>,
    /// Something to say in the status line, which a screen reader announces.
    said: Option<String>,
}

impl HotkeyEdit {
    /// What to announce, once.
    pub fn take_said(&mut self) -> Option<String> {
        self.said.take()
    }

    fn fill(&mut self, keys: &HotkeySet) {
        for (i, (_, key)) in keys.entries().iter().enumerate() {
            self.texts[i] = key.describe();
        }
        self.filled_for = Some(*keys);
    }
}

fn seconds_words(ms: u64) -> String {
    if ms == 0 {
        "None".to_string()
    } else if ms.is_multiple_of(1000) {
        if ms == 1000 {
            tr("1 second")
        } else {
            crate::i18n::trf("{1} seconds", &[&(ms / 1000)])
        }
    } else {
        tt(format!("{ms} milliseconds"))
    }
}

pub fn show(
    ui: &mut egui::Ui,
    settings: &mut AppSettings,
    edit: &mut HotkeyEdit,
    info: &SettingsInfo,
) -> SettingsAction {
    let before = settings.clone();
    let mut action = SettingsAction::None;
    if super::shell::screen_header(ui, "settings-top", tr("Back to guides"), tr("Settings"), false) {
        action = SettingsAction::Back;
    }
    egui::CentralPanel::default().frame(super::shell::page_frame(ui)).show(ui, |ui| {
        let p = palette(ui);
        let mut page = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(y) = info.scroll {
            page = page.vertical_scroll_offset(y);
        }
        page.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.set_max_width(ui.available_width().min(super::shell::PAGE_WIDTH));
            if let Some(note) = &info.note {
                ui.label(RichText::new(note).color(p.text));
            }

widgets::card_frame(ui).show(ui, |ui| {
ui.set_width(ui.available_width());
            widgets::subheading(ui, tr("Language of the program"));
            ui.label(
                RichText::new(tr("The words on the buttons, in the menus and in the status line. It changes at once. Words not translated yet stay in English."))
                    .color(p.muted),
            );
            ui.horizontal_wrapped(|ui| {
                for lang in crate::i18n::Lang::ALL {
                    let r = ui.radio_value(&mut settings.interface_language, lang, lang.own_name());
                    let name = tt(format!("Language of the program: {}", lang.own_name()));
                    ui.ctx().accesskit_node_builder(r.id, move |node| node.set_label(name));
                    widgets::ring(ui, &r);
                }
            });
});
ui.add_space(12.0);
widgets::card_frame(ui).show(ui, |ui| {
ui.set_width(ui.available_width());
            widgets::subheading(ui, tr("Appearance"));
            for (value, words) in
                [(Appearance::System, super::commands::on_this_system(k("Follow Windows"), k("Follow the Mac"))), (Appearance::Light, k("Light")), (Appearance::Dark, k("Dark"))]
            {
                let r = ui.radio_value(&mut settings.appearance, value, tr(words));
                widgets::ring(ui, &r);
            }

});
ui.add_space(12.0);
widgets::card_frame(ui).show(ui, |ui| {
ui.set_width(ui.available_width());
            widgets::subheading(ui, tr("Capturing"));
            ui.label(RichText::new(tr("A click makes a step:")).color(p.muted));
            for (value, words) in [
                (ModeChoice::OnClick, k("every time")),
                (ModeChoice::WithKey, k("only when I hold a key while I click")),
                (ModeChoice::ExceptKey, k("every time except when I hold a key while I click")),
                (ModeChoice::HotkeyOnly, k("never. Only the capture now hotkey makes a step")),
            ] {
                let r = ui.radio_value(&mut settings.capture_mode, value, tr(words));
                widgets::ring(ui, &r);
            }
            let uses_key = matches!(settings.capture_mode, ModeChoice::WithKey | ModeChoice::ExceptKey);
            ui.label(RichText::new(tr("The key to hold:")).color(p.muted));
            ui.horizontal(|ui| {
                for key in [KeyChoice::Ctrl, KeyChoice::Shift, KeyChoice::Alt] {
                    let r = ui.add_enabled(uses_key, egui::RadioButton::new(settings.capture_key == key, key.name()));
                    widgets::ring(ui, &r);
                    if r.clicked() {
                        settings.capture_key = key;
                    }
                }
            });
            for (value, words) in [
                (&mut settings.show_cursor, k("Draw a pointer at each click")),
                (&mut settings.mark_clicked_area, k("Draw a circle round each click")),
                (&mut settings.capture_typing, k("Make a step for what I type (never for a password)")),
                (&mut settings.say_field_not_text, k("Say which field was typed in, not what was typed")),
                (&mut settings.focused_view_for_new_steps, k("Start new steps with a close-up of the click")),
            ] {
                let r = ui.checkbox(value, tr(words));
                widgets::ring(ui, &r);
            }
            ui.label(RichText::new(tr("The language of step titles:")).color(p.muted));
            ui.horizontal(|ui| {
                for language in [TitleLanguage::En, TitleLanguage::De, TitleLanguage::Fr] {
                    let r = ui.radio_value(&mut settings.title_language, language, tr(language.name()));
                    widgets::ring(ui, &r);
                }
            });
            ui.label(
                RichText::new(tr("Changes to capturing apply the next time you start capturing."))
                    .size(13.5)
                    .color(p.muted),
            );

});
ui.add_space(12.0);
widgets::card_frame(ui).show(ui, |ui| {
ui.set_width(ui.available_width());
            widgets::subheading(ui, tr("Folders"));
            let guides = ui.label(RichText::new(&info.guides_folder).color(p.text));
            let name = tt(format!("Guides folder: {}", info.guides_folder));
            ui.ctx().accesskit_node_builder(guides.id, |node| node.set_label(name));
            if widgets::button(ui, tr("Choose guides folder...")).clicked() {
                action = SettingsAction::ChooseGuidesFolder;
            }
            let exports = ui.label(RichText::new(&info.exports_folder).color(p.text));
            let name = tt(format!("Exports folder: {}", info.exports_folder));
            ui.ctx().accesskit_node_builder(exports.id, |node| node.set_label(name));
            if widgets::button(ui, tr("Choose exports folder...")).clicked() {
                action = SettingsAction::ChooseExportsFolder;
            }
            let r = ui.checkbox(&mut settings.open_folder_after_export, "Open the folder when an export is done");
            widgets::ring(ui, &r);

});
ui.add_space(12.0);
widgets::card_frame(ui).show(ui, |ui| {
ui.set_width(ui.available_width());
            widgets::subheading(ui, tr("Hotkeys"));
            let words = if info.hotkeys.is_empty() { "No hotkeys could be set." } else { info.hotkeys.as_str() };
            ui.label(RichText::new(words).color(p.text));
            ui.label(
                RichText::new(
                    tr(super::commands::on_this_system(
                        k("To change one, write its keys joined with plus signs, such as Ctrl+Shift+Q. Use a letter, a digit or F1 to F24 \
                     with at least two of Ctrl, Alt, Shift and Windows (one is enough with a function key). Ctrl and Alt together \
                     with a letter are not allowed, because some keyboards type characters with them. The change is made when you \
                     leave the box with Tab or Enter."),
                        k("To change one, write its keys joined with plus signs, such as Shift+Cmd+K. Use a letter, a digit or F1 to F20 \
                     with at least two of Control, Option, Shift and Cmd (one is enough with a function key). Control and Option \
                     together are not allowed, because VoiceOver uses them, and nor is Option with a letter without Cmd, because it \
                     types a character. Keys the Mac keeps for itself, such as Cmd+Q, are refused. On most Mac keyboards, hold Fn to \
                     press F7 and the other function keys. The change is made when you leave the box with Tab or Enter."),
                    )),
                )
                .size(13.5)
                .color(p.muted),
            );
            if edit.filled_for != Some(settings.hotkeys) && !ui.ctx().text_edit_focused() {
                edit.fill(&settings.hotkeys);
            }
            for (i, hotkey) in HotkeyAction::ALL.into_iter().enumerate() {
                let label = ui.label(hotkey.label());
                let field = ui.add(egui::TextEdit::singleline(&mut edit.texts[i]).desired_width(220.0)).labelled_by(label.id);
                widgets::ring(ui, &field);
                if field.lost_focus() {
                    let current = settings.hotkeys.get(hotkey);
                    let typed = edit.texts[i].trim().to_string();
                    // The box still says what the key already is (it was filled in again a moment ago): nothing to do.
                    if typed != current.describe() {
                        match settings.hotkeys.try_set(hotkey, &typed) {
                            Ok(key) => {
                                edit.problems[i] = None;
                                edit.texts[i] = key.describe();
                                if key != current {
                                    action = SettingsAction::HotkeysChanged;
                                }
                            }
                            Err(why) => {
                                edit.said = Some(tt(format!("{} was not changed. {why}", hotkey.label())));
                                edit.problems[i] = Some(why);
                            }
                        }
                    }
                }
                if let Some(problem) = &edit.problems[i] {
                    ui.label(RichText::new(problem).color(p.text));
                }
            }
            if widgets::button(ui, tr("Use the usual hotkeys")).clicked() {
                // Whatever is typed in the boxes, good or not, goes back to the keys in use.
                edit.problems = Default::default();
                edit.filled_for = None;
                if settings.hotkeys != HotkeySet::default() {
                    settings.hotkeys = HotkeySet::default();
                    action = SettingsAction::HotkeysChanged;
                }
            }

});
ui.add_space(12.0);
widgets::card_frame(ui).show(ui, |ui| {
ui.set_width(ui.available_width());
            widgets::subheading(ui, tr("Sounds"));
            ui.label(RichText::new(tr("A quiet sound, off unless you turn it on:")).color(p.muted));
            for (value, words) in [
                (&mut settings.sounds.start_and_stop, "When capturing starts or resumes, and when it pauses or finishes"),
                (&mut settings.sounds.step, "When a step is captured"),
                (&mut settings.sounds.problem, "When something goes wrong or needs a look"),
            ] {
                let r = ui.checkbox(value, words);
                widgets::ring(ui, &r);
            }
            ui.horizontal_wrapped(|ui| {
                for cue in Cue::ALL {
                    if widgets::button(ui, tt(format!("Hear the {} sound", cue.name()))).clicked() {
                        action = SettingsAction::Hear(cue);
                    }
                }
            });

});
ui.add_space(12.0);
widgets::card_frame(ui).show(ui, |ui| {
ui.set_width(ui.available_width());
            let header =
                egui::CollapsingHeader::new(RichText::new(tr("Advanced")).size(19.0).family(super::fonts::bold_family()))
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.label(RichText::new(tr("Wait before taking a picture after a click:")).color(p.muted));
                        ui.horizontal_wrapped(|ui| {
                            for ms in SCREENSHOT_DELAYS_MS {
                                let r = ui.radio_value(&mut settings.screenshot_delay_ms, ms, seconds_words(ms));
                                widgets::ring(ui, &r);
                            }
                        });
                        ui.label(RichText::new(tr("Typing ends after this long without a key:")).color(p.muted));
                        ui.horizontal_wrapped(|ui| {
                            for ms in TYPING_DELAYS_MS {
                                let r = ui.radio_value(&mut settings.typing_delay_ms, ms, seconds_words(ms));
                                widgets::ring(ui, &r);
                            }
                        });
                        let r = ui.checkbox(
                            &mut settings.capture_outside_clicks,
                            "Make steps for clicks outside the captured screen",
                        );
                        widgets::ring(ui, &r);
                        let r = ui.checkbox(
                            &mut settings.hotkey_captures_cursor,
                            "The capture now hotkey also marks where the pointer is",
                        );
                        widgets::ring(ui, &r);
                    });
            widgets::ring(ui, &header.header_response);
});
ui.add_space(12.0);
        });
    });
    if action == SettingsAction::None && *settings != before {
        action = SettingsAction::Changed;
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_are_said_in_words() {
        assert_eq!(seconds_words(0), "None");
        assert_eq!(seconds_words(250), "250 milliseconds");
        assert_eq!(seconds_words(1000), "1 second");
        assert_eq!(seconds_words(2000), "2 seconds");
    }
}
