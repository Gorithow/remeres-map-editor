//! Status bar fields (`MapCanvas::UpdatePositionStatus` /
//! `UpdateZoomStatus` and the `OnMouseMove` dragging/selection
//! texts in `map_display.cpp`, `Selection::updateSelectionCount`
//! in `selection.cpp`). The original frame has four fields:
//! 0 = message (`GUI::SetStatusText`), 1 = tile description,
//! 2 = cursor position, 3 = zoom. This module only formats the
//! texts; the GUI gathers the facts and owns the fields.
//!
//! Quirks kept from the original:
//! - The description priority is monster spawn, monsters, NPC
//!   spawn, NPC, top item — each creature branch gated by its
//!   `SHOW_*` toggle, so a hidden spawn falls through to the
//!   monsters under it, and so on down to the item.
//! - `uid`/`aid` appear only when non-zero, in that order, and
//!   the weight only for a pickupable top item (`hasWeight`),
//!   formatted with two decimals.
//! - The zoom percentage truncates toward zero:
//!   `(int)((1.0 / zoom) * 100)` on the divisor zoom, so 0.3
//!   reads 333% and 25 reads 4%.
//! - Dragging reads `Dragging dx,dy,dz` (current minus start,
//!   floor included), boundbox `Selection w:h` with both spans
//!   inclusive, and the selection count says nothing at all for
//!   an empty selection, leaving the previous message standing.
//!
//! Deviation: `UpdatePositionStatus()` with no arguments is
//! meant to reuse the cursor, but its `x == -1 ? cursor_x : x;`
//! lines discard the result, so the original recomputes the
//! position from screen (-1,-1) on zoom/floor changes. The GUI
//! here keeps the hovered tile's fields instead of reproducing
//! that top-left-corner readout.

use rme_core::Position;

use crate::SelectionVisibility;

/// One creature on the hovered tile, as the description prints
/// it. `weight` is the monster weight; NPCs print no weight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusCreature {
    pub name: String,
    pub spawn_time: i32,
    pub weight: i32,
}

/// The tile's top item (`Tile::getTopItem`, metaitems skipped
/// by the caller), as the description prints it. `weight` is
/// `Some` only when the item type is pickupable; the caller
/// computes it (`Item::getWeight`: type weight times subtype
/// for stackables, the subtype as-is).
#[derive(Debug, Clone, PartialEq)]
pub struct StatusItem {
    pub name: String,
    pub id: u16,
    pub unique_id: u16,
    pub action_id: u16,
    pub weight: Option<f64>,
}

/// What sits on the hovered tile, for field 1. In the original
/// the spawns and creatures live on the tile, so a tile holding
/// any of them exists; here they are gathered from the map's
/// spawn areas whether or not a tile row exists.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatusTileFacts {
    /// Monster spawn radius centred on the tile.
    pub spawn_monster_radius: Option<i32>,
    pub monsters: Vec<StatusCreature>,
    /// NPC spawn radius centred on the tile.
    pub spawn_npc_radius: Option<i32>,
    pub npc: Option<StatusCreature>,
    pub top_item: Option<StatusItem>,
}

/// Field 2: the cursor's map position.
pub fn position_status(position: Position) -> String {
    format!("x: {} y: {} z: {}", position.x, position.y, position.z)
}

/// Field 3: the zoom percentage of the divisor zoom
/// (1.0 = 100%), truncated toward zero like the C++ cast.
pub fn zoom_status(zoom_divisor: f64) -> String {
    let percentage = ((1.0 / zoom_divisor) * 100.0) as i64;
    format!("zoom: {percentage}%")
}

/// Field 1: the hovered tile's description, or "Nothing".
pub fn tile_description(facts: &StatusTileFacts, visibility: SelectionVisibility) -> String {
    if let Some(radius) = facts
        .spawn_monster_radius
        .filter(|_| visibility.show_spawns_monster)
    {
        return format!("Monster spawn radius: {radius}");
    }
    if visibility.show_monsters && !facts.monsters.is_empty() {
        return facts
            .monsters
            .iter()
            .map(|monster| {
                format!(
                    "Monster \"{}\", spawntime: {}, weight: {}",
                    monster.name, monster.spawn_time, monster.weight
                )
            })
            .collect::<Vec<_>>()
            .join(" - ");
    }
    if let Some(radius) = facts
        .spawn_npc_radius
        .filter(|_| visibility.show_spawns_npc)
    {
        return format!("Npc spawn radius: {radius}");
    }
    if visibility.show_npcs {
        if let Some(npc) = &facts.npc {
            return format!("NPC \"{}\", spawntime: {}", npc.name, npc.spawn_time);
        }
    }
    if let Some(item) = &facts.top_item {
        let mut description = format!("Item \"{}\", id: {}", item.name, item.id);
        if item.unique_id != 0 {
            description = format!("{description}, uid: {}", item.unique_id);
        }
        if item.action_id != 0 {
            description = format!("{description}, aid: {}", item.action_id);
        }
        if let Some(weight) = item.weight {
            description = format!("{description}, weight: {weight:.2}");
        }
        return description;
    }
    "Nothing".to_owned()
}

