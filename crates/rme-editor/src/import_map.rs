//! File → Import → Import Map (`Editor::importMap` plus the
//! `ImportMapWindow` dialog in `common_windows.cpp`).
//!
//! The imported map's tiles replace whatever is at the destination
//! (offset applied), towns/houses merge per the chosen
//! [`ImportType`], monster/NPC spawn areas move to their offset
//! centres, and waypoints merge by name. Zones are not merged: tile
//! zone ids are carried verbatim even though the imported zone
//! definitions are dropped, exactly as in the original. The import
//! is not undoable — the original clears the selection and the whole
//! action queue before it even tries to load the file (the GUI layer
//! mirrors that); this module only performs the merge.
//!
//! Original quirks preserved on purpose:
//!
//! * The dialog's house choices are labelled Smart Merge / Insert /
//!   Merge / Don't Import, but the switch maps "Insert" to
//!   `IMPORT_MERGE` and "Merge" to `IMPORT_INSERT` — the two are
//!   swapped ([`house_import_type_for_choice`]).
//! * Town renumbering (smart-merge conflict and insert) records
//!   `town_id_map[new_id] = new_id` instead of keying by the old id,
//!   so houses of a renumbered town look up their old town id, miss,
//!   and land in town 0.
//! * A smart-merged house that matches an existing one sets its exit
//!   on the imported (discarded) house, so the existing house keeps
//!   its old exit — but `House::setExit` still creates the exit tile
//!   in the destination map. Plain merge does move the existing
//!   house's exit.
//! * `setExit(nullptr, Position())` does not reset the exit (invalid
//!   positions are ignored), so a house whose offset exit is invalid
//!   keeps its original, un-offset exit coordinates.
//! * Spawn areas are installed even when their centre tile was
//!   discarded as invalid/out of scope, creating an empty tile at
//!   the (possibly out-of-bounds) centre.
//! * Waypoints are offset unconditionally and merged with
//!   `std::map::insert` semantics: an existing name wins.
//!
//! One divergence: the original's house `getEmptyID` remembers the
//! highest id ever added, even after that house is deleted; here it
//! is seeded from the highest house id currently on the map.

use std::collections::{BTreeMap, HashSet};

use rme_core::{ItemAttribute, Map, Position};

/// `ImportType` from `iomap.h`, in declaration order (defined with
/// the rest of the `IOMap` contract in `rme_data::iomap`).
pub use rme_data::ImportType;

/// The `ImportMapWindow` house choice labels, in dialog order.
pub const HOUSE_IMPORT_CHOICES: [&str; 4] = ["Smart Merge", "Insert", "Merge", "Don't Import"];
/// The monster/NPC spawn choice labels, in dialog order.
pub const SPAWN_IMPORT_CHOICES: [&str; 2] = ["Merge", "Don't Import"];

/// Dialog house choice index → import type. Index 1 is labelled
/// "Insert" but maps to merge and index 2 labelled "Merge" maps to
/// insert, as in `ImportMapWindow::OnClickOK`.
pub fn house_import_type_for_choice(choice: usize) -> ImportType {
    match choice {
        0 => ImportType::SmartMerge,
        1 => ImportType::Merge,
        2 => ImportType::Insert,
        _ => ImportType::Dont,
    }
}

