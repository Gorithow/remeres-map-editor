//! Map/Edit/Select cleanup tools: the headless core of the original
//! `main_menubar` Tools submenu (`OnMapRemoveItems`,
//! `OnRemoveItemOnSelection`, `OnMapRemoveCorpses`,
//! `OnMapRemoveUnreachable`, `RemoveDuplicatesItems`,
//! `OnMapRemoveEmptyMonsterSpawns`, `OnMapRemoveEmptyNpcSpawns`,
//! `OnClearHouseTiles`), Map → Cleanup (`Map::cleanInvalidTiles`)
//! and the Select-menu monster tools (`RemoveMonstersOnMap`,
//! `CountMonstersOnMap`, `EditMonsterSpawnTime` in `map.cpp`).
//!
//! Every operation returns its undoable [`Action`] plus the count
//! the original reports, even where the original throws the history
//! away (`clearActions`) or never records one (clear invalid
//! houses / cleanup): the GUI decides whether to push the action,
//! clear the history, or drop it, matching the original handler.
//! Returning the action keeps the operations testable headlessly.
//!
//! Semantics ported from the C++ original:
//! - item removal (`RemoveItemOnMap`) visits ground + top-level
//!   items only, never container contents, and skips complex items.
//!   `Item::isComplex` is "has a named-attribute map"; our `Item`
//!   folds every OTBM attribute into `attributes`, so complex here
//!   is `!item.is_simple()` (any attribute, container contents or
//!   unknown children). That is deliberately broader than the
//!   original: an item with only an action/unique id, a count, text
//!   or contents survives, where the original would delete it. It
//!   never deletes data the original would keep.
//! - corpses are the items whose brush / doodad brush / raw brush
//!   sits in the `Corpses` tileset (`Materials::isInTileset`), and
//!   only when the item type is known (`type.id != 0`). We have no
//!   brush assignment on `ItemType`, so membership is approximated
//!   from the tileset itself: its item ranges (the shipped
//!   `corpses.xml` is a `<doodad_and_raw>` id list, which the
//!   original turns into one doodad+raw brush per id — for that
//!   data the range set is exact) plus every item id of the
//!   terrain/doodad brushes the tileset names. The gap: an item
//!   whose brush is in the tileset but which is not itself listed
//!   in the brush definition (e.g. a border piece of a terrain
//!   brush, or a raw brush created for an id range elsewhere) is
//!   missed, and an id listed in a named brush but assigned to a
//!   different brush in the original is wrongly included. Without
//!   an item database the `type.id != 0` gate cannot be checked,
//!   so ids match on tileset membership alone.
//! - unreachable tiles: a tile is removed when no existing
//!   non-blocking tile lies in the box x±10, y±8 and, for
//!   `z < 8`, floors 0..=9, otherwise floors
//!   `max(z-2, MapGroundLayer=7)..=min(z+2, MapMaxLayer=15)`.
//!   Blocking is `Tile::update`'s `TILESTATE_BLOCKING`: any
//!   ground/item type unpassable, or a tile with no ground and no
//!   items. Without an item database no type is known unpassable,
//!   so only empty tiles block. Deviation (bug fix, as in
//!   `search.rs`): the original deletes tiles while scanning, so a
//!   tile deleted early can no longer make a later tile reachable;
//!   here reachability is judged on the map as it was before the
//!   operation (snapshot semantics). The result is idempotent
//!   either way, but a chain of blocking tiles next to one
//!   reachable tile keeps one more ring than the original.
//! - duplicated items (`RemoveDuplicatesItems::condition` +
//!   `RemoveItemDuplicateOnMap`): ground first, then items in
//!   storage order, removing live. An item is skipped when its
//!   type is a ground tile, when it is moveable and has elevation,
//!   or when it carries an action/unique id; otherwise it is
//!   removed when its id occurs at least twice in the tile's
//!   *current* item list (the ground is judged against the item
//!   list only, so a ground id needs two matching items to go).
//!   Live removal means the last of a run of duplicates survives,
//!   and a skipped (aid/uid) first copy causes the second copy to
//!   be removed. Without an item database no type is a ground tile
//!   and none has elevation, so only the aid/uid skip applies.
//! - empty spawns: a spawn area is empty when no creature of the
//!   same kind stands in its radius box on its floor. Our
//!   creatures live in the spawn areas (position = centre +
//!   offset, z offset included, so only same-floor creatures
//!   count, as the original scans one floor of tiles). The
//!   original's save-flag quirks are kept: for monsters any
//!   monster in the box makes the spawn non-empty, while for NPCs
//!   only a not-yet-claimed NPC counts — an NPC claimed by an
//!   earlier (in list order) spawn does not save a later
//!   overlapping spawn, which is then removed as "empty". Areas
//!   are judged in list order, as the original walks its spawn
//!   position list.
//! - clear invalid houses (`Editor::clearInvalidHouseTiles`):
//!   houses whose town no longer exists are dropped first, then
//!   tiles whose house id belongs to no remaining house lose it.
//! - cleanup (`Map::cleanInvalidTiles`): top-level items (never
//!   the ground, never container contents) whose id is not a valid
//!   item type are removed.
//! - monster selection tools act on creatures whose tile
//!   (centre + offset) is selected. Count results are sorted by
//!   name; the original iterates an `unordered_map`.

