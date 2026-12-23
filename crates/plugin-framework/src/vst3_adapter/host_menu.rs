//! The context menu that a VST3 host creates for a parameter, through `IComponentHandler3`.

#![expect(unsafe_code, reason = "calls the host's live COM menu on the interface thread")]

use vst3::Steinberg::Vst::{
    IComponentHandler, IComponentHandler3, IComponentHandler3Trait as _, IContextMenu, IContextMenuItem,
    IContextMenuItem_::Flags_, IContextMenuTarget, IContextMenuTargetTrait as _, IContextMenuTrait as _, ParamID,
};
use vst3::Steinberg::{IPlugView, kResultOk};
use vst3::{ComPtr, ComRef};

use super::enums::to_i32;
use super::text::read_utf16;
use crate::host_menu::{HostMenuAction, HostMenuItem};
use crate::listed_menu::{HostMenuBuilder, ListedMenu};

/// Menu of a host, kept alive while the editor shows its items.
pub(super) type ListedHostMenu = ListedMenu<ComPtr<IContextMenu>>;

/// Item of a host's menu together with the receiver of its command.
struct MenuEntry<'a> {
    /// Name, tag, and flags.
    item: IContextMenuItem,
    /// Receiver, which the menu owns. An item without one cannot be invoked.
    target: Option<ComRef<'a, IContextMenuTarget>>,
}

/// Lists the items that the host has for a parameter.
/// Returns `None` for a host without the interface, without a menu, or with a malformed or empty one.
///
/// # Safety
///
/// `view` must be the live view of the editor, and the caller must be on its interface thread
/// without holding a lock or a borrow that the host could need again.
pub(super) unsafe fn list(
    listed: &ListedHostMenu,
    handler: &ComPtr<IComponentHandler>,
    view: *mut IPlugView,
    id: ParamID,
) -> Option<Vec<HostMenuItem>> {
    let identity = listed.begin();
    let handler = handler.cast::<IComponentHandler3>()?;
    // SAFETY: the view is live, the id outlives the call, and the host transfers one reference of the menu.
    let menu = unsafe { ComPtr::from_raw(handler.createContextMenu(view, &raw const id)) }?;
    let mut builder = HostMenuBuilder::new(identity);
    // SAFETY: this is the interface thread that the menu belongs to.
    let count = unsafe { menu.getItemCount() };
    for index in 0..count {
        let Some(MenuEntry { item, target }) = entry(&menu, index) else {
            continue;
        };
        // The group flags contain the separator and the disabled flag, so they are compared first and as a whole.
        let has = |flag| item.flags & flag == flag;
        if has(to_i32(Flags_::kIsGroupStart)) {
            builder.begin_submenu(read_utf16(&item.name), true);
        } else if has(to_i32(Flags_::kIsGroupEnd)) {
            if !builder.end_submenu() {
                return None;
            }
        } else if has(to_i32(Flags_::kIsSeparator)) {
            builder.separator();
        } else {
            builder.action(
                index.cast_unsigned(),
                read_utf16(&item.name),
                target.is_some() && !has(to_i32(Flags_::kIsDisabled)),
                has(to_i32(Flags_::kIsChecked)),
            );
        }
    }
    let items = builder.finish()?;
    listed.keep(identity, menu).then_some(items)
}

/// Executes a listed command and releases its menu. Returns whether the host accepted the command.
///
/// # Safety
///
/// The caller must be on the interface thread, without holding a lock or a borrow that the host could need again.
pub(super) unsafe fn invoke(listed: &ListedHostMenu, action: HostMenuAction) -> bool {
    let Some(menu) = listed.take(action) else {
        return false;
    };
    let Some(MenuEntry {
        item,
        target: Some(target),
    }) = entry(&menu, action.item().cast_signed())
    else {
        return false;
    };
    // SAFETY: the menu keeps its target alive until it is released after this call.
    unsafe { target.executeMenuItem(item.tag) == kResultOk }
}

/// Reads one item, or `None` for an index that the host refuses.
fn entry(menu: &ComPtr<IContextMenu>, index: i32) -> Option<MenuEntry<'_>> {
    let mut item = IContextMenuItem {
        name: [0; 128],
        tag: 0,
        flags: 0,
    };
    let mut target = std::ptr::null_mut();
    // SAFETY: both outputs are writable, and the menu is live on its interface thread.
    let result = unsafe { menu.getItem(index, &raw mut item, &raw mut target) };
    (result == kResultOk).then(|| MenuEntry {
        item,
        // SAFETY: the menu owns the target that it returns, and the borrow ends before the menu.
        target: unsafe { ComRef::from_raw(target) },
    })
}
