//! Flag, zone, house, house-exit, waypoint and spawn/creature brushes,
//! ported from `brush.cpp` (`FlagBrush`), `zone_brush.cpp`,
//! `house_brush.cpp`, `house_exit_brush.cpp`, `waypoint_brush.cpp`,
//! `spawn_monster_brush.cpp`, `spawn_npc_brush.cpp`,
//! `monster_brush.cpp` and `npc_brush.cpp`, plus their branches in
//! `Editor::drawInternal` and `House::getEmptyDoorID` in `house.cpp`.
//!
//! Tile-level brushes (flag/zone/house) paint many positions as one
//! undoable action. House-exit and waypoint brushes move a map-level
//! record (the original's `Change::Create(house/waypoint, position)`),
//! and the spawn/creature brushes edit the spawn-area lists that the
//! external spawns XML serializes; both go through the action's
//! map-list snapshots so undo/redo stays exact.
//!
//! Deviations, all where the original needs data not wired into the
//! editor yet or keeps state per tile that this model keeps per spawn
//! area:
//! - Which items are doors, not-moveable or blocking
//!   (`TILESTATE_BLOCKING` from item types' `unpassable`) comes from
//!   the caller via the options structs, like the other engines'
//!   caller-supplied classifications; the GUI fills them from the
//!   item database (`ITEM_TYPE_DOOR`, `!moveable`, `unpassable`).
//!   An item carrying a `HouseDoorId` attribute always counts as a
//!   door, so door ids survive painting without a loaded database
//!   (the original drops the attribute for non-door types on load;
//!   this model preserves it verbatim).
//! - A creature belongs to the spawn area centred on its tile, else
//!   the first area covering it, else a freshly auto-created radius-1
//!   area — the assignment the spawns XML forces. Removing a spawn
//!   area removes its creatures with it; the original deletes only
//!   the spawn marker and leaves creatures on their tiles, orphaned
//!   from any spawn on save.
//! - The monster scatter of `SpawnMonsterBrush::draw` checks
//!   `MonsterBrush::canDraw` with the new spawn area already counted
//!   as covering its square. In the original the spawn marker sits on
//!   an uncommitted tile copy, so the location spawn counts do not
//!   include it yet and scattering silently depends on the
//!   auto-create-spawn setting instead.

use std::collections::HashSet;

use rme_core::{
    House, Item, ItemAttribute, Map, Position, SpawnArea, SpawnedCreature, Tile, TileFlags,
    Waypoint, Zone,
};

use crate::{Action, ActionBuilder, ActionKind};

// ---------------------------------------------------------------------------
// Flag brush (PZ / no-PVP / no-logout / PVP zone)

/// `FlagBrush::canDraw`: an existing tile with ground.
pub fn flag_can_draw(map: &Map, position: Position) -> bool {
    map.tiles
        .get(&position)
        .is_some_and(|tile| tile.ground.is_some())
}

/// `FlagBrush::draw` over a stroke: set `flag` on tiles with ground.
pub fn paint_flag(map: &mut Map, positions: &[Position], flag: TileFlags) -> Action {
    let mut builder = ActionBuilder::new("Paint flag");
    for &position in positions {
        if flag_can_draw(map, position) {
            builder.tile_mut(map, position).flags.insert(flag);
        }
    }
    builder.finish(map)
}

/// `FlagBrush::undraw`: clear `flag` (no ground requirement).
pub fn undraw_flag(map: &mut Map, positions: &[Position], flag: TileFlags) -> Action {
    let mut builder = ActionBuilder::new("Erase flag").with_kind(ActionKind::Erase);
    for &position in positions {
        if map.tiles.contains_key(&position) {
            builder.tile_mut(map, position).flags.remove(flag);
        }
    }
    builder.finish(map)
}

// ---------------------------------------------------------------------------
// Zone brush

/// `ZoneBrush::canDraw`: an existing tile and a selected zone.
pub fn zone_can_draw(map: &Map, position: Position, zone_id: u16) -> bool {
    map.tiles.contains_key(&position) && zone_id != 0
}

/// `ZoneBrush::draw` over a stroke: add the zone to tiles with ground.
pub fn paint_zone(map: &mut Map, positions: &[Position], zone_id: u16) -> Action {
    let mut builder = ActionBuilder::new("Paint zone");
    for &position in positions {
        if zone_can_draw(map, position, zone_id) && map.tiles[&position].ground.is_some() {
            builder.tile_mut(map, position).zones.insert(zone_id);
        }
    }
    builder.finish(map)
}

/// `ZoneBrush::undraw`: remove the zone from the tiles.
pub fn undraw_zone(map: &mut Map, positions: &[Position], zone_id: u16) -> Action {
    let mut builder = ActionBuilder::new("Erase zone").with_kind(ActionKind::Erase);
    for &position in positions {
        if map.tiles.contains_key(&position) {
            builder.tile_mut(map, position).zones.remove(&zone_id);
        }
    }
    builder.finish(map)
}

// ---------------------------------------------------------------------------
// House brush

/// Options for the house brush, mirroring the settings the original
/// reads (`HOUSE_BRUSH_REMOVE_ITEMS`, `AUTO_ASSIGN_DOORID`, both with
/// their shipped defaults) and the caller-supplied item
/// classifications.
#[derive(Debug, Clone, Default)]
pub struct HousePaintOptions {
    pub remove_loose_items: bool,
    pub auto_assign_door_id: bool,
    pub door_item_ids: HashSet<u16>,
    pub not_moveable_item_ids: HashSet<u16>,
}

impl HousePaintOptions {
    /// The shipped settings defaults: keep loose items, auto-assign
    /// door ids.
    pub fn with_settings_defaults() -> Self {
        Self {
            remove_loose_items: false,
            auto_assign_door_id: true,
            ..Self::default()
        }
    }
}

fn is_door(item: &Item, options: &HousePaintOptions) -> bool {
    options.door_item_ids.contains(&item.id)
        || item
            .attributes
            .iter()
            .any(|attr| matches!(attr, ItemAttribute::HouseDoorId(_)))
}

fn door_id(item: &Item) -> u8 {
    item.attributes
        .iter()
        .find_map(|attr| match attr {
            ItemAttribute::HouseDoorId(value) => Some(*value),
            _ => None,
        })
        .unwrap_or(0)
}

fn set_door_id(item: &mut Item, value: u8) {
    for attr in &mut item.attributes {
        if let ItemAttribute::HouseDoorId(current) = attr {
            *current = value;
            return;
        }
    }
    item.attributes.push(ItemAttribute::HouseDoorId(value));
}

/// `House::getEmptyDoorID`: the lowest door id in 1..=255 not used by
/// a door on any tile of the house and not reserved earlier in this
/// stroke; 0 when the range is exhausted.
pub fn empty_door_id(
    map: &Map,
    house_id: u32,
    options: &HousePaintOptions,
    reserved: &[bool; 256],
) -> u8 {
    let mut taken = *reserved;
    for tile in map.tiles.values() {
        if tile.house_id != Some(house_id) {
            continue;
        }
        for item in &tile.items {
            if is_door(item, options) {
                taken[door_id(item) as usize] = true;
            }
        }
    }
    (1..256).find(|id| !taken[*id]).map_or(0, |id| id as u8)
}

/// `HouseBrush::drawWithDoorIDs` over a stroke: assign the tiles to
/// the house, mark them protection zone, optionally remove loose
/// (moveable) items, and auto-assign door ids — a door keeps its id
/// only when the tile already belonged to this house. Door ids handed
/// out earlier in the stroke stay reserved, as in the original's
/// shared `reservedDoorIDs` bitset.
pub fn paint_house(
    map: &mut Map,
    positions: &[Position],
    house_id: u32,
    options: &HousePaintOptions,
) -> Action {
    let mut builder = ActionBuilder::new("Paint house");
    let mut reserved = [false; 256];
    for &position in positions {
        let old_house_id = map.tiles.get(&position).and_then(|tile| tile.house_id);
        {
            let tile = builder.tile_mut(map, position);
            tile.house_id = Some(house_id);
            tile.flags.insert(TileFlags::PROTECTION_ZONE);
            if options.remove_loose_items {
                tile.items
                    .retain(|item| options.not_moveable_item_ids.contains(&item.id));
            }
        }
        if options.auto_assign_door_id {
            // Collect first: assigning scans the whole house, which
            // includes this tile with the door zeroed, as in the
            // original.
            let door_indexes: Vec<usize> = map.tiles[&position]
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    is_door(item, options) && (door_id(item) == 0 || old_house_id != Some(house_id))
                })
                .map(|(index, _)| index)
                .collect();
            for index in door_indexes {
                set_door_id(&mut builder.tile_mut(map, position).items[index], 0);
                let assigned = empty_door_id(map, house_id, options, &reserved);
                set_door_id(&mut builder.tile_mut(map, position).items[index], assigned);
                if assigned != 0 {
                    reserved[assigned as usize] = true;
                }
            }
        }
    }
    builder.finish(map)
}

/// `HouseBrush::undraw` over a stroke: clear the house, clear PZ when
/// the tile was a house tile, and clear door ids when auto-assign is
/// on.
pub fn undraw_house(map: &mut Map, positions: &[Position], options: &HousePaintOptions) -> Action {
    let mut builder = ActionBuilder::new("Erase house").with_kind(ActionKind::Erase);
    for &position in positions {
        if !map.tiles.contains_key(&position) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if tile.house_id.is_some() {
            tile.flags.remove(TileFlags::PROTECTION_ZONE);
        }
        tile.house_id = None;
        if options.auto_assign_door_id {
            for item in &mut tile.items {
                if is_door(item, options) {
                    set_door_id(item, 0);
                }
            }
        }
    }
    builder.finish(map)
}

// ---------------------------------------------------------------------------
// House exit brush

fn tile_is_blocking(tile: &Tile, blocking_item_ids: &HashSet<u16>) -> bool {
    tile.ground
        .iter()
        .chain(tile.items.iter())
        .any(|item| blocking_item_ids.contains(&item.id))
}

/// `HouseExitBrush` (`house_exit_brush.h`): holds the selected
/// house's id (`draw_house`, 0 until `setHouse`); draw/undraw assert
/// in the original (the editor moves the exit itself), so only the
/// brush properties and `canDraw` exist here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HouseExitBrush {
    draw_house: u32,
}

impl HouseExitBrush {
    pub const NAME: &'static str = "House Exit Brush";
    pub const LOOK_ID: i32 = 0;
    pub const CAN_DRAG: bool = false;
    pub const CAN_SMEAR: bool = false;
    pub const ONE_SIZE_FITS_ALL: bool = true;

    /// `setHouse` (the original dereferences the house, so there is
    /// no null case to model).
    pub fn set_house(&mut self, house: &House) {
        self.draw_house = house.id;
    }

    /// `getHouseID`.
    pub fn house_id(&self) -> u32 {
        self.draw_house
    }

    pub fn can_draw(
        &self,
        map: &Map,
        position: Position,
        blocking_item_ids: &HashSet<u16>,
    ) -> bool {
        house_exit_can_draw(map, position, blocking_item_ids)
    }
}

/// `HouseExitBrush::canDraw`: ground, not a house tile, not blocking.
pub fn house_exit_can_draw(
    map: &Map,
    position: Position,
    blocking_item_ids: &HashSet<u16>,
) -> bool {
    match map.tiles.get(&position) {
        Some(tile) => {
            tile.ground.is_some()
                && tile.house_id.is_none()
                && !tile_is_blocking(tile, blocking_item_ids)
        }
        None => false,
    }
}

/// The house-exit branch of `Editor::drawInternal`: move the house's
/// exit to `position` when it can be drawn there. No-op when the
/// house does not exist.
pub fn paint_house_exit(
    map: &mut Map,
    house_id: u32,
    position: Position,
    blocking_item_ids: &HashSet<u16>,
) -> Action {
    // House-exit batches are `ACTION_DRAW`.
    let mut builder = ActionBuilder::new("Set house exit");
    if house_exit_can_draw(map, position, blocking_item_ids)
        && map.houses.iter().any(|house| house.id == house_id)
    {
        builder.record_map_lists(map);
        if let Some(house) = map.houses.iter_mut().find(|house| house.id == house_id) {
            house.exit = position;
        }
    }
    builder.finish(map)
}

// ---------------------------------------------------------------------------
// Waypoint brush

/// `WaypointBrush` (`waypoint_brush.h`): holds the selected
/// waypoint's name; draw/undraw assert in the original (the editor
/// moves the waypoint itself), so only the brush properties and
/// `canDraw` exist here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WaypointBrush {
    waypoint_name: Vec<u8>,
}

impl WaypointBrush {
    pub const NAME: &'static str = "Waypoint Brush";
    pub const LOOK_ID: i32 = 0;
    pub const CAN_DRAG: bool = false;
    pub const CAN_SMEAR: bool = false;
    pub const ONE_SIZE_FITS_ALL: bool = true;

    /// `setWaypoint`: null clears the name.
    pub fn set_waypoint(&mut self, waypoint: Option<&Waypoint>) {
        self.waypoint_name = waypoint.map_or_else(Vec::new, |wp| wp.name.clone());
    }

    pub fn waypoint(&self) -> &[u8] {
        &self.waypoint_name
    }

    pub fn can_draw(&self, map: &Map, position: Position) -> bool {
        waypoint_can_draw(map, position)
    }
}

/// `WaypointBrush::canDraw`: the tile exists.
pub fn waypoint_can_draw(map: &Map, position: Position) -> bool {
    map.tiles.contains_key(&position)
}

/// The waypoint branch of `Editor::drawInternal`: move the named
/// waypoint to `position`. No-op when the waypoint does not exist or
/// is already there.
pub fn paint_waypoint(map: &mut Map, name: &[u8], position: Position) -> Action {
    // Waypoint batches are `ACTION_DRAW`.
    let mut builder = ActionBuilder::new("Move waypoint");
    // `getWaypoint` lower-cases the brush name, so the lookup is
    // case-insensitive even though the brush stores the exact name.
    let exists_elsewhere = map
        .waypoint_by_name(name)
        .is_some_and(|waypoint| waypoint.position != position);
    if waypoint_can_draw(map, position) && exists_elsewhere {
        builder.record_map_lists(map);
        if let Some(waypoint) = map.waypoint_by_name_mut(name) {
            waypoint.position = position;
        }
    }
    builder.finish(map)
}

// ---------------------------------------------------------------------------
// Spawn areas and creature brushes

/// How many spawn areas cover `position` — the original's per-location
/// spawn count, incremented over each spawn's square.
pub fn spawn_cover_count(areas: &[SpawnArea], position: Position) -> usize {
    areas
        .iter()
        .filter(|area| {
            area.center.z == position.z
                && (position.x - area.center.x).abs() <= area.radius
                && (position.y - area.center.y).abs() <= area.radius
        })
        .count()
}

