// SPDX-License-Identifier: Apache-2.0
//! The Mac's accessibility information (the AX API), used for the same two questions as UI Automation on Windows (spec sections 8.3
//! and 8.4):
//!
//! * What is under this click? Its name and kind give the step its title (`Click "Save"`).
//! * What does the field that has the keyboard hold? The text of a `Type` step is read from it when typing finishes. A password
//!   field is never read.
//!
//! **Passwords.** A Mac password field has the role or the subrole `AXSecureTextField`. Before anything else is asked of the focused
//! field, both are read; if either says secure, the field is a password field and its value is never asked for, not even its length.
//! If the role cannot be read at all, the field is treated as a password field too (the check fails closed, as on Windows since the
//! security review of 2026-11-13). The Mac itself returns no value for a secure field, but Express does not rely on that.
//!
//! **Chrome and Electron programs** build their accessibility information only when something asks for it. Express asks once per
//! program, the first time it meets one: `AXManualAccessibility` (Electron's switch) on every program, and `AXEnhancedUserInterface`
//! only on the Chromium browsers, because on other programs that one also turns on window animations meant for screen readers.
//!
//! Asking can take a long time when a program is busy, so every question has a half-second limit and this is only ever used from the
//! noting thread, never from the event tap. It needs the Accessibility permission ([`crate::permissions`]); without it [`Uia::new`]
//! says `None` and steps are titled from the picture alone.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ptr::NonNull;

use objc2_app_kit::NSRunningApplication;
use objc2_application_services::{AXError, AXIsProcessTrusted, AXUIElement};
use objc2_core_foundation::{CFBoolean, CFHash, CFNumber, CFRetained, CFString, CFType};
use openstage_capture_windows::role_name;
use openstage_express_core::builder::{FieldText, FocusedField};

/// A field with more text than this is not read: it is a whole document, not what was typed, and a wrong `Type` step is worse
/// than `Type in "Name"`.
pub const MAX_FIELD_CHARS: usize = 500;

/// How long one question to another program may take, in seconds.
const ASK_LIMIT: f32 = 0.5;

/// What is at a point of the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementInfo {
    pub name: String,
    /// Capture's English role name (`button`, `edit`, ...).
    pub role: String,
    /// A field that takes typing: a text field, a text area, or an editable combo box.
    pub editable: bool,
    /// The program the element belongs to.
    pub process_id: u32,
}

/// The AX API, ready for questions.
pub struct Uia {
    system: CFRetained<AXUIElement>,
    /// Pixels to a point on the main display, since clicks come in pixels and the AX API works in points.
    scale: f64,
    /// The programs already asked to build their accessibility information.
    woken: RefCell<HashSet<i32>>,
}

/// The AX role of a password field, and its subrole too.
const SECURE: &str = "AXSecureTextField";

/// UI Automation's number for the kind of control an AX role is, so that the role is named by the core's `role_name` and reads
/// the same as on Windows. A stand-in: the core has this table for its own recorder but does not export it (CORE-REQUESTS.md).
fn control_type(role: &str, subrole: &str) -> i32 {
    match (role, subrole) {
        (_, "AXSearchField") => 50004,
        ("AXButton", "AXTabButton") => 50019,
        ("AXButton" | "AXPopUpButton" | "AXMenuButton" | "AXDisclosureTriangle", _) => 50000,
        ("AXCheckBox", "AXToggle" | "AXSwitch") => 50000,
        ("AXCheckBox", _) => 50002,
        ("AXRadioButton", "AXTabButton") => 50019,
        ("AXRadioButton", _) => 50013,
        ("AXComboBox", _) => 50003,
        ("AXTextField" | "AXTextArea" | "AXSecureTextField", _) => 50004,
        ("AXLink", _) => 50005,
        ("AXImage", _) => 50006,
        ("AXCell" | "AXRow", _) => 50007,
        ("AXList", _) => 50008,
        ("AXMenu", _) => 50009,
        ("AXMenuBar", _) => 50010,
        ("AXMenuItem" | "AXMenuBarItem", _) => 50011,
        ("AXProgressIndicator" | "AXBusyIndicator", _) => 50012,
        ("AXScrollBar", _) => 50014,
        ("AXSlider", _) => 50015,
        ("AXIncrementor", _) => 50016,
        ("AXTabGroup", _) => 50018,
        ("AXStaticText", _) => 50020,
        ("AXToolbar", _) => 50021,
        ("AXOutline", _) => 50023,
        ("AXGroup" | "AXSplitGroup" | "AXRadioGroup", _) => 50026,
        ("AXTable", _) => 50036,
        ("AXWebArea", _) => 50030,
        ("AXWindow" | "AXSheet" | "AXDrawer", _) => 50032,
        ("AXScrollArea" | "AXLayoutArea", _) => 50033,
        ("AXSplitter", _) => 50038,
        _ => 50025,
    }
}

