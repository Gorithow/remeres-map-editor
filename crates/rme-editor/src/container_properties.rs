//! Headless core of the original `container_properties_window`:
//! the `ContainerItemButton` slot grid shared by the Contents tab
//! of `PropertiesWindow` and the Contents box of
//! `OldPropertiesWindow`, plus its right-click popup menu.
//!
//! Both windows build one button per volume slot, filled or not.
//! `USE_LARGE_CONTAINER_ICONS` picks the button's render size
//! (32x32 sprite in a 36 px `DCButton` cell, or 16x16 in 20 px).
//! The windows differ in columns: the Contents tab always uses a
//! 6-column `wxGridSizer` with 5 px gaps, while the old window
//! wraps after 6 large or 12 small buttons with no gap.
//!
//! The original button hands the child's server item id straight
//! to `DCButton`/`getSprite` (0 for an empty slot), i.e. it looks
//! the id up in the appearance-keyed sprite space without going
//! through the item type's client id. The GUI resolves the client
//! look id first (as the other item pickers do), so the icon is
//! the child's actual sprite when the two ids differ;
//! [`container_slot_sprite_id`] keeps the original value for
//! reference and tests.

/// Which window's slot grid is being laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerWindowKind {
    /// `PropertiesWindow::createContainerPanel` (Contents tab).
    Properties,
    /// `OldPropertiesWindow`'s Contents box.
    OldProperties,
}

/// Slot-grid geometry for one container window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerSlotLayout {
    /// `USE_LARGE_CONTAINER_ICONS` as read when the window opens.
    pub large_icons: bool,
    /// Buttons per row before wrapping.
    pub columns: usize,
    /// `DCButton` cell side: 36 large, 20 small.
    pub cell_px: u32,
    /// Sprite render side inside the cell: 32 large, 16 small.
    pub sprite_px: u32,
    /// Gap between cells (the Contents tab's grid sizer uses 5).
    pub spacing_px: u32,
}

/// Layout for `kind` under the large-icons setting.
pub fn container_slot_layout(kind: ContainerWindowKind, large_icons: bool) -> ContainerSlotLayout {
    let (cell_px, sprite_px) = if large_icons { (36, 32) } else { (20, 16) };
    match kind {
        // wxGridSizer(6, 5, 5) regardless of icon size.
        ContainerWindowKind::Properties => ContainerSlotLayout {
            large_icons,
            columns: 6,
            cell_px,
            sprite_px,
            spacing_px: 5,
        },
        // maxColumns 6 large / 12 small, plain box sizers.
        ContainerWindowKind::OldProperties => ContainerSlotLayout {
            large_icons,
            columns: if large_icons { 6 } else { 12 },
            cell_px,
            sprite_px,
            spacing_px: 0,
        },
    }
}

/// Rows needed for `volume` slots at `columns` per row (0 volume
/// is 0 rows; the original still creates the empty sizer).
pub fn container_slot_rows(volume: usize, columns: usize) -> usize {
    let columns = columns.max(1);
    volume.div_ceil(columns)
}

/// The sprite id the original `ContainerItemButton` passes to
/// `DCButton`: the child's item id, or 0 (no sprite) when empty.
pub fn container_slot_sprite_id(item_id: Option<u16>) -> u32 {
    item_id.map_or(0, u32::from)
}

/// One `ContainerItemPopupMenu` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerPopupAction {
    EditItem,
    AddItem,
    RemoveItem,
}

impl ContainerPopupAction {
    /// Offset from `CONTAINER_POPUP_MENU_ADD` in `gui_ids.h`:
    /// the enum declares ADD, EDIT, REMOVE, although the menu
    /// itself appends Edit, Add, Remove for a filled slot.
    pub fn original_menu_id_offset(self) -> u32 {
        match self {
            Self::AddItem => 0,
            Self::EditItem => 1,
            Self::RemoveItem => 2,
        }
    }

    /// Menu label exactly as appended, `&` mnemonic included.
    pub fn mnemonic_label(self) -> &'static str {
        match self {
            Self::EditItem => "&Edit Item",
            Self::AddItem => "&Add Item",
            Self::RemoveItem => "&Remove Item",
        }
    }

    /// Menu label without the `&` mnemonic marker.
    pub fn label(self) -> &'static str {
        match self {
            Self::EditItem => "Edit Item",
            Self::AddItem => "Add Item",
            Self::RemoveItem => "Remove Item",
        }
    }

    /// The original's menu help string (including its "newd"
    /// typo in the Add entry).
    pub fn help(self) -> &'static str {
        match self {
            Self::EditItem => "Open the properties menu for this item",
            Self::AddItem => "Add a newd item to the container",
            Self::RemoveItem => "Remove this item from the container",
        }
    }
}