fn area_index_for(areas: &[SpawnArea], position: Position) -> Option<usize> {
    areas
        .iter()
        .position(|area| area.center == position)
        .or_else(|| {
            areas.iter().position(|area| {
                area.center.z == position.z
                    && (position.x - area.center.x).abs() <= area.radius
                    && (position.y - area.center.y).abs() <= area.radius
            })
        })
}

fn creature_position(area: &SpawnArea, creature: &SpawnedCreature) -> Position {
    Position::new(
        area.center.x + creature.x,
        area.center.y + creature.y,
        creature.z,
    )
}

/// Options for the monster brush, mirroring the settings it reads
/// (`AUTO_CREATE_SPAWN_MONSTER`, `MONSTER_DEFAULT_WEIGHT`) and the
/// caller-supplied blocking classification.
#[derive(Debug, Clone)]
pub struct MonsterPaintOptions {
    pub spawn_time: i32,
    pub weight: u8,
    pub auto_create_spawn: bool,
    pub blocking_item_ids: HashSet<u16>,
}

impl Default for MonsterPaintOptions {
    fn default() -> Self {
        Self {
            spawn_time: 60,
            weight: 100,
            auto_create_spawn: true,
            blocking_item_ids: HashSet::new(),
        }
    }
}

/// `MonsterBrush::canDraw`: ground, not blocking, covered by a spawn
/// (or auto-create on), and not protection zone.
pub fn monster_can_draw(map: &Map, position: Position, options: &MonsterPaintOptions) -> bool {
    match map.tiles.get(&position) {
        Some(tile) => {
            tile.ground.is_some()
                && !tile_is_blocking(tile, &options.blocking_item_ids)
                && (spawn_cover_count(&map.monster_spawns, position) > 0
                    || options.auto_create_spawn)
                && !tile.flags.contains(TileFlags::PROTECTION_ZONE)
        }
        None => false,
    }
}

/// `MonsterBrush::draw` + `drawMonster`: place the monster, creating
/// a radius-1 spawn on the tile first when nothing covers it. A tile
/// never holds two monsters of the same name.
pub fn paint_monster(
    map: &mut Map,
    position: Position,
    name: &str,
    options: &MonsterPaintOptions,
) -> Action {
    let mut builder = ActionBuilder::new("Place monster");
    if monster_can_draw(map, position, options) {
        builder.record_map_lists(map);
        // `MonsterBrush::draw` creates the radius-1 spawn before
        // `drawMonster`'s duplicate check, so a duplicate monster
        // orphaned outside any covering area still gets its spawn.
        place_monster(map, position, name, options, true);
    }
    builder.finish(map)
}

fn place_monster(
    map: &mut Map,
    position: Position,
    name: &str,
    options: &MonsterPaintOptions,
    create_spawn: bool,
) {
    let index = match area_index_for(&map.monster_spawns, position) {
        Some(index) => index,
        None if create_spawn => {
            map.monster_spawns.push(SpawnArea {
                center: position,
                radius: 1,
                creatures: Vec::new(),
                ..Default::default()
            });
            map.monster_spawns.len() - 1
        }
        // `drawMonster` alone creates no spawn; a monster with no
        // covering area has nowhere to live in this model.
        None => return,
    };
    let duplicate = map.monster_spawns.iter().any(|area| {
        area.creatures
            .iter()
            .any(|creature| creature.name == name && creature_position(area, creature) == position)
    });
    if duplicate {
        return;
    }
    let area = &mut map.monster_spawns[index];
    area.creatures.push(SpawnedCreature {
        name: name.to_owned(),
        x: position.x - area.center.x,
        y: position.y - area.center.y,
        z: position.z,
        spawn_time: options.spawn_time,
        direction: None,
        weight: Some(options.weight),
        ..SpawnedCreature::default()
    });
}

/// `MonsterBrush::undraw` does nothing in the original; monsters are
/// removed by erasing their spawn or through the properties window.
pub fn undraw_monster(map: &mut Map, _position: Position) -> Action {
    ActionBuilder::new("Erase monster")
        .with_kind(ActionKind::Erase)
        .finish(map)
}

/// `MonsterBrush` (`monster_brush.h`): bound to one monster type
/// (the constructor registers itself as the type's brush); a brush
/// whose type is gone (`None`) keeps the fallback name and can
/// never draw, as in the original.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonsterBrush {
    monster_type: Option<String>,
}

impl MonsterBrush {
    pub const LOOK_ID: i32 = 0;
    pub const CAN_DRAG: bool = false;
    pub const CAN_SMEAR: bool = true;
    pub const ONE_SIZE_FITS_ALL: bool = true;

    pub fn new(monster_type: Option<String>) -> Self {
        Self { monster_type }
    }

    /// `getType` (the type's name, our handle for the type).
    pub fn monster_type(&self) -> Option<&str> {
        self.monster_type.as_deref()
    }

    /// `getName`: the type name, else "Monster Brush".
    pub fn name(&self) -> &str {
        self.monster_type.as_deref().unwrap_or("Monster Brush")
    }

    pub fn can_draw(&self, map: &Map, position: Position, options: &MonsterPaintOptions) -> bool {
        self.monster_type.is_some() && monster_can_draw(map, position, options)
    }

    /// `draw`: auto-create the radius-1 spawn when uncovered, then
    /// `drawMonster` with the GUI spawn time from `options`.
    pub fn draw(&self, map: &mut Map, position: Position, options: &MonsterPaintOptions) -> Action {
        match &self.monster_type {
            Some(name) => paint_monster(map, position, name, options),
            None => ActionBuilder::new("Place monster").finish(map),
        }
    }

    /// `drawMonster`: place without creating a spawn (the scatter
    /// path); still gated by `canDraw` and the per-tile dedupe.
    pub fn draw_monster(
        &self,
        map: &mut Map,
        position: Position,
        options: &MonsterPaintOptions,
    ) -> Action {
        let mut builder = ActionBuilder::new("Place monster");
        if self.can_draw(map, position, options) {
            builder.record_map_lists(map);
            if let Some(name) = &self.monster_type {
                place_monster(map, position, name, options, false);
            }
        }
        builder.finish(map)
    }

    /// `undraw` does nothing, type or not.
    pub fn undraw(&self, map: &mut Map, position: Position) -> Action {
        undraw_monster(map, position)
    }
}

/// Options for the NPC brush (`AUTO_CREATE_SPAWN_NPC` plus the
/// blocking classification).
#[derive(Debug, Clone)]
pub struct NpcPaintOptions {
    pub spawn_time: i32,
    pub auto_create_spawn: bool,
    pub blocking_item_ids: HashSet<u16>,
}

impl Default for NpcPaintOptions {
    fn default() -> Self {
        Self {
            spawn_time: 60,
            auto_create_spawn: true,
            blocking_item_ids: HashSet::new(),
        }
    }
}

/// `NpcBrush::canDraw`: an existing, non-blocking tile covered by an
/// NPC spawn (or auto-create on). Unlike the monster brush there is
/// no ground or PZ requirement — the original's PZ branch returns
/// true either way.
pub fn npc_can_draw(map: &Map, position: Position, options: &NpcPaintOptions) -> bool {
    match map.tiles.get(&position) {
        Some(tile) => {
            !tile_is_blocking(tile, &options.blocking_item_ids)
                && (spawn_cover_count(&map.npc_spawns, position) > 0 || options.auto_create_spawn)
        }
        None => false,
    }
}

/// `NpcBrush::draw`: place the NPC, replacing any NPC already on the
/// tile and auto-creating a radius-1 spawn when nothing covers it.
pub fn paint_npc(
    map: &mut Map,
    position: Position,
    name: &str,
    options: &NpcPaintOptions,
) -> Action {
    let mut builder = ActionBuilder::new("Place NPC");
    if npc_can_draw(map, position, options) {
        builder.record_map_lists(map);
        remove_creature_at(&mut map.npc_spawns, position);
        let index = match area_index_for(&map.npc_spawns, position) {
            Some(index) => index,
            None => {
                map.npc_spawns.push(SpawnArea {
                    center: position,
                    radius: 1,
                    creatures: Vec::new(),
                    ..Default::default()
                });
                map.npc_spawns.len() - 1
            }
        };
        let area = &mut map.npc_spawns[index];
        area.creatures.push(SpawnedCreature {
            name: name.to_owned(),
            x: position.x - area.center.x,
            y: position.y - area.center.y,
            z: position.z,
            spawn_time: options.spawn_time,
            direction: None,
            weight: None,
            ..SpawnedCreature::default()
        });
    }
    builder.finish(map)
}

fn remove_creature_at(areas: &mut [SpawnArea], position: Position) -> bool {
    let mut removed = false;
    for area in areas.iter_mut() {
        let center = area.center;
        let before = area.creatures.len();
        area.creatures.retain(|creature| {
            Position::new(center.x + creature.x, center.y + creature.y, creature.z) != position
        });
        removed |= area.creatures.len() != before;
    }
    removed
}

/// `NpcBrush::undraw`: remove the NPC on the tile.
pub fn undraw_npc(map: &mut Map, position: Position) -> Action {
    // NPC/spawn-NPC batches are `ACTION_DRAW` even undrawing
    // (unlike monster/spawn-monster).
    let mut builder = ActionBuilder::new("Erase NPC");
    builder.record_map_lists(map);
    remove_creature_at(&mut map.npc_spawns, position);
    builder.finish(map)
}

/// `NpcBrush` (`npc_brush.h`): bound to one NPC type; a brush whose
/// type is gone (`None`) keeps the fallback name and can never
/// draw, but `undraw` still deletes the tile's NPC, as in the
/// original.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcBrush {
    npc_type: Option<String>,
}

impl NpcBrush {
    pub const LOOK_ID: i32 = 0;
    pub const CAN_DRAG: bool = false;
    pub const CAN_SMEAR: bool = true;
    pub const ONE_SIZE_FITS_ALL: bool = true;

    pub fn new(npc_type: Option<String>) -> Self {
        Self { npc_type }
    }

    /// `getType` (the type's name, our handle for the type).
    pub fn npc_type(&self) -> Option<&str> {
        self.npc_type.as_deref()
    }

    /// `getName`: the type name, else "Npc Brush".
    pub fn name(&self) -> &str {
        self.npc_type.as_deref().unwrap_or("Npc Brush")
    }

    pub fn can_draw(&self, map: &Map, position: Position, options: &NpcPaintOptions) -> bool {
        self.npc_type.is_some() && npc_can_draw(map, position, options)
    }

    /// `draw`: replace the tile's NPC, auto-creating the radius-1
    /// spawn when uncovered, with the GUI spawn time from `options`.
    pub fn draw(&self, map: &mut Map, position: Position, options: &NpcPaintOptions) -> Action {
        match &self.npc_type {
            Some(name) => paint_npc(map, position, name, options),
            None => ActionBuilder::new("Place NPC").finish(map),
        }
    }

    pub fn undraw(&self, map: &mut Map, position: Position) -> Action {
        undraw_npc(map, position)
    }
}

// ---------------------------------------------------------------------------
// Spawn brushes

/// `SpawnMonsterBrush::canDraw`: false only on a ground tile that
/// already carries a spawn marker.
pub fn spawn_monster_can_draw(map: &Map, position: Position) -> bool {
    match map.tiles.get(&position) {
        Some(tile) if tile.ground.is_some() => !map
            .monster_spawns
            .iter()
            .any(|area| area.center == position),
        _ => true,
    }
}

/// Options for the spawn-monster brush (`SPAWN_MONSTER_DENSITY`,
/// `DEFAULT_SPAWN_MONSTER_TIME`, `MONSTER_DEFAULT_WEIGHT`).
#[derive(Debug, Clone)]
pub struct SpawnMonsterOptions {
    pub density_percent: i32,
    pub spawn_time: i32,
    pub weight: u8,
    pub blocking_item_ids: HashSet<u16>,
}

impl Default for SpawnMonsterOptions {
    fn default() -> Self {
        Self {
            density_percent: 10,
            spawn_time: 60,
            weight: 100,
            blocking_item_ids: HashSet::new(),
        }
    }
}

/// `SpawnMonsterBrush::draw`: create a spawn of `size` (radius,
/// minimum 1) on a ground tile without one, then scatter
/// `ceil(side² · density%)` monsters from `monsters` onto random
/// ground tiles of the square, each position used at most once.
/// The roll source supplies the randomness, as in the other engines.
pub fn paint_spawn_monster(
    map: &mut Map,
    position: Position,
    size: i32,
    monsters: &[String],
    options: &SpawnMonsterOptions,
    roll: &mut dyn FnMut() -> u32,
) -> Action {
    let mut builder = ActionBuilder::new("Place monster spawn");
    let has_ground = map
        .tiles
        .get(&position)
        .is_some_and(|tile| tile.ground.is_some());
    if !has_ground
        || map
            .monster_spawns
            .iter()
            .any(|area| area.center == position)
    {
        return builder.finish(map);
    }
    builder.record_map_lists(map);
    let size = size.max(1);
    map.monster_spawns.push(SpawnArea {
        center: position,
        radius: size,
        creatures: Vec::new(),
        ..Default::default()
    });
    if monsters.is_empty() {
        return builder.finish(map);
    }
    let side = size * 2 + 1;
    let to_spawn = ((side * side) as f64 * (options.density_percent as f64 / 100.0)).ceil() as i32;
    // Ordered like the original's std::set<Position> (z, then y, then x).
    let mut positions: Vec<Position> = Vec::new();
    for y in position.y - size..=position.y + size {
        for x in position.x - size..=position.x + size {
            positions.push(Position::new(x, y, position.z));
        }
    }
    let monster_options = MonsterPaintOptions {
        spawn_time: options.spawn_time,
        weight: options.weight,
        auto_create_spawn: false,
        blocking_item_ids: options.blocking_item_ids.clone(),
    };
    for _ in 0..to_spawn {
        let mut target = None;
        while !positions.is_empty() {
            let index = (roll() as usize) % positions.len();
            let candidate = positions.remove(index);
            if map
                .tiles
                .get(&candidate)
                .is_some_and(|tile| tile.ground.is_some())
            {
                target = Some(candidate);
                break;
            }
        }
        if let Some(target) = target {
            // The original picks the monster brush first, then
            // `drawMonster` checks `canDraw` — the name roll is
            // consumed even when the tile refuses the monster.
            let name = monsters[(roll() as usize) % monsters.len()].clone();
            if monster_can_draw(map, target, &monster_options) {
                place_monster(map, target, &name, &monster_options, false);
            }
        }
    }
    builder.finish(map)
}

/// `SpawnMonsterBrush::undraw`: remove the spawn centred on the tile
/// (with its creatures — see the module deviation note).
pub fn undraw_spawn_monster(map: &mut Map, position: Position) -> Action {
    let mut builder = ActionBuilder::new("Erase monster spawn").with_kind(ActionKind::Erase);
    builder.record_map_lists(map);
    map.monster_spawns.retain(|area| area.center != position);
    builder.finish(map)
}

