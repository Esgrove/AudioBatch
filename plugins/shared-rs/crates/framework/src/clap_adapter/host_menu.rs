//! The items that a CLAP host contributes to the context menu of a parameter, through its context menu extension.

use clack_extensions::context_menu::{
    ContextMenuBuilder, ContextMenuBuilderImpl, ContextMenuError, ContextMenuTarget, HostContextMenu, Item, ItemKind,
};
use clack_plugin::prelude::*;

use crate::host_menu::{HostMenuAction, HostMenuItem};
use crate::listed_menu::{HostMenuBuilder, ListedMenu};

/// Parameter whose menu the host listed, which the host needs again to perform an action of that menu.
pub(super) type ListedHostMenu = ListedMenu<ClapId>;

impl ContextMenuBuilderImpl for HostMenuBuilder {
    fn supports(&mut self, kind: ItemKind) -> bool {
        matches!(
            kind,
            ItemKind::Entry
                | ItemKind::CheckEntry
                | ItemKind::Separator
                | ItemKind::BeginSubmenu
                | ItemKind::EndSubmenu
                | ItemKind::Title
        )
    }

    fn add_item(&mut self, item: Item) -> Result<(), ContextMenuError> {
        let text = |label: &std::ffi::CStr| label.to_string_lossy().into_owned();
        match item {
            Item::Entry {
                label,
                enabled,
                action_id,
            } => self.action(action_id.get(), text(label), enabled, false),
            Item::CheckEntry {
                label,
                enabled,
                checked,
                action_id,
            } => self.action(action_id.get(), text(label), enabled, checked),
            Item::Separator => self.separator(),
            Item::BeginSubmenu { label, enabled } => self.begin_submenu(text(label), enabled),
            Item::EndSubmenu => {
                if !self.end_submenu() {
                    return Err(ContextMenuError::Builder);
                }
            }
            Item::Title { title, .. } => self.title(text(title)),
            _ => return Err(ContextMenuError::Builder),
        }
        Ok(())
    }
}

/// Lists the items that the host has for a parameter.
/// Returns `None` for a host without the extension, or with a failed, malformed, or empty menu.
pub(super) fn list(listed: &ListedHostMenu, host: HostMainThreadHandle, id: u32) -> Option<Vec<HostMenuItem>> {
    let identity = listed.begin();
    let extension = host.get_extension::<HostContextMenu>()?;
    let parameter = ClapId::new(id);
    let mut builder = HostMenuBuilder::new(identity);
    extension
        .populate(
            &host,
            ContextMenuTarget::Param(parameter),
            &mut ContextMenuBuilder::new(&mut builder),
        )
        .ok()?;
    let items = builder.finish()?;
    listed.keep(identity, parameter).then_some(items)
}

/// Asks the host to perform a listed action. Returns whether it did.
pub(super) fn invoke(listed: &ListedHostMenu, host: HostMainThreadHandle, action: HostMenuAction) -> bool {
    let (Some(parameter), Some(item)) = (listed.take(action), ClapId::from_raw(action.item())) else {
        return false;
    };
    host.get_extension::<HostContextMenu>().is_some_and(|extension| {
        extension
            .perform(&host, ContextMenuTarget::Param(parameter), item)
            .is_ok()
    })
}