/// A popup entry with its enablement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContainerPopupEntry {
    pub action: ContainerPopupAction,
    pub enabled: bool,
}

/// `ContainerItemPopupMenu::Update`: a filled slot offers Edit /
/// Add / Remove, an empty slot only Add; Add is disabled once
/// the container holds at least its volume (`getVolume() <=
/// getVector().size()`, so over-full containers disable it too).
pub fn container_popup_entries(
    filled: bool,
    volume: usize,
    count: usize,
) -> Vec<ContainerPopupEntry> {
    let add = ContainerPopupEntry {
        action: ContainerPopupAction::AddItem,
        enabled: count < volume,
    };
    if filled {
        vec![
            ContainerPopupEntry {
                action: ContainerPopupAction::EditItem,
                enabled: true,
            },
            add,
            ContainerPopupEntry {
                action: ContainerPopupAction::RemoveItem,
                enabled: true,
            },
        ]
    } else {
        vec![add]
    }
}

/// `OnMouseDoubleLeftClick`, despite the name bound to
/// `EVT_LEFT_DOWN`, so a single left press acts: a filled slot
/// edits its child, an empty slot adds while the container has
/// room (`getVolume() > getItemCount()`), and an empty slot of
/// a full (or over-full) container does nothing.
pub fn container_slot_click(
    filled: bool,
    volume: usize,
    count: usize,
) -> Option<ContainerPopupAction> {
    if filled {
        Some(ContainerPopupAction::EditItem)
    } else if count < volume {
        Some(ContainerPopupAction::AddItem)
    } else {
        None
    }
}

/// Which properties window `OnEditItem` opens for a child. The
/// choice reads `USE_OLD_ITEM_PROPERTIES_WINDOW` at edit time
/// (any nonzero integer in the original; the settings layer's
/// boolean is the same test), not the kind of the parent
/// window the slot sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerEditWindow {
    Properties,
    OldProperties,
}

pub fn container_edit_window(use_old_item_properties_window: bool) -> ContainerEditWindow {
    if use_old_item_properties_window {
        ContainerEditWindow::OldProperties
    } else {
        ContainerEditWindow::Properties
    }
}

/// `OnEditItem` places the child dialog at the enclosing
/// properties window's position plus this offset; with no
/// enclosing window found the search leaves the point at
/// (0, 0), so the dialog lands at the offset itself.
pub const CONTAINER_EDIT_DIALOG_OFFSET: (i32, i32) = (20, 20);

pub fn container_edit_dialog_position(parent: Option<(i32, i32)>) -> (i32, i32) {
    let (x, y) = parent.unwrap_or((0, 0));
    (
        x + CONTAINER_EDIT_DIALOG_OFFSET.0,
        y + CONTAINER_EDIT_DIALOG_OFFSET.1,
    )
}

/// `OnAddItem`'s picker: `FindItemDialog(parent, "Choose Item
/// to add", true)`, the `true` being `onlyPickupables`.
pub const ADD_CONTAINER_ITEM_TITLE: &str = "Choose Item to add";
pub const ADD_CONTAINER_ITEM_ONLY_PICKUPABLES: bool = true;

/// Where `OnAddItem` puts the created item: inserted at the
/// slot index when that slot is occupied (shifting the rest),
/// appended otherwise — i.e. `min(index, count)`.
pub fn container_add_insert_index(index: usize, count: usize) -> usize {
    index.min(count)
}