/// `SpawnMonsterBrush` (`spawn_monster_brush.h`): the ticked monster
/// brushes to scatter are set with `setMonsters` before drawing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnMonsterBrush {
    monsters: Vec<String>,
}

impl SpawnMonsterBrush {
    pub const NAME: &'static str = "SpawnMonster Brush";
    pub const LOOK_ID: i32 = 0;
    pub const CAN_DRAG: bool = true;
    pub const CAN_SMEAR: bool = false;
    pub const ONE_SIZE_FITS_ALL: bool = true;

    /// `setMonsters`.
    pub fn set_monsters(&mut self, monsters: Vec<String>) {
        self.monsters = monsters;
    }

    pub fn monsters(&self) -> &[String] {
        &self.monsters
    }

    pub fn can_draw(&self, map: &Map, position: Position) -> bool {
        spawn_monster_can_draw(map, position)
    }

    /// `draw` with the brush size as `size` (minimum 1).
    pub fn draw(
        &self,
        map: &mut Map,
        position: Position,
        size: i32,
        options: &SpawnMonsterOptions,
        roll: &mut dyn FnMut() -> u32,
    ) -> Action {
        paint_spawn_monster(map, position, size, &self.monsters, options, roll)
    }

    pub fn undraw(&self, map: &mut Map, position: Position) -> Action {
        undraw_spawn_monster(map, position)
    }
}

/// `SpawnNpcBrush::canDraw`: ground and no NPC spawn marker yet.
pub fn spawn_npc_can_draw(map: &Map, position: Position) -> bool {
    map.tiles
        .get(&position)
        .is_some_and(|tile| tile.ground.is_some())
        && !map.npc_spawns.iter().any(|area| area.center == position)
}

/// `SpawnNpcBrush::draw`: create an NPC spawn of `size` (minimum 1).
pub fn paint_spawn_npc(map: &mut Map, position: Position, size: i32) -> Action {
    let mut builder = ActionBuilder::new("Place NPC spawn");
    if spawn_npc_can_draw(map, position) {
        builder.record_map_lists(map);
        map.npc_spawns.push(SpawnArea {
            center: position,
            radius: size.max(1),
            creatures: Vec::new(),
            ..Default::default()
        });
    }
    builder.finish(map)
}

/// `SpawnNpcBrush::undraw`: remove the NPC spawn centred on the tile.
pub fn undraw_spawn_npc(map: &mut Map, position: Position) -> Action {
    let mut builder = ActionBuilder::new("Erase NPC spawn");
    builder.record_map_lists(map);
    map.npc_spawns.retain(|area| area.center != position);
    builder.finish(map)
}

/// `SpawnNpcBrush` (`spawn_npc_brush.h`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpawnNpcBrush;

impl SpawnNpcBrush {
    pub const NAME: &'static str = "Spawn Npc Brush";
    pub const LOOK_ID: i32 = 0;
    pub const CAN_DRAG: bool = true;
    pub const CAN_SMEAR: bool = false;
    pub const ONE_SIZE_FITS_ALL: bool = true;

    pub fn can_draw(&self, map: &Map, position: Position) -> bool {
        spawn_npc_can_draw(map, position)
    }

    /// `draw` with the brush size as `size` (minimum 1).
    pub fn draw(&self, map: &mut Map, position: Position, size: i32) -> Action {
        paint_spawn_npc(map, position, size)
    }

    pub fn undraw(&self, map: &mut Map, position: Position) -> Action {
        undraw_spawn_npc(map, position)
    }
}

// ---------------------------------------------------------------------------
// House / zone / waypoint palettes (`palette_house`, `palette_zones`,
// `palette_waypoints`, `house.cpp`, `zones.cpp`, `waypoints.cpp`).
// None of these is an undoable action in the original.

/// `House::getDescription`: the house list label.
pub fn house_description(house: &House) -> String {
    house.description()
}

/// Houses shown for a town choice: that town's houses, or for
/// "No Town" (`None`) the houses whose town does not exist
/// (`SelectTown`). `SelectTown` appends in `HouseMap` (id) order
/// and `SortableListBox::Sort` is a stable insertion sort by
/// `wxString::CmpNoCase`, so the list is id order stably sorted
/// by case-insensitive description.
pub fn houses_for_town(map: &Map, town_id: Option<u32>) -> Vec<House> {
    let mut houses: Vec<House> = map
        .houses
        .iter()
        .filter(|house| match town_id {
            Some(id) => house.town_id == id,
            None => !map.towns.iter().any(|town| town.id == house.town_id),
        })
        .cloned()
        .collect();
    houses.sort_by_key(|house| house.id);
    houses.sort_by_key(|house| house_description(house).to_lowercase());
    houses
}

/// The town choice entries `OnUpdate` builds: towns in `TownMap`
/// (id) order, then "No Town" (`None`) last.
pub fn house_palette_town_choices(map: &Map) -> Vec<Option<u32>> {
    let mut town_ids: Vec<u32> = map.towns.iter().map(|town| town.id).collect();
    town_ids.sort_unstable();
    town_ids
        .into_iter()
        .map(Some)
        .chain(std::iter::once(None))
        .collect()
}

/// How many other houses already carry `name`: `EditHouseDialog`
/// asks its duplicate-name warning once per such house, in
/// `HouseMap` order, and a single "No" aborts the edit.
pub fn house_name_duplicate_count(map: &Map, house_id: u32, name: &str) -> usize {
    map.houses
        .iter()
        .filter(|house| house.name == name && house.id != house_id)
        .count()
}

/// `OnClickAddHouse`: a new house in the chosen town (the button is
/// disabled for "No Town"), named `Unnamed House #<id>`. The id is
/// `Houses::getEmptyID` (`++max_house_id`), so removing the highest
/// house does not make its id available again.
pub fn add_house(map: &mut Map, town_id: u32) -> u32 {
    let id = map.get_empty_house_id();
    map.add_house(House {
        id,
        name: format!("Unnamed House #{id}"),
        town_id,
        ..House::default()
    });
    id
}

/// `EditHouseDialog` fields. The id field is disabled in the dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HouseEdit {
    pub name: String,
    pub rent: i64,
    pub client_id: i64,
    pub beds: i64,
    pub guildhall: bool,
}

/// `EditHouseDialog::OnClickOK` validation, in the original order.
/// `warn_duplicate` is `WARN_FOR_DUPLICATE_ID`; when it fires and
/// `duplicate_confirmed` is false the error is the warning text and
/// nothing is applied (the dialog stays open for a yes/no answer).
pub fn edit_house(
    map: &mut Map,
    house_id: u32,
    edit: &HouseEdit,
    warn_duplicate: bool,
    duplicate_confirmed: bool,
) -> Result<(), String> {
    if edit.rent < 0 {
        return Err("House rent cannot be less than 0.".to_owned());
    }
    if edit.beds < 0 {
        return Err("House beds cannot be less than 0.".to_owned());
    }
    if edit.name.is_empty() {
        return Err("House name cannot be nil.".to_owned());
    }
    if warn_duplicate
        && !duplicate_confirmed
        && map
            .houses
            .iter()
            .any(|house| house.name == edit.name && house.id != house_id)
    {
        return Err(
            "This house name is already in use, are you sure you want to continue?".to_owned(),
        );
    }
    let Some(house) = map.houses.iter_mut().find(|house| house.id == house_id) else {
        return Err(format!("House #{house_id} no longer exists."));
    };
    house.name = edit.name.clone();
    house.rent = edit.rent as i32;
    house.client_id = edit.client_id as u32;
    house.beds = edit.beds as u32;
    house.guildhall = edit.guildhall;
    Ok(())
}

/// `OnClickRemoveHouse` + `Houses::removeHouse`/`House::clean`: the
/// house record goes and its tiles lose their house (the exit marker
/// is derived from the record, so it goes with it).
pub fn remove_house(map: &mut Map, house_id: u32) -> bool {
    let before = map.houses.len();
    map.houses.retain(|house| house.id != house_id);
    if map.houses.len() == before {
        return false;
    }
    for tile in map.tiles.values_mut() {
        if tile.house_id == Some(house_id) {
            tile.house_id = None;
        }
    }
    true
}

/// House list double-click target: the exit when valid, else the
/// first house tile (`OnListBoxDoubleClick`; tile order here is
/// position order, the original's is insertion order).
pub fn house_goto_position(map: &Map, house_id: u32) -> Option<Position> {
    let house = map.houses.iter().find(|house| house.id == house_id)?;
    if house.exit.is_valid() {
        return Some(house.exit);
    }
    map.tiles
        .iter()
        .find(|(_, tile)| tile.house_id == Some(house_id))
        .map(|(position, _)| *position)
}

/// Which brush `HousePalettePanel::GetSelectedBrush` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HousePaletteBrush {
    /// `g_gui.house_brush` pointed at this house id.
    House(u32),
    /// `g_gui.house_exit_brush` pointed at this house id.
    Exit(u32),
}

/// The brush kinds `HousePalettePanel::SelectBrush` distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HousePaletteSelectBrush {
    /// A null brush: always false.
    None,
    /// A `HouseBrush` carrying this house id (`getHouseID`).
    House(u32),
    /// A spawn-monster brush: selects the exit toggle, still false.
    SpawnMonster,
    /// A spawn-NPC brush: selects the exit toggle, still false.
    SpawnNpc,
    /// Anything else (including the house-exit brush): false.
    Other,
}

/// Headless `HousePalettePanel` + `EditHouseDialog`
/// (`palette_house.cpp`): town choice, house list, the two brush
/// toggles and the Add/Edit/Remove buttons, with the original's
/// selection quirks. The `g_gui.SelectBrush()`/`RefreshView()`
/// calls at the handlers' tails are the caller's. `SaveHouse` is
/// declared in the header but never defined upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HousePalette {
    /// Town choice entries (`None` = "No Town", always last).
    pub town_choices: Vec<Option<u32>>,
    /// Selected town choice index; `None` is `wxNOT_FOUND`.
    pub town_selection: Option<usize>,
    /// House list rows (house ids) in visible order. Add appends
    /// unsorted at the end; only `SelectTown` and Edit sort.
    pub house_rows: Vec<u32>,
    /// Selected house row; `None` is `wxNOT_FOUND`.
    pub house_selection: Option<usize>,
    /// The "House tiles" toggle value.
    pub house_brush_on: bool,
    /// The "Select Exit" toggle value.
    pub exit_brush_on: bool,
    pub add_enabled: bool,
    pub edit_enabled: bool,
    pub remove_enabled: bool,
    pub house_brush_enabled: bool,
    pub exit_brush_enabled: bool,
    /// `house_list->Enable(true)` runs only in `OnUpdate`'s
    /// has-towns branch; nothing ever disables the list.
    pub house_list_enabled: bool,
    /// `g_gui.house_brush->getHouseID()` (0 = no house).
    pub house_brush_house_id: u32,
    /// `g_gui.house_exit_brush->getHouseID()`; `SetMap` and an
    /// empty selection leave it stale, as upstream.
    pub exit_brush_house_id: u32,
    /// The one-shot layout-fix hack flag (`do_resize_on_display`).
    pub do_resize_on_display: bool,
    /// Pending one-shot layout-fix timer (`fix_size_timer`).
    pub layout_fix_timer_ms: Option<u32>,
    /// Pending one-shot refresh of the *other* palettes
    /// (`refresh_timer.Start(300)`; `OnRefreshTimer` refreshes
    /// every palette except this one's window, then reselects
    /// the front palette's brush — this panel is not rebuilt).
    pub refresh_timer_ms: Option<u32>,
}

impl Default for HousePalette {
    fn default() -> Self {
        // wx controls start enabled, toggles off, lists empty.
        Self {
            town_choices: Vec::new(),
            town_selection: None,
            house_rows: Vec::new(),
            house_selection: None,
            house_brush_on: false,
            exit_brush_on: false,
            add_enabled: true,
            edit_enabled: true,
            remove_enabled: true,
            house_brush_enabled: true,
            exit_brush_enabled: true,
            house_list_enabled: true,
            house_brush_house_id: 0,
            exit_brush_house_id: 0,
            do_resize_on_display: true,
            layout_fix_timer_ms: None,
            refresh_timer_ms: None,
        }
    }
}

impl HousePalette {
    /// Static-box and button labels from the constructor.
    pub const HOUSES_LABEL: &'static str = "Houses";
    pub const BRUSHES_LABEL: &'static str = "Brushes";
    pub const HOUSE_BRUSH_LABEL: &'static str = "House tiles";
    pub const EXIT_BRUSH_LABEL: &'static str = "Select Exit";
    /// Add/Edit/Remove button widths (50/50/70).
    pub const BUTTON_WIDTHS: [i32; 3] = [50, 50, 70];
    /// `EditHouseDialog` title and size (250x160).
    pub const EDIT_DIALOG_TITLE: &'static str = "House";
    pub const EDIT_DIALOG_SIZE: (i32, i32) = (250, 160);
    /// `GetSelectedBrushSize` is always 0.
    pub const SELECTED_BRUSH_SIZE: i32 = 0;
    /// `OnSwitchIn`'s one-shot layout-fix timer delay.
    pub const LAYOUT_FIX_TIMER_MS: u32 = 100;
    /// `OnLayoutFixTimer` grows the palette window by 1px and
    /// shrinks it back.
    pub const LAYOUT_FIX_HEIGHT_DELTAS: [i32; 2] = [1, -1];
    /// Add/Edit/Remove's other-palettes refresh delay.
    pub const REFRESH_TIMER_MS: u32 = 300;

    /// `SetMap`: clears the house brush (not the exit brush),
    /// then `OnUpdate`.
    pub fn set_map(&mut self, map: Option<&Map>) {
        self.house_brush_house_id = 0;
        self.on_update(map);
    }

    /// `OnSwitchIn` beyond the base class: the first display
    /// arms the 100 ms layout-fix timer, later ones do not.
    pub fn on_switch_in(&mut self) -> Option<u32> {
        if self.do_resize_on_display {
            self.layout_fix_timer_ms = Some(Self::LAYOUT_FIX_TIMER_MS);
            self.do_resize_on_display = false;
        }
        self.layout_fix_timer_ms
    }

    /// `SelectFirstBrush` is `SelectHouseBrush`.
    pub fn select_first_brush(&mut self) {
        self.select_house_brush();
    }

    /// `GetCurrentlySelectedHouse` as an id.
    pub fn currently_selected_house_id(&self) -> Option<u32> {
        if self.house_rows.is_empty() {
            return None;
        }
        self.house_selection
            .and_then(|index| self.house_rows.get(index).copied())
    }

    /// `SelectHouseBrush`: house toggle on (exit off) with a
    /// non-empty list, both off without one.
    pub fn select_house_brush(&mut self) {
        if self.house_rows.is_empty() {
            self.house_brush_on = false;
            self.exit_brush_on = false;
        } else {
            self.house_brush_on = true;
            self.exit_brush_on = false;
        }
    }