/// Dialog spawn choice index → import type.
pub fn spawn_import_type_for_choice(choice: usize) -> ImportType {
    match choice {
        0 => ImportType::Merge,
        _ => ImportType::Dont,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportMapOptions {
    pub offset: Position,
    pub houses: ImportType,
    pub monster_spawns: ImportType,
    pub npc_spawns: ImportType,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportMapOutcome {
    /// Imported tiles installed at their destination.
    pub merged_tiles: usize,
    /// Imported tiles dropped as invalid or out of scope (the
    /// original's success message reports this count).
    pub discarded_tiles: usize,
    pub towns_added: usize,
    pub houses_added: usize,
    pub monster_spawns_added: usize,
    pub npc_spawns_added: usize,
    pub waypoints_added: usize,
    /// The user accepted the resize prompt (map grew to fit).
    pub resized: bool,
}

/// Whether importing would hit the original's "Collision" resize
/// prompt: a valid destination tile outside the current map scope
/// (`x > width || y > height`). The GUI asks up front; the merge
/// itself asks through the `resize` callback at the same point the
/// original pops the dialog, at most once.
pub fn import_needs_resize(map: &Map, imported: &Map, offset: Position) -> bool {
    imported.tiles.keys().any(|position| {
        let new_pos = *position + offset;
        new_pos.is_valid()
            && (new_pos.x > i32::from(map.width) || new_pos.y > i32::from(map.height))
    })
}

/// `Editor::importMap` minus file loading and dialogs. `resize` is
/// called at most once, when the first valid imported tile lands
/// outside the map scope; returning `false` discards that tile and
/// every later out-of-scope tile, as answering No does.
pub fn import_map(
    map: &mut Map,
    mut imported: Map,
    options: ImportMapOptions,
    resize: &mut dyn FnMut() -> bool,
) -> ImportMapOutcome {
    let offset = options.offset;
    let mut outcome = ImportMapOutcome::default();
    let mut town_id_map: BTreeMap<u32, u32> = BTreeMap::new();
    let mut house_id_map: BTreeMap<u32, u32> = BTreeMap::new();

    if options.houses != ImportType::Dont {
        // TownMap/HouseMap iterate in id order.
        imported.towns.sort_by_key(|town| town.id);
        for mut town in imported.towns.drain(..) {
            let current = map.towns.iter().find(|existing| existing.id == town.id);
            let new_temple = town.temple + offset;
            if new_temple.is_valid() {
                town.temple = new_temple;
            }
            match options.houses {
                ImportType::Merge => {
                    town_id_map.insert(town.id, town.id);
                    if current.is_some() {
                        continue;
                    }
                }
                ImportType::SmartMerge => {
                    if let Some(current) = current {
                        if current.name == town.name && current.id == town.id {
                            town_id_map.insert(town.id, current.id);
                            continue;
                        }
                        let new_id = map.get_empty_town_id();
                        town.id = new_id;
                        // Original bug: keyed by the new id.
                        town_id_map.insert(town.id, new_id);
                    } else {
                        town_id_map.insert(town.id, town.id);
                    }
                }
                ImportType::Insert => {
                    let new_id = map.get_empty_town_id();
                    town.id = new_id;
                    // Original bug: keyed by the new id.
                    town_id_map.insert(town.id, new_id);
                }
                ImportType::Dont => unreachable!("guarded above"),
            }
            map.towns.push(town);
            outcome.towns_added += 1;
        }

        imported.houses.sort_by_key(|house| house.id);
        // Renumbering goes through `Houses::getEmptyID` /
        // `addHouse`, so the map's counter carries over (a highest
        // house removed before the import still reserves its id).
        for mut house in imported.houses.drain(..) {
            let current_index = map
                .houses
                .iter()
                .position(|existing| existing.id == house.id);
            house.town_id = town_id_map.get(&house.town_id).copied().unwrap_or(0);
            let old_exit = house.exit;
            // `setExit(nullptr, Position())` is a no-op for the
            // invalid position, so `house.exit` still holds the old
            // exit until a valid offset exit replaces it below.
            match options.houses {
                ImportType::Merge => {
                    house_id_map.insert(house.id, house.id);
                    if let Some(index) = current_index {
                        let new_exit = old_exit + offset;
                        if new_exit.is_valid() {
                            set_house_exit(map, index, new_exit);
                        }
                        continue;
                    }
                }
                ImportType::SmartMerge => {
                    if let Some(index) = current_index {
                        let current = &map.houses[index];
                        if current.name == house.name && current.town_id == house.town_id {
                            house_id_map.insert(house.id, current.id);
                            // The exit is set on the discarded imported
                            // house; only the exit tile creation in
                            // the destination map is observable.
                            let new_exit = old_exit + offset;
                            if new_exit.is_valid() && new_exit != house.exit {
                                ensure_tile(map, new_exit);
                            }
                            continue;
                        }
                        let new_id = map.get_empty_house_id();
                        house_id_map.insert(house.id, new_id);
                        house.id = new_id;
                    } else {
                        house_id_map.insert(house.id, house.id);
                    }
                }
                ImportType::Insert => {
                    let new_id = map.get_empty_house_id();
                    house_id_map.insert(house.id, new_id);
                    house.id = new_id;
                }
                ImportType::Dont => unreachable!("guarded above"),
            }
            let new_exit = old_exit + offset;
            if new_exit.is_valid() && new_exit != house.exit {
                ensure_tile(map, new_exit);
                house.exit = new_exit;
            }
            map.add_house(house);
            outcome.houses_added += 1;
        }
    }

    // Spawn areas keyed by offset centre (`std::map<Position, …>`:
    // a later duplicate centre overwrites an earlier one).
    let monster_spawns: BTreeMap<Position, _> = if options.monster_spawns == ImportType::Dont {
        BTreeMap::new()
    } else {
        imported
            .monster_spawns
            .drain(..)
            .map(|mut area| {
                area.center = area.center + offset;
                (area.center, area)
            })
            .collect()
    };
    let npc_spawns: BTreeMap<Position, _> = if options.npc_spawns == ImportType::Dont {
        BTreeMap::new()
    } else {
        imported
            .npc_spawns
            .drain(..)
            .map(|mut area| {
                area.center = area.center + offset;
                (area.center, area)
            })
            .collect()
    };

    // Waypoints: plain merge by name, existing names win.
    imported.waypoints.sort_by(|a, b| a.name.cmp(&b.name));
    for mut waypoint in imported.waypoints.drain(..) {
        waypoint.position = waypoint.position + offset;
        if !map
            .waypoints
            .iter()
            .any(|existing| existing.name == waypoint.name)
        {
            map.waypoints.push(waypoint);
            outcome.waypoints_added += 1;
        }
    }

    // Spawn centres present before the tile merge, so replacing a
    // tile only scans the spawn lists when it actually carries a
    // spawn (the original removes them through the tile pointer).
    let mut monster_centres: HashSet<Position> =
        map.monster_spawns.iter().map(|area| area.center).collect();
    let mut npc_centres: HashSet<Position> =
        map.npc_spawns.iter().map(|area| area.center).collect();
    let mut resize_map = false;
    let mut resize_asked = false;
    let mut new_width = i32::from(map.width);
    let mut new_height = i32::from(map.height);
    for (position, mut tile) in std::mem::take(&mut imported.tiles) {
        let new_pos = position + offset;
        if !new_pos.is_valid() {
            outcome.discarded_tiles += 1;
            continue;
        }
        if !resize_map && (new_pos.x > i32::from(map.width) || new_pos.y > i32::from(map.height)) {
            if resize_asked {
                outcome.discarded_tiles += 1;
                continue;
            }
            resize_asked = true;
            if resize() {
                resize_map = true;
                outcome.resized = true;
            } else {
                outcome.discarded_tiles += 1;
                continue;
            }
        }
        new_width = new_width.max(new_pos.x);
        new_height = new_height.max(new_pos.y);

        // `Tile::isHouseTile` is `house_id != 0`.
        let was_house_tile = matches!(tile.house_id, Some(id) if id != 0);
        let new_house_id = tile
            .house_id
            .and_then(|id| house_id_map.get(&id).copied())
            .unwrap_or(0);
        if was_house_tile
            && options.houses != ImportType::Dont
            && map.houses.iter().any(|house| house.id == new_house_id)
        {
            tile.house_id = Some(new_house_id);
        } else {
            tile.house_id = None;
        }

        if offset != Position::default() {
            for item in &mut tile.items {
                for attribute in &mut item.attributes {
                    if let ItemAttribute::TeleportDestination(destination) = attribute {
                        *destination = *destination + offset;
                    }
                }
            }
        }

        // Replacing a tile removes its spawn areas; imported areas
        // are re-installed below (or lost when not importing).
        if map.tiles.contains_key(&new_pos) {
            if monster_centres.remove(&new_pos) {
                map.monster_spawns.retain(|area| area.center != new_pos);
            }
            if npc_centres.remove(&new_pos) {
                map.npc_spawns.retain(|area| area.center != new_pos);
            }
        }
        map.tiles.insert(new_pos, tile);
        outcome.merged_tiles += 1;
    }

    for (center, area) in monster_spawns {
        ensure_tile(map, center);
        map.monster_spawns
            .retain(|existing| existing.center != center);
        map.monster_spawns.push(area);
        outcome.monster_spawns_added += 1;
    }
    for (center, area) in npc_spawns {
        ensure_tile(map, center);
        map.npc_spawns.retain(|existing| existing.center != center);
        map.npc_spawns.push(area);
        outcome.npc_spawns_added += 1;
    }

    map.width = new_width as u16;
    map.height = new_height as u16;
    outcome
}

/// `House::setExit(map, pos)` for a house already on the map:
/// invalid or unchanged positions are ignored, otherwise the exit
/// tile is created if missing and the exit moves.
fn set_house_exit(map: &mut Map, house_index: usize, new_exit: Position) {
    if !new_exit.is_valid() || map.houses[house_index].exit == new_exit {
        return;
    }
    ensure_tile(map, new_exit);
    map.houses[house_index].exit = new_exit;
}

fn ensure_tile(map: &mut Map, position: Position) {
    map.tiles.entry(position).or_default();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::{House, Item, SpawnArea, SpawnedCreature, Tile, Town, Waypoint};

    fn tile_with_ground(id: u16) -> Tile {
        Tile {
            ground: Some(Item::new(id)),
            ..Tile::default()
        }
    }

    fn base_map() -> Map {
        let mut map = Map {
            width: 100,
            height: 100,
            ..Map::default()
        };
        map.tiles
            .insert(Position::new(10, 10, 7), tile_with_ground(100));
        map.towns.push(Town {
            id: 1,
            name: b"Thais".to_vec(),
            temple: Position::new(10, 10, 7),
            unknown_tail: Vec::new(),
        });
        map.houses.push(House {
            id: 1,
            name: "Villa".to_owned(),
            exit: Position::new(11, 10, 7),
            town_id: 1,
            ..House::default()
        });
        map.waypoints.push(Waypoint {
            name: b"depot".to_vec(),
            position: Position::new(10, 11, 7),
            unknown_tail: Vec::new(),
        });
        map
    }

    fn imported_map() -> Map {
        let mut map = Map {
            width: 100,
            height: 100,
            ..Map::default()
        };
        let mut house_tile = tile_with_ground(200);
        house_tile.house_id = Some(1);
        map.tiles.insert(Position::new(20, 20, 7), house_tile);
        let mut teleport_tile = tile_with_ground(201);
        let mut teleport = Item::new(1387);
        teleport
            .attributes
            .push(ItemAttribute::TeleportDestination(Position::new(20, 20, 7)));
        teleport_tile.items.push(teleport);
        map.tiles.insert(Position::new(21, 20, 7), teleport_tile);
        map.towns.push(Town {
            id: 1,
            name: b"Thais".to_vec(),
            temple: Position::new(20, 20, 7),
            unknown_tail: Vec::new(),
        });
        map.houses.push(House {
            id: 1,
            name: "Villa".to_owned(),
            exit: Position::new(19, 20, 7),
            town_id: 1,
            ..House::default()
        });
        map.monster_spawns.push(SpawnArea {
            center: Position::new(20, 20, 7),
            radius: 3,
            creatures: vec![SpawnedCreature {
                name: "Rat".to_owned(),
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        map.waypoints.push(Waypoint {
            name: b"depot".to_vec(),
            position: Position::new(20, 21, 7),
            unknown_tail: Vec::new(),
        });
        map.waypoints.push(Waypoint {
            name: b"temple".to_vec(),
            position: Position::new(20, 20, 7),
            unknown_tail: Vec::new(),
        });
        map
    }

    fn options(houses: ImportType) -> ImportMapOptions {
        ImportMapOptions {
            offset: Position::new(5, 5, 0),
            houses,
            monster_spawns: ImportType::Merge,
            npc_spawns: ImportType::Merge,
        }
    }

    #[test]
    fn dialog_choices_keep_the_swapped_insert_merge_mapping() {
        assert_eq!(house_import_type_for_choice(0), ImportType::SmartMerge);
        // Labelled "Insert" / "Merge" in the dialog, swapped in code.
        assert_eq!(HOUSE_IMPORT_CHOICES[1], "Insert");
        assert_eq!(house_import_type_for_choice(1), ImportType::Merge);
        assert_eq!(HOUSE_IMPORT_CHOICES[2], "Merge");
        assert_eq!(house_import_type_for_choice(2), ImportType::Insert);
        assert_eq!(house_import_type_for_choice(3), ImportType::Dont);
        assert_eq!(spawn_import_type_for_choice(0), ImportType::Merge);
        assert_eq!(spawn_import_type_for_choice(1), ImportType::Dont);
    }

    #[test]
    fn smart_merge_matches_town_and_house_and_offsets_everything() {
        let mut map = base_map();
        let outcome = import_map(
            &mut map,
            imported_map(),
            options(ImportType::SmartMerge),
            &mut || panic!("no resize prompt expected"),
        );
        assert_eq!(outcome.merged_tiles, 2);
        assert_eq!(outcome.discarded_tiles, 0);
        assert_eq!(outcome.towns_added, 0);
        assert_eq!(outcome.houses_added, 0);
        assert_eq!(outcome.monster_spawns_added, 1);
        assert_eq!(outcome.waypoints_added, 1);
        // House tile joined the existing house; teleport destination
        // and spawn centre moved by the offset.
        let house_tile = &map.tiles[&Position::new(25, 25, 7)];
        assert_eq!(house_tile.house_id, Some(1));
        assert_eq!(house_tile.ground.as_ref().unwrap().id, 200);
        let teleport_tile = &map.tiles[&Position::new(26, 25, 7)];
        assert_eq!(
            teleport_tile.items[0].attributes,
            vec![ItemAttribute::TeleportDestination(Position::new(25, 25, 7))]
        );
        assert_eq!(map.monster_spawns[0].center, Position::new(25, 25, 7));
        // Smart-merge exit goes to the discarded house: the existing
        // house keeps its exit, but the offset exit tile was created.
        assert_eq!(map.houses[0].exit, Position::new(11, 10, 7));
        assert!(map.tiles.contains_key(&Position::new(24, 25, 7)));
        // Existing waypoint name wins; the new one is offset.
        assert_eq!(map.waypoints.len(), 2);
        assert_eq!(map.waypoints[0].position, Position::new(10, 11, 7));
        assert_eq!(map.waypoints[1].name, b"temple");
        assert_eq!(map.waypoints[1].position, Position::new(25, 25, 7));
    }

    #[test]
    fn merge_moves_existing_house_exit() {
        let mut map = base_map();
        let outcome = import_map(
            &mut map,
            imported_map(),
            options(ImportType::Merge),
            &mut || panic!("no resize prompt expected"),
        );
        assert_eq!(outcome.towns_added, 0);
        assert_eq!(outcome.houses_added, 0);
        assert_eq!(map.houses[0].exit, Position::new(24, 25, 7));
        assert_eq!(map.tiles[&Position::new(25, 25, 7)].house_id, Some(1));
    }

    #[test]
    fn insert_renumbers_and_houses_land_in_town_zero() {
        let mut map = base_map();
        let outcome = import_map(
            &mut map,
            imported_map(),
            options(ImportType::Insert),
            &mut || panic!("no resize prompt expected"),
        );
        assert_eq!(outcome.towns_added, 1);
        assert_eq!(outcome.houses_added, 1);
        let town = map.towns.iter().find(|town| town.id == 2).unwrap();
        assert_eq!(town.temple, Position::new(25, 25, 7));
        let house = map.houses.iter().find(|house| house.id == 2).unwrap();
        // town_id_map keyed by the new id: the house's old town id
        // misses and becomes 0.
        assert_eq!(house.town_id, 0);
        assert_eq!(house.exit, Position::new(24, 25, 7));
        assert_eq!(map.tiles[&Position::new(25, 25, 7)].house_id, Some(2));
        // Renumbering consumed getEmptyID on the destination map:
        // its counter now covers the imported house.
        assert_eq!(map.max_house_id, 2);
        assert_eq!(map.get_empty_house_id(), 3);
    }

    #[test]
    fn dont_import_clears_house_tiles_and_skips_spawns() {
        let mut map = base_map();
        map.tiles
            .insert(Position::new(25, 25, 7), tile_with_ground(100));
        map.monster_spawns.push(SpawnArea {
            center: Position::new(25, 25, 7),
            radius: 1,
            creatures: Vec::new(),
            ..Default::default()
        });
        let mut opts = options(ImportType::Dont);
        opts.monster_spawns = ImportType::Dont;
        let outcome = import_map(&mut map, imported_map(), opts, &mut || {
            panic!("no resize prompt expected")
        });
        assert_eq!(outcome.towns_added, 0);
        assert_eq!(outcome.houses_added, 0);
        assert_eq!(outcome.monster_spawns_added, 0);
        assert_eq!(map.tiles[&Position::new(25, 25, 7)].house_id, None);
        // The replaced tile's spawn area was removed and the
        // imported one not installed.
        assert!(map.monster_spawns.is_empty());
        // Waypoints merge regardless of the house/spawn choices.
        assert_eq!(outcome.waypoints_added, 1);
    }

    #[test]
    fn out_of_scope_tiles_ask_once_and_resize_or_discard() {
        let mut imported = Map::default();
        imported
            .tiles
            .insert(Position::new(150, 10, 7), tile_with_ground(300));
        imported
            .tiles
            .insert(Position::new(160, 10, 7), tile_with_ground(301));
        imported
            .tiles
            .insert(Position::new(10, 10, 20), tile_with_ground(302));
        let opts = ImportMapOptions {
            offset: Position::default(),
            houses: ImportType::Dont,
            monster_spawns: ImportType::Dont,
            npc_spawns: ImportType::Dont,
        };

        let mut map = base_map();
        assert!(import_needs_resize(&map, &imported, Position::default()));
        let mut asks = 0;
        let outcome = import_map(&mut map, imported.clone(), opts, &mut || {
            asks += 1;
            false
        });
        assert_eq!(asks, 1);
        assert_eq!(outcome.merged_tiles, 0);
        assert_eq!(outcome.discarded_tiles, 3);
        assert_eq!(map.width, 100);

        let mut map = base_map();
        let outcome = import_map(&mut map, imported, opts, &mut || true);
        assert!(outcome.resized);
        assert_eq!(outcome.merged_tiles, 2);
        assert_eq!(outcome.discarded_tiles, 1);
        assert_eq!(map.width, 160);
        assert_eq!(map.height, 100);
    }

    #[test]
    fn spawn_centre_tile_is_created_even_when_its_tile_was_discarded() {
        let mut map = base_map();
        let mut imported = Map::default();
        imported
            .tiles
            .insert(Position::new(10, 10, 7), tile_with_ground(300));
        imported.monster_spawns.push(SpawnArea {
            center: Position::new(10, 10, 7),
            radius: 2,
            creatures: Vec::new(),
            ..Default::default()
        });
        let opts = ImportMapOptions {
            offset: Position::new(0, 0, 10),
            houses: ImportType::Dont,
            monster_spawns: ImportType::Merge,
            npc_spawns: ImportType::Dont,
        };
        let outcome = import_map(&mut map, imported, opts, &mut || true);
        assert_eq!(outcome.discarded_tiles, 1);
        assert_eq!(outcome.monster_spawns_added, 1);
        assert_eq!(map.monster_spawns[0].center, Position::new(10, 10, 17));
        assert!(map.tiles.contains_key(&Position::new(10, 10, 17)));
    }

    #[test]
    fn invalid_offset_exit_keeps_original_house_exit() {
        let mut map = base_map();
        let mut opts = options(ImportType::Insert);
        opts.offset = Position::new(-30, 0, 0);
        import_map(&mut map, imported_map(), opts, &mut || true);
        let house = map.houses.iter().find(|house| house.id == 2).unwrap();
        assert_eq!(house.exit, Position::new(19, 20, 7));
    }
}