/// `OnRemoveItem`'s confirmation dialog title.
pub const REMOVE_CONTAINER_ITEM_TITLE: &str = "Remove Item";
/// `OnRemoveItem`'s confirmation dialog text.
pub const REMOVE_CONTAINER_ITEM_TEXT: &str =
    "Are you sure you want to remove this item from the container?";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_both_windows() {
        // Contents tab: always 6 columns, 5 px gaps; only the
        // cell/sprite size follows the setting.
        let large = container_slot_layout(ContainerWindowKind::Properties, true);
        assert_eq!(
            (
                large.columns,
                large.cell_px,
                large.sprite_px,
                large.spacing_px
            ),
            (6, 36, 32, 5)
        );
        let small = container_slot_layout(ContainerWindowKind::Properties, false);
        assert_eq!(
            (
                small.columns,
                small.cell_px,
                small.sprite_px,
                small.spacing_px
            ),
            (6, 20, 16, 5)
        );
        // Old window: 6 large / 12 small columns, no gap.
        let old_large = container_slot_layout(ContainerWindowKind::OldProperties, true);
        assert_eq!((old_large.columns, old_large.spacing_px), (6, 0));
        let old_small = container_slot_layout(ContainerWindowKind::OldProperties, false);
        assert_eq!(
            (old_small.columns, old_small.cell_px, old_small.sprite_px),
            (12, 20, 16)
        );
        assert_eq!(container_slot_rows(0, 6), 0);
        assert_eq!(container_slot_rows(6, 6), 1);
        assert_eq!(container_slot_rows(7, 6), 2);
        assert_eq!(container_slot_rows(25, 12), 3);
    }

    #[test]
    fn popup_entries_and_sprite_id() {
        let actions = |entries: &[ContainerPopupEntry]| {
            entries
                .iter()
                .map(|entry| (entry.action, entry.enabled))
                .collect::<Vec<_>>()
        };
        // Filled with room: Edit/Add/Remove all enabled.
        assert_eq!(
            actions(&container_popup_entries(true, 8, 3)),
            vec![
                (ContainerPopupAction::EditItem, true),
                (ContainerPopupAction::AddItem, true),
                (ContainerPopupAction::RemoveItem, true),
            ]
        );
        // Full (and over-full) disables only Add.
        assert_eq!(
            actions(&container_popup_entries(true, 2, 2))[1],
            (ContainerPopupAction::AddItem, false)
        );
        assert_eq!(
            actions(&container_popup_entries(true, 2, 5))[1],
            (ContainerPopupAction::AddItem, false)
        );
        // Empty slot: Add only, gated the same way.
        assert_eq!(
            actions(&container_popup_entries(false, 8, 3)),
            vec![(ContainerPopupAction::AddItem, true)]
        );
        assert_eq!(
            actions(&container_popup_entries(false, 2, 2)),
            vec![(ContainerPopupAction::AddItem, false)]
        );
        assert_eq!(ContainerPopupAction::AddItem.label(), "Add Item");
        assert_eq!(
            ContainerPopupAction::AddItem.help(),
            "Add a newd item to the container"
        );
        assert_eq!(container_slot_sprite_id(Some(2148)), 2148);
        assert_eq!(container_slot_sprite_id(None), 0);
    }
    #[test]
    fn click_edit_window_and_add_decisions() {
        // Single left press: filled edits even when full, empty
        // adds only with room, empty+full/over-full is inert.
        assert_eq!(
            container_slot_click(true, 2, 2),
            Some(ContainerPopupAction::EditItem)
        );
        assert_eq!(
            container_slot_click(false, 8, 3),
            Some(ContainerPopupAction::AddItem)
        );
        assert_eq!(container_slot_click(false, 2, 2), None);
        assert_eq!(container_slot_click(false, 2, 5), None);
        // Edit window follows the setting, not the parent kind.
        assert_eq!(
            container_edit_window(true),
            ContainerEditWindow::OldProperties
        );
        assert_eq!(
            container_edit_window(false),
            ContainerEditWindow::Properties
        );
        // Child dialog at parent + (20, 20); no parent -> (20, 20).
        assert_eq!(container_edit_dialog_position(Some((100, 50))), (120, 70));
        assert_eq!(container_edit_dialog_position(None), (20, 20));
        // Add inserts at an occupied slot, appends past the end.
        assert_eq!(container_add_insert_index(1, 3), 1);
        assert_eq!(container_add_insert_index(3, 3), 3);
        assert_eq!(container_add_insert_index(7, 3), 3);
        assert_eq!(ADD_CONTAINER_ITEM_TITLE, "Choose Item to add");
        // Menu ids are ADD/EDIT/REMOVE in the enum, labels carry
        // their mnemonics.
        assert_eq!(ContainerPopupAction::AddItem.original_menu_id_offset(), 0);
        assert_eq!(ContainerPopupAction::EditItem.original_menu_id_offset(), 1);
        assert_eq!(
            ContainerPopupAction::RemoveItem.original_menu_id_offset(),
            2
        );
        assert_eq!(
            ContainerPopupAction::EditItem.mnemonic_label(),
            "&Edit Item"
        );
        assert_eq!(
            ContainerPopupAction::RemoveItem.mnemonic_label(),
            "&Remove Item"
        );
    }
}
