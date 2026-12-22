//! The RAW brush (`raw_brush.cpp`): place one item type exactly as
//! chosen in the item palette, plus the `Tile::addItem` insertion
//! order and `Item::Create` default subtype it relies on.
//!
//! Deviations from the original, both deliberate:
//! - `Item::Create` returns null for a type without a sprite; the
//!   headless model has no sprite table, so creation only fails for
//!   id 0 / unknown type at the brush level.
//! - `RAWBrush::undraw` dereferences a null type; here an unknown
//!   item id is a no-op `None` instead.

use rme_core::{Item, ItemAttribute, Map, Position, Tile};
use rme_data::{ItemDatabase, ItemType};

use crate::{Action, ActionBuilder, ActionKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawBrushOptions {
    /// `RAW_LIKE_SIMONE` (default on): painting an always-on-bottom
    /// order-2 item first removes the tile's other order-2 items,
    /// like SimOne's editor.
    pub like_simone: bool,
    /// The Alt parameter of `RAWBrush::draw`: keep the existing
    /// order-2 items even with `like_simone` on.
    pub allow_multiple: bool,
}

impl Default for RawBrushOptions {
    fn default() -> Self {
        Self {
            like_simone: true,
            allow_multiple: false,
        }
    }
}

/// `RAWBrush` (`raw_brush.h`): bound to one item id, resolved
/// against the item database on use (the original resolves the type
/// once in the constructor and keeps a null type for unknown ids:
/// `getName` reads "RAWBrush", `getLookID` 0, `draw` does nothing,
/// `canDraw` still true; `getItemID` dereferences the null type
/// there, here it returns the construction id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawBrush {
    item_id: u16,
}

impl RawBrush {
    pub const CAN_DRAG: bool = true;
    pub const CAN_SMEAR: bool = true;
    pub const ONE_SIZE_FITS_ALL: bool = false;
    pub const NEED_BORDERS: bool = false;

    pub fn new(item_id: u16) -> Self {
        Self { item_id }
    }

    /// `getItemID`.
    pub fn item_id(&self) -> u16 {
        self.item_id
    }

    /// `getLookID`: the type's id, 0 for an unknown type.
    pub fn look_id(&self, database: &ItemDatabase) -> i32 {
        database.get(self.item_id).map_or(0, |t| t.id as i32)
    }

    /// `getName`: "RAWBrush" for an unknown type, else the
    /// `id - name` brush name with hook/editor suffix.
    pub fn name(&self, database: &ItemDatabase) -> String {
        database
            .get(self.item_id)
            .map_or_else(|| "RAWBrush".to_owned(), |t| t.raw_brush_name())
    }

    /// `canDraw` is unconditionally true.
    pub fn can_draw(&self) -> bool {
        true
    }

    /// `draw` on one tile; `None` for an unknown type.
    pub fn draw(
        &self,
        map: &mut Map,
        position: Position,
        database: &ItemDatabase,
        options: &RawBrushOptions,
    ) -> Option<Action> {
        paint_raw(map, &[position], database, self.item_id, options)
    }

    /// `undraw` on one tile; `None` for an unknown type.
    pub fn undraw(
        &self,
        map: &mut Map,
        position: Position,
        database: &ItemDatabase,
    ) -> Option<Action> {
        undraw_raw(map, &[position], database, self.item_id)
    }
}

/// `Item::Create(id)` with the type's default subtype, encoded the
/// way OTBM serialization writes it: `COUNT` for stackable / splash /
/// fluid items, `CHARGES` for client/extra-charged ones.
pub fn create_item(item_type: &ItemType) -> Item {
    let mut item = Item::new(item_type.id);
    if let Some(subtype) = item_type.default_subtype() {
        if item_type.stackable || item_type.is_splash() || item_type.is_fluid_container() {
            item.attributes
                .push(ItemAttribute::Count(subtype.min(0xFF) as u8));
        }
        if item_type.is_client_charged() || item_type.is_extra_charged() {
            item.attributes.push(ItemAttribute::Charges(subtype));
        }
    }
    item
}