    /// `SelectExitBrush`: exit toggle on (house off), but only
    /// with a non-empty list — an empty list leaves both toggles
    /// untouched (unlike `SelectHouseBrush`).
    pub fn select_exit_brush(&mut self) {
        if !self.house_rows.is_empty() {
            self.house_brush_on = false;
            self.exit_brush_on = true;
        }
    }

    /// `GetSelectedBrush`: the exit toggle wins over the house
    /// toggle. Exit keeps its stale house when nothing is
    /// selected; house is pointed at the selection (or cleared).
    /// A brush whose house id is 0 yields `None`.
    pub fn get_selected_brush(&mut self) -> Option<HousePaletteBrush> {
        if self.exit_brush_on {
            if let Some(id) = self.currently_selected_house_id() {
                self.exit_brush_house_id = id;
            }
            (self.exit_brush_house_id != 0)
                .then_some(HousePaletteBrush::Exit(self.exit_brush_house_id))
        } else if self.house_brush_on {
            self.house_brush_house_id = self.currently_selected_house_id().unwrap_or(0);
            (self.house_brush_house_id != 0)
                .then_some(HousePaletteBrush::House(self.house_brush_house_id))
        } else {
            None
        }
    }

    /// `SelectBrush`: a house brush whose house exists selects
    /// the first town entry that is "No Town" or the house's
    /// town (No Town is last, so a real town wins; a house whose
    /// town is gone lands on No Town), then the house row when
    /// listed — true either way. Spawn brushes flip to the exit
    /// toggle and still return false.
    pub fn select_brush(&mut self, map: Option<&Map>, brush: HousePaletteSelectBrush) -> bool {
        match brush {
            HousePaletteSelectBrush::House(house_id) => {
                let Some(map) = map else { return false };
                let Some(house) = map.houses.iter().find(|house| house.id == house_id) else {
                    return false;
                };
                let town_id = house.town_id;
                for (index, entry) in self.town_choices.clone().iter().enumerate() {
                    if entry.is_none() || *entry == Some(town_id) {
                        self.select_town(Some(map), index);
                        if let Some(row) = self.house_rows.iter().position(|id| *id == house_id) {
                            self.select_house(row);
                        }
                        return true;
                    }
                }
                false
            }
            HousePaletteSelectBrush::SpawnMonster | HousePaletteSelectBrush::SpawnNpc => {
                self.select_exit_brush();
                false
            }
            HousePaletteSelectBrush::None | HousePaletteSelectBrush::Other => false,
        }
    }

    /// `SelectTown`: rebuild the house list for the entry (No
    /// Town lists houses whose town does not exist), select the
    /// first house, enable Add only for a real town. Without a
    /// map or entries only Add is disabled. An out-of-range
    /// index (reachable from `OnUpdate`'s `<=` quirk) reads as
    /// No Town with no choice selection, where wx would read
    /// past the choice.
    pub fn select_town(&mut self, map: Option<&Map>, index: usize) {
        let Some(map) = map.filter(|_| !self.town_choices.is_empty()) else {
            self.add_enabled = false;
            return;
        };
        let entry = self.town_choices.get(index).copied();
        let what_town = entry.flatten();
        self.house_rows = houses_for_town(map, what_town)
            .iter()
            .map(|house| house.id)
            .collect();
        self.select_house(0);
        self.town_selection = entry.map(|_| index);
        self.add_enabled = what_town.is_some();
    }

    /// `SelectHouse`: with rows, enable Edit/Remove/both brush
    /// buttons and select the row; without, disable them. Either
    /// way `SelectHouseBrush` runs (twice upstream), so picking
    /// a house always flips back to the house brush.
    pub fn select_house(&mut self, index: usize) {
        if self.house_rows.is_empty() {
            self.edit_enabled = false;
            self.remove_enabled = false;
            self.exit_brush_enabled = false;
            self.house_brush_enabled = false;
            self.house_selection = None;
        } else {
            self.edit_enabled = true;
            self.remove_enabled = true;
            self.exit_brush_enabled = true;
            self.house_brush_enabled = true;
            self.house_selection = (index < self.house_rows.len()).then_some(index);
        }
        self.select_house_brush();
    }

    /// `OnUpdate`: rebuild the town choice (towns in id order +
    /// No Town) preserving the old choice *index* — `<= 0`
    /// picks the first entry, an index past the new count picks
    /// one before it, and an index equal to the count is passed
    /// through out of range. Without towns, everything is
    /// disabled and cleared first, then `SelectTown(0)` may
    /// re-enable Edit/Remove/brushes for townless houses. No
    /// map clears both lists and leaves buttons/toggles alone.
    pub fn on_update(&mut self, map: Option<&Map>) {
        let old_town_selection = self.town_selection.map_or(-1, |index| index as i64);
        self.town_choices.clear();
        self.town_selection = None;
        self.house_rows.clear();
        self.house_selection = None;
        let Some(map) = map else { return };
        if map.towns.is_empty() {
            self.town_choices = vec![None];
            self.exit_brush_enabled = false;
            self.exit_brush_on = false;
            self.house_brush_enabled = false;
            self.house_brush_on = false;
            self.add_enabled = false;
            self.edit_enabled = false;
            self.remove_enabled = false;
            self.select_town(Some(map), 0);
        } else {
            self.town_choices = house_palette_town_choices(map);
            if old_town_selection <= 0 {
                self.select_town(Some(map), 0);
            } else if (old_town_selection as usize) <= self.town_choices.len() {
                self.select_town(Some(map), old_town_selection as usize);
            } else {
                self.select_town(Some(map), old_town_selection as usize - 1);
            }
            self.house_list_enabled = true;
        }
    }

    /// `OnTownChange` (the caller then reselects the brush).
    pub fn on_town_change(&mut self, map: Option<&Map>, index: usize) {
        self.select_town(map, index);
    }

    /// `OnListBoxChange` (the caller then reselects the brush).
    pub fn on_list_box_change(&mut self, index: usize) {
        self.select_house(index);
    }

    /// `OnListBoxDoubleClick`: centre on the exit, else the
    /// first house tile; selection and toggles are untouched.
    pub fn on_list_box_double_click(&self, map: &Map, house_id: u32) -> Option<Position> {
        house_goto_position(map, house_id)
    }

    /// `OnClickHouseBrushButton`.
    pub fn on_click_house_brush_button(&mut self) {
        self.select_house_brush();
    }

    /// `OnClickSelectExitButton`.
    pub fn on_click_select_exit_button(&mut self) {
        self.select_exit_brush();
    }

    /// `OnClickAddHouse`: create the house in the chosen town,
    /// append its row *unsorted* at the end of the list, select
    /// the first row with its description (`FindString`), and
    /// arm the other-palettes refresh. No Town (Add disabled
    /// there; upstream dereferences the null town) is a no-op.
    pub fn on_click_add(&mut self, map: &mut Map) -> Option<u32> {
        let town_id = self
            .town_selection
            .and_then(|index| self.town_choices.get(index).copied().flatten())?;
        let id = add_house(map, town_id);
        self.house_rows.push(id);
        let description = map
            .houses
            .iter()
            .find(|house| house.id == id)
            .map(house_description)
            .unwrap_or_default();
        let index = self
            .house_rows
            .iter()
            .position(|row| {
                map.houses
                    .iter()
                    .find(|house| house.id == *row)
                    .is_some_and(|house| {
                        house_description(house).eq_ignore_ascii_case(&description)
                    })
            })
            .unwrap_or(self.house_rows.len() - 1);
        self.select_house(index);
        self.refresh_timer_ms = Some(Self::REFRESH_TIMER_MS);
        Some(id)
    }

    /// `OnClickEditHouse` with the dialog's OK outcome: apply
    /// the edit, re-sort the list (selection follows the house,
    /// as `SortableListBox::DoSort` tracks it) and arm the
    /// refresh. An empty list or no selection (upstream reads
    /// client data at `wxNOT_FOUND`) opens nothing.
    pub fn on_click_edit(
        &mut self,
        map: &mut Map,
        edit: &HouseEdit,
        warn_duplicate: bool,
        duplicate_confirmed: bool,
    ) -> Result<bool, String> {
        if self.house_rows.is_empty() {
            return Ok(false);
        }
        let Some(house_id) = self.currently_selected_house_id() else {
            return Ok(false);
        };
        edit_house(map, house_id, edit, warn_duplicate, duplicate_confirmed)?;
        self.sort_rows(map);
        self.refresh_timer_ms = Some(Self::REFRESH_TIMER_MS);
        Ok(true)
    }

    /// `SortableListBox::Sort` over the current rows: stable,
    /// case-insensitive by description, selection follows.
    fn sort_rows(&mut self, map: &Map) {
        let selected = self.currently_selected_house_id();
        let description = |id: &u32| {
            map.houses
                .iter()
                .find(|house| house.id == *id)
                .map(|house| house_description(house).to_lowercase())
                .unwrap_or_default()
        };
        self.house_rows.sort_by_key(description);
        self.house_selection =
            selected.and_then(|id| self.house_rows.iter().position(|row| *row == id));
    }

    /// `OnClickRemoveHouse`: remove the house (cleaning its
    /// tiles), drop the row, arm the refresh, and select the
    /// row that took its place (or the previous one) *without*
    /// `SelectHouse`, so the brush toggles keep their state.
    /// Removing the last row disables and clears Edit/Remove
    /// and both toggles. No selection is a no-op.
    pub fn on_click_remove(&mut self, map: &mut Map) -> bool {
        let Some(selection) = self.house_selection else {
            return false;
        };
        if selection >= self.house_rows.len() {
            return false;
        }
        let house_id = self.house_rows[selection];
        remove_house(map, house_id);
        self.house_rows.remove(selection);
        self.refresh_timer_ms = Some(Self::REFRESH_TIMER_MS);
        let mut next = selection as i64;
        if self.house_rows.len() as i64 <= next {
            next -= 1;
        }
        if next >= 0 && !self.house_rows.is_empty() {
            self.house_selection = Some(next as usize);
        } else {
            self.house_selection = None;
            self.exit_brush_enabled = false;
            self.exit_brush_on = false;
            self.house_brush_enabled = false;
            self.house_brush_on = false;
            self.edit_enabled = false;
            self.remove_enabled = false;
        }
        true
    }

    /// `OnListBoxClick` (wxMac deselect detection): a deselected
    /// list disables and clears Edit/Remove and both toggles.
    /// Returns whether that happened (the caller reselects).
    pub fn on_list_box_click_deselect(&mut self) -> bool {
        if self.house_selection.is_some() {
            return false;
        }
        self.exit_brush_enabled = false;
        self.exit_brush_on = false;
        self.house_brush_enabled = false;
        self.house_brush_on = false;
        self.edit_enabled = false;
        self.remove_enabled = false;
        true
    }
}

/// `Zones::addZone(name)`: false when the name already exists.
pub fn add_zone(map: &mut Map, name: &str) -> Option<u16> {
    map.add_zone(name)
}

/// `Map::cleanDeletedZones`: strip tile zone ids that no longer
/// exist (the load-bar/dialog part is the caller's).
pub fn clean_deleted_zones(map: &mut Map) {
    map.clean_deleted_zones();
}

/// `OnClickRemoveZone`: remove the zone and clean its tile ids.
pub fn remove_zone(map: &mut Map, name: &str) -> bool {
    if !map.remove_zone(name) {
        return false;
    }
    clean_deleted_zones(map);
    true
}

/// Zone label edit (`OnEditZoneLabel`): an empty name removes the
/// zone (without cleaning tile ids, as in the original), a duplicate
/// name is vetoed with the original status text, and a rename is
/// remove + add — so the zone gets a freshly generated id and tiles
/// painted with the old id keep it until a later clean, exactly as
/// upstream. Returns the zone's id after the edit.
pub fn rename_zone(map: &mut Map, old_name: &str, new_name: &str) -> Result<Option<u16>, String> {
    if new_name.is_empty() {
        map.remove_zone(old_name);
        return Ok(None);
    }
    if new_name == old_name {
        return Ok(map
            .zones
            .iter()
            .find(|zone| zone.name == old_name)
            .map(|zone| zone.id));
    }
    if map.zones.iter().any(|zone| zone.name == new_name) {
        // Vetoed; an unnamed placeholder (the Add flow) is removed.
        if old_name.is_empty() {
            map.remove_zone(old_name);
        }
        return Err("There already is a zone with this name.".to_owned());
    }
    map.remove_zone(old_name);
    Ok(add_zone(map, new_name))
}

/// `Map::getZonePosition`: the first non-empty tile carrying the
/// zone (position order here), for the palette right-click.
pub fn zone_position(map: &Map, zone_id: u16) -> Option<Position> {
    map.tiles
        .iter()
        .find(|(_, tile)| {
            (tile.ground.is_some() || !tile.items.is_empty()) && tile.zones.contains(&zone_id)
        })
        .map(|(position, _)| *position)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `OnClickExportZone`: zones (name order, as the original's
/// `std::map`) with every painted position on a non-empty tile
/// (`Tile::size() != 0`), pugixml-shaped (tab indentation,
/// declaration without encoding, childless elements self-closed).
/// Position order is this model's position order; the original
/// walks its quadtree.
pub fn export_zones_xml(map: &Map) -> String {
    let mut zones: Vec<&Zone> = map.zones.iter().collect();
    zones.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = String::from("<?xml version=\"1.0\"?>\n");
    if zones.is_empty() {
        out.push_str("<zones />\n");
        return out;
    }
    out.push_str("<zones>\n");
    for zone in zones {
        let positions: Vec<Position> = map
            .tiles
            .iter()
            .filter(|(_, tile)| {
                (tile.ground.is_some() || !tile.items.is_empty()) && tile.zones.contains(&zone.id)
            })
            .map(|(position, _)| *position)
            .collect();
        if positions.is_empty() {
            out.push_str(&format!(
                "\t<zone name=\"{}\" id=\"{}\" />\n",
                xml_escape(&zone.name),
                zone.id
            ));
            continue;
        }
        out.push_str(&format!(
            "\t<zone name=\"{}\" id=\"{}\">\n",
            xml_escape(&zone.name),
            zone.id
        ));
        for position in positions {
            out.push_str(&format!(
                "\t\t<position x=\"{}\" y=\"{}\" z=\"{}\" />\n",
                position.x, position.y, position.z
            ));
        }
        out.push_str("\t</zone>\n");
    }
    out.push_str("</zones>\n");
    out
}

/// pugixml attribute lookup is case-sensitive (unlike the generic
/// data-file helpers), as are its element names.
fn exact_attr<'a>(node: &'a rme_data::XmlElement, name: &str) -> Option<&'a str> {
    node.attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// pugixml `as_uint`: leading whitespace/sign/digits prefix,
/// negative wraps, overflow clamps to `u32::MAX`, no digits is 0.
fn pugi_as_uint(value: Option<&str>) -> u32 {
    let value = value.unwrap_or_default().trim_start();
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut result: u64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        if !byte.is_ascii_digit() {
            break;
        }
        any = true;
        result = result
            .saturating_mul(10)
            .saturating_add(u64::from(byte - b'0'));
    }
    if !any {
        return 0;
    }
    let clamped = result.min(u64::from(u32::MAX)) as u32;
    if negative {
        clamped.wrapping_neg()
    } else {
        clamped
    }
}