use std::collections::{BTreeMap, HashMap, HashSet};

use rme_core::{Item, Map, Position, SpawnArea};
use rme_data::{ItemDatabase, MaterialsDatabase};

use crate::search::SearchScope;
use crate::{Action, ActionBuilder, ActionKind, Selection};

/// `Item::isComplex`, mapped to our item model (see module docs).
fn is_complex(item: &Item) -> bool {
    !item.is_simple()
}

/// Tile positions a scope covers, in `Position` order, restricted
/// to tiles that exist.
fn scoped_positions(map: &Map, scope: SearchScope<'_>) -> Vec<Position> {
    match scope {
        SearchScope::WholeMap => map.tiles.keys().copied().collect(),
        SearchScope::Selection(selection) => selection
            .iter()
            .filter(|position| map.tiles.contains_key(position))
            .collect(),
    }
}

/// `RemoveItemOnMap`: removes ground/top-level items matching
/// `condition` on every tile in scope. Returns the action and the
/// number of items removed.
fn remove_items_matching(
    map: &mut Map,
    scope: SearchScope<'_>,
    label: &str,
    condition: &dyn Fn(&Item) -> bool,
) -> (Action, usize) {
    let mut builder = ActionBuilder::new(label).with_kind(ActionKind::DeleteTiles);
    let mut removed = 0usize;
    for position in scoped_positions(map, scope) {
        let Some(tile) = map.tiles.get(&position) else {
            continue;
        };
        let touches =
            tile.ground.as_ref().is_some_and(condition) || tile.items.iter().any(condition);
        if !touches {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if tile.ground.as_ref().is_some_and(condition) {
            tile.ground = None;
            removed += 1;
        }
        let before = tile.items.len();
        tile.items.retain(|item| !condition(item));
        removed += before - tile.items.len();
    }
    (builder.finish(map), removed)
}

/// `OnMapRemoveItems` / `OnRemoveItemOnSelection`
/// (`RemoveItemCondition`): every non-complex ground/top-level
/// item with this id in scope.
pub fn remove_items_by_id(map: &mut Map, scope: SearchScope<'_>, id: u16) -> (Action, usize) {
    remove_items_matching(map, scope, "Remove items", &|item| {
        item.id == id && !is_complex(item)
    })
}

/// Item ids the `Corpses` tileset covers (see module docs for the
/// approximation). Empty when the materials have no such tileset.
pub fn corpse_item_ids(materials: &MaterialsDatabase) -> HashSet<u16> {
    let mut ids = HashSet::new();
    let Some(tileset) = materials
        .tilesets
        .iter()
        .find(|tileset| tileset.name == "Corpses")
    else {
        return ids;
    };
    for &(from, to) in &tileset.item_ranges {
        // The original expands `fromid..=toid`; reversed ranges in
        // the shipped data (e.g. 27707-22013) expand to nothing.
        if from <= to {
            for id in from.max(1)..=to.min(u32::from(u16::MAX)) {
                ids.insert(id as u16);
            }
        }
    }
    for name in tileset
        .terrain_brushes
        .iter()
        .chain(&tileset.doodad_brushes)
    {
        let Some(brush) = materials.brush(name) else {
            continue;
        };
        let mut add = |id: u32| {
            if id != 0 && id <= u32::from(u16::MAX) {
                ids.insert(id as u16);
            }
        };
        for item in &brush.items {
            add(item.id);
        }
        for (_, item) in &brush.wall_items {
            add(item.id);
        }
        for door in &brush.wall_doors {
            add(door.id);
        }
        for (_, item, _) in &brush.carpet_items {
            add(item.id);
        }
        for (_, item) in &brush.table_items {
            add(item.id);
        }
        for alternative in &brush.doodad_alternatives {
            for item in &alternative.single_items {
                add(item.id);
            }
            for composite in &alternative.composite_items {
                for tile in &composite.tiles {
                    for item in &tile.items {
                        add(item.id);
                    }
                }
            }
        }
    }
    ids.remove(&0);
    ids
}

/// `OnMapRemoveCorpses`: every non-complex ground/top-level item
/// in the `Corpses` tileset. With an item database, unknown ids
/// are kept (`type.id != 0` in the original); without one,
/// tileset membership alone decides.
pub fn remove_corpses(
    map: &mut Map,
    materials: &MaterialsDatabase,
    items_db: Option<&ItemDatabase>,
) -> (Action, usize) {
    let ids = corpse_item_ids(materials);
    remove_items_matching(map, SearchScope::WholeMap, "Remove corpses", &|item| {
        ids.contains(&item.id)
            && items_db.map_or(true, |database| database.is_valid_id(item.id))
            && !is_complex(item)
    })
}

/// `Tile::isBlocking` (`Tile::update`): empty tiles block, and so
/// does any tile carrying an unpassable ground/item type. Unknown
/// types (no database, or id absent) never block.
fn tile_is_blocking(tile: &rme_core::Tile, items_db: Option<&ItemDatabase>) -> bool {
    if tile.ground.is_none() && tile.items.is_empty() {
        return true;
    }
    let unpassable = |item: &Item| {
        items_db
            .and_then(|database| database.get(item.id))
            .is_some_and(|item_type| item_type.unpassable)
    };
    tile.ground.as_ref().is_some_and(unpassable) || tile.items.iter().any(unpassable)
}

/// Floors the unreachable check scans for a tile on floor `z`.
fn unreachable_floors(z: i32) -> (i32, i32) {
    if z < 8 {
        (0, 9)
    } else {
        // MapGroundLayer = 7, MapMaxLayer = 15 (`const.h`).
        ((z - 2).max(7), (z + 2).min(15))
    }
}

/// `OnMapRemoveUnreachable`: removes every tile with no reachable
/// (existing, non-blocking) tile in its x±10/y±8/floor-range box,
/// judged on the pre-operation map (snapshot; see module docs).
///
/// Performance: reachable positions are bucketed by
/// (floor, 21×17 cell) once, so each tile checks itself first
/// (the common case on a real map) and otherwise only the
/// reachable tiles in the at most 2×2 cells its box overlaps per
/// floor — never a per-tile box scan over the tile map.
pub fn remove_unreachable_tiles(map: &mut Map, items_db: Option<&ItemDatabase>) -> (Action, usize) {
    let mut buckets: HashMap<(i32, i32, i32), Vec<(i32, i32)>> = HashMap::new();
    for (position, tile) in &map.tiles {
        if !tile_is_blocking(tile, items_db) {
            buckets
                .entry((
                    position.z,
                    position.x.div_euclid(21),
                    position.y.div_euclid(17),
                ))
                .or_default()
                .push((position.x, position.y));
        }
    }
    let is_reachable_box = |position: Position, tile: &rme_core::Tile| -> bool {
        // The tile itself is in its own box: a non-blocking tile
        // is always reachable (the common case on a real map).
        if !tile_is_blocking(tile, items_db) {
            return true;
        }
        let (sz, ez) = unreachable_floors(position.z);
        for z in sz..=ez {
            for cell_x in (position.x - 10).div_euclid(21)..=(position.x + 10).div_euclid(21) {
                for cell_y in (position.y - 8).div_euclid(17)..=(position.y + 8).div_euclid(17) {
                    if let Some(points) = buckets.get(&(z, cell_x, cell_y)) {
                        if points.iter().any(|&(x, y)| {
                            (x - position.x).abs() <= 10 && (y - position.y).abs() <= 8
                        }) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    };
    let doomed: Vec<Position> = map
        .tiles
        .iter()
        .filter(|(position, tile)| !is_reachable_box(**position, tile))
        .map(|(position, _)| *position)
        .collect();
    let mut builder =
        ActionBuilder::new("Remove unreachable tiles").with_kind(ActionKind::DeleteTiles);
    for position in &doomed {
        builder.remove_tile(map, *position);
    }
    (builder.finish(map), doomed.len())
}

/// `RemoveDuplicatesItems`: live-removal duplicate cleanup in
/// scope (see module docs for the exact condition and quirks).
pub fn remove_duplicated_items(
    map: &mut Map,
    scope: SearchScope<'_>,
    items_db: Option<&ItemDatabase>,
) -> (Action, usize) {
    // The condition, against the tile's current item ids.
    let should_remove = |item: &Item, item_ids: &[u16]| -> bool {
        let item_type = items_db.and_then(|database| database.get(item.id));
        if item_type.is_some_and(|item_type| item_type.is_ground_tile()) {
            return false;
        }
        if item_type.is_some_and(|item_type| item_type.moveable && item_type.has_elevation) {
            return false;
        }
        if item.action_id().is_some_and(|aid| aid > 0)
            || item.unique_id().is_some_and(|uid| uid > 0)
        {
            return false;
        }
        item_ids.iter().filter(|&&id| id == item.id).count() >= 2
    };

    let mut builder =
        ActionBuilder::new("Remove duplicated items").with_kind(ActionKind::DeleteTiles);
    let mut removed = 0usize;
    for position in scoped_positions(map, scope) {
        // Simulate first so untouched tiles are not cloned into
        // the action: ground judged against the item list, then
        // items in order with live removal.
        let Some(tile) = map.tiles.get(&position) else {
            continue;
        };
        // Fast path: with no duplicated id in the item list,
        // nothing can be removed (the ground needs two matches
        // too), so most tiles cost one pairwise scan and no
        // allocation.
        let has_duplicate = tile
            .items
            .iter()
            .enumerate()
            .any(|(index, item)| tile.items[..index].iter().any(|other| other.id == item.id));
        if !has_duplicate {
            continue;
        }
        let mut item_ids: Vec<u16> = tile.items.iter().map(|item| item.id).collect();
        let ground_removed = tile
            .ground
            .as_ref()
            .is_some_and(|ground| should_remove(ground, &item_ids));
        let mut kept: Vec<bool> = Vec::with_capacity(tile.items.len());
        for item in &tile.items {
            if should_remove(item, &item_ids) {
                // Live removal: drop the first occurrence of the
                // id, which is this item's own slot in the list
                // (earlier duplicates were already removed or
                // skipped, and a skipped copy keeps its slot —
                // removing any one occurrence leaves the same
                // multiset for the remaining evaluations).
                if let Some(index) = item_ids.iter().position(|&id| id == item.id) {
                    item_ids.remove(index);
                }
                kept.push(false);
            } else {
                kept.push(true);
            }
        }
        if !ground_removed && kept.iter().all(|&keep| keep) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if ground_removed {
            tile.ground = None;
            removed += 1;
        }
        let mut index = 0usize;
        tile.items.retain(|_| {
            let keep = kept[index];
            index += 1;
            if !keep {
                removed += 1;
            }
            keep
        });
    }
    (builder.finish(map), removed)
}

/// Shared empty-spawn removal. `claim` is the NPC save-flag quirk:
/// creatures claimed by an earlier spawn do not count for later
/// ones. Monsters pass `claim = false`.
fn remove_empty_spawns(map: &mut Map, npc: bool) -> (Action, usize) {
    let areas: &[SpawnArea] = if npc {
        &map.npc_spawns
    } else {
        &map.monster_spawns
    };
    // Every creature position, flattened in area order; the index
    // is its claim identity.
    let creatures: Vec<Position> = areas
        .iter()
        .flat_map(|area| {
            area.creatures
                .iter()
                .map(move |creature| creature.position(area.center))
        })
        .collect();
    let mut claimed = vec![false; creatures.len()];
    let mut empty = vec![false; areas.len()];
    for (index, area) in areas.iter().enumerate() {
        let mut found = false;
        if area.radius >= 0 {
            for (creature_index, position) in creatures.iter().enumerate() {
                if position.z != area.center.z
                    || (position.x - area.center.x).abs() > area.radius
                    || (position.y - area.center.y).abs() > area.radius
                {
                    continue;
                }
                if npc {
                    if !claimed[creature_index] {
                        claimed[creature_index] = true;
                        found = true;
                    }
                } else {
                    found = true;
                }
            }
        }
        empty[index] = !found;
    }
    let removed = empty.iter().filter(|&&is_empty| is_empty).count();
    let label = if npc {
        "Remove empty npcs spawns"
    } else {
        "Remove empty monsters spawns"
    };
    let mut builder = ActionBuilder::new(label).with_kind(ActionKind::DeleteTiles);
    builder.record_map_lists(map);
    let mut index = 0usize;
    let areas = if npc {
        &mut map.npc_spawns
    } else {
        &mut map.monster_spawns
    };
    areas.retain(|_| {
        let keep = !empty[index];
        index += 1;
        keep
    });
    (builder.finish(map), removed)
}

/// `OnMapRemoveEmptyMonsterSpawns` (undoable in the original).
pub fn remove_empty_monster_spawns(map: &mut Map) -> (Action, usize) {
    remove_empty_spawns(map, false)
}

/// `OnMapRemoveEmptyNpcSpawns` (undoable; NPC claim quirk, see
/// module docs).
pub fn remove_empty_npc_spawns(map: &mut Map) -> (Action, usize) {
    remove_empty_spawns(map, true)
}

/// Outcome of [`clear_invalid_house_tiles`].
#[derive(Debug, Clone, PartialEq)]
pub struct ClearInvalidHouses {
    pub action: Action,
    /// Houses dropped because their town no longer exists.
    pub houses_removed: usize,
    /// Tiles whose house id belonged to no remaining house.
    pub tiles_cleared: usize,
}

/// `Editor::clearInvalidHouseTiles`: drop houses with a missing
/// town, then clear house ids that belong to no remaining house.
/// The original records no undo action; the returned action is
/// for the caller to drop (or push, headlessly).
pub fn clear_invalid_house_tiles(map: &mut Map) -> ClearInvalidHouses {
    let town_ids: HashSet<u32> = map.towns.iter().map(|town| town.id).collect();
    let mut builder =
        ActionBuilder::new("Clear invalid house tiles").with_kind(ActionKind::DeleteTiles);
    builder.record_map_lists(map);
    let houses_before = map.houses.len();
    map.houses.retain(|house| town_ids.contains(&house.town_id));
    let houses_removed = houses_before - map.houses.len();
    let house_ids: HashSet<u32> = map.houses.iter().map(|house| house.id).collect();
    let doomed: Vec<Position> = map
        .tiles
        .iter()
        .filter(|(_, tile)| tile.house_id.is_some_and(|id| !house_ids.contains(&id)))
        .map(|(position, _)| *position)
        .collect();
    for position in &doomed {
        builder.tile_mut(map, *position).house_id = None;
    }
    ClearInvalidHouses {
        action: builder.finish(map),
        houses_removed,
        tiles_cleared: doomed.len(),
    }
}

/// `Map::cleanInvalidTiles` (Map → Cleanup): remove top-level
/// items whose id is not a valid item type. The ground and
/// container contents are never touched.
pub fn clean_invalid_items(map: &mut Map, items_db: &ItemDatabase) -> (Action, usize) {
    let mut builder = ActionBuilder::new("Cleanup").with_kind(ActionKind::DeleteTiles);
    let mut removed = 0usize;
    for position in scoped_positions(map, SearchScope::WholeMap) {
        let Some(tile) = map.tiles.get(&position) else {
            continue;
        };
        if !tile.items.iter().any(|item| !items_db.is_valid_id(item.id)) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        let before = tile.items.len();
        tile.items.retain(|item| items_db.is_valid_id(item.id));
        removed += before - tile.items.len();
    }
    (builder.finish(map), removed)
}

/// `RemoveMonstersOnMap` with `selectedOnly`: remove every
/// monster whose tile is selected, from its spawn area.
pub fn remove_monsters_on_selection(map: &mut Map, selection: &Selection) -> (Action, usize) {
    let mut builder =
        ActionBuilder::new("Remove monsters on selection").with_kind(ActionKind::DeleteTiles);
    builder.record_map_lists(map);
    let mut removed = 0usize;
    for area in &mut map.monster_spawns {
        let center = area.center;
        let before = area.creatures.len();
        area.creatures
            .retain(|creature| !selection.contains(creature.position(center)));
        removed += before - area.creatures.len();
    }
    (builder.finish(map), removed)
}

/// `CountMonstersOnMap` with `selectedOnly`: total plus per-name
/// counts, sorted by name (the original's order is unordered).
pub fn count_monsters_on_selection(
    map: &Map,
    selection: &Selection,
) -> (usize, Vec<(String, usize)>) {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0usize;
    for area in &map.monster_spawns {
        for creature in &area.creatures {
            if selection.contains(creature.position(area.center)) {
                *counts.entry(creature.name.clone()).or_default() += 1;
                total += 1;
            }
        }
    }
    (total, counts.into_iter().collect())
}

/// `EditMonsterSpawnTime` with `selectedOnly`: set the spawn time
/// of every monster whose tile is selected.
pub fn edit_monster_spawn_time(
    map: &mut Map,
    selection: &Selection,
    spawn_time: i32,
) -> (Action, usize) {
    let mut builder =
        ActionBuilder::new("Edit monster spawn time").with_kind(ActionKind::ChangeProperties);
    builder.record_map_lists(map);
    let mut updated = 0usize;
    for area in &mut map.monster_spawns {
        let center = area.center;
        for creature in &mut area.creatures {
            if selection.contains(creature.position(center)) {
                creature.spawn_time = spawn_time;
                updated += 1;
            }
        }
    }
    (builder.finish(map), updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::{House, ItemAttribute, SpawnedCreature, Tile, Town};
    use rme_data::{ItemGroup, ItemType, Tileset};

    fn tile_with(ground: Option<u16>, items: &[u16]) -> Tile {
        Tile {
            ground: ground.map(Item::new),
            items: items.iter().map(|&id| Item::new(id)).collect(),
            ..Tile::default()
        }
    }

    fn map_with(tiles: &[(i32, i32, i32, Tile)]) -> Map {
        let mut map = Map::default();
        for (x, y, z, tile) in tiles {
            map.tiles.insert(Position::new(*x, *y, *z), tile.clone());
        }
        map
    }

    fn item_with(id: u16, attributes: Vec<ItemAttribute>) -> Item {
        Item {
            id,
            attributes,
            ..Item::default()
        }
    }

    /// ItemDatabase has no public insert; build one from synthetic
    /// appearances (as the search tests do), then overwrite each
    /// type with the template the test wants.
    fn database(types: Vec<ItemType>) -> ItemDatabase {
        use rme_data::appearances::{Appearance, AppearanceFlags};
        use rme_data::Appearances;

        let mut appearances = Appearances::default();
        appearances.objects = types
            .iter()
            .map(|item_type| Appearance {
                id: u32::from(item_type.id),
                flags: Some(AppearanceFlags::default()),
                ..Appearance::default()
            })
            .collect();
        let mut database = ItemDatabase::from_appearances(&appearances);
        for item_type in types {
            let id = item_type.id;
            *database.get_mut(id).expect("synthetic type") = item_type;
        }
        database
    }

    fn item_type(id: u16) -> ItemType {
        ItemType {
            id,
            ..ItemType::default()
        }
    }

    #[test]
    fn remove_items_by_id_skips_complex_and_container_children() {
        let mut container = Item::new(1988);
        container.children.push(Item::new(100));
        let complex = item_with(100, vec![ItemAttribute::ActionId(5)]);
        let mut map = map_with(&[
            (100, 100, 7, tile_with(Some(100), &[100, 200])),
            (
                101,
                100,
                7,
                Tile {
                    ground: Some(Item::new(4526)),
                    items: vec![complex, container],
                    ..Tile::default()
                },
            ),
        ]);
        let (action, removed) = remove_items_by_id(&mut map, SearchScope::WholeMap, 100);
        assert_eq!(removed, 2, "ground + plain top-level item");
        assert_eq!(action.kind, ActionKind::DeleteTiles);
        let first = &map.tiles[&Position::new(100, 100, 7)];
        assert!(first.ground.is_none());
        assert_eq!(first.items.len(), 1);
        let second = &map.tiles[&Position::new(101, 100, 7)];
        assert_eq!(second.items.len(), 2, "complex + container kept");
        assert_eq!(second.items[1].children.len(), 1, "child untouched");
        // Idempotent.
        let (_, again) = remove_items_by_id(&mut map, SearchScope::WholeMap, 100);
        assert_eq!(again, 0);

        // Selection scope only touches selected tiles.
        let mut map = map_with(&[
            (100, 100, 7, tile_with(Some(4526), &[100])),
            (101, 100, 7, tile_with(Some(4526), &[100])),
        ]);
        let mut selection = Selection::new();
        selection.insert(Position::new(101, 100, 7));
        let (_, removed) = remove_items_by_id(&mut map, SearchScope::Selection(&selection), 100);
        assert_eq!(removed, 1);
        assert_eq!(map.tiles[&Position::new(100, 100, 7)].items.len(), 1);
    }

    #[test]
    fn remove_corpses_uses_tileset_ranges_and_brush_items() {
        let materials = MaterialsDatabase {
            tilesets: vec![Tileset {
                name: "Corpses".to_owned(),
                doodad_brushes: vec!["corpse brush".to_owned()],
                item_ranges: vec![(269, 275), (500, 400)],
                ..Tileset::default()
            }],
            brushes: vec![rme_data::BrushDef {
                name: "corpse brush".to_owned(),
                kind: "doodad".to_owned(),
                doodad_alternatives: vec![rme_data::DoodadAlternative {
                    single_items: vec![rme_data::DoodadItem {
                        id: 600,
                        count: 1,
                        chance: 1,
                    }],
                    composite_items: Vec::new(),
                }],
                ..rme_data::BrushDef::default()
            }],
            ..MaterialsDatabase::default()
        };
        let ids = corpse_item_ids(&materials);
        assert!(ids.contains(&269) && ids.contains(&275) && ids.contains(&600));
        assert!(!ids.contains(&450), "reversed range expands to nothing");

        let mut map = map_with(&[(
            100,
            100,
            7,
            Tile {
                ground: Some(Item::new(4526)),
                items: vec![
                    Item::new(270),
                    item_with(271, vec![ItemAttribute::Count(3)]),
                    Item::new(600),
                    Item::new(200),
                ],
                ..Tile::default()
            },
        )]);
        // Without a database both plain corpses go; complex stays.
        let (_, removed) = remove_corpses(&mut map, &materials, None);
        assert_eq!(removed, 2);
        // With a database that only knows 270, 600 is kept
        // (original `type.id != 0` gate).
        let mut map = map_with(&[(100, 100, 7, tile_with(Some(4526), &[270, 600]))]);
        let db = database(vec![item_type(270)]);
        let (_, removed) = remove_corpses(&mut map, &materials, Some(&db));
        assert_eq!(removed, 1);
        assert_eq!(map.tiles[&Position::new(100, 100, 7)].items[0].id, 600);
    }

    #[test]
    fn remove_unreachable_tiles_box_floors_and_blocking() {
        // A reachable ground tile at (100,100,7); blocking tiles
        // (empty: no ground, no items) at increasing distance.
        let empty = Tile::default();
        let mut map = map_with(&[
            (100, 100, 7, tile_with(Some(4526), &[])),
            (110, 108, 7, empty.clone()),  // box corner: dx=10, dy=8
            (111, 100, 7, empty.clone()),  // dx=11: out of box
            (100, 109, 7, empty.clone()),  // dy=9: out of box
            (100, 100, 0, empty.clone()),  // z<8 scans floors 0..=9
            (100, 100, 9, empty.clone()),  // underground scans 7..=11
            (100, 100, 10, empty.clone()), // scans 8..=12: 7 not included
            (200, 200, 7, tile_with(Some(4526), &[])), // reachable itself
        ]);
        let (_, removed) = remove_unreachable_tiles(&mut map, None);
        assert_eq!(removed, 3);
        for kept in [(110, 108, 7), (100, 100, 0), (100, 100, 9), (200, 200, 7)] {
            assert!(
                map.tiles
                    .contains_key(&Position::new(kept.0, kept.1, kept.2)),
                "kept {kept:?}"
            );
        }
        let (_, again) = remove_unreachable_tiles(&mut map, None);
        assert_eq!(again, 0, "idempotent");

        // Unpassable types block: a lone tile whose ground is
        // unpassable has no reachable tile in its box (itself
        // blocks), so it is removed with a database, kept without.
        let mut wall = item_type(1000);
        wall.unpassable = true;
        let db = database(vec![wall, item_type(4526)]);
        let mut map = map_with(&[(100, 100, 7, tile_with(Some(1000), &[]))]);
        let (_, removed) = remove_unreachable_tiles(&mut map, Some(&db));
        assert_eq!(removed, 1);
        let mut map = map_with(&[(100, 100, 7, tile_with(Some(1000), &[]))]);
        let (_, removed) = remove_unreachable_tiles(&mut map, None);
        assert_eq!(removed, 0, "unknown types do not block");
        // An unpassable item on passable ground also blocks.
        let mut map = map_with(&[
            (100, 100, 7, tile_with(Some(4526), &[1000])),
            (101, 100, 7, tile_with(Some(4526), &[])),
        ]);
        let (_, removed) = remove_unreachable_tiles(&mut map, Some(&db));
        assert_eq!(removed, 0, "neighbour reachable");
    }

    #[test]
    fn remove_duplicated_items_live_removal_quirks() {
        let ids = |map: &Map, position: Position| -> Vec<u16> {
            map.tiles[&position]
                .items
                .iter()
                .map(|item| item.id)
                .collect()
        };
        let at = Position::new(100, 100, 7);
        // Two identical: first removed, last kept. Three: first
        // two removed.
        let mut map = map_with(&[(100, 100, 7, tile_with(Some(4526), &[200, 200, 200]))]);
        let (_, removed) = remove_duplicated_items(&mut map, SearchScope::WholeMap, None);
        assert_eq!(removed, 2);
        assert_eq!(ids(&map, at), vec![200]);
        let (_, again) = remove_duplicated_items(&mut map, SearchScope::WholeMap, None);
        assert_eq!(again, 0);

        // Aid first copy is skipped, so the plain second copy sees
        // a duplicate and is removed.
        let mut map = map_with(&[(
            100,
            100,
            7,
            Tile {
                ground: Some(Item::new(4526)),
                items: vec![
                    item_with(200, vec![ItemAttribute::ActionId(1)]),
                    Item::new(200),
                ],
                ..Tile::default()
            },
        )]);
        let (_, removed) = remove_duplicated_items(&mut map, SearchScope::WholeMap, None);
        assert_eq!(removed, 1);
        assert_eq!(ids(&map, at), vec![200]);
        assert!(map.tiles[&at].items[0].action_id().is_some());

        // Ground judged against the item list only: one matching
        // item keeps the ground (and the item, whose id occurs
        // once in the list); two matching items remove the ground
        // and then one item.
        let mut map = map_with(&[(100, 100, 7, tile_with(Some(200), &[200]))]);
        let (_, removed) = remove_duplicated_items(&mut map, SearchScope::WholeMap, None);
        assert_eq!(removed, 0);
        let mut map = map_with(&[(100, 100, 7, tile_with(Some(200), &[200, 200]))]);
        let (_, removed) = remove_duplicated_items(&mut map, SearchScope::WholeMap, None);
        assert_eq!(removed, 2);
        assert!(map.tiles[&at].ground.is_none());
        assert_eq!(ids(&map, at), vec![200]);

        // With a database: ground-tile types and moveable+elevation
        // types are skipped; unmoveable elevation is not.
        let mut ground_type = item_type(200);
        ground_type.group = ItemGroup::Ground;
        let mut elevated = item_type(201);
        elevated.moveable = true;
        elevated.has_elevation = true;
        let mut fixed_elevated = item_type(202);
        fixed_elevated.moveable = false;
        fixed_elevated.has_elevation = true;
        let db = database(vec![ground_type, elevated, fixed_elevated]);
        let mut map = map_with(&[(
            100,
            100,
            7,
            tile_with(Some(200), &[200, 200, 201, 201, 202, 202]),
        )]);
        let (_, removed) = remove_duplicated_items(&mut map, SearchScope::WholeMap, Some(&db));
        assert_eq!(removed, 1, "only the unmoveable elevated duplicate");
        assert_eq!(ids(&map, at), vec![200, 200, 201, 201, 202]);
        assert!(map.tiles[&at].ground.is_some());
    }

    fn spawn(
        center: (i32, i32, i32),
        radius: i32,
        creatures: &[(&str, i32, i32, i32)],
    ) -> SpawnArea {
        SpawnArea {
            center: Position::new(center.0, center.1, center.2),
            radius,
            creatures: creatures
                .iter()
                .map(|(name, x, y, z)| SpawnedCreature {
                    name: (*name).to_owned(),
                    x: *x,
                    y: *y,
                    z: *z,
                    spawn_time: 60,
                    ..SpawnedCreature::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn remove_empty_spawns_monster_and_npc_claim_quirk() {
        // Two overlapping monster spawns sharing one monster: both
        // non-empty. A third, far away and creature-less, goes. A
        // creature on another floor does not count.
        let mut map = Map {
            monster_spawns: vec![
                spawn((100, 100, 7), 2, &[("Rat", 0, 0, 7)]),
                spawn((101, 100, 7), 2, &[]),
                spawn((200, 200, 7), 2, &[]),
                spawn((300, 300, 7), 2, &[("Rat", 0, 0, 8)]),
            ],
            ..Map::default()
        };
        let original = map.clone();
        let (action, removed) = remove_empty_monster_spawns(&mut map);
        assert_eq!(removed, 2);
        assert_eq!(map.monster_spawns.len(), 2);
        // Undo restores exactly.
        let mut history = crate::History::new();
        history.push(action);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(map, original);
        let (_, removed) = remove_empty_monster_spawns(&mut map);
        assert_eq!(removed, 2);
        let (_, again) = remove_empty_monster_spawns(&mut map);
        assert_eq!(again, 0);

        // NPC quirk: the shared NPC is claimed by the first spawn,
        // so the overlapping second spawn counts as empty.
        let mut map = Map {
            npc_spawns: vec![
                spawn((100, 100, 7), 2, &[("Cipfried", 0, 0, 7)]),
                spawn((101, 100, 7), 2, &[]),
                spawn((200, 200, 7), 2, &[("Cipfried", 1, 1, 7)]),
            ],
            ..Map::default()
        };
        let (_, removed) = remove_empty_npc_spawns(&mut map);
        assert_eq!(removed, 1);
        assert_eq!(map.npc_spawns.len(), 2);
        assert_eq!(map.npc_spawns[0].center, Position::new(100, 100, 7));
        assert_eq!(map.npc_spawns[1].center, Position::new(200, 200, 7));
        let (_, again) = remove_empty_npc_spawns(&mut map);
        assert_eq!(again, 0);
    }

    #[test]
    fn clear_invalid_house_tiles_cascades_from_towns() {
        let mut map = Map {
            towns: vec![Town {
                id: 1,
                ..Town::default()
            }],
            houses: vec![
                House {
                    id: 10,
                    town_id: 1,
                    ..House::default()
                },
                House {
                    id: 11,
                    town_id: 99,
                    ..House::default()
                },
            ],
            ..Map::default()
        };
        for (x, house_id) in [
            (100, Some(10)),
            (101, Some(11)),
            (102, Some(77)),
            (103, None),
        ] {
            map.tiles.insert(
                Position::new(x, 100, 7),
                Tile {
                    ground: Some(Item::new(4526)),
                    house_id,
                    ..Tile::default()
                },
            );
        }
        let outcome = clear_invalid_house_tiles(&mut map);
        assert_eq!(outcome.houses_removed, 1);
        assert_eq!(outcome.tiles_cleared, 2, "house 11's tile + unknown 77");
        assert_eq!(map.houses.len(), 1);
        assert_eq!(map.tiles[&Position::new(100, 100, 7)].house_id, Some(10));
        assert_eq!(map.tiles[&Position::new(101, 100, 7)].house_id, None);
        let again = clear_invalid_house_tiles(&mut map);
        assert_eq!((again.houses_removed, again.tiles_cleared), (0, 0));
    }

    #[test]
    fn clean_invalid_items_keeps_ground_and_children() {
        let db = database(vec![item_type(4526), item_type(200)]);
        let mut container = Item::new(200);
        container.children.push(Item::new(9999));
        let mut map = map_with(&[(
            100,
            100,
            7,
            Tile {
                ground: Some(Item::new(9998)),
                items: vec![Item::new(200), Item::new(9999), container],
                ..Tile::default()
            },
        )]);
        let (_, removed) = clean_invalid_items(&mut map, &db);
        assert_eq!(removed, 1);
        let tile = &map.tiles[&Position::new(100, 100, 7)];
        assert_eq!(tile.ground.as_ref().unwrap().id, 9998, "ground kept");
        assert_eq!(tile.items.len(), 2);
        assert_eq!(tile.items[1].children.len(), 1, "child kept");
        let (_, again) = clean_invalid_items(&mut map, &db);
        assert_eq!(again, 0);
    }

    #[test]
    fn monster_selection_tools() {
        let mut map = Map {
            monster_spawns: vec![
                spawn(
                    (100, 100, 7),
                    3,
                    &[("Rat", 0, 0, 7), ("Cave Rat", 1, 0, 7), ("Rat", 5, 5, 7)],
                ),
                spawn((200, 200, 7), 3, &[("Rat", 0, 0, 7)]),
            ],
            ..Map::default()
        };
        let mut selection = Selection::new();
        selection.insert(Position::new(100, 100, 7));
        selection.insert(Position::new(101, 100, 7));
        selection.insert(Position::new(200, 200, 7));

        let (total, counts) = count_monsters_on_selection(&map, &selection);
        assert_eq!(total, 3);
        assert_eq!(
            counts,
            vec![("Cave Rat".to_owned(), 1), ("Rat".to_owned(), 2)],
            "sorted by name"
        );

        let (_, updated) = edit_monster_spawn_time(&mut map, &selection, 120);
        assert_eq!(updated, 3);
        assert_eq!(map.monster_spawns[0].creatures[0].spawn_time, 120);
        assert_eq!(
            map.monster_spawns[0].creatures[2].spawn_time, 60,
            "unselected creature untouched"
        );

        let (_, removed) = remove_monsters_on_selection(&mut map, &selection);
        assert_eq!(removed, 3);
        assert_eq!(map.monster_spawns[0].creatures.len(), 1);
        assert!(map.monster_spawns[1].creatures.is_empty());
        let (total, _) = count_monsters_on_selection(&map, &selection);
        assert_eq!(total, 0);
    }
}
