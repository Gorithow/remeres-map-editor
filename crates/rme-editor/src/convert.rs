//! `Map::convert(const ConversionMap&, bool)` (`map.cpp`): rewrite a
//! map's ground/border/item ids through a conversion template (see
//! `rme_data::templates`). The original's only call site is commented
//! out and no menu reaches it, so this is the headless engine; the
//! load-bar dialog becomes an optional progress callback reporting the
//! same percentage (`tiles_done / tile_count * 100`, every 0x10000
//! tiles).
//!
//! Quirks kept from the original:
//! - The many-to-many lookup sorts ground + border ids, then pops the
//!   largest id until a key matches, so a shorter key can win over
//!   extra border pieces — and the removal step then deletes *every*
//!   item whose id is in the matched key, border or not.
//! - Replacements that are not ground are inserted at the very bottom
//!   of the tile one by one, so they end up in reverse order, and the
//!   single-to-many item pass skips exactly those inserted items.
//! - The ground's action/unique ids survive only onto ground-typed
//!   single-to-many replacements; item replacements lose theirs (the
//!   original has that code commented out).
//! - A ground-typed id produced by the item pass stays in the item
//!   list (no `Tile::addItem` there), unlike the ground pass.
//!
//! Deviations: creatures/spawns live outside `Tile` in this model, so
//! a tile holding only creatures counts as size 0 here and is skipped
//! (the conversion would not touch it anyway; only the progress
//! denominator differs). `Item::Create` on an id the database does not
//! know makes a plain item instead of dereferencing a null sprite.

use rme_core::{Item, ItemAttribute, Map, Tile};
use rme_data::{ConversionMap, ItemDatabase};

use crate::raw::{add_item_to_tile, create_item};

/// What one `convert_map` pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConvertStats {
    /// Tiles with a ground or items (the original's `tiles_done`).
    pub tiles_done: u64,
    /// Tiles where a many-to-many key matched.
    pub mtm_conversions: u64,
    /// Grounds replaced through the single-to-many table.
    pub stm_ground_conversions: u64,
    /// Items replaced through the single-to-many table.
    pub stm_item_conversions: u64,
}

/// `Map::convert(rm, showdialog)` without the dialog.
pub fn convert_map(
    map: &mut Map,
    replacements: &ConversionMap,
    database: &ItemDatabase,
) -> ConvertStats {
    convert_map_with_progress(map, replacements, database, &mut |_| {})
}

/// `Map::convert(rm, true)`: `progress` receives the load-bar
/// percentage every 0x10000 processed tiles.
pub fn convert_map_with_progress(
    map: &mut Map,
    replacements: &ConversionMap,
    database: &ItemDatabase,
    progress: &mut dyn FnMut(u8),
) -> ConvertStats {
    let tile_count = map.tiles.len() as u64;
    let mut stats = ConvertStats::default();
    for tile in map.tiles.values_mut() {
        if tile.ground.is_none() && tile.items.is_empty() {
            continue;
        }
        convert_tile(tile, replacements, database, &mut stats);
        stats.tiles_done += 1;
        if stats.tiles_done % 0x10000 == 0 && tile_count > 0 {
            progress((stats.tiles_done as f64 / tile_count as f64 * 100.0) as u8);
        }
    }
    stats
}

fn create(database: &ItemDatabase, id: u16) -> Item {
    match database.get(id) {
        Some(item_type) => create_item(item_type),
        None => Item::new(id),
    }
}

fn is_ground(database: &ItemDatabase, id: u16) -> bool {
    database
        .get(id)
        .is_some_and(|item_type| item_type.is_ground_tile())
}