/// pugixml `as_int`: leading whitespace/sign/digits prefix,
/// overflow clamps to the `i32` range, no digits is 0.
fn pugi_as_int(value: Option<&str>) -> i32 {
    let value = value.unwrap_or_default().trim_start();
    let (sign, digits) = match value.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1i64, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut result: i64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        if !byte.is_ascii_digit() {
            break;
        }
        any = true;
        result = result
            .saturating_mul(10)
            .saturating_add(i64::from(byte - b'0'));
    }
    if any {
        (sign * result).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    } else {
        0
    }
}

/// `OnClickImportZone`: the document's `zones` child (exact,
/// case-sensitive pugixml names) contributes zones whose name and
/// id are both new (ids above the model's u16 are skipped — the
/// original registers u32 ids that OTBM truncates on save), their
/// positions paint onto tiles with ground (`Tile::addZone` ignores
/// id 0), and the imported count plus per-position warnings come
/// back. Invalid XML is the original error text; a document
/// without a `zones` root imports nothing, successfully.
pub fn import_zones_xml(map: &mut Map, bytes: &[u8]) -> Result<(usize, Vec<String>), String> {
    let root = rme_data::parse_xml(bytes)
        .map_err(|_| "Failed to import zones: Invalid XML format.".to_owned())?;
    let mut imported = 0usize;
    let mut warnings = Vec::new();
    if root.name != "zones" {
        return Ok((0, warnings));
    }
    for zone_node in root.children.iter().filter(|child| child.name == "zone") {
        let name = exact_attr(zone_node, "name").unwrap_or_default().to_owned();
        let id = pugi_as_uint(exact_attr(zone_node, "id"));
        if id > u32::from(u16::MAX)
            || map.zones.iter().any(|zone| zone.name == name)
            || map.zones.iter().any(|zone| u32::from(zone.id) == id)
        {
            continue;
        }
        if !map.add_zone_with_id(&name, id as u16) {
            continue;
        }
        imported += 1;
        for pos_node in zone_node
            .children
            .iter()
            .filter(|child| child.name == "position")
        {
            let position = Position::new(
                pugi_as_int(exact_attr(pos_node, "x")),
                pugi_as_int(exact_attr(pos_node, "y")),
                pugi_as_int(exact_attr(pos_node, "z")),
            );
            match map.tiles.get_mut(&position) {
                Some(tile) if tile.ground.is_some() => {
                    if id != 0 {
                        tile.zones.insert(id as u16);
                    }
                }
                _ => warnings.push(format!(
                    "Warning: Invalid tile at ({},{},{}) for zone '{}'.",
                    position.x, position.y, position.z, name
                )),
            }
        }
    }
    Ok((imported, warnings))
}

/// Outcome of `ZonesPalettePanel::OnEditZoneLabel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneLabelEdit {
    /// Edit cancelled: the handler returns before re-enabling
    /// hotkeys, so they stay disabled (original quirk).
    Cancelled,
    /// Empty new name: the zone was removed (tile ids are *not*
    /// cleaned, as in the original) and the palettes refresh
    /// immediately.
    Removed,
    /// The name was not changed.
    Unchanged,
    /// Another zone already has the name: vetoed with the status
    /// text, so `IsAllowed()` is false and hotkeys stay disabled
    /// too; an unnamed placeholder is removed as well.
    VetoedDuplicate,
    /// Renamed by remove + add, so the zone carries a freshly
    /// generated id (tiles painted with the old id keep it until a
    /// later clean); the brush adopts the new id and the other
    /// palettes refresh after 300 ms.
    Renamed { brush_zone: u16 },
}

/// Headless `ZonesPalettePanel` (`palette_zones.cpp`): the list,
/// label-edit and selection semantics the egui panel mirrors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZonePalette {
    /// Label currently being edited (the old name), if any.
    editing: Option<String>,
    /// `g_gui.DisableHotkeys`/`EnableHotkeys` around label edits.
    pub hotkeys_enabled: bool,
    /// Pending one-shot palette refresh (`refresh_timer.Start(300)`).
    pub refresh_timer_ms: Option<u32>,
}

impl Default for ZonePalette {
    fn default() -> Self {
        Self {
            editing: None,
            hotkeys_enabled: true,
            refresh_timer_ms: None,
        }
    }
}

impl ZonePalette {
    pub const NAME: &'static str = "Zone Palette";
    /// `GetSelectedBrushSize` is always 0.
    pub const SELECTED_BRUSH_SIZE: i32 = 0;

    /// `SetMap`: the panel is enabled only with a map of OTBM 3+
    /// (`version.otbm >= MAP_OTBM_3`, raw value 2). `OnUpdate`
    /// additionally disables every control without a map.
    pub fn enabled(map: Option<&Map>) -> bool {
        map.is_some_and(|map| map.otbm_version >= 2)
    }

    /// `SelectFirstBrush` is an empty body and `SelectBrush`
    /// asserts and returns false.
    pub fn select_first_brush(&mut self) {}
    pub fn select_brush(&mut self) -> bool {
        false
    }

    /// `OnUpdate`: rebuilds the list. While a label edit is open,
    /// a zone whose name equals the edit text is removed and its
    /// tile ids cleaned first (the abandoned-edit cleanup — it
    /// fires on whatever existing name the field currently holds).
    pub fn on_update(&mut self, map: &mut Map, edit_text: Option<&str>) -> Vec<String> {
        if let Some(text) = edit_text {
            if map.has_zone_name(text) {
                map.remove_zone(text);
                map.clean_deleted_zones();
            }
        }
        Self::list_names(map)
    }

    /// The visible list order: `OnUpdate` iterates the name-keyed
    /// `std::map` ascending and inserts every row at index 0, so
    /// the list reads descending by name.
    pub fn list_names(map: &Map) -> Vec<String> {
        let mut names: Vec<String> = map.zones.iter().map(|zone| zone.name.clone()).collect();
        names.sort_by(|a, b| b.cmp(a));
        names
    }

    /// `GetSelectedBrush`: points the zone brush at the selected
    /// row's zone, or at zone 0 with no selection or a stale row.
    pub fn selected_brush_zone(&self, map: &Map, selected: Option<&str>) -> u16 {
        selected.map_or(0, |name| map.zone_id(name))
    }

    /// `OnClickZone`: points the brush at the clicked zone.
    pub fn on_click_zone(&self, map: &Map, name: &str) -> Option<u16> {
        map.has_zone_name(name).then(|| map.zone_id(name))
    }

    /// `OnRightClickZone`: points the brush at the zone and centres
    /// the screen on `Map::getZonePosition` — the invalid origin
    /// when no non-empty tile carries it. Returns both.
    pub fn on_right_click_zone(&self, map: &Map, name: &str) -> Option<(u16, Position)> {
        let zone_id = self.on_click_zone(map, name)?;
        Some((zone_id, map.zone_position(zone_id)))
    }

    /// Label currently being edited (the old name), if any.
    pub fn editing_name(&self) -> Option<&str> {
        self.editing.as_deref()
    }

    /// `OnBeginEditZoneLabel`: hotkeys off while typing.
    pub fn on_begin_edit_label(&mut self, old_name: &str) {
        self.editing = Some(old_name.to_owned());
        self.hotkeys_enabled = false;
    }

    /// `OnClickAddZone`: adds an unnamed zone (or reuses the
    /// existing unnamed row) and starts editing its label at the
    /// top of the list. Returns whether the zone was newly added.
    pub fn on_click_add(&mut self, map: &mut Map) -> bool {
        let added = map.add_zone("").is_some();
        self.on_begin_edit_label("");
        added
    }

    /// `OnEditZoneLabel` for the edit started by
    /// [`Self::on_begin_edit_label`]/[`Self::on_click_add`].
    pub fn on_end_edit_label(
        &mut self,
        map: &mut Map,
        new_name: &str,
        cancelled: bool,
    ) -> ZoneLabelEdit {
        let old_name = self.editing.take().unwrap_or_default();
        if cancelled {
            // Returns before `EnableHotkeys` (original quirk).
            return ZoneLabelEdit::Cancelled;
        }
        if new_name.is_empty() {
            map.remove_zone(&old_name);
            self.hotkeys_enabled = true;
            return ZoneLabelEdit::Removed;
        }
        if new_name == old_name {
            self.hotkeys_enabled = true;
            return ZoneLabelEdit::Unchanged;
        }
        if map.has_zone_name(new_name) {
            // Vetoed: `IsAllowed()` stays false, so the handler
            // skips `EnableHotkeys` here as well.
            if old_name.is_empty() {
                map.remove_zone(&old_name);
            }
            return ZoneLabelEdit::VetoedDuplicate;
        }
        map.remove_zone(&old_name);
        let brush_zone = map.add_zone(new_name).unwrap_or(0);
        self.refresh_timer_ms = Some(300);
        self.hotkeys_enabled = true;
        ZoneLabelEdit::Renamed { brush_zone }
    }

    /// `OnClickRemoveZone`: removes the selected zone and cleans
    /// its tile ids, drops the row and starts the 300 ms palette
    /// refresh (the row/timer happen even for a stale name); no
    /// selection is a no-op. Returns whether a zone was removed.
    pub fn on_click_remove(&mut self, map: &mut Map, selected: Option<&str>) -> bool {
        let Some(name) = selected else {
            return false;
        };
        let removed = if map.has_zone_name(name) {
            map.remove_zone(name);
            map.clean_deleted_zones();
            true
        } else {
            false
        };
        self.refresh_timer_ms = Some(300);
        removed
    }
}

/// Waypoint lookup is case-insensitive (`Waypoints::getWaypoint`
/// lowercases the key; the stored name keeps its case).
fn waypoint_index(map: &Map, name: &[u8]) -> Option<usize> {
    let lower = name.to_ascii_lowercase();
    map.waypoints
        .iter()
        .position(|waypoint| waypoint.name.to_ascii_lowercase() == lower)
}

/// Waypoint label edit (`OnEditWaypointLabel`): an empty name
/// removes it, a name another waypoint already has (case-insensitive,
/// so a case-only rename also counts, as upstream) is vetoed with
/// the original status text, otherwise the waypoint keeps its
/// position under the new name.
pub fn rename_waypoint(map: &mut Map, old_name: &[u8], new_name: &[u8]) -> Result<bool, String> {
    if new_name.is_empty() {
        if let Some(index) = waypoint_index(map, old_name) {
            map.waypoints.remove(index);
        }
        return Ok(false);
    }
    let Some(index) = waypoint_index(map, old_name) else {
        return Ok(false);
    };
    if map.waypoints[index].name == new_name {
        return Ok(true);
    }
    if waypoint_index(map, new_name).is_some() {
        return Err("There already is a waypoint with this name.".to_owned());
    }
    map.waypoints[index].name = new_name.to_vec();
    Ok(true)
}

/// `OnClickRemoveWaypoint`.
pub fn remove_waypoint(map: &mut Map, name: &[u8]) -> bool {
    map.remove_waypoint(name)
}

/// `OnClickAddWaypoint` plus its label edit, collapsed: the original
/// inserts an unnamed, positionless (`Position(0, 0, 0)`, invalid)
/// waypoint and immediately edits its label; finishing the edit
/// renames that placeholder in place, still positionless — the
/// waypoint brush places it on the map afterwards. An empty finished
/// name removes the placeholder again, and a duplicate name
/// (case-insensitive) is vetoed with the palette status text and
/// also removes the placeholder (`OnEditWaypointLabel`).
pub fn add_waypoint(map: &mut Map, name: &[u8]) -> Result<(), String> {
    let mut palette = WaypointPalette::default();
    palette.on_click_add(map);
    match palette.on_end_edit_label(map, name, false) {
        WaypointLabelEdit::Renamed { .. } => Ok(()),
        WaypointLabelEdit::Removed => Err("Waypoint name is empty.".to_owned()),
        WaypointLabelEdit::VetoedDuplicate => {
            Err("There already is a waypoint with this name.".to_owned())
        }
        WaypointLabelEdit::Cancelled | WaypointLabelEdit::Unchanged => {
            Err("Waypoint name is empty.".to_owned())
        }
    }
}

/// Outcome of `WaypointPalettePanel::OnEditWaypointLabel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaypointLabelEdit {
    /// Edit cancelled: the handler returns before re-enabling
    /// hotkeys, so they stay disabled (original quirk).
    Cancelled,
    /// Empty new name: the waypoint was removed and the palettes
    /// refresh immediately.
    Removed,
    /// The name was not changed.
    Unchanged,
    /// Another waypoint (case-insensitive, so a case-only rename
    /// counts) already has the name: vetoed with the status text;
    /// an unnamed placeholder is removed as well.
    VetoedDuplicate,
    /// Renamed: a copy under the new name replaces the old record
    /// (creating its tile when the position is valid), the brush
    /// adopts it and the other palettes refresh after 300 ms.
    Renamed { brush_waypoint: Vec<u8> },
}

/// Headless `WaypointPalettePanel` (`palette_waypoints.cpp`): the
/// list, label-edit and selection semantics the egui panel mirrors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaypointPalette {
    /// Label currently being edited (the old name), if any.
    editing: Option<Vec<u8>>,
    /// `g_gui.DisableHotkeys`/`EnableHotkeys` around label edits.
    pub hotkeys_enabled: bool,
    /// Pending one-shot palette refresh (`refresh_timer.Start(300)`).
    pub refresh_timer_ms: Option<u32>,
}

impl Default for WaypointPalette {
    fn default() -> Self {
        Self {
            editing: None,
            hotkeys_enabled: true,
            refresh_timer_ms: None,
        }
    }
}

impl WaypointPalette {
    pub const NAME: &'static str = "Waypoint Palette";
    /// `GetSelectedBrushSize` is always 0.
    pub const SELECTED_BRUSH_SIZE: i32 = 0;

    /// `SetMap`: the panel is enabled only with a map of OTBM 3+
    /// (`version.otbm >= MAP_OTBM_3`, raw value 2).
    pub fn enabled(map: Option<&Map>) -> bool {
        map.is_some_and(|map| map.otbm_version >= 2)
    }

    /// `SelectFirstBrush` is an empty body (the call is commented
    /// out) and `SelectBrush` asserts and returns false.
    pub fn select_first_brush(&mut self) {}
    pub fn select_brush(&mut self) -> bool {
        false
    }