/// The Chromium browsers, which build their accessibility information for `AXEnhancedUserInterface`.
const CHROMIUM: [&str; 7] = [
    "com.google.Chrome",
    "com.google.Chrome.canary",
    "com.brave.Browser",
    "com.microsoft.edgemac",
    "org.chromium.Chromium",
    "com.vivaldi.Vivaldi",
    "com.operasoftware.Opera",
];

/// Whether a program is a Chromium browser, from its bundle identifier.
pub fn is_chromium(bundle_id: &str) -> bool {
    CHROMIUM.contains(&bundle_id)
}

fn cf(name: &'static str) -> CFRetained<CFString> {
    CFString::from_static_str(name)
}

/// One attribute of an element, if it has it.
fn attribute(element: &AXUIElement, name: &'static str) -> Option<CFRetained<CFType>> {
    let mut value: *const CFType = std::ptr::null();
    let error = unsafe { element.copy_attribute_value(&cf(name), NonNull::from(&mut value)) };
    if error != AXError::Success {
        return None;
    }
    NonNull::new(value as *mut CFType).map(|v| unsafe { CFRetained::from_raw(v) })
}

/// A text attribute (AXRole, AXTitle, ...).
fn text(element: &AXUIElement, name: &'static str) -> Option<String> {
    attribute(element, name)?.downcast::<CFString>().ok().map(|s| s.to_string())
}

/// An attribute that is itself an element (AXParent, AXFocusedUIElement, AXTitleUIElement).
fn element_of(of: &AXUIElement, name: &'static str) -> Option<CFRetained<AXUIElement>> {
    attribute(of, name)?.downcast::<AXUIElement>().ok()
}

/// A number attribute (AXNumberOfCharacters).
fn number(element: &AXUIElement, name: &'static str) -> Option<i64> {
    attribute(element, name)?.downcast::<CFNumber>().ok()?.as_i64()
}

fn is_settable(element: &AXUIElement, name: &'static str) -> bool {
    let mut settable: u8 = 0;
    let error = unsafe { element.is_attribute_settable(&cf(name), NonNull::from(&mut settable)) };
    error == AXError::Success && settable != 0
}

fn pid_of(element: &AXUIElement) -> i32 {
    let mut pid: libc::pid_t = 0;
    let error = unsafe { element.pid(NonNull::from(&mut pid)) };
    if error == AXError::Success {
        pid
    } else {
        0
    }
}

/// The name a person would give a control: its title, else its description, else the text of the label that titles it. The value
/// is not a name and is never used here, except as the words of a piece of static text (which is not a field).
fn name_of(element: &AXUIElement, role: &str) -> String {
    let found = text(element, "AXTitle")
        .filter(|t| !t.trim().is_empty())
        .or_else(|| text(element, "AXDescription").filter(|t| !t.trim().is_empty()))
        .or_else(|| element_title(element))
        .or_else(|| {
            (role == "AXStaticText").then(|| text(element, "AXValue")).flatten().filter(|t| !t.trim().is_empty())
        });
    found.map(|t| t.trim().to_string()).unwrap_or_default()
}

fn element_title(of: &AXUIElement) -> Option<String> {
    let label = element_of(of, "AXTitleUIElement")?;
    let role = text(&label, "AXRole").unwrap_or_default();
    (role == "AXStaticText").then(|| text(&label, "AXValue")).flatten().filter(|t| !t.trim().is_empty())
}

/// What the password check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secure {
    /// A password field (or one whose role could not be read): never read.
    Yes,
    /// An ordinary field.
    No,
}

/// Whether the focused field must be treated as a password field, from its role and subrole as read (`None` when the Mac would not
/// say). Fails closed: a role that cannot be read counts as a password field.
pub fn counts_as_password(role: Option<&str>, subrole: Option<&str>) -> Secure {
    match role {
        None => Secure::Yes,
        Some(role) if role == SECURE || subrole == Some(SECURE) => Secure::Yes,
        Some(_) => Secure::No,
    }
}