/// `Tile::addItem(item, type)`: ground types replace the ground,
/// border pieces with a ground equivalent replace the ground and go
/// to the very bottom, always-on-bottom items insert in top-order,
/// everything else lands on top. Returns where the item landed:
/// `None` when it became the ground, else its index in `items`
/// (copybuffer/move selection remapping reads it).
pub fn add_item_to_tile(
    tile: &mut Tile,
    item: Item,
    item_type: &ItemType,
    database: &ItemDatabase,
) -> Option<usize> {
    if item_type.is_ground_tile() {
        tile.ground = Some(item);
        return None;
    }
    if item_type.ground_equivalent != 0 {
        if let Some(equivalent) = database.get(item_type.ground_equivalent) {
            tile.ground = Some(create_item(equivalent));
        }
        tile.items.insert(0, item);
        return Some(0);
    }
    if item_type.always_on_bottom {
        // findBottomInsertPosition: before the first item that is not
        // always-on-bottom, or whose top order exceeds the new one.
        let order = item_type.always_on_top_order;
        let index = tile
            .items
            .iter()
            .position(|existing| {
                let existing_type = database.get(existing.id);
                let existing_bottom = existing_type.is_some_and(|t| t.always_on_bottom);
                let existing_order = existing_type.map_or(0, |t| t.always_on_top_order);
                !existing_bottom || order < existing_order
            })
            .unwrap_or(tile.items.len());
        tile.items.insert(index, item);
        Some(index)
    } else {
        tile.items.push(item);
        Some(tile.items.len() - 1)
    }
}

/// `RAWBrush::draw` over a stroke. `None` for an unknown item id
/// (the original brush would have a null type and draw nothing).
pub fn paint_raw(
    map: &mut Map,
    positions: &[Position],
    database: &ItemDatabase,
    item_id: u16,
    options: &RawBrushOptions,
) -> Option<Action> {
    let item_type = database.get(item_id)?;
    let mut builder = ActionBuilder::new(format!("Place {}", item_type.raw_brush_name()));
    for &position in positions {
        let tile = builder.tile_mut(map, position);
        if options.like_simone
            && !options.allow_multiple
            && item_type.always_on_bottom
            && item_type.always_on_top_order == 2
        {
            tile.items.retain(|existing| {
                database
                    .get(existing.id)
                    .map_or(0, |t| t.always_on_top_order)
                    != 2
            });
        }
        add_item_to_tile(tile, create_item(item_type), item_type, database);
    }
    Some(builder.finish(map))
}

