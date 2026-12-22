//! Canvas right-click popup menu (`MapPopupMenu::Update` in
//! `map_display.cpp`): which entries appear, in which order, with
//! which labels, help texts and enabled states, given the facts
//! about the selection the GUI can read off the map. The handlers
//! (`MapCanvas::OnCut` and friends) stay with the GUI; this module
//! only builds the menu, as `Update()` does.
//!
//! Quirks kept from the original:
//! - `topMonster` is declared but never assigned in `Update()`, so
//!   an unselected monster on the tile never opens the first
//!   branch and never adds "Select Monster" there; only a single
//!   selected monster (`topSelectedMonster`) does. The second
//!   branch still tests the same always-null pointer.
//! - `topItem` is the last selected item in tile order, falling
//!   back to the ground (selected or not), so a tile with ground
//!   always takes the first branch when it is the only selected
//!   tile.
//! - The two branches label the spawn entries differently
//!   ("Select Monster Spawn" / "Select Monster", "Select Npc
//!   Spawn" / "Select Npc") and the ground entry's help differs.
//! - "Copy Item Id" / "Copy Item Name" and the rotate / teleport /
//!   door entries need exactly one selected item (ground counts);
//!   the rotate/teleport/door block is additionally gated on that
//!   item being a brush door, roteable or a teleport, so a plain
//!   door item alone gets no "Open door" entry.
//! - Separators are appended unconditionally at the same points,
//!   even when the block before them added nothing (e.g. after the
//!   teleport entries and before "Browse Field").

/// One popup entry's handler (`MAP_POPUP_MENU_*` in `gui_ids.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapPopupAction {
    Cut,
    Copy,
    CopyPosition,
    Paste,
    Delete,
    CopyItemId,
    CopyName,
    Rotate,
    GotoDestination,
    CopyDestination,
    SwitchDoor,
    SelectMonsterBrush,
    SelectSpawnBrush,
    SelectNpcBrush,
    SelectSpawnNpcBrush,
    SelectRawBrush,
    MoveToTileset,
    SelectWallBrush,
    ReplaceBuildingWalls,
    SelectCarpetBrush,
    SelectTableBrush,
    SelectDoodadBrush,
    SelectDoorBrush,
    SelectGroundBrush,
    SelectHouseBrush,
    Properties,
    BrowseTile,
}

/// One row of the popup: a separator, or an entry with its label
/// (mnemonic `&` stripped), shortcut text (the part after `\t` in
/// the original label), help text and enabled state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapPopupEntry {
    Separator,
    Item {
        action: MapPopupAction,
        label: &'static str,
        shortcut: Option<&'static str>,
        help: &'static str,
        enabled: bool,
    },
}

impl MapPopupEntry {
    fn item(action: MapPopupAction, label: &'static str, help: &'static str) -> Self {
        Self::Item {
            action,
            label,
            shortcut: None,
            help,
            enabled: true,
        }
    }

    fn gated(
        action: MapPopupAction,
        label: &'static str,
        shortcut: Option<&'static str>,
        help: &'static str,
        enabled: bool,
    ) -> Self {
        Self::Item {
            action,
            label,
            shortcut,
            help,
            enabled,
        }
    }
}

/// Facts about the single selected item (`topSelectedItem`, set
/// only when exactly one item — ground included — is selected).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MapPopupSelectedItem {
    /// `Item::isBrushDoor` (a wall brush's door/window piece).
    pub is_brush_door: bool,
    /// `Item::isRoteable` (`rotateTo != 0`).
    pub is_roteable: bool,
    /// The item is a `Teleport` (type `ITEM_TYPE_TELEPORT`).
    pub is_teleport: bool,
    /// `Teleport::hasDestination` (destination position valid).
    pub teleport_has_destination: bool,
    /// `Item::isDoor` (type `ITEM_TYPE_DOOR`).
    pub is_door: bool,
    /// `Item::isOpen`, stamped by the wall brush loader.
    pub is_open: bool,
    /// `getDoodadBrush()` exists and is `visibleInPalette()`.
    pub doodad_brush_visible: bool,
    /// `getDoorBrush()` is non-null.
    pub has_door_brush: bool,
}