impl Uia {
    /// Ready for questions. `None` if the Mac has not allowed Express to use accessibility information.
    pub fn new() -> Option<Uia> {
        if !unsafe { AXIsProcessTrusted() } {
            return None;
        }
        let system = unsafe { AXUIElement::new_system_wide() };
        unsafe { system.set_messaging_timeout(ASK_LIMIT) };
        Some(Uia { system, scale: crate::screen::main_scale(), woken: RefCell::new(HashSet::new()) })
    }

    /// Ask a program, once, to build its accessibility information (Electron and Chromium build it only when asked).
    fn wake(&self, pid: i32) {
        if pid <= 0 || !self.woken.borrow_mut().insert(pid) {
            return;
        }
        let app = unsafe { AXUIElement::new_application(pid) };
        unsafe { app.set_messaging_timeout(ASK_LIMIT) };
        let yes: &CFType = CFBoolean::new(true);
        let _ = unsafe { app.set_attribute_value(&cf("AXManualAccessibility"), yes) };
        let chromium = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|running| running.bundleIdentifier())
            .is_some_and(|id| is_chromium(&id.to_string()));
        if chromium {
            let _ = unsafe { app.set_attribute_value(&cf("AXEnhancedUserInterface"), yes) };
        }
    }

    /// The control at this point of the desktop (pixels, as the event tap reports clicks).
    pub fn element_at(&self, x: i32, y: i32) -> Option<ElementInfo> {
        let (px, py) = ((f64::from(x) / self.scale) as f32, (f64::from(y) / self.scale) as f32);
        let mut found: *const AXUIElement = std::ptr::null();
        let error = unsafe { self.system.copy_element_at_position(px, py, NonNull::from(&mut found)) };
        if error != AXError::Success {
            return None;
        }
        let mut element = NonNull::new(found as *mut AXUIElement).map(|e| unsafe { CFRetained::from_raw(e) })?;
        let pid = pid_of(&element);
        if self.woken.borrow().get(&pid).is_none() {
            self.wake(pid);
            // Asked again now that the program may have built its information.
            let mut again: *const AXUIElement = std::ptr::null();
            if unsafe { self.system.copy_element_at_position(px, py, NonNull::from(&mut again)) } == AXError::Success {
                if let Some(e) = NonNull::new(again as *mut AXUIElement) {
                    element = unsafe { CFRetained::from_raw(e) };
                }
            }
        }
        // A click on a button's label or picture lands on the text or the image inside it: the control is a little way up.
        for _ in 0..3 {
            let role = text(&element, "AXRole").unwrap_or_default();
            if !matches!(role.as_str(), "AXStaticText" | "AXImage") {
                break;
            }
            let Some(parent) = element_of(&element, "AXParent") else { break };
            let parent_role = text(&parent, "AXRole").unwrap_or_default();
            if matches!(control_type(&parent_role, ""), 50000 | 50002 | 50005 | 50007 | 50011 | 50013 | 50019) {
                element = parent;
            } else {
                break;
            }
        }
        let role = text(&element, "AXRole").unwrap_or_default();
        let subrole = text(&element, "AXSubrole").unwrap_or_default();
        let kind = control_type(&role, &subrole);
        let name = name_of(&element, &role);
        let editable = match role.as_str() {
            "AXTextField" | "AXTextArea" | "AXSecureTextField" => true,
            "AXComboBox" => is_settable(&element, "AXValue"),
            _ => false,
        };
        Some(ElementInfo { name, role: role_name(kind).to_string(), editable, process_id: pid.max(0) as u32 })
    }

    /// The field that has the keyboard now, and what it holds when `read_text` is true (see `Host::focused_field`).
    pub fn focused_field(&self, read_text: bool) -> FocusedField {
        let unknown = FocusedField { name: String::new(), role: String::new(), text: FieldText::Unreadable, id: None };
        let Some(field) = element_of(&self.system, "AXFocusedUIElement") else { return unknown };
        self.wake(pid_of(&field));
        let role = text(&field, "AXRole");
        let subrole = text(&field, "AXSubrole");
        let secure = counts_as_password(role.as_deref(), subrole.as_deref());
        let role = role.unwrap_or_default();
        let name = name_of(&field, &role);
        let role_words = if role.is_empty() {
            String::new()
        } else {
            role_name(control_type(&role, subrole.as_deref().unwrap_or(""))).to_string()
        };
        let id = Some(id_of(&field));
        // A password field is never read, not even to check how long it is.
        if secure == Secure::Yes {
            return FocusedField { name, role: role_words, text: FieldText::Password, id };
        }
        if !read_text {
            return FocusedField { name, role: role_words, text: FieldText::Unreadable, id };
        }
        let text = match read_value(&field, &role) {
            Some(text) => FieldText::Text(text),
            None => FieldText::Unreadable,
        };
        FocusedField { name, role: role_words, text, id }
    }
}

