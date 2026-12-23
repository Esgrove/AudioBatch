//! Context menus of the editor elements.
//!
//! A [`MenuArea`] around an element asks for its menu on a right click, a Control click on macOS, or a menu key.
//! The editor answers with a [`ContextMenu`], which [`context_menu`] shows above everything else.
//! Each row carries the message of its command, so a menu edits what the controls and Settings edit.

mod area;
mod geometry;
mod overlay;
mod sections;

use std::sync::atomic::{AtomicU64, Ordering};

use iced::Point;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced_baseview as iced;
use plugin_shared_framework::{HostMenuAction, HostMenuItem};

use crate::setting::{SettingChoice, SettingToggle};

pub use area::{MenuArea, MenuOpening};
pub use overlay::context_menu;
pub use sections::{general_items, meter_items, parameter_button_items, parameter_slider_items};

/// Gives every opened menu its own number.
static OPENINGS: AtomicU64 = AtomicU64::new(0);

/// Menu that is open in an editor.
#[derive(Clone, Debug)]
pub struct ContextMenu<Message> {
    /// Rows of the first panel.
    items: Vec<MenuItem<Message>>,
    /// Corner of the first panel in the window, before it is moved to fit.
    anchor: Point,
    /// Number of the opening, which tells a new menu from the one before it.
    opening: u64,
}

/// One row of a context menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuItem<Message> {
    /// Line between groups of rows.
    Separator,
    /// Heading that cannot be chosen.
    Title(String),
    /// Command of the menu.
    Action {
        /// Text of the command.
        label: String,
        /// Whether the command can be chosen now.
        enabled: bool,
        /// Whether the row shows a check mark.
        checked: bool,
        /// Message of the command.
        message: Message,
    },
    /// Nested menu.
    Submenu {
        /// Text of the row that opens the menu.
        label: String,
        /// Whether the menu can be opened now.
        enabled: bool,
        /// Rows of the menu.
        items: Vec<Self>,
    },
}

/// What the user did with an open menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MenuEvent<Message> {
    /// Chose a command, which closes the menu.
    Chosen(Message),
    /// Closed the menu without a command.
    Dismissed,
}

impl<Message> ContextMenu<Message> {
    /// Opens a menu at a position of the window, or returns nothing when it has no rows.
    #[must_use]
    pub fn new(items: Vec<MenuItem<Message>>, anchor: Point) -> Option<Self> {
        let items = without_stray_separators(items);
        (!items.is_empty()).then(|| Self {
            items,
            anchor,
            opening: OPENINGS.fetch_add(1, Ordering::Relaxed),
        })
    }

    /// Returns the rows of the first panel.
    #[must_use]
    pub fn items(&self) -> &[MenuItem<Message>] {
        &self.items
    }
}

impl<Message> MenuItem<Message> {
    /// Returns a command that can always be chosen.
    #[must_use]
    pub fn action(label: impl Into<String>, message: Message) -> Self {
        Self::Action {
            label: label.into(),
            enabled: true,
            checked: false,
            message,
        }
    }

    /// Returns a command that flips a setting, with a check mark while the setting is on.
    #[must_use]
    pub fn toggle(setting: SettingToggle<Message>) -> Self {
        Self::Action {
            label: setting.label.to_owned(),
            enabled: true,
            checked: setting.enabled,
            message: setting.message,
        }
    }

    /// Returns a submenu with the options of a setting, which cannot be opened while the setting has no effect.
    #[must_use]
    pub fn choice(setting: SettingChoice<Message>) -> Self {
        Self::Submenu {
            label: setting.title.to_owned(),
            enabled: setting.active,
            items: Self::options(setting),
        }
    }

    /// Returns one command for each option of a setting, with a check mark on the selected one.
    #[must_use]
    pub fn options(setting: SettingChoice<Message>) -> Vec<Self> {
        let selected = setting.selected;
        setting
            .options
            .into_iter()
            .enumerate()
            .map(|(index, option)| Self::Action {
                label: option.label.into_owned(),
                enabled: true,
                checked: selected == Some(index),
                message: option.message,
            })
            .collect()
    }

    /// Converts the rows that a host offers for a parameter.
    #[must_use]
    pub fn from_host(items: Vec<HostMenuItem>, message: fn(HostMenuAction) -> Message) -> Vec<Self> {
        items
            .into_iter()
            .map(|item| match item {
                HostMenuItem::Separator => Self::Separator,
                HostMenuItem::Title(label) => Self::Title(label),
                HostMenuItem::Action {
                    label,
                    enabled,
                    checked,
                    action,
                } => Self::Action {
                    label,
                    enabled,
                    checked,
                    message: message(action),
                },
                HostMenuItem::Submenu { label, enabled, items } => Self::Submenu {
                    label,
                    enabled,
                    items: Self::from_host(items, message),
                },
            })
            .collect()
    }

