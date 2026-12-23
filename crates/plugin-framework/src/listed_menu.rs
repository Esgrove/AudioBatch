//! Collects the menu that a host lists for a parameter and keeps it alive while the editor shows it.

use std::cell::{Cell, RefCell};

use crate::host_menu::{HostMenuAction, HostMenuItem};

/// Collects rows that a host lists in order, with markers around its submenus.
pub struct HostMenuBuilder {
    /// Menu that the actions belong to.
    menu: u64,
    /// Rows of the main menu, or of the innermost submenu while one is open.
    items: Vec<HostMenuItem>,
    /// Submenus around the current rows, outermost first.
    parents: Vec<OpenSubmenu>,
}

/// Keeps the newest listed menu of a host until a command is invoked or the editor no longer needs it.
///
/// No borrow lasts while a menu is released, because that may call the host, which may call the binding again.
pub struct ListedMenu<M> {
    /// Identity of the newest menu.
    identity: Cell<u64>,
    /// What the adapter needs to invoke a command.
    menu: RefCell<Option<M>>,
}

/// Submenu whose end the host has not listed yet.
struct OpenSubmenu {
    /// Text of the row that opens the submenu.
    label: String,
    /// Whether the submenu can be opened.
    enabled: bool,
    /// Rows of the surrounding menu so far.
    surrounding: Vec<HostMenuItem>,
}

impl HostMenuBuilder {
    /// Starts an empty menu with the identity from [`ListedMenu::begin`].
    pub(crate) const fn new(menu: u64) -> Self {
        Self {
            menu,
            items: Vec::new(),
            parents: Vec::new(),
        }
    }

    /// Adds a line.
    pub(crate) fn separator(&mut self) {
        self.items.push(HostMenuItem::Separator);
    }

    /// Adds a heading.
    #[cfg(feature = "clap")]
    pub(crate) fn title(&mut self, label: String) {
        self.items.push(HostMenuItem::Title(label));
    }

    /// Adds a command that the host knows by `item`.
    pub(crate) fn action(&mut self, item: u32, label: String, enabled: bool, checked: bool) {
        self.items.push(HostMenuItem::Action {
            label,
            enabled,
            checked,
            action: HostMenuAction::new(self.menu, item),
        });
    }

    /// Starts a submenu that holds the rows up to its end.
    pub(crate) fn begin_submenu(&mut self, label: String, enabled: bool) {
        self.parents.push(OpenSubmenu {
            label,
            enabled,
            surrounding: std::mem::take(&mut self.items),
        });
    }

    /// Ends the innermost submenu, and returns whether there was one.
    pub(crate) fn end_submenu(&mut self) -> bool {
        let Some(OpenSubmenu {
            label,
            enabled,
            surrounding,
        }) = self.parents.pop()
        else {
            return false;
        };
        let items = std::mem::replace(&mut self.items, surrounding);
        self.items.push(HostMenuItem::Submenu { label, enabled, items });
        true
    }

    /// Returns the rows, or `None` for an empty menu or one with an unfinished submenu.
    pub(crate) fn finish(self) -> Option<Vec<HostMenuItem>> {
        (self.parents.is_empty() && !self.items.is_empty()).then_some(self.items)
    }
}

impl<M> Default for ListedMenu<M> {
    fn default() -> Self {
        Self {
            identity: Cell::new(0),
            menu: RefCell::new(None),
        }
    }
}

impl<M> ListedMenu<M> {
    /// Releases the previous menu and returns the identity of the next one.
    pub(crate) fn begin(&self) -> u64 {
        self.release();
        let identity = self.identity.get() + 1;
        self.identity.set(identity);
        identity
    }

    /// Keeps the menu that a host listed, unless the host already asked for another one meanwhile.
    /// Returns whether it was kept.
    pub(crate) fn keep(&self, identity: u64, menu: M) -> bool {
        if self.identity.get() != identity {
            return false;
        }
        let previous = self.menu.replace(Some(menu));
        drop(previous);
        true
    }

    /// Takes the menu that listed an action, so that every listing invokes at most one command.
    pub(crate) fn take(&self, action: HostMenuAction) -> Option<M> {
        if self.identity.get() == action.menu() {
            self.menu.take()
        } else {
            None
        }
    }

    /// Releases the menu, after which its actions do nothing.
    pub(crate) fn release(&self) {
        let menu = self.menu.take();
        drop(menu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nested submenus keep their rows, their order, and the identities of their commands.
    #[test]
    fn submenus_hold_the_rows_between_their_markers() {
        let mut builder = HostMenuBuilder::new(3);
        builder.action(0, "Learn".into(), true, false);
        builder.begin_submenu("Lanes".into(), true);
        builder.action(2, "Read".into(), true, true);
        builder.begin_submenu("More".into(), false);
        assert!(builder.end_submenu());
        assert!(builder.end_submenu());
        builder.separator();
        let action = |item, label: &str, checked| HostMenuItem::Action {
            label: label.into(),
            enabled: true,
            checked,
            action: HostMenuAction::new(3, item),
        };
        assert_eq!(
            builder.finish(),
            Some(vec![
                action(0, "Learn", false),
                HostMenuItem::Submenu {
                    label: "Lanes".into(),
                    enabled: true,
                    items: vec![
                        action(2, "Read", true),
                        HostMenuItem::Submenu {
                            label: "More".into(),
                            enabled: false,
                            items: Vec::new(),
                        },
                    ],
                },
                HostMenuItem::Separator,
            ])
        );
    }

    /// An end without a submenu, a submenu without an end, and a menu without rows are not shown.
    #[test]
    fn malformed_and_empty_menus_are_unavailable() {
        assert!(!HostMenuBuilder::new(1).end_submenu());
        assert_eq!(HostMenuBuilder::new(1).finish(), None);
        let mut unfinished = HostMenuBuilder::new(1);
        unfinished.separator();
        unfinished.begin_submenu("Open".into(), true);
        assert_eq!(unfinished.finish(), None);
    }

    /// Only the newest listing answers, and only once.
    #[test]
    fn an_action_reaches_only_the_menu_that_listed_it() {
        let listed = ListedMenu::default();
        let first = listed.begin();
        assert!(listed.keep(first, "first"));
        let second = listed.begin();
        assert!(!listed.keep(first, "late"));
        assert!(listed.keep(second, "second"));
        assert_eq!(listed.take(HostMenuAction::new(first, 0)), None);
        assert_eq!(listed.take(HostMenuAction::new(second, 0)), Some("second"));
        assert_eq!(listed.take(HostMenuAction::new(second, 0)), None);
        let third = listed.begin();
        assert!(listed.keep(third, "third"));
        listed.release();
        assert_eq!(listed.take(HostMenuAction::new(third, 0)), None);
    }
}