    /// `OnUpdate`: rebuilds the list. The original iterates the
    /// lower-cased-name `std::map` ascending and inserts every row
    /// at index 0, so the visible order is descending by
    /// lower-cased name. While a label edit is open, a waypoint
    /// whose name equals the edit text and whose position is
    /// invalid is removed first (the abandoned-placeholder cleanup).
    pub fn on_update(&mut self, map: &mut Map, edit_text: Option<&[u8]>) -> Vec<Vec<u8>> {
        if let Some(text) = edit_text {
            let abandoned = map
                .waypoint_by_name(text)
                .is_some_and(|waypoint| !waypoint.position.is_valid());
            if abandoned {
                map.remove_waypoint(text);
            }
        }
        Self::list_names(map)
    }

    /// The visible list order (see [`Self::on_update`]).
    pub fn list_names(map: &Map) -> Vec<Vec<u8>> {
        let mut names: Vec<Vec<u8>> = map
            .waypoints
            .iter()
            .map(|waypoint| waypoint.name.clone())
            .collect();
        names.sort_by_key(|name| std::cmp::Reverse(name.to_ascii_lowercase()));
        names
    }

    /// `GetSelectedBrush`: points the waypoint brush at the selected
    /// row's waypoint (or clears it with no selection) and always
    /// returns the brush; here the name the brush adopts.
    pub fn selected_brush_waypoint(&self, map: &Map, selected: Option<&[u8]>) -> Option<Vec<u8>> {
        selected
            .and_then(|name| map.waypoint_by_name(name))
            .map(|waypoint| waypoint.name.clone())
    }

    /// `OnClickWaypoint`: centres the screen on the waypoint (even a
    /// positionless one, whose centre target is the invalid origin)
    /// and points the brush at it. Returns the centre target.
    pub fn on_click_waypoint(&self, map: &Map, name: &[u8]) -> Option<Position> {
        map.waypoint_by_name(name).map(|waypoint| waypoint.position)
    }

    /// Label currently being edited (the old name), if any.
    pub fn editing_name(&self) -> Option<&[u8]> {
        self.editing.as_deref()
    }

    /// `OnBeginEditWaypointLabel`: hotkeys off while typing.
    pub fn on_begin_edit_label(&mut self, old_name: &[u8]) {
        self.editing = Some(old_name.to_vec());
        self.hotkeys_enabled = false;
    }

    /// `OnClickAddWaypoint`: adds an unnamed positionless waypoint
    /// (replacing any previous unnamed placeholder, as
    /// `Waypoints::addWaypoint` removes by name first) and starts
    /// editing its label.
    pub fn on_click_add(&mut self, map: &mut Map) {
        map.add_waypoint(Waypoint {
            name: Vec::new(),
            position: Position::new(0, 0, 0),
            unknown_tail: Vec::new(),
        });
        self.on_begin_edit_label(b"");
    }

    /// `OnEditWaypointLabel` for the edit started by
    /// [`Self::on_begin_edit_label`]/[`Self::on_click_add`].
    pub fn on_end_edit_label(
        &mut self,
        map: &mut Map,
        new_name: &[u8],
        cancelled: bool,
    ) -> WaypointLabelEdit {
        let old_name = self.editing.take().unwrap_or_default();
        if cancelled {
            // Returns before `EnableHotkeys` (original quirk).
            return WaypointLabelEdit::Cancelled;
        }
        let outcome = if new_name.is_empty() {
            map.remove_waypoint(&old_name);
            WaypointLabelEdit::Removed
        } else if waypoint_index(map, &old_name).is_none() || new_name == old_name.as_slice() {
            WaypointLabelEdit::Unchanged
        } else if waypoint_index(map, new_name).is_some() {
            if old_name.is_empty() {
                map.remove_waypoint(&old_name);
            }
            WaypointLabelEdit::VetoedDuplicate
        } else {
            // Copy, remove the old record, re-add under the new name
            // (`addWaypoint` creates the tile for a valid position).
            let mut renamed = map.waypoints[waypoint_index(map, &old_name).unwrap()].clone();
            renamed.name = new_name.to_vec();
            map.remove_waypoint(&old_name);
            map.add_waypoint(renamed);
            self.refresh_timer_ms = Some(300);
            WaypointLabelEdit::Renamed {
                brush_waypoint: new_name.to_vec(),
            }
        };
        self.hotkeys_enabled = true;
        outcome
    }