    /// Wraps the message of every command, also inside submenus.
    #[must_use]
    pub fn map<Wrapped>(self, wrap: &impl Fn(Message) -> Wrapped) -> MenuItem<Wrapped> {
        match self {
            Self::Separator => MenuItem::Separator,
            Self::Title(label) => MenuItem::Title(label),
            Self::Action {
                label,
                enabled,
                checked,
                message,
            } => MenuItem::Action {
                label,
                enabled,
                checked,
                message: wrap(message),
            },
            Self::Submenu { label, enabled, items } => MenuItem::Submenu {
                label,
                enabled,
                items: items.into_iter().map(|item| item.map(wrap)).collect(),
            },
        }
    }

    /// Reports whether the pointer and the arrow keys can highlight the row.
    const fn is_selectable(&self) -> bool {
        match self {
            Self::Separator | Self::Title(_) => false,
            Self::Action { enabled, .. } => *enabled,
            Self::Submenu { enabled, items, .. } => *enabled && !items.is_empty(),
        }
    }
}

/// Reports whether a key press asks for the context menu of the focused element:
/// Shift+F10, or the menu key of a Windows keyboard.
#[must_use]
pub fn opens_menu(key: &Key, modifiers: Modifiers) -> bool {
    match key {
        Key::Named(Named::F10) => modifiers == Modifiers::SHIFT,
        Key::Named(Named::ContextMenu) => cfg!(target_os = "windows"),
        _ => false,
    }
}

/// Reports whether an open menu handles a key press, so the window keeps it from the host.
#[must_use]
pub const fn menu_uses_key(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            Named::ArrowUp
                | Named::ArrowDown
                | Named::ArrowLeft
                | Named::ArrowRight
                | Named::Home
                | Named::End
                | Named::Enter
                | Named::Space
                | Named::Escape
        )
    )
}

/// Drops separators at the start and end of every panel and repeated ones,
/// so a section can add its own without knowing what follows.
fn without_stray_separators<Message>(items: Vec<MenuItem<Message>>) -> Vec<MenuItem<Message>> {
    let mut kept: Vec<MenuItem<Message>> = Vec::with_capacity(items.len());
    for item in items {
        match item {
            MenuItem::Separator if matches!(kept.last(), None | Some(MenuItem::Separator)) => {}
            MenuItem::Submenu { label, enabled, items } => kept.push(MenuItem::Submenu {
                label,
                enabled,
                items: without_stray_separators(items),
            }),
            item => kept.push(item),
        }
    }
    if matches!(kept.last(), Some(MenuItem::Separator)) {
        kept.pop();
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Separators stay only between two groups of rows, at every depth.
    #[test]
    fn separators_only_stand_between_rows() {
        let action = || MenuItem::action("Reset", 1);
        let items = vec![
            MenuItem::Separator,
            action(),
            MenuItem::Separator,
            MenuItem::Separator,
            MenuItem::Submenu {
                label: "More".to_owned(),
                enabled: true,
                items: vec![MenuItem::Separator, action(), MenuItem::Separator],
            },
            MenuItem::Separator,
        ];
        let menu = ContextMenu::new(items, Point::ORIGIN).expect("menu with rows");
        let more = MenuItem::Submenu {
            label: "More".to_owned(),
            enabled: true,
            items: vec![action()],
        };
        assert_eq!(menu.items(), [action(), MenuItem::Separator, more]);
        assert!(ContextMenu::<u8>::new(vec![MenuItem::Separator], Point::ORIGIN).is_none());
    }

    /// The rows of a host keep their order, state, and nesting.
    #[test]
    fn host_rows_convert_with_their_state() {
        let action = HostMenuAction::new(3, 7);
        let host = vec![
            HostMenuItem::Title("Automation".to_owned()),
            HostMenuItem::Submenu {
                label: "Show".to_owned(),
                enabled: false,
                items: vec![HostMenuItem::Action {
                    label: "Lane".to_owned(),
                    enabled: true,
                    checked: true,
                    action,
                }],
            },
        ];
        assert_eq!(
            MenuItem::from_host(host, |action| action),
            [
                MenuItem::Title("Automation".to_owned()),
                MenuItem::Submenu {
                    label: "Show".to_owned(),
                    enabled: false,
                    items: vec![MenuItem::Action {
                        label: "Lane".to_owned(),
                        enabled: true,
                        checked: true,
                        message: action,
                    }],
                },
            ]
        );
    }

    /// Only Shift+F10 without another modifier opens a menu from every keyboard.
    #[test]
    fn menu_keys_need_their_exact_modifiers() {
        let f10 = Key::Named(Named::F10);
        assert!(opens_menu(&f10, Modifiers::SHIFT));
        assert!(!opens_menu(&f10, Modifiers::empty()));
        assert!(!opens_menu(&f10, Modifiers::SHIFT | Modifiers::ALT));
        assert_eq!(
            opens_menu(&Key::Named(Named::ContextMenu), Modifiers::empty()),
            cfg!(target_os = "windows")
        );
    }
}