fn convert_tile(
    tile: &mut Tile,
    replacements: &ConversionMap,
    database: &ItemDatabase,
    stats: &mut ConvertStats,
) {
    // Many-to-many: ground + border ids, sorted, longest match by
    // popping the largest id.
    let mut id_list: Vec<u16> = Vec::new();
    if let Some(ground) = &tile.ground {
        id_list.push(ground.id);
    }
    for item in &tile.items {
        if database.get(item.id).is_some_and(|t| t.is_border) {
            id_list.push(item.id);
        }
    }
    id_list.sort_unstable();
    let mut matched: Option<(&Vec<u16>, &Vec<u16>)> = None;
    while !id_list.is_empty() {
        if let Some((key, value)) = replacements.mtm.get_key_value(&id_list) {
            matched = Some((key, value));
            break;
        }
        id_list.pop();
    }

    // Items inserted at the bottom by the passes below; the item pass
    // starts after them.
    let mut inserted_items = 0usize;
    if let Some((key, new_items)) = matched {
        stats.mtm_conversions += 1;
        if tile
            .ground
            .as_ref()
            .is_some_and(|ground| key.contains(&ground.id))
        {
            tile.ground = None;
        }
        tile.items.retain(|item| !key.contains(&item.id));
        for &id in new_items {
            let item = create(database, id);
            if is_ground(database, id) {
                tile.ground = Some(item);
            } else {
                tile.items.insert(0, item);
                inserted_items += 1;
            }
        }
    }

    // Single-to-many on the ground, preserving action/unique ids onto
    // ground-typed replacements (through `Tile::addItem`).
    if let Some(ground) = &tile.ground {
        if let Some(new_items) = replacements.stm.get(&ground.id) {
            stats.stm_ground_conversions += 1;
            let action_id = ground.action_id().unwrap_or(0);
            let unique_id = ground.unique_id().unwrap_or(0);
            tile.ground = None;
            for &id in new_items {
                let mut item = create(database, id);
                if is_ground(database, id) {
                    if action_id != 0 {
                        item.attributes.push(ItemAttribute::ActionId(action_id));
                    }
                    if unique_id != 0 {
                        item.attributes.push(ItemAttribute::UniqueId(unique_id));
                    }
                    // add_item_to_tile re-checks the type; a ground
                    // type replaces the ground exactly like addItem.
                    let item_type = database.get(id).expect("ground type exists");
                    add_item_to_tile(tile, item, item_type, database);
                } else {
                    tile.items.insert(0, item);
                    inserted_items += 1;
                }
            }
        }
    }

    // Single-to-many on the remaining items, in place and in order;
    // replacements are not themselves re-converted.
    let mut index = inserted_items;
    while index < tile.items.len() {
        let id = tile.items[index].id;
        match replacements.stm.get(&id) {
            Some(new_items) => {
                stats.stm_item_conversions += 1;
                tile.items.remove(index);
                for &new_id in new_items {
                    tile.items.insert(index, create(database, new_id));
                    index += 1;
                }
            }
            None => index += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::Position;
    use rme_data::appearances::{Appearance, AppearanceFlags};
    use rme_data::{replacement_map_classic, Appearances};

    /// Grounds 100/200/300, border 400, plain items 500/600/700.
    fn database() -> ItemDatabase {
        let object = |id: u32, ground: bool| Appearance {
            id,
            name: format!("item {id}"),
            flags: Some(AppearanceFlags {
                bank_waypoints: ground.then_some(150),
                ..AppearanceFlags::default()
            }),
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects = vec![
            object(100, true),
            object(200, true),
            object(300, true),
            object(400, false),
            object(500, false),
            object(600, false),
            object(700, false),
        ];
        let mut database = ItemDatabase::from_appearances(&appearances);
        database.get_mut(400).unwrap().is_border = true;
        database
    }

    fn tile(ground: Option<Item>, items: &[u16]) -> Tile {
        Tile {
            ground,
            items: items.iter().map(|&id| Item::new(id)).collect(),
            ..Tile::default()
        }
    }

    fn item_ids(tile: &Tile) -> Vec<u16> {
        tile.items.iter().map(|item| item.id).collect()
    }

    #[test]
    fn mtm_pops_largest_and_removes_every_keyed_item() {
        let database = database();
        let mut replacements = ConversionMap::default();
        // Key [100, 400]: ground 100 + border 400. The tile also has a
        // second border piece 400 and a plain 500 whose id is not in
        // the key; the sorted list [100, 400, 400] only matches after
        // popping one 400, and removal deletes both 400s.
        replacements.mtm.insert(vec![100, 400], vec![200, 600, 700]);
        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        map.tiles
            .insert(position, tile(Some(Item::new(100)), &[400, 500, 400]));

        let stats = convert_map(&mut map, &replacements, &database);
        let tile = &map.tiles[&position];
        assert_eq!(tile.ground.as_ref().unwrap().id, 200);
        // Non-ground replacements land at the bottom in reverse order.
        assert_eq!(item_ids(tile), vec![700, 600, 500]);
        assert_eq!(stats.mtm_conversions, 1);
        assert_eq!(stats.tiles_done, 1);
    }

    #[test]
    fn stm_ground_preserves_ids_and_item_pass_skips_inserted() {
        let database = database();
        let mut replacements = ConversionMap::default();
        // Ground 100 -> ground 200 + item 500; item 500 -> 600 must
        // not apply to the just-inserted 500, only to the old one.
        replacements.stm.insert(100, vec![200, 500]);
        replacements.stm.insert(500, vec![600, 700]);
        let mut ground = Item::new(100);
        ground.attributes = vec![ItemAttribute::ActionId(42), ItemAttribute::UniqueId(7)];
        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        map.tiles.insert(position, tile(Some(ground), &[500]));

        let stats = convert_map(&mut map, &replacements, &database);
        let tile = &map.tiles[&position];
        let ground = tile.ground.as_ref().unwrap();
        assert_eq!(ground.id, 200);
        assert_eq!(ground.action_id(), Some(42));
        assert_eq!(ground.unique_id(), Some(7));
        assert_eq!(item_ids(tile), vec![500, 600, 700]);
        assert_eq!(stats.stm_ground_conversions, 1);
        assert_eq!(stats.stm_item_conversions, 1);
    }

    #[test]
    fn classic_template_converts_ground_and_border() {
        // Real template data: classic maps ground 105 + border 4667 to
        // ground 146. Without a database entry for those ids nothing
        // is classified ground/border, so use a database that knows
        // them: 105/146 ground, 4667 border.
        let object = |id: u32, ground: bool| Appearance {
            id,
            flags: Some(AppearanceFlags {
                bank_waypoints: ground.then_some(150),
                ..AppearanceFlags::default()
            }),
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects = vec![object(105, true), object(146, true), object(4667, false)];
        let mut database = ItemDatabase::from_appearances(&appearances);
        database.get_mut(4667).unwrap().is_border = true;

        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        map.tiles
            .insert(position, tile(Some(Item::new(105)), &[4667]));
        let stats = convert_map(&mut map, &replacement_map_classic(), &database);
        let tile = &map.tiles[&position];
        assert_eq!(tile.ground.as_ref().unwrap().id, 146);
        assert!(tile.items.is_empty());
        assert_eq!(stats.mtm_conversions, 1);
    }

    #[test]
    fn empty_tiles_and_unknown_ids() {
        let database = database();
        let mut replacements = ConversionMap::default();
        replacements.stm.insert(999, vec![888]);
        let mut map = Map::default();
        map.tiles.insert(Position::new(1, 1, 7), Tile::default());
        map.tiles.insert(Position::new(2, 2, 7), tile(None, &[999]));
        let stats = convert_map(&mut map, &replacements, &database);
        assert_eq!(stats.tiles_done, 1);
        assert_eq!(item_ids(&map.tiles[&Position::new(2, 2, 7)]), vec![888]);
    }
}