/// Field 0 while drag-moving the selection (`OnMouseMove`):
/// the offset from the press tile, floor included.
pub fn dragging_status(start: Position, current: Position) -> String {
    let delta = current - start;
    format!("Dragging {},{},{}", delta.x, delta.y, delta.z)
}

/// Field 0 while boundbox-selecting (`OnMouseMove`): the
/// inclusive span from the press tile, width:height.
pub fn boundbox_status(start: Position, current: Position) -> String {
    format!(
        "Selection {}:{}",
        (start.x - current.x).abs() + 1,
        (start.y - current.y).abs() + 1
    )
}

/// Field 0 after a selection change
/// (`Selection::updateSelectionCount`): `None` for an empty
/// selection, which leaves the previous message standing.
pub fn selection_count_status(size: usize) -> Option<String> {
    match size {
        0 => None,
        1 => Some("One tile selected.".to_owned()),
        size => Some(format!("{size} tiles selected.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creature(name: &str, spawn_time: i32, weight: i32) -> StatusCreature {
        StatusCreature {
            name: name.to_owned(),
            spawn_time,
            weight,
        }
    }

    #[test]
    fn position_and_zoom_fields_truncate_like_the_original() {
        assert_eq!(
            position_status(Position::new(1000, 1001, 7)),
            "x: 1000 y: 1001 z: 7"
        );
        assert_eq!(zoom_status(1.0), "zoom: 100%");
        assert_eq!(zoom_status(0.5), "zoom: 200%");
        // (int)(100 / 0.3) = 333, not 334; the bounds of
        // SetZoom read 800% and 4%.
        assert_eq!(zoom_status(0.3), "zoom: 333%");
        assert_eq!(zoom_status(0.125), "zoom: 800%");
        assert_eq!(zoom_status(25.0), "zoom: 4%");
        assert_eq!(zoom_status(3.0), "zoom: 33%");
    }

    #[test]
    fn description_priority_and_show_gates() {
        let facts = StatusTileFacts {
            spawn_monster_radius: Some(5),
            monsters: vec![creature("Rat", 60, 100), creature("Cave Rat", 120, 50)],
            spawn_npc_radius: Some(3),
            npc: Some(creature("Cipfried", 30, 100)),
            top_item: Some(StatusItem {
                name: "grass".to_owned(),
                id: 4526,
                unique_id: 0,
                action_id: 0,
                weight: None,
            }),
        };
        let all = SelectionVisibility::default();
        assert_eq!(tile_description(&facts, all), "Monster spawn radius: 5");
        // Hiding the spawn falls through to the monsters, joined
        // with " - "; hiding those, to the NPC spawn, then the
        // NPC, then the item.
        let mut visibility = all;
        visibility.show_spawns_monster = false;
        assert_eq!(
            tile_description(&facts, visibility),
            "Monster \"Rat\", spawntime: 60, weight: 100 - \
             Monster \"Cave Rat\", spawntime: 120, weight: 50"
        );
        visibility.show_monsters = false;
        assert_eq!(tile_description(&facts, visibility), "Npc spawn radius: 3");
        visibility.show_spawns_npc = false;
        assert_eq!(
            tile_description(&facts, visibility),
            "NPC \"Cipfried\", spawntime: 30"
        );
        visibility.show_npcs = false;
        assert_eq!(
            tile_description(&facts, visibility),
            "Item \"grass\", id: 4526"
        );
        // Nothing on the tile at all.
        assert_eq!(
            tile_description(&StatusTileFacts::default(), all),
            "Nothing"
        );
    }

    #[test]
    fn item_description_uid_aid_weight_order_and_gates() {
        let mut facts = StatusTileFacts {
            top_item: Some(StatusItem {
                name: "bag".to_owned(),
                id: 1988,
                unique_id: 42,
                action_id: 7,
                weight: Some(8.0),
            }),
            ..StatusTileFacts::default()
        };
        let all = SelectionVisibility::default();
        assert_eq!(
            tile_description(&facts, all),
            "Item \"bag\", id: 1988, uid: 42, aid: 7, weight: 8.00"
        );
        // Zero uid/aid are omitted; a non-pickupable item has no
        // weight even when the type carries one.
        facts.top_item = Some(StatusItem {
            name: String::new(),
            id: 100,
            unique_id: 0,
            action_id: 0,
            weight: None,
        });
        assert_eq!(tile_description(&facts, all), "Item \"\", id: 100");
    }

    #[test]
    fn dragging_boundbox_and_selection_count_texts() {
        let start = Position::new(100, 100, 7);
        assert_eq!(
            dragging_status(start, Position::new(103, 98, 6)),
            "Dragging 3,-2,-1"
        );
        assert_eq!(dragging_status(start, start), "Dragging 0,0,0");
        // Inclusive spans, either direction.
        assert_eq!(
            boundbox_status(start, Position::new(102, 99, 7)),
            "Selection 3:2"
        );
        assert_eq!(boundbox_status(start, start), "Selection 1:1");
        assert_eq!(selection_count_status(0), None);
        assert_eq!(
            selection_count_status(1).as_deref(),
            Some("One tile selected.")
        );
        assert_eq!(
            selection_count_status(12).as_deref(),
            Some("12 tiles selected.")
        );
    }
}