/// Which element this is, for as long as it lives: the program's number and the Mac's hash of the element (two elements for the same
/// control are equal and hash the same).
fn id_of(element: &AXUIElement) -> Vec<i32> {
    let hash = CFHash(Some(element.as_ref())) as u64;
    vec![pid_of(element), hash as u32 as i32, (hash >> 32) as u32 as i32]
}

/// The text of a field, only for kinds of field that hold typed text. Its length is asked first, and a field far longer than any
/// typed text is not copied at all.
fn read_value(field: &AXUIElement, role: &str) -> Option<String> {
    if !matches!(role, "AXTextField" | "AXTextArea" | "AXComboBox") {
        return None;
    }
    if let Some(count) = number(field, "AXNumberOfCharacters") {
        if count < 0 || count as usize > MAX_FIELD_CHARS * 4 {
            return None;
        }
    }
    let value = attribute(field, "AXValue")?.downcast::<CFString>().ok()?;
    fit(value.to_string())
}

/// Keep the text if it is a plausible field value (not a whole document).
pub fn fit(text: String) -> Option<String> {
    if text.chars().count() > MAX_FIELD_CHARS {
        None
    } else {
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secure_field_or_one_whose_role_cannot_be_read_counts_as_a_password_field() {
        assert_eq!(counts_as_password(Some("AXSecureTextField"), None), Secure::Yes);
        assert_eq!(
            counts_as_password(Some("AXTextField"), Some("AXSecureTextField")),
            Secure::Yes,
            "the subrole is enough"
        );
        assert_eq!(counts_as_password(None, None), Secure::Yes, "the check fails closed");
        assert_eq!(counts_as_password(None, Some("AXSearchField")), Secure::Yes);
        assert_eq!(counts_as_password(Some("AXTextField"), None), Secure::No);
        assert_eq!(counts_as_password(Some("AXTextField"), Some("AXSearchField")), Secure::No);
        assert_eq!(counts_as_password(Some("AXTextArea"), None), Secure::No);
    }

    #[test]
    fn the_ax_roles_are_named_as_on_windows() {
        assert_eq!(role_name(control_type("AXButton", "")), "button");
        assert_eq!(role_name(control_type("AXTextField", "")), "edit");
        assert_eq!(role_name(control_type("AXTextArea", "")), "edit");
        assert_eq!(role_name(control_type("AXTextField", "AXSearchField")), "edit");
        assert_eq!(role_name(control_type("AXCheckBox", "")), "check box");
        assert_eq!(role_name(control_type("AXRadioButton", "")), "radio button");
        assert_eq!(role_name(control_type("AXRadioButton", "AXTabButton")), "tab item");
        assert_eq!(role_name(control_type("AXComboBox", "")), "combo box");
        assert_eq!(role_name(control_type("AXLink", "")), "link");
        assert_eq!(role_name(control_type("AXMenuItem", "")), "menu item");
        assert_eq!(role_name(control_type("AXWebArea", "")), "document");
        assert_eq!(role_name(control_type("AXCell", "")), "list item");
    }

    #[test]
    fn the_chromium_browsers_are_known_by_their_bundle_identifiers() {
        assert!(is_chromium("com.google.Chrome"));
        assert!(is_chromium("com.microsoft.edgemac"));
        assert!(!is_chromium("com.apple.Safari"));
        assert!(!is_chromium("com.microsoft.VSCode"), "Electron programs are woken with AXManualAccessibility only");
    }

    #[test]
    fn a_field_value_that_is_a_whole_document_is_not_taken_as_what_was_typed() {
        assert_eq!(fit("ann@example.org".to_string()).as_deref(), Some("ann@example.org"));
        assert_eq!(fit(String::new()).as_deref(), Some(""));
        assert!(fit("x".repeat(MAX_FIELD_CHARS)).is_some());
        assert!(fit("x".repeat(MAX_FIELD_CHARS + 1)).is_none());
        assert!(fit("é".repeat(MAX_FIELD_CHARS + 1)).is_none(), "letters are counted, not bytes");
    }

    /// The value of a field is read only for the kinds that hold typed text; a secure field never reaches `read_value` (see
    /// `focused_field`), and if it did, its role is not one that is read.
    #[test]
    fn only_text_fields_are_read() {
        let system = unsafe { AXUIElement::new_system_wide() };
        assert!(read_value(&system, SECURE).is_none());
        assert!(read_value(&system, "AXButton").is_none());
    }
}