/// Facts about the one selected tile; `None` in
/// [`MapPopupFacts::single_tile`] when the selection is empty or
/// covers more than one tile (`Selection::size() != 1`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MapPopupTile {
    /// The single selected item, when exactly one is selected.
    pub selected_item: Option<MapPopupSelectedItem>,
    /// Exactly one monster is selected on the tile
    /// (`topSelectedMonster`).
    pub single_selected_monster: bool,
    /// `tile->spawnMonster` is set.
    pub has_spawn_monster: bool,
    /// `tile->npc` is set.
    pub has_npc: bool,
    /// `tile->spawnNpc` is set.
    pub has_spawn_npc: bool,
    /// `topItem` is non-null: some item is selected, or the tile
    /// has ground.
    pub has_top_item: bool,
    /// Some item is a wall whose brush is `visibleInPalette()`.
    pub has_visible_wall: bool,
    /// `!editor.IsLive() && hasBuildingWall(tile)`.
    pub can_replace_walls: bool,
    /// Some item is a carpet whose brush is `visibleInPalette()`.
    pub has_visible_carpet: bool,
    /// Some item is a table whose brush is `visibleInPalette()`.
    pub has_visible_table: bool,
    /// `SHOW_TILESET_EDITOR` setting.
    pub show_tileset_editor: bool,
    /// The tile has ground whose ground brush is
    /// `visibleInPalette()`.
    pub ground_brush_visible: bool,
    /// `tile->hasGround()`.
    pub has_ground: bool,
    /// `tile->isHouseTile()`.
    pub is_house_tile: bool,
}

/// Everything `MapPopupMenu::Update` reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MapPopupFacts {
    /// `editor.hasSelection()`.
    pub anything_selected: bool,
    /// `editor.copybuffer.canPaste()`.
    pub can_paste: bool,
    /// The single selected tile's facts, when exactly one tile is
    /// selected.
    pub single_tile: Option<MapPopupTile>,
}