/// `RAWBrush::undraw` over a stroke: remove the ground and every
/// item of this type. `None` for an unknown item id.
pub fn undraw_raw(
    map: &mut Map,
    positions: &[Position],
    database: &ItemDatabase,
    item_id: u16,
) -> Option<Action> {
    let item_type = database.get(item_id)?;
    let mut builder = ActionBuilder::new(format!("Remove {}", item_type.raw_brush_name()))
        .with_kind(ActionKind::Erase);
    for &position in positions {
        if !map.tiles.contains_key(&position) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if tile
            .ground
            .as_ref()
            .is_some_and(|ground| ground.id == item_id)
        {
            tile.ground = None;
        }
        tile.items.retain(|item| item.id != item_id);
    }
    Some(builder.finish(map))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;
    use rme_data::appearances::{Appearance, AppearanceFlags};
    use rme_data::Appearances;

    fn database() -> ItemDatabase {
        let object = |id: u32, flags: AppearanceFlags| Appearance {
            id,
            name: format!("item {id}"),
            flags: Some(flags),
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects = vec![
            object(
                4526,
                AppearanceFlags {
                    bank_waypoints: Some(150),
                    ..AppearanceFlags::default()
                },
            ),
            // Order-2 bottom (border-like), order-1 clip, order-3 top.
            object(
                6299,
                AppearanceFlags {
                    bottom: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(
                6300,
                AppearanceFlags {
                    bottom: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(
                6301,
                AppearanceFlags {
                    clip: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(
                6302,
                AppearanceFlags {
                    top: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(1988, AppearanceFlags::default()),
            object(
                2148,
                AppearanceFlags {
                    cumulative: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(
                2010,
                AppearanceFlags {
                    liquidpool: true,
                    ..AppearanceFlags::default()
                },
            ),
        ];
        ItemDatabase::from_appearances(&appearances)
    }

    fn ids(map: &Map, position: Position) -> Vec<u16> {
        map.tiles[&position]
            .items
            .iter()
            .map(|item| item.id)
            .collect()
    }

    #[test]
    fn ground_replace_bottom_order_and_undraw() {
        let database = database();
        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        let options = RawBrushOptions::default();

        paint_raw(&mut map, &[position], &database, 4526, &options).unwrap();
        assert_eq!(map.tiles[&position].ground.as_ref().unwrap().id, 4526);
        // Common item, then bottom pieces: clip (1) under bottom (2)
        // under top (3), common stays above the bottom stack.
        paint_raw(&mut map, &[position], &database, 1988, &options).unwrap();
        paint_raw(&mut map, &[position], &database, 6299, &options).unwrap();
        paint_raw(&mut map, &[position], &database, 6301, &options).unwrap();
        paint_raw(&mut map, &[position], &database, 6302, &options).unwrap();
        assert_eq!(ids(&map, position), vec![6301, 6299, 6302, 1988]);

        // Simone: another order-2 piece replaces the old one...
        paint_raw(&mut map, &[position], &database, 6300, &options).unwrap();
        assert_eq!(ids(&map, position), vec![6301, 6300, 6302, 1988]);
        // ...unless Alt allows multiple, or the setting is off.
        let alt = RawBrushOptions {
            allow_multiple: true,
            ..options
        };
        paint_raw(&mut map, &[position], &database, 6299, &alt).unwrap();
        assert_eq!(ids(&map, position), vec![6301, 6300, 6299, 6302, 1988]);

        let mut history = History::new();
        history.push(undraw_raw(&mut map, &[position], &database, 6299).unwrap());
        history.push(undraw_raw(&mut map, &[position], &database, 4526).unwrap());
        assert_eq!(ids(&map, position), vec![6301, 6300, 6302, 1988]);
        assert!(map.tiles[&position].ground.is_none());
        history.undo(&mut map);
        assert_eq!(map.tiles[&position].ground.as_ref().unwrap().id, 4526);

        assert!(paint_raw(&mut map, &[position], &database, 9999, &options).is_none());
        assert!(undraw_raw(&mut map, &[position], &database, 0).is_none());
    }

    #[test]
    fn raw_brush_identity_and_unknown_type() {
        let database = database();
        let brush = RawBrush::new(1988);
        assert_eq!(brush.item_id(), 1988);
        assert_eq!(brush.look_id(&database), 1988);
        assert_eq!(brush.name(&database), "1988 - item 1988");
        assert!(brush.can_draw());
        assert_eq!(
            (
                RawBrush::CAN_DRAG,
                RawBrush::CAN_SMEAR,
                RawBrush::ONE_SIZE_FITS_ALL,
                RawBrush::NEED_BORDERS
            ),
            (true, true, false, false)
        );

        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        brush
            .draw(&mut map, position, &database, &RawBrushOptions::default())
            .unwrap();
        assert_eq!(ids(&map, position), vec![1988]);
        brush.undraw(&mut map, position, &database).unwrap();
        assert!(ids(&map, position).is_empty());

        // Unknown type: fallback name, look 0, draw/undraw no-op,
        // canDraw still true.
        let unknown = RawBrush::new(9999);
        assert_eq!(unknown.name(&database), "RAWBrush");
        assert_eq!(unknown.look_id(&database), 0);
        assert!(unknown.can_draw());
        assert!(unknown
            .draw(&mut map, position, &database, &RawBrushOptions::default())
            .is_none());
        assert!(unknown.undraw(&mut map, position, &database).is_none());
    }

    #[test]
    fn default_subtypes_and_ground_equivalent() {
        let mut database = database();
        let coins = create_item(database.get(2148).unwrap());
        assert_eq!(coins.attributes, vec![ItemAttribute::Count(1)]);
        let splash = create_item(database.get(2010).unwrap());
        assert_eq!(splash.attributes, vec![ItemAttribute::Count(1)]);

        // A border piece with a ground equivalent sets the ground.
        database.get_mut(6299).unwrap().ground_equivalent = 4526;
        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        paint_raw(
            &mut map,
            &[position],
            &database,
            6299,
            &RawBrushOptions::default(),
        )
        .unwrap();
        assert_eq!(map.tiles[&position].ground.as_ref().unwrap().id, 4526);
        assert_eq!(ids(&map, position), vec![6299]);
    }
}
