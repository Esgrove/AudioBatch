//! Items that a host contributes to the context menu of a parameter, as plain data that an editor draws itself.

/// Identity of a command in the menu that listed it.
///
/// It stays valid until the binding lists another menu, dismisses this one, invokes a command, or closes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct HostMenuAction {
    /// Menu that listed the command, unique within a binding.
    menu: u64,
    /// Identity of the command within the host's menu.
    item: u32,
}

/// One row of a host's parameter menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HostMenuItem {
    /// Line between groups of items.
    Separator,
    /// Heading that cannot be chosen.
    Title(String),
    /// Command of the host.
    Action {
        /// Text of the command.
        label: String,
        /// Whether the command can be chosen now. The editor shows a disabled one without invoking it.
        enabled: bool,
        /// Whether the command shows a check mark.
        checked: bool,
        /// Identity of the command for [`EditorBinding::invoke_host_menu`](crate::EditorBinding::invoke_host_menu).
        action: HostMenuAction,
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

impl HostMenuAction {
    /// Names a command of a menu, for bindings outside this crate.
    #[must_use]
    pub const fn new(menu: u64, item: u32) -> Self {
        Self { menu, item }
    }

    /// Returns the menu that listed the command.
    #[must_use]
    pub const fn menu(self) -> u64 {
        self.menu
    }

    /// Returns the identity of the command within the host's menu.
    #[must_use]
    pub const fn item(self) -> u32 {
        self.item
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::EditorBinding;

    /// Binding of a format without host menus.
    struct MenulessBinding;

    impl EditorBinding for MenulessBinding {
        fn begin_edit(&self, _: u32) {}
        fn set_value(&self, _: u32, _: f64) {}
        fn end_edit(&self, _: u32) {}
    }

    /// A binding reports no menu unless its format implements one.
    #[test]
    fn host_menus_are_not_available_by_default() {
        assert_eq!(MenulessBinding.host_menu(0), None);
        assert!(!MenulessBinding.invoke_host_menu(HostMenuAction::new(1, 0)));
        MenulessBinding.dismiss_host_menu();
    }
}