    /// `OnClickRemoveWaypoint`: removes the selected waypoint and
    /// starts the 300 ms palette refresh; no selection is a no-op.
    pub fn on_click_remove(&mut self, map: &mut Map, selected: Option<&[u8]>) -> bool {
        let Some(name) = selected else {
            return false;
        };
        if map.remove_waypoint(name) {
            self.refresh_timer_ms = Some(300);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;
    use rme_core::{Item, Town};

    fn pos(x: i32, y: i32) -> Position {
        Position::new(x, y, 7)
    }

    fn map_with_ground() -> Map {
        let mut map = Map::default();
        for x in 100..110 {
            for y in 100..110 {
                map.tile_mut(pos(x, y)).ground = Some(Item::new(4526));
            }
        }
        map
    }

    #[test]
    fn flag_and_zone_brushes_need_ground() {
        let mut map = map_with_ground();
        map.tile_mut(pos(200, 200)); // tile without ground
        let positions = [pos(100, 100), pos(200, 200), pos(300, 300)];
        paint_flag(&mut map, &positions, TileFlags::NO_PVP);
        assert!(map.tiles[&pos(100, 100)].flags.contains(TileFlags::NO_PVP));
        assert!(map.tiles[&pos(200, 200)].flags.is_empty());
        assert!(!map.tiles.contains_key(&pos(300, 300)));

        paint_zone(&mut map, &positions, 5);
        assert!(map.tiles[&pos(100, 100)].zones.contains(&5));
        assert!(map.tiles[&pos(200, 200)].zones.is_empty());
        // Zone 0 is "no zone selected": canDraw fails everywhere,
        // and painting with it changes nothing.
        assert!(!zone_can_draw(&map, pos(101, 101), 0));
        paint_zone(&mut map, &[pos(101, 101)], 0);
        assert!(map.tiles[&pos(101, 101)].zones.is_empty());
        // Undraw has no ground requirement in the original.
        map.tile_mut(pos(200, 200)).zones.insert(5);
        undraw_zone(&mut map, &[pos(200, 200)], 5);
        assert!(map.tiles[&pos(200, 200)].zones.is_empty());
        undraw_zone(&mut map, &[pos(100, 100)], 5);
        assert!(map.tiles[&pos(100, 100)].zones.is_empty());
        undraw_flag(&mut map, &[pos(100, 100)], TileFlags::NO_PVP);
        assert!(map.tiles[&pos(100, 100)].flags.is_empty());
    }

    #[test]
    fn house_brush_assigns_door_ids_and_undraw_clears() {
        let mut map = map_with_ground();
        // Two doors on adjacent tiles, a loose item and a fixed item.
        map.tile_mut(pos(100, 100)).items.push(Item::new(6251));
        map.tile_mut(pos(101, 100)).items.push(Item::new(6251));
        map.tile_mut(pos(100, 100)).items.push(Item::new(1988));
        map.tile_mut(pos(100, 100)).items.push(Item::new(1497));
        let mut options = HousePaintOptions::with_settings_defaults();
        options.remove_loose_items = true;
        options.door_item_ids.insert(6251);
        options.not_moveable_item_ids.insert(1497);
        options.not_moveable_item_ids.insert(6251);

        let mut history = History::new();
        history.push(paint_house(
            &mut map,
            &[pos(100, 100), pos(101, 100)],
            7,
            &options,
        ));
        let first = &map.tiles[&pos(100, 100)];
        assert_eq!(first.house_id, Some(7));
        assert!(first.flags.contains(TileFlags::PROTECTION_ZONE));
        // Loose item removed, door + fixed item kept, door id 1.
        assert_eq!(first.items.len(), 2);
        assert_eq!(door_id(&first.items[0]), 1);
        assert_eq!(door_id(&map.tiles[&pos(101, 100)].items[0]), 2);

        // Repainting the same house keeps door ids.
        paint_house(&mut map, &[pos(100, 100)], 7, &options);
        assert_eq!(door_id(&map.tiles[&pos(100, 100)].items[0]), 1);
        // Moving the tile to another house reassigns from scratch.
        paint_house(&mut map, &[pos(100, 100)], 8, &options);
        assert_eq!(door_id(&map.tiles[&pos(100, 100)].items[0]), 1);

        undraw_house(&mut map, &[pos(100, 100)], &options);
        let tile = &map.tiles[&pos(100, 100)];
        assert_eq!(tile.house_id, None);
        assert!(!tile.flags.contains(TileFlags::PROTECTION_ZONE));
        assert_eq!(door_id(&tile.items[0]), 0);

        // Undo of the original stroke restores the pre-paint tiles.
        assert!(history.undo(&mut map).is_some());
        assert_eq!(map.tiles[&pos(101, 100)].house_id, None);
    }

    #[test]
    fn house_exit_and_waypoint_move_with_undo() {
        let mut map = map_with_ground();
        map.houses.push(House {
            id: 3,
            name: "Villa".to_owned(),
            exit: pos(100, 100),
            ..House::default()
        });
        map.waypoints.push(Waypoint {
            name: b"temple".to_vec(),
            position: pos(100, 100),
            unknown_tail: Vec::new(),
        });
        map.tile_mut(pos(102, 100)).house_id = Some(3);
        map.tile_mut(pos(103, 100)).items.push(Item::new(1497));
        let blocking: HashSet<u16> = [1497].into_iter().collect();

        // House tile and blocking tile refuse the exit.
        assert!(paint_house_exit(&mut map, 3, pos(102, 100), &blocking).is_empty());
        assert!(paint_house_exit(&mut map, 3, pos(103, 100), &blocking).is_empty());
        assert_eq!(map.houses[0].exit, pos(100, 100));

        let mut history = History::new();
        history.push(paint_house_exit(&mut map, 3, pos(104, 100), &blocking));
        history.push(paint_waypoint(&mut map, b"temple", pos(105, 100)));
        assert_eq!(map.houses[0].exit, pos(104, 100));
        assert_eq!(map.waypoints[0].position, pos(105, 100));
        // Same position and unknown waypoint are no-ops.
        assert!(paint_waypoint(&mut map, b"temple", pos(105, 100)).is_empty());
        assert!(paint_waypoint(&mut map, b"nowhere", pos(106, 100)).is_empty());

        assert!(history.undo(&mut map).is_some());
        assert!(history.undo(&mut map).is_some());
        assert_eq!(map.houses[0].exit, pos(100, 100));
        assert_eq!(map.waypoints[0].position, pos(100, 100));
        assert!(history.redo(&mut map).is_some());
        assert_eq!(map.houses[0].exit, pos(104, 100));
    }

    #[test]
    fn monster_and_npc_brushes_auto_create_spawns() {
        let mut map = map_with_ground();
        let monster_options = MonsterPaintOptions::default();
        let mut history = History::new();
        history.push(paint_monster(
            &mut map,
            pos(102, 102),
            "Rat",
            &monster_options,
        ));
        assert_eq!(map.monster_spawns.len(), 1);
        assert_eq!(map.monster_spawns[0].radius, 1);
        assert_eq!(map.monster_spawns[0].creatures.len(), 1);
        assert_eq!(map.monster_spawns[0].creatures[0].weight, Some(100));
        // Same name on the same tile is a duplicate; another name fits
        // into the covering spawn without a new area.
        paint_monster(&mut map, pos(102, 102), "Rat", &monster_options);
        paint_monster(&mut map, pos(103, 102), "Snake", &monster_options);
        assert_eq!(map.monster_spawns.len(), 1);
        assert_eq!(map.monster_spawns[0].creatures.len(), 2);
        assert_eq!(map.monster_spawns[0].creatures[1].x, 1);

        // PZ refuses monsters; without auto-create and without cover
        // nothing is placed.
        map.tile_mut(pos(105, 105))
            .flags
            .insert(TileFlags::PROTECTION_ZONE);
        assert!(!monster_can_draw(&map, pos(105, 105), &monster_options));
        let no_auto = MonsterPaintOptions {
            auto_create_spawn: false,
            ..MonsterPaintOptions::default()
        };
        assert!(paint_monster(&mut map, pos(107, 107), "Rat", &no_auto).is_empty());

        // NPC replaces the NPC on the tile; undraw removes it.
        let npc_options = NpcPaintOptions::default();
        paint_npc(&mut map, pos(102, 105), "Cipfried", &npc_options);
        paint_npc(&mut map, pos(102, 105), "Quentin", &npc_options);
        assert_eq!(map.npc_spawns.len(), 1);
        assert_eq!(map.npc_spawns[0].creatures.len(), 1);
        assert_eq!(map.npc_spawns[0].creatures[0].name, "Quentin");
        undraw_npc(&mut map, pos(102, 105));
        assert!(map.npc_spawns[0].creatures.is_empty());

        // Undo removes the auto-created monster spawn entirely.
        assert!(history.undo(&mut map).is_some());
        assert!(map.monster_spawns.is_empty());
    }

    #[test]
    fn spawn_brushes_scatter_and_remove() {
        let mut map = map_with_ground();
        let monsters = vec!["Rat".to_owned(), "Snake".to_owned()];
        let options = SpawnMonsterOptions {
            density_percent: 50,
            ..SpawnMonsterOptions::default()
        };
        // Deterministic roll: always the first remaining position and
        // the first monster.
        let mut roll = || 0;
        let mut history = History::new();
        history.push(paint_spawn_monster(
            &mut map,
            pos(104, 104),
            2,
            &monsters,
            &options,
            &mut roll,
        ));
        assert_eq!(map.monster_spawns.len(), 1);
        let area = &map.monster_spawns[0];
        assert_eq!(area.radius, 2);
        // ceil(25 * 50%) = 13 monsters, all distinct positions.
        assert_eq!(area.creatures.len(), 13);
        let mut seen = HashSet::new();
        for creature in &area.creatures {
            assert!(seen.insert((creature.x, creature.y)));
            assert_eq!(creature.name, "Rat");
            assert_eq!(creature.z, 7);
        }
        // A second spawn on the same centre is refused.
        assert!(!spawn_monster_can_draw(&map, pos(104, 104)));
        assert!(
            paint_spawn_monster(&mut map, pos(104, 104), 2, &monsters, &options, &mut roll)
                .is_empty()
        );

        // NPC spawn brush: ground + no marker, size clamped to >= 1.
        paint_spawn_npc(&mut map, pos(104, 104), 0);
        assert_eq!(map.npc_spawns[0].radius, 1);
        assert!(!spawn_npc_can_draw(&map, pos(104, 104)));
        undraw_spawn_npc(&mut map, pos(104, 104));
        assert!(map.npc_spawns.is_empty());

        undraw_spawn_monster(&mut map, pos(104, 104));
        assert!(map.monster_spawns.is_empty());
        // Undo of the scatter brings the area and creatures back.
        assert!(history.undo(&mut map).is_some());
        assert!(map.monster_spawns.is_empty());
        assert!(history.redo(&mut map).is_some());
        assert_eq!(map.monster_spawns[0].creatures.len(), 13);
    }

    #[test]
    fn creature_brush_identity_null_type_and_quirks() {
        let mut map = map_with_ground();
        let monster_options = MonsterPaintOptions::default();
        let npc_options = NpcPaintOptions::default();

        // Identity: names, look ids, drag/smear/one-size per header.
        let rat = MonsterBrush::new(Some("Rat".to_owned()));
        assert_eq!(rat.name(), "Rat");
        assert_eq!(rat.monster_type(), Some("Rat"));
        assert_eq!(
            (
                MonsterBrush::CAN_DRAG,
                MonsterBrush::CAN_SMEAR,
                MonsterBrush::ONE_SIZE_FITS_ALL,
                MonsterBrush::LOOK_ID
            ),
            (false, true, true, 0)
        );
        let cipfried = NpcBrush::new(Some("Cipfried".to_owned()));
        assert_eq!(cipfried.name(), "Cipfried");
        assert_eq!(
            (
                NpcBrush::CAN_DRAG,
                NpcBrush::CAN_SMEAR,
                NpcBrush::ONE_SIZE_FITS_ALL,
                NpcBrush::LOOK_ID
            ),
            (false, true, true, 0)
        );
        assert_eq!(SpawnMonsterBrush::NAME, "SpawnMonster Brush");
        assert_eq!(
            (
                SpawnMonsterBrush::CAN_DRAG,
                SpawnMonsterBrush::CAN_SMEAR,
                SpawnMonsterBrush::ONE_SIZE_FITS_ALL,
                SpawnMonsterBrush::LOOK_ID
            ),
            (true, false, true, 0)
        );
        assert_eq!(SpawnNpcBrush::NAME, "Spawn Npc Brush");
        assert_eq!(
            (
                SpawnNpcBrush::CAN_DRAG,
                SpawnNpcBrush::CAN_SMEAR,
                SpawnNpcBrush::ONE_SIZE_FITS_ALL,
                SpawnNpcBrush::LOOK_ID
            ),
            (true, false, true, 0)
        );
        let mut exit = HouseExitBrush::default();
        assert_eq!(exit.house_id(), 0);
        assert_eq!(HouseExitBrush::NAME, "House Exit Brush");
        assert_eq!(
            (
                HouseExitBrush::CAN_DRAG,
                HouseExitBrush::CAN_SMEAR,
                HouseExitBrush::ONE_SIZE_FITS_ALL,
                HouseExitBrush::LOOK_ID
            ),
            (false, false, true, 0)
        );
        exit.set_house(&House {
            id: 9,
            ..House::default()
        });
        assert_eq!(exit.house_id(), 9);
        assert!(exit.can_draw(&map, pos(101, 101), &HashSet::new()));

        // Null type: fallback name, never draws; NPC undraw still
        // deletes the tile's NPC.
        let no_monster = MonsterBrush::new(None);
        assert_eq!(no_monster.name(), "Monster Brush");
        assert!(!no_monster.can_draw(&map, pos(102, 102), &monster_options));
        assert!(no_monster
            .draw(&mut map, pos(102, 102), &monster_options)
            .is_empty());
        assert!(map.monster_spawns.is_empty());
        cipfried.draw(&mut map, pos(102, 102), &npc_options);
        assert_eq!(map.npc_spawns[0].creatures.len(), 1);
        let no_npc = NpcBrush::new(None);
        assert_eq!(no_npc.name(), "Npc Brush");
        assert!(!no_npc.can_draw(&map, pos(102, 102), &npc_options));
        assert!(no_npc
            .draw(&mut map, pos(103, 103), &npc_options)
            .is_empty());
        no_npc.undraw(&mut map, pos(102, 102));
        assert!(map.npc_spawns[0].creatures.is_empty());

        // draw creates the spawn before the dedupe: a duplicate Rat
        // orphaned outside any covering area still gets a spawn,
        // and no second Rat is placed.
        map.monster_spawns.push(SpawnArea {
            center: pos(90, 90),
            radius: 1,
            creatures: vec![SpawnedCreature {
                name: "Rat".to_owned(),
                x: 12,
                y: 12,
                z: 7,
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        rat.draw(&mut map, pos(102, 102), &monster_options);
        assert_eq!(map.monster_spawns.len(), 2);
        assert_eq!(map.monster_spawns[1].center, pos(102, 102));
        assert!(map.monster_spawns[1].creatures.is_empty());
        // drawMonster alone creates no spawn.
        let snake = MonsterBrush::new(Some("Snake".to_owned()));
        snake.draw_monster(&mut map, pos(108, 108), &monster_options);
        assert_eq!(map.monster_spawns.len(), 2);

        // Spawn brushes through their types; setMonsters feeds the
        // scatter, and the name roll is consumed even when the
        // picked tile refuses the monster (blocking item).
        let mut spawn_brush = SpawnMonsterBrush::default();
        spawn_brush.set_monsters(vec!["Rat".to_owned(), "Snake".to_owned()]);
        assert_eq!(spawn_brush.monsters().len(), 2);
        map.tile_mut(pos(103, 103)).items.push(Item::new(1497));
        let options = SpawnMonsterOptions {
            density_percent: 1,
            blocking_item_ids: [1497].into_iter().collect(),
            ..SpawnMonsterOptions::default()
        };
        let mut rolls = vec![0u32, 1].into_iter();
        let mut roll = move || rolls.next().unwrap_or(0);
        // ceil(9 * 1%) = 1 attempt: first position (103,103) is
        // blocking, so nothing is placed but both rolls are used.
        spawn_brush.draw(&mut map, pos(104, 104), 1, &options, &mut roll);
        let area = map
            .monster_spawns
            .iter()
            .find(|area| area.center == pos(104, 104))
            .unwrap();
        assert!(area.creatures.is_empty());
        assert!(spawn_brush.can_draw(&map, pos(106, 106)));
        assert!(!spawn_brush.can_draw(&map, pos(104, 104)));
        spawn_brush.undraw(&mut map, pos(104, 104));
        assert!(!map.monster_spawns.iter().any(|a| a.center == pos(104, 104)));

        let spawn_npc = SpawnNpcBrush;
        assert!(spawn_npc.can_draw(&map, pos(106, 106)));
        spawn_npc.draw(&mut map, pos(106, 106), 2);
        assert!(!spawn_npc.can_draw(&map, pos(106, 106)));
        spawn_npc.undraw(&mut map, pos(106, 106));
        assert!(spawn_npc.can_draw(&map, pos(106, 106)));
    }

    #[test]
    fn house_palette_add_edit_remove_and_town_filter() {
        let mut map = map_with_ground();
        map.towns.push(Town {
            id: 1,
            name: b"Thais".to_vec(),
            temple: pos(100, 100),
            unknown_tail: Vec::new(),
        });
        let first = add_house(&mut map, 1);
        let second = add_house(&mut map, 99); // town does not exist
        assert_eq!((first, second), (1, 2));
        assert_eq!(map.houses[0].name, "Unnamed House #1");
        assert_eq!(houses_for_town(&map, Some(1)).len(), 1);
        assert_eq!(houses_for_town(&map, None)[0].id, second);
        assert_eq!(
            house_description(&map.houses[0]),
            "Unnamed House #1 (ID:1; Rent: 0; Max Beds: 0)"
        );

        // Validation order and duplicate-name warning.
        let bad = HouseEdit {
            rent: -1,
            ..HouseEdit::default()
        };
        assert_eq!(
            edit_house(&mut map, first, &bad, true, false).unwrap_err(),
            "House rent cannot be less than 0."
        );
        let dup = HouseEdit {
            name: "Unnamed House #2".to_owned(),
            rent: 100,
            beds: 2,
            guildhall: true,
            ..HouseEdit::default()
        };
        assert!(edit_house(&mut map, first, &dup, true, false)
            .unwrap_err()
            .contains("already in use"));
        assert_eq!(map.houses[0].rent, 0, "warning applied nothing");
        edit_house(&mut map, first, &dup, true, true).unwrap();
        assert_eq!((map.houses[0].rent, map.houses[0].beds), (100, 2));
        assert!(map.houses[0].guildhall);

        // Goto: exit first, else a house tile; remove cleans tiles.
        map.tile_mut(pos(101, 101)).house_id = Some(first);
        assert_eq!(house_goto_position(&map, first), Some(pos(101, 101)));
        map.houses[0].exit = pos(105, 105);
        assert_eq!(house_goto_position(&map, first), Some(pos(105, 105)));
        assert!(remove_house(&mut map, first));
        assert_eq!(map.tiles[&pos(101, 101)].house_id, None);
        assert!(!remove_house(&mut map, first));

        // getEmptyID never reuses: removing the highest house
        // (id 3) still hands out 4 next (max_house_id counter).
        let third = add_house(&mut map, 1);
        assert_eq!(third, 3);
        assert!(remove_house(&mut map, third));
        assert_eq!(add_house(&mut map, 1), 4);
        assert_eq!(map.max_house_id, 4);
    }

    #[test]
    fn house_palette_panel_semantics() {
        let town = |id: u32, name: &[u8]| Town {
            id,
            name: name.to_vec(),
            temple: pos(100, 100),
            unknown_tail: Vec::new(),
        };
        let mut map = map_with_ground();
        // Towns/houses pushed out of id order: choice and list
        // follow TownMap/HouseMap order, list sorted stably by
        // case-insensitive description.
        map.towns.push(town(2, b"Venore"));
        map.towns.push(town(1, b"Thais"));
        for (id, name, town_id) in [
            (3, "Banana", 1),
            (1, "apple", 1),
            (2, "Cherry", 2),
            (4, "orphan", 99),
        ] {
            map.add_house(House {
                id,
                name: name.to_owned(),
                town_id,
                ..House::default()
            });
        }
        assert_eq!(house_palette_town_choices(&map), [Some(1), Some(2), None]);
        assert_eq!(
            houses_for_town(&map, Some(1))
                .iter()
                .map(|house| house.id)
                .collect::<Vec<_>>(),
            [1, 3],
            "apple before Banana case-insensitively"
        );

        let mut palette = HousePalette::default();
        assert_eq!(palette.on_switch_in(), Some(100));
        assert_eq!(palette.on_switch_in(), Some(100), "timer stays armed");
        palette.layout_fix_timer_ms = None;
        assert_eq!(palette.on_switch_in(), None, "layout fix is one-shot");

        palette.exit_brush_house_id = 42;
        palette.set_map(Some(&map));
        assert_eq!(palette.house_brush_house_id, 0, "SetMap clears house brush");
        assert_eq!(palette.exit_brush_house_id, 42, "exit brush stays stale");
        assert_eq!(palette.town_selection, Some(0));
        assert_eq!(palette.house_rows, [1, 3]);
        assert_eq!(palette.currently_selected_house_id(), Some(1));
        assert!(palette.house_brush_on && !palette.exit_brush_on);
        assert!(palette.add_enabled && palette.edit_enabled && palette.remove_enabled);
        assert_eq!(
            palette.get_selected_brush(),
            Some(HousePaletteBrush::House(1))
        );

        // Picking a house flips back from Select Exit.
        palette.on_click_select_exit_button();
        assert!(palette.exit_brush_on);
        assert_eq!(
            palette.get_selected_brush(),
            Some(HousePaletteBrush::Exit(1))
        );
        palette.on_list_box_change(1);
        assert!(palette.house_brush_on && !palette.exit_brush_on);
        assert_eq!(palette.currently_selected_house_id(), Some(3));

        // Town change selects its first house; No Town lists the
        // orphan and disables Add.
        palette.on_town_change(Some(&map), 1);
        assert_eq!(palette.house_rows, [2]);
        palette.on_town_change(Some(&map), 2);
        assert_eq!(palette.house_rows, [4]);
        assert!(!palette.add_enabled);
        assert_eq!(
            palette.on_click_add(&mut map),
            None,
            "No Town add is a no-op"
        );
        assert_eq!(map.houses.len(), 4);

        // SelectBrush: house in a town, orphan house, unknown
        // house, spawn brushes (exit toggle, false), null/other.
        assert!(palette.select_brush(Some(&map), HousePaletteSelectBrush::House(3)));
        assert_eq!(palette.town_selection, Some(0));
        assert_eq!(palette.currently_selected_house_id(), Some(3));
        assert!(palette.select_brush(Some(&map), HousePaletteSelectBrush::House(4)));
        assert_eq!(palette.town_selection, Some(2), "orphan lands on No Town");
        assert!(!palette.select_brush(Some(&map), HousePaletteSelectBrush::House(77)));
        assert!(!palette.select_brush(None, HousePaletteSelectBrush::House(3)));
        assert!(!palette.select_brush(Some(&map), HousePaletteSelectBrush::None));
        assert!(!palette.select_brush(Some(&map), HousePaletteSelectBrush::Other));
        assert!(!palette.select_brush(Some(&map), HousePaletteSelectBrush::SpawnMonster));
        assert!(palette.exit_brush_on, "spawn brush selects exit toggle");
        palette.select_first_brush();
        assert!(palette.house_brush_on);

        // Add appends unsorted, selects the new house, arms the
        // other-palettes refresh.
        palette.on_town_change(Some(&map), 0);
        let added = palette.on_click_add(&mut map).unwrap();
        assert_eq!(palette.house_rows, [1, 3, added], "appended, not sorted");
        assert_eq!(palette.currently_selected_house_id(), Some(added));
        assert_eq!(palette.refresh_timer_ms, Some(300));
        palette.refresh_timer_ms = None;

        // Edit re-sorts and selection follows the house.
        let edit = HouseEdit {
            name: "aardvark".to_owned(),
            ..HouseEdit::default()
        };
        assert!(palette
            .on_click_edit(&mut map, &edit, false, false)
            .unwrap());
        assert_eq!(palette.house_rows, [added, 1, 3]);
        assert_eq!(palette.currently_selected_house_id(), Some(added));
        assert_eq!(palette.refresh_timer_ms, Some(300));
        palette.refresh_timer_ms = None;

        // Remove selects the next row (then the previous) and
        // keeps the exit toggle; removing the last row clears.
        palette.on_click_select_exit_button();
        assert!(palette.on_click_remove(&mut map));
        assert_eq!(palette.house_rows, [1, 3]);
        assert_eq!(palette.currently_selected_house_id(), Some(1));
        assert!(palette.exit_brush_on, "remove does not SelectHouse");
        palette.house_selection = Some(1);
        assert!(palette.on_click_remove(&mut map));
        assert_eq!(
            palette.currently_selected_house_id(),
            Some(1),
            "previous row"
        );
        assert!(palette.on_click_remove(&mut map));
        assert!(palette.house_rows.is_empty());
        assert_eq!(palette.currently_selected_house_id(), None);
        assert!(!palette.exit_brush_on && !palette.house_brush_on);
        assert!(!palette.edit_enabled && !palette.remove_enabled);
        assert!(!palette.on_click_remove(&mut map), "no selection, no-op");
        // Exit toggle with an empty list leaves toggles untouched;
        // GetSelectedBrush then returns the stale exit house.
        palette.exit_brush_on = true;
        palette.select_exit_brush();
        assert!(palette.exit_brush_on);
        palette.house_selection = None;
        assert_eq!(
            palette.get_selected_brush(),
            Some(HousePaletteBrush::Exit(1)),
            "stale exit house survives an empty selection"
        );
        assert!(palette.on_list_box_click_deselect());
        assert!(!palette.exit_brush_on);

        // OnUpdate preserves the town index; shrinking towns can
        // push it out of range (the `<=` quirk), reading as
        // No Town with no choice selection.
        let mut palette = HousePalette::default();
        palette.set_map(Some(&map));
        palette.on_town_change(Some(&map), 2);
        palette.on_update(Some(&map));
        assert_eq!(palette.town_selection, Some(2), "index preserved");
        map.towns.retain(|town| town.id == 1);
        palette.on_update(Some(&map));
        assert_eq!(palette.town_choices, [Some(1), None]);
        assert_eq!(
            palette.town_selection, None,
            "old index == count, out of range"
        );
        assert_eq!(palette.house_rows, [2, 4], "read as No Town");
        assert!(!palette.add_enabled);

        // No towns: disabled first, then townless houses
        // re-enable Edit/Remove/brushes via SelectTown(0).
        map.towns.clear();
        palette.on_update(Some(&map));
        assert_eq!(palette.town_choices, [None]);
        assert_eq!(palette.house_rows, [2, 4]);
        assert!(palette.edit_enabled && palette.house_brush_enabled);
        assert!(!palette.add_enabled);
        // No map clears lists, leaves buttons/toggles alone.
        palette.on_update(None);
        assert!(palette.town_choices.is_empty() && palette.house_rows.is_empty());
        assert!(palette.edit_enabled, "untouched without a map");
        palette.select_town(None, 0);
        assert!(!palette.add_enabled);

        // Duplicate-name warnings count every other house.
        map.add_house(House {
            id: 9,
            name: "Cherry".to_owned(),
            ..House::default()
        });
        assert_eq!(house_name_duplicate_count(&map, 4, "Cherry"), 2);
        assert_eq!(house_name_duplicate_count(&map, 2, "Cherry"), 1);
    }

    #[test]
    fn zone_and_waypoint_palette_rename_remove_import_export() {
        let mut map = map_with_ground();
        assert_eq!(add_zone(&mut map, "arena"), Some(1));
        assert_eq!(add_zone(&mut map, "arena"), None);
        assert_eq!(add_zone(&mut map, "quest"), Some(2));
        paint_zone(&mut map, &[pos(100, 100), pos(101, 100)], 2);
        assert_eq!(zone_position(&map, 2), Some(pos(100, 100)));

        // Duplicate rename vetoed; empty rename removes without
        // cleaning tile ids; remove cleans them.
        assert_eq!(
            rename_zone(&mut map, "quest", "arena").unwrap_err(),
            "There already is a zone with this name."
        );
        assert_eq!(rename_zone(&mut map, "quest", "boss").unwrap(), Some(2));
        let xml = export_zones_xml(&map);
        assert!(xml.contains("<zone name=\"boss\" id=\"2\">"));
        assert!(xml.contains("<position x=\"100\" y=\"100\" z=\"7\" />"));

        let mut other = map_with_ground();
        let (imported, warnings) = import_zones_xml(&mut other, xml.as_bytes()).unwrap();
        assert_eq!(imported, 2, "both zones new: {warnings:?}");
        assert!(other.tiles[&pos(100, 100)].zones.contains(&2));
        // Re-import: every name/id already exists, nothing is added.
        let (imported, _) = import_zones_xml(&mut other, xml.as_bytes()).unwrap();
        assert_eq!(imported, 0);
        assert!(import_zones_xml(&mut other, b"<zones").is_err());

        assert!(remove_zone(&mut map, "boss"));
        assert!(map.tiles[&pos(100, 100)].zones.is_empty());
        assert_eq!(rename_zone(&mut map, "arena", "").unwrap(), None);
        assert!(map.zones.is_empty());

        // Waypoints: case-insensitive uniqueness, case-only rename
        // counts as a duplicate, empty rename removes.
        add_waypoint(&mut map, b"Temple").unwrap();
        // A fresh waypoint is positionless until the brush places it.
        assert_eq!(map.waypoints[0].position, Position::new(0, 0, 0));
        map.waypoints[0].position = pos(100, 100);
        assert!(add_waypoint(&mut map, b"temple").is_err());
        assert_eq!(map.waypoints.len(), 1, "placeholder removed on veto");
        assert!(rename_waypoint(&mut map, b"Temple", b"TEMPLE").is_err());
        assert!(rename_waypoint(&mut map, b"temple", b"Depot").unwrap());
        assert_eq!(map.waypoints[0].name, b"Depot");
        assert_eq!(map.waypoints[0].position, pos(100, 100));
        assert!(!rename_waypoint(&mut map, b"Depot", b"").unwrap());
        assert!(map.waypoints.is_empty());
        add_waypoint(&mut map, b"Depot").unwrap();
        assert!(remove_waypoint(&mut map, b"depot"));
    }

    #[test]
    fn zone_palette_panel_semantics() {
        let mut map = map_with_ground();
        map.otbm_version = 1;
        assert!(!ZonePalette::enabled(Some(&map)));
        assert!(!ZonePalette::enabled(None));
        map.otbm_version = 2;
        assert!(ZonePalette::enabled(Some(&map)));
        assert_eq!(ZonePalette::NAME, "Zone Palette");
        assert_eq!(ZonePalette::SELECTED_BRUSH_SIZE, 0);

        for name in ["alpha", "Bravo", "charlie"] {
            add_zone(&mut map, name).unwrap();
        }
        let bravo = map.zone_id("Bravo");
        paint_zone(&mut map, &[pos(100, 100)], bravo);
        let mut palette = ZonePalette::default();
        // Insert-at-0 over the ascending name map: descending,
        // byte order (uppercase before lowercase).
        assert_eq!(
            palette.on_update(&mut map, None),
            vec!["charlie", "alpha", "Bravo"]
        );
        assert_eq!(palette.selected_brush_zone(&map, Some("Bravo")), 2);
        assert_eq!(palette.selected_brush_zone(&map, Some("stale")), 0);
        assert_eq!(palette.selected_brush_zone(&map, None), 0);
        assert_eq!(palette.on_click_zone(&map, "alpha"), Some(1));
        assert_eq!(palette.on_click_zone(&map, "stale"), None);
        // Right-click centres on the first painted tile, or on the
        // invalid origin for an unpainted zone.
        assert_eq!(
            palette.on_right_click_zone(&map, "Bravo"),
            Some((2, pos(100, 100)))
        );
        assert_eq!(
            palette.on_right_click_zone(&map, "alpha"),
            Some((1, Position::new(0, 0, 0)))
        );
        assert!(!palette.select_brush());
        palette.select_first_brush();

        // OnUpdate while the edit field holds an existing name
        // removes that zone and cleans its tile ids.
        palette.on_begin_edit_label("Bravo");
        assert_eq!(
            palette.on_update(&mut map, Some("Bravo")),
            vec!["charlie", "alpha"]
        );
        assert!(map.tiles[&pos(100, 100)].zones.is_empty());
        assert_eq!(
            palette.on_end_edit_label(&mut map, "Bravo", true),
            ZoneLabelEdit::Cancelled
        );
        assert!(!palette.hotkeys_enabled, "cancel skips EnableHotkeys");

        // Add edits an unnamed placeholder; a duplicate finish is
        // vetoed, drops the placeholder and leaves hotkeys off.
        assert!(palette.on_click_add(&mut map));
        assert!(!palette.on_click_add(&mut map), "unnamed row reused");
        assert_eq!(
            palette.on_end_edit_label(&mut map, "alpha", false),
            ZoneLabelEdit::VetoedDuplicate
        );
        assert!(!map.has_zone_name(""));
        assert!(!palette.hotkeys_enabled, "veto skips EnableHotkeys");
        // Empty finish removes; a good finish renames by remove+add
        // with a regenerated id and the 300 ms refresh.
        assert!(palette.on_click_add(&mut map));
        assert_eq!(
            palette.on_end_edit_label(&mut map, "", false),
            ZoneLabelEdit::Removed
        );
        assert!(palette.hotkeys_enabled);
        palette.on_begin_edit_label("alpha");
        assert_eq!(
            palette.on_end_edit_label(&mut map, "alpha", false),
            ZoneLabelEdit::Unchanged
        );
        paint_zone(&mut map, &[pos(101, 100)], 1);
        palette.on_begin_edit_label("alpha");
        assert_eq!(
            palette.on_end_edit_label(&mut map, "delta", false),
            ZoneLabelEdit::Renamed { brush_zone: 1 },
            "smallest free id is reused"
        );
        assert_eq!(palette.refresh_timer_ms, Some(300));
        assert!(
            map.tiles[&pos(101, 100)].zones.contains(&1),
            "painted ids are not rewritten by a rename"
        );

        // Remove cleans tile ids and starts the timer; a stale row
        // still starts it; no selection is a no-op.
        palette.refresh_timer_ms = None;
        assert!(!palette.on_click_remove(&mut map, None));
        assert_eq!(palette.refresh_timer_ms, None);
        assert!(!palette.on_click_remove(&mut map, Some("stale")));
        assert_eq!(palette.refresh_timer_ms, Some(300));
        assert!(palette.on_click_remove(&mut map, Some("delta")));
        assert!(map.tiles[&pos(101, 100)].zones.is_empty());

        // Export: childless zones/zones-root self-close, pugixml
        // shape; import: exact names, as_uint/as_int prefixes, id 0
        // registers but paints nothing.
        assert_eq!(
            export_zones_xml(&Map::default()),
            "<?xml version=\"1.0\"?>\n<zones />\n"
        );
        let xml = export_zones_xml(&map);
        assert!(xml.contains("<zone name=\"charlie\" id=\"3\" />"), "{xml}");
        let mut other = map_with_ground();
        let (imported, warnings) = import_zones_xml(
            &mut other,
            b"<zones><zone name=\"zero\" id=\"0\"><position x=\"100\" y=\"100\" z=\"7\" /></zone>              <zone name=\"prefixed\" id=\" 9x\"><position x=\"101abc\" y=\"+100\" z=\" 7\" />              <position x=\"999\" y=\"100\" z=\"7\" /></zone>              <Zone name=\"wrong-case\" id=\"10\" /></zones>",
        )
        .unwrap();
        assert_eq!(imported, 2);
        assert_eq!(warnings.len(), 1);
        assert!(other.has_zone_name("zero"));
        assert!(
            other.tiles[&pos(100, 100)].zones.is_empty(),
            "id 0 paints nothing"
        );
        assert!(other.tiles[&pos(101, 100)].zones.contains(&9));
        let (imported, _) = import_zones_xml(
            &mut other,
            b"<root><zones><zone name=\"nested\" id=\"1\" /></zones></root>",
        )
        .unwrap();
        assert_eq!(imported, 0, "only the document's zones child counts");
    }

    #[test]
    fn waypoint_palette_panel_semantics() {
        let mut map = map_with_ground();
        // Enabled only for OTBM 3+ (raw version 2).
        map.otbm_version = 1;
        assert!(!WaypointPalette::enabled(Some(&map)));
        assert!(!WaypointPalette::enabled(None));
        map.otbm_version = 2;
        assert!(WaypointPalette::enabled(Some(&map)));

        for name in [&b"alpha"[..], b"Bravo", b"charlie"] {
            add_waypoint(&mut map, name).unwrap();
        }
        map.waypoint_by_name_mut(b"Bravo").unwrap().position = pos(100, 100);
        let mut palette = WaypointPalette::default();
        // Insert-at-0 over the ascending lower-cased map: descending.
        assert_eq!(
            palette.on_update(&mut map, None),
            vec![b"charlie".to_vec(), b"Bravo".to_vec(), b"alpha".to_vec()]
        );
        assert_eq!(
            palette.selected_brush_waypoint(&map, Some(b"bravo")),
            Some(b"Bravo".to_vec())
        );
        assert_eq!(palette.selected_brush_waypoint(&map, None), None);
        assert_eq!(
            palette.on_click_waypoint(&map, b"alpha"),
            Some(Position::new(0, 0, 0))
        );
        assert!(!palette.select_brush());
        palette.select_first_brush();

        // Add starts a label edit on an unnamed placeholder; a
        // cancelled edit leaves it (and hotkeys disabled).
        palette.on_click_add(&mut map);
        assert!(!palette.hotkeys_enabled);
        assert!(map.waypoint_by_name(b"").is_some());
        assert_eq!(
            palette.on_end_edit_label(&mut map, b"delta", true),
            WaypointLabelEdit::Cancelled
        );
        assert!(!palette.hotkeys_enabled, "cancel skips EnableHotkeys");
        // OnUpdate with the placeholder named in the edit box cleans
        // the invalid-position record up.
        palette.on_update(&mut map, Some(b""));
        assert!(map.waypoint_by_name(b"").is_none());

        // Duplicate finish vetoes and drops the placeholder; empty
        // finish removes it; a good finish renames positionless.
        palette.on_click_add(&mut map);
        assert_eq!(
            palette.on_end_edit_label(&mut map, b"ALPHA", false),
            WaypointLabelEdit::VetoedDuplicate
        );
        assert!(map.waypoint_by_name(b"").is_none());
        assert!(palette.hotkeys_enabled);
        palette.on_click_add(&mut map);
        assert_eq!(
            palette.on_end_edit_label(&mut map, b"", false),
            WaypointLabelEdit::Removed
        );
        palette.on_click_add(&mut map);
        assert_eq!(
            palette.on_end_edit_label(&mut map, b"delta", false),
            WaypointLabelEdit::Renamed {
                brush_waypoint: b"delta".to_vec()
            }
        );
        assert_eq!(palette.refresh_timer_ms, Some(300));
        assert_eq!(
            map.waypoint_by_name(b"delta").unwrap().position,
            Position::new(0, 0, 0)
        );

        // Rename of a placed waypoint keeps position and tile;
        // case-only rename is a duplicate veto.
        palette.on_begin_edit_label(b"Bravo");
        assert_eq!(
            palette.on_end_edit_label(&mut map, b"bravo", false),
            WaypointLabelEdit::VetoedDuplicate
        );
        palette.on_begin_edit_label(b"Bravo");
        assert!(matches!(
            palette.on_end_edit_label(&mut map, b"Depot", false),
            WaypointLabelEdit::Renamed { .. }
        ));
        assert_eq!(
            map.waypoint_by_name(b"Depot").unwrap().position,
            pos(100, 100)
        );

        assert!(!palette.on_click_remove(&mut map, None));
        palette.refresh_timer_ms = None;
        assert!(palette.on_click_remove(&mut map, Some(b"delta")));
        assert_eq!(palette.refresh_timer_ms, Some(300));
    }
}