/// `MapPopupMenu::Update`: rebuild the whole menu from the facts.
pub fn map_popup_entries(facts: &MapPopupFacts) -> Vec<MapPopupEntry> {
    use MapPopupAction as A;
    use MapPopupEntry as E;

    let anything_selected = facts.anything_selected;
    let mut entries = vec![
        E::gated(
            A::Cut,
            "Cut",
            Some("CTRL+X"),
            "Cut out all selected items",
            anything_selected,
        ),
        E::gated(
            A::Copy,
            "Copy",
            Some("CTRL+C"),
            "Copy all selected items",
            anything_selected,
        ),
        E::item(
            A::CopyPosition,
            "Copy Position",
            "Copy the position as a lua table",
        ),
        E::gated(
            A::Paste,
            "Paste",
            Some("CTRL+V"),
            "Paste items in the copybuffer here",
            facts.can_paste,
        ),
        E::gated(
            A::Delete,
            "Delete",
            Some("DEL"),
            // The original's typo is part of the help text.
            "Removes all seleceted items",
            anything_selected,
        ),
    ];

    if !anything_selected {
        return entries;
    }
    let Some(tile) = &facts.single_tile else {
        return entries;
    };

    entries.push(E::Separator);

    if tile.selected_item.is_some() {
        entries.push(E::item(
            A::CopyItemId,
            "Copy Item Id",
            "Copy the id of this item",
        ));
        entries.push(E::item(
            A::CopyName,
            "Copy Item Name",
            "Copy the name of this item",
        ));
        entries.push(E::Separator);
    }

    // `topMonster` is never assigned in the original, so it does
    // not appear in this condition.
    let first_branch = tile.selected_item.is_some()
        || tile.single_selected_monster
        || tile.has_npc
        || tile.has_top_item;

    if first_branch {
        if let Some(item) = &tile.selected_item {
            if item.is_brush_door || item.is_roteable || item.is_teleport {
                if item.is_roteable {
                    entries.push(E::item(A::Rotate, "Rotate item", "Rotate this item"));
                }
                if item.is_teleport {
                    entries.push(E::gated(
                        A::GotoDestination,
                        "Go To Destination",
                        None,
                        "Go to the destination of this teleport",
                        item.teleport_has_destination,
                    ));
                    entries.push(E::gated(
                        A::CopyDestination,
                        "Copy Destination",
                        None,
                        "Copy the destination of this teleport",
                        item.teleport_has_destination,
                    ));
                    entries.push(E::Separator);
                }
                if item.is_door {
                    entries.push(E::item(
                        A::SwitchDoor,
                        if item.is_open {
                            "Close door"
                        } else {
                            "Open door"
                        },
                        if item.is_open {
                            "Close this door"
                        } else {
                            "Open this door"
                        },
                    ));
                    entries.push(E::Separator);
                }
            }
        }

        if tile.single_selected_monster {
            entries.push(E::item(
                A::SelectMonsterBrush,
                "Select Monster",
                "Uses the current monster as a monster brush",
            ));
        }
        if tile.has_spawn_monster {
            entries.push(E::item(
                A::SelectSpawnBrush,
                "Select Monster Spawn",
                "Select the npc brush",
            ));
        }
        if tile.has_npc {
            entries.push(E::item(
                A::SelectNpcBrush,
                "Select Npc",
                "Uses the current npc as a npc brush",
            ));
        }
        if tile.has_spawn_npc {
            entries.push(E::item(
                A::SelectSpawnNpcBrush,
                "Select Npc Spawn",
                "Select the npc brush",
            ));
        }

        entries.push(E::item(
            A::SelectRawBrush,
            "Select RAW",
            "Uses the top item as a RAW brush",
        ));
        if tile.show_tileset_editor {
            entries.push(E::item(
                A::MoveToTileset,
                "Move To Tileset",
                "Move this item to any tileset",
            ));
        }
        if tile.has_visible_wall {
            entries.push(E::item(
                A::SelectWallBrush,
                "Select Wallbrush",
                "Uses the current item as a wallbrush",
            ));
        }
        if tile.can_replace_walls {
            entries.push(E::item(
                A::ReplaceBuildingWalls,
                "Replace Building Walls...",
                "Replaces the walls of this building with another wall style",
            ));
        }
        if tile.has_visible_carpet {
            entries.push(E::item(
                A::SelectCarpetBrush,
                "Select Carpetbrush",
                "Uses the current item as a carpetbrush",
            ));
        }
        if tile.has_visible_table {
            entries.push(E::item(
                A::SelectTableBrush,
                "Select Tablebrush",
                "Uses the current item as a tablebrush",
            ));
        }
        if let Some(item) = &tile.selected_item {
            if item.doodad_brush_visible {
                entries.push(E::item(
                    A::SelectDoodadBrush,
                    "Select Doodadbrush",
                    "Use this doodad brush",
                ));
            }
            if item.is_brush_door && item.has_door_brush {
                entries.push(E::item(
                    A::SelectDoorBrush,
                    "Select Doorbrush",
                    "Use this door brush",
                ));
            }
        }
        if tile.ground_brush_visible {
            entries.push(E::item(
                A::SelectGroundBrush,
                "Select Groundbrush",
                "Uses the current item as a groundbrush",
            ));
        }
        if tile.is_house_tile {
            entries.push(E::item(
                A::SelectHouseBrush,
                "Select House",
                "Draw with the house on this tile.",
            ));
        }

        entries.push(E::Separator);
        entries.push(E::item(
            A::Properties,
            "Properties",
            "Properties for the current object",
        ));
    } else {
        // `topMonster` is always null here too, so "Select
        // Monster" for an unselected monster never appears.
        if tile.has_spawn_monster {
            entries.push(E::item(
                A::SelectSpawnBrush,
                "Select Monster",
                "Select the monster brush",
            ));
        }
        if tile.has_npc {
            entries.push(E::item(
                A::SelectNpcBrush,
                "Select Npc",
                "Uses the current npc as a npc brush",
            ));
        }
        if tile.has_spawn_npc {
            entries.push(E::item(
                A::SelectSpawnNpcBrush,
                "Select Npc",
                "Select the npc brush",
            ));
        }

        entries.push(E::item(
            A::SelectRawBrush,
            "Select RAW",
            "Uses the top item as a RAW brush",
        ));
        if tile.has_visible_wall {
            entries.push(E::item(
                A::SelectWallBrush,
                "Select Wallbrush",
                "Uses the current item as a wallbrush",
            ));
        }
        if tile.can_replace_walls {
            entries.push(E::item(
                A::ReplaceBuildingWalls,
                "Replace Building Walls...",
                "Replaces the walls of this building with another wall style",
            ));
        }
        if tile.ground_brush_visible {
            entries.push(E::item(
                A::SelectGroundBrush,
                "Select Groundbrush",
                "Uses the current tile as a groundbrush",
            ));
        }
        if tile.is_house_tile {
            entries.push(E::item(
                A::SelectHouseBrush,
                "Select House",
                "Draw with the house on this tile.",
            ));
        }

        if tile.has_ground || tile.has_spawn_monster || tile.has_npc || tile.has_spawn_npc {
            entries.push(E::Separator);
            entries.push(E::item(
                A::Properties,
                "Properties",
                "Properties for the current object",
            ));
        }
    }

    entries.push(E::Separator);
    entries.push(E::gated(
        A::BrowseTile,
        "Browse Field",
        None,
        "Navigate from tile items",
        anything_selected,
    ));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(entries: &[MapPopupEntry]) -> Vec<Option<&str>> {
        entries
            .iter()
            .map(|entry| match entry {
                MapPopupEntry::Separator => None,
                MapPopupEntry::Item { label, .. } => Some(*label),
            })
            .collect()
    }

    fn actions(entries: &[MapPopupEntry]) -> Vec<MapPopupAction> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                MapPopupEntry::Separator => None,
                MapPopupEntry::Item { action, .. } => Some(*action),
            })
            .collect()
    }

    #[test]
    fn empty_and_multi_selection_menus() {
        // Nothing selected: only the five fixed entries, cut/copy/
        // delete disabled, copy position always enabled, paste by
        // the copybuffer.
        let entries = map_popup_entries(&MapPopupFacts::default());
        assert_eq!(
            labels(&entries),
            [
                Some("Cut"),
                Some("Copy"),
                Some("Copy Position"),
                Some("Paste"),
                Some("Delete")
            ]
        );
        let enabled: Vec<bool> = entries
            .iter()
            .map(|entry| match entry {
                MapPopupEntry::Item { enabled, .. } => *enabled,
                MapPopupEntry::Separator => unreachable!(),
            })
            .collect();
        assert_eq!(enabled, [false, false, true, false, false]);

        // Several tiles selected: the fixed entries enable, but no
        // per-tile block and no Browse Field.
        let entries = map_popup_entries(&MapPopupFacts {
            anything_selected: true,
            can_paste: true,
            single_tile: None,
        });
        assert_eq!(entries.len(), 5);
        assert!(entries.iter().all(|entry| match entry {
            MapPopupEntry::Item { enabled, .. } => *enabled,
            MapPopupEntry::Separator => false,
        }));
    }

    #[test]
    fn single_item_tile_menu_with_quirks() {
        // One selected roteable teleport door on a house tile with
        // every brush kind visible: full first branch, separators
        // after copy-name, teleport and door blocks.
        let entries = map_popup_entries(&MapPopupFacts {
            anything_selected: true,
            can_paste: false,
            single_tile: Some(MapPopupTile {
                selected_item: Some(MapPopupSelectedItem {
                    is_brush_door: true,
                    is_roteable: true,
                    is_teleport: true,
                    teleport_has_destination: false,
                    is_door: true,
                    is_open: true,
                    doodad_brush_visible: true,
                    has_door_brush: true,
                }),
                single_selected_monster: true,
                has_spawn_monster: true,
                has_npc: true,
                has_spawn_npc: true,
                has_top_item: true,
                has_visible_wall: true,
                can_replace_walls: true,
                has_visible_carpet: true,
                has_visible_table: true,
                show_tileset_editor: true,
                ground_brush_visible: true,
                has_ground: true,
                is_house_tile: true,
            }),
        });
        assert_eq!(
            labels(&entries),
            [
                Some("Cut"),
                Some("Copy"),
                Some("Copy Position"),
                Some("Paste"),
                Some("Delete"),
                None,
                Some("Copy Item Id"),
                Some("Copy Item Name"),
                None,
                Some("Rotate item"),
                Some("Go To Destination"),
                Some("Copy Destination"),
                None,
                Some("Close door"),
                None,
                Some("Select Monster"),
                Some("Select Monster Spawn"),
                Some("Select Npc"),
                Some("Select Npc Spawn"),
                Some("Select RAW"),
                Some("Move To Tileset"),
                Some("Select Wallbrush"),
                Some("Replace Building Walls..."),
                Some("Select Carpetbrush"),
                Some("Select Tablebrush"),
                Some("Select Doodadbrush"),
                Some("Select Doorbrush"),
                Some("Select Groundbrush"),
                Some("Select House"),
                None,
                Some("Properties"),
                None,
                Some("Browse Field"),
            ]
        );
        // Teleport entries disabled without a destination.
        for entry in &entries {
            if let MapPopupEntry::Item {
                action, enabled, ..
            } = entry
            {
                if matches!(
                    action,
                    MapPopupAction::GotoDestination | MapPopupAction::CopyDestination
                ) {
                    assert!(!enabled);
                }
            }
        }

        // A plain door item (not brush door / roteable / teleport)
        // gets no Open door entry; a closed brush door does.
        let plain_door = map_popup_entries(&MapPopupFacts {
            anything_selected: true,
            can_paste: false,
            single_tile: Some(MapPopupTile {
                selected_item: Some(MapPopupSelectedItem {
                    is_door: true,
                    ..MapPopupSelectedItem::default()
                }),
                has_top_item: true,
                ..MapPopupTile::default()
            }),
        });
        assert!(!actions(&plain_door).contains(&MapPopupAction::SwitchDoor));
        let closed = map_popup_entries(&MapPopupFacts {
            anything_selected: true,
            can_paste: false,
            single_tile: Some(MapPopupTile {
                selected_item: Some(MapPopupSelectedItem {
                    is_brush_door: true,
                    is_door: true,
                    ..MapPopupSelectedItem::default()
                }),
                has_top_item: true,
                ..MapPopupTile::default()
            }),
        });
        assert!(labels(&closed).contains(&Some("Open door")));
    }

    #[test]
    fn second_branch_labels_and_properties_gate() {
        // No selected item/monster, no npc, no ground: second
        // branch with its differing spawn labels; the spawns still
        // earn a Properties entry, and Browse Field is appended.
        let entries = map_popup_entries(&MapPopupFacts {
            anything_selected: true,
            can_paste: false,
            single_tile: Some(MapPopupTile {
                has_spawn_monster: true,
                has_spawn_npc: true,
                has_visible_wall: true,
                can_replace_walls: true,
                ..MapPopupTile::default()
            }),
        });
        assert_eq!(
            labels(&entries),
            [
                Some("Cut"),
                Some("Copy"),
                Some("Copy Position"),
                Some("Paste"),
                Some("Delete"),
                None,
                Some("Select Monster"),
                Some("Select Npc"),
                Some("Select RAW"),
                Some("Select Wallbrush"),
                Some("Replace Building Walls..."),
                None,
                Some("Properties"),
                None,
                Some("Browse Field"),
            ]
        );
        // The spawn entries carry the second branch's actions.
        assert!(actions(&entries).contains(&MapPopupAction::SelectSpawnBrush));
        assert!(actions(&entries).contains(&MapPopupAction::SelectSpawnNpcBrush));

        // Ground alone (whole-tile selection, several items) takes
        // the first branch through topItem, without copy-id/name.
        let entries = map_popup_entries(&MapPopupFacts {
            anything_selected: true,
            can_paste: false,
            single_tile: Some(MapPopupTile {
                has_top_item: true,
                has_ground: true,
                ground_brush_visible: true,
                ..MapPopupTile::default()
            }),
        });
        assert_eq!(
            labels(&entries),
            [
                Some("Cut"),
                Some("Copy"),
                Some("Copy Position"),
                Some("Paste"),
                Some("Delete"),
                None,
                Some("Select RAW"),
                Some("Select Groundbrush"),
                None,
                Some("Properties"),
                None,
                Some("Browse Field"),
            ]
        );
    }
}
