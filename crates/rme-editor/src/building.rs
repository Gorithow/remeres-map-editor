//! Building wall scan + replacement planning, ported from
//! `building_walls.cpp` (the headless core of the replace-building-walls
//! dialog; the dialog itself is `replace_building_walls_window.cpp`).
//!
//! Brush identity is the brush name (the original uses `WallBrush*`).
//! Item classification comes from [`WallBrushes`] (wall piece / door
//! kind / open state / decoration / railing) plus an optional
//! [`ItemDatabase`] for the flags the original reads from `g_items`
//! (blocking, block-missiles, moveable, door type, name, floor change).
//! Without an item database, wall pieces are assumed blocking and
//! missile-blocking (railings excepted) and everything else is assumed
//! passable and moveable; with a database, classification reads the
//! item-type stamps the materials loader wrote (`isWall`,
//! `isBrushDoor`, `isOpen`, `border_alignment`, as `getWallBrush` /
//! `getWallAlignment` do) and unknown ids get the original's dummy
//! type (not a wall, passable, moveable, no name).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use rme_core::{Map, Position, Tile, MAP_MAX_LAYER, MAP_MIN_LAYER};
use rme_data::{DoorKind, ItemDatabase, WallAlignment};

use crate::search::transform_item;
use crate::wall::simplified_alignment;
use crate::{Action, ActionBuilder, ActionKind, WallBrushes};

/// Walled areas bigger than this are outdoors, like a town behind its walls.
const MAX_ROOM_TILES: usize = 1600;
/// A door or a counter into something bigger than this leads out.
const MAX_ROOM_BEHIND_DOOR: usize = 400;
/// Share of matching walls that makes another floor part of the building.
const FLOOR_OVERLAP_PERCENT: usize = 40;
/// Walls that close no room are no building; following them stops here.
const MAX_LOOSE_WALLS: usize = 1600;
/// Maps have stray house tiles in other towns; no house is wider.
const MAX_HOUSE_REACH: i32 = 64;
const GROUND_LAYER: i32 = 7;

/// The visible face of a wall looks south or east, so those go first.
const CARDINAL: [(i32, i32); 4] = [(0, 1), (1, 0), (0, -1), (-1, 0)];
const DIAGONAL: [(i32, i32); 4] = [(1, 1), (-1, 1), (1, -1), (-1, -1)];

/// How far the search for the walls of a building goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BuildingScope {
    Room,
    #[default]
    House,
    Building,
    ConnectedWalls,
}

/// What to do with an opening the new wall style does not have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OpeningAction {
    #[default]
    KeepCurrent,
    UseClosest,
    ReplaceWithWall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildingWall {
    pub position: Position,
    pub brush: String,
    pub alignment: WallAlignment,
    pub item_id: u16,
    pub opening: DoorKind,
    pub open: bool,
    /// Also closes a room that is not part of the building.
    pub shared: bool,
    /// A railing or anything else that stops a walker but not the view.
    pub low: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildingFloor {
    pub z: i32,
    pub walls: Vec<BuildingWall>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuildingScan {
    pub floors: Vec<BuildingFloor>,
    /// The walls and the rooms, which is what the preview keeps lit.
    pub tiles: BTreeSet<Position>,
    pub origin_brush: Option<String>,
    /// False when the walls close no room and the scan fell back to
    /// the connected walls.
    pub enclosed: bool,
    /// The building has no closed room here, so its roof shows where
    /// it ends.
    pub open_to_street: bool,
    /// The house around the wall the scan started from, when it has one.
    pub house: u32,
    pub house_name: String,
    /// Rooms found on each side of the wall the scan started from.
    pub side_count: i32,
    pub side: i32,
    /// Walls of the building that no wall brush knows; these cannot
    /// be replaced.
    pub unknown_walls: usize,
}

impl BuildingScan {
    pub fn is_valid(&self) -> bool {
        self.origin_brush.is_some() && !self.floors.is_empty()
    }

    pub fn wall_count(&self) -> usize {
        self.floors.iter().map(|floor| floor.walls.len()).sum()
    }
}

/// A wall brush that can be offered as a new style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallStyle {
    pub brush: String,
    pub corner_item: u16,
    pub run_item: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallReplacementRequest {
    pub target: String,
    pub floors: BTreeSet<i32>,
    pub sources: BTreeSet<String>,
    pub excluded: BTreeSet<Position>,
    pub include_shared: bool,
    pub replace_railings: bool,
    pub opening_actions: BTreeMap<DoorKind, OpeningAction>,
}

impl Default for WallReplacementRequest {
    /// The header defaults: shared walls and railings included.
    fn default() -> Self {
        Self {
            target: String::new(),
            floors: BTreeSet::new(),
            sources: BTreeSet::new(),
            excluded: BTreeSet::new(),
            include_shared: true,
            replace_railings: true,
            opening_actions: BTreeMap::new(),
        }
    }
}

/// All the openings of one type in a replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpeningGroup {
    pub kind: DoorKind,
    pub count: usize,
    /// The new item, or the current one when the style has no equivalent.
    pub sample_item: u16,
    pub missing: bool,
    pub closest_type: DoorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallChange {
    pub position: Position,
    pub from_item: u16,
    pub to_item: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WallReplacementPlan {
    pub changes: Vec<WallChange>,
    pub openings: Vec<OpeningGroup>,
    /// Why the style cannot be used; no changes when this is set.
    pub problem: Option<String>,
    pub wall_count: usize,
    pub door_count: usize,
    pub window_count: usize,
    pub floor_count: usize,
    pub missing_openings: usize,
    /// The railing of the new style; railings stay when it has none.
    pub railing: Option<String>,
    pub railing_count: usize,
    pub railings_changed: usize,
    pub railing_sample: u16,
}

impl WallReplacementPlan {
    pub fn is_usable(&self) -> bool {
        self.problem.is_none()
    }

    pub fn is_complete(&self) -> bool {
        self.is_usable() && self.missing_openings == 0
    }
}

/// `getOpeningName`.
pub fn opening_name(kind: DoorKind, plural: bool) -> String {
    let name = match kind {
        DoorKind::Archway => "archway",
        DoorKind::Normal => "door",
        DoorKind::Locked => "locked door",
        DoorKind::Quest => "quest door",
        DoorKind::Magic => "magic door",
        DoorKind::Window => "window",
        DoorKind::HatchWindow => "hatch window",
        DoorKind::Undefined => "opening",
    };
    if plural {
        format!("{name}s")
    } else {
        name.to_owned()
    }
}

fn with_neighbours(position: Position) -> Vec<Position> {
    let mut positions = Vec::with_capacity(9);
    for y in -1..=1 {
        for x in -1..=1 {
            positions.push(position.offset(x, y, 0));
        }
    }
    positions
}

/// One structural wall item on a tile, resolved against the brushes.
#[derive(Debug, Clone)]
struct WallHit {
    brush: String,
    alignment: WallAlignment,
    door: Option<(DoorKind, bool)>,
}

#[derive(Debug, Clone, Default)]
struct FloorScan {
    walls: Vec<BuildingWall>,
    rooms: BTreeSet<Position>,
    enclosed: bool,
    open_to_street: bool,
    side_count: i32,
    side: i32,
    unknown_walls: usize,
}

/// The scan/plan engine: wall brushes plus optional item classification.
#[derive(Debug, Clone, Copy)]
pub struct BuildingWalls<'a> {
    walls: &'a WallBrushes,
    items: Option<&'a ItemDatabase>,
}

impl<'a> BuildingWalls<'a> {
    pub fn new(walls: &'a WallBrushes, items: Option<&'a ItemDatabase>) -> Self {
        Self { walls, items }
    }

    // -- item classification (the original's `Item` flag accessors) --

    fn is_blocking(&self, id: u16) -> bool {
        match self.items {
            Some(items) => items.get(id).is_some_and(|item| item.unpassable),
            None => self.walls.is_wall_item(id),
        }
    }

    fn block_missiles(&self, id: u16) -> bool {
        match self.items {
            Some(items) => items.get(id).is_some_and(|item| item.block_missiles),
            None => {
                self.walls.is_wall_item(id)
                    && self
                        .walls
                        .wall_brush_of_item(id)
                        .map_or(true, |brush| !self.walls.is_railing(brush))
            }
        }
    }

    fn is_moveable(&self, id: u16) -> bool {
        match self.items {
            Some(items) => items.get(id).map_or(true, |item| item.moveable),
            // Wall pieces are never moveable in practice; assuming so
            // keeps railings/counters-as-walls furniture-like.
            None => !self.walls.is_wall_item(id),
        }
    }

    fn is_door_type(&self, id: u16) -> bool {
        self.items
            .and_then(|items| items.get(id))
            .is_some_and(|item| item.is_door())
    }

    fn is_floor_change(&self, id: u16) -> bool {
        self.items
            .and_then(|items| items.get(id))
            .is_some_and(|item| item.is_floor_change())
    }

    fn full_name(&self, id: u16) -> String {
        self.items
            .and_then(|items| items.get(id))
            .map(|item| format!("{}{}", item.name, item.editor_suffix))
            .unwrap_or_default()
    }

    fn is_brush_door(&self, id: u16) -> bool {
        match self.items {
            // `ItemType::isBrushDoor`, stamped by the wall loader;
            // an unknown id reads the dummy type.
            Some(items) => items.get(id).is_some_and(|item| item.is_brush_door),
            None => self.walls.door_open_of_item(id).is_some(),
        }
    }

    fn is_loose_archway(&self, id: u16) -> bool {
        let is_wall = match self.items {
            Some(items) => items.get(id).is_some_and(|item| item.is_wall),
            None => self.walls.is_wall_item(id),
        };
        !is_wall && self.full_name(id).to_ascii_lowercase().contains("archway")
    }

    fn find_loose_archway(&self, tile: &Tile) -> Option<u16> {
        tile.items
            .iter()
            .map(|item| item.id)
            .find(|id| self.is_loose_archway(*id))
    }

    /// Pipes and cracks are drawn with wall brushes too, but nothing
    /// stops at them.
    fn structural_wall(&self, id: u16) -> Option<WallHit> {
        let brush = self.walls.wall_brush_of_item(id)?;
        if self.walls.is_decoration(brush) {
            return None;
        }
        // With an item database the stamps decide, as `getWallBrush`
        // (`isWall` + brush) and `getWallAlignment`
        // (`border_alignment`, which a border piece can have claimed
        // before the wall loader overwrote it) do; an id the
        // database does not know is the dummy type, never a wall.
        // Without one, the materials classification stands in.
        let (alignment, door) = match self.items {
            Some(items) => {
                let item = items.get(id).filter(|item| item.is_wall)?;
                let alignment = WallAlignment::ALL
                    .get(usize::from(item.border_alignment))
                    .copied()
                    .unwrap_or_else(|| self.walls.alignment_of_item(id).unwrap_or_default());
                let door = item
                    .is_brush_door
                    .then(|| (self.walls.door_kind_for_brush_item(brush, id), item.is_open));
                (alignment, door)
            }
            None => {
                let door = self
                    .walls
                    .door_open_of_item(id)
                    .map(|open| (self.walls.door_kind_for_brush_item(brush, id), open));
                (self.walls.alignment_of_item(id).unwrap_or_default(), door)
            }
        };
        if !self.is_blocking(id) && door.is_none() {
            return None;
        }
        Some(WallHit {
            brush: brush.to_owned(),
            alignment,
            door,
        })
    }

    /// A full wall comes first; a railing on the same tile is not what
    /// a click on that wall means.
    fn find_structural_wall(&self, tile: &Tile) -> Option<WallHit> {
        let mut found = None;
        for item in &tile.items {
            if let Some(hit) = self.structural_wall(item.id) {
                if self.block_missiles(item.id) {
                    return Some(hit);
                }
                if found.is_none() {
                    found = Some(hit);
                }
            }
        }
        found
    }

    /// Rooms end at anything that cannot be crossed or moved away.
    /// Item flags decide this instead of wall brushes because maps are
    /// full of walls and windows that no brush knows.
    fn is_room_limit(&self, tile: Option<&Tile>) -> bool {
        let Some(tile) = tile else {
            return false;
        };
        if let Some(ground) = &tile.ground {
            if self.is_blocking(ground.id) && self.block_missiles(ground.id) {
                return true;
            }
        }
        tile.items.iter().any(|item| {
            self.structural_wall(item.id).is_some()
                || self.is_door_type(item.id)
                || (self.is_blocking(item.id) && !self.is_moveable(item.id))
                || self.is_loose_archway(item.id)
        })
    }

    /// Counters, lockers and railings stop a walker but not the view,
    /// so they stand inside rooms.
    fn is_furniture(&self, tile: Option<&Tile>) -> bool {
        let Some(tile) = tile else {
            return false;
        };
        if tile
            .ground
            .as_ref()
            .is_some_and(|ground| self.is_blocking(ground.id))
        {
            return false;
        }
        let mut blocks = false;
        for item in &tile.items {
            if self.is_door_type(item.id)
                || self.is_brush_door(item.id)
                || self.is_loose_archway(item.id)
                || self.block_missiles(item.id)
            {
                return false;
            }
            blocks = blocks || (self.is_blocking(item.id) && !self.is_moveable(item.id));
        }
        blocks
    }

    fn has_solid_wall(&self, tile: Option<&Tile>) -> bool {
        tile.is_some_and(|tile| {
            tile.items.iter().any(|item| {
                self.structural_wall(item.id).is_some()
                    && (self.block_missiles(item.id) || self.is_brush_door(item.id))
            })
        })
    }

    /// Something that blocks walkers between two walls is a window
    /// that no brush knows.
    fn is_in_wall_line(&self, map: &Map, position: Position) -> bool {
        let solid_at =
            |x: i32, y: i32| self.has_solid_wall(map.tiles.get(&position.offset(x, y, 0)));
        (solid_at(-1, 0) && solid_at(1, 0)) || (solid_at(0, -1) && solid_at(0, 1))
    }

    fn is_doorway(&self, tile: Option<&Tile>) -> bool {
        let Some(tile) = tile else {
            return false;
        };
        if self.find_loose_archway(tile).is_some() {
            return true;
        }
        for item in &tile.items {
            // Some windows are named after their wall, so the brush
            // knows better than the name.
            if self.is_brush_door(item.id) {
                if let Some(brush) = self.walls.wall_brush_of_item(item.id) {
                    let kind = self.walls.door_kind_for_brush_item(brush, item.id);
                    return !kind.is_window();
                }
            }
            if self.is_door_type(item.id) {
                return !self
                    .full_name(item.id)
                    .to_ascii_lowercase()
                    .contains("window");
            }
        }
        false
    }

    fn is_under_roof(map: &Map, position: Position) -> bool {
        position.z > MAP_MIN_LAYER && map.tiles.contains_key(&position.offset(0, 0, -1))
    }

    fn is_mostly_roofed(map: &Map, room: &BTreeSet<Position>) -> bool {
        let covered = room
            .iter()
            .filter(|position| Self::is_under_roof(map, **position))
            .count();
        covered * 2 >= room.len()
    }

    /// A low style replaces low walls only, a full one full walls only.
    pub fn is_low_wall_style(&self, brush: &str) -> bool {
        if self.walls.is_railing(brush) {
            return true;
        }
        let piece = self
            .walls
            .wall_item_id(brush, WallAlignment::Horizontal, 0)
            .or_else(|| self.walls.wall_item_id(brush, WallAlignment::Vertical, 0));
        piece.is_some_and(|id| !self.block_missiles(id))
    }

    /// If a wall on this tile can start a scan.
    pub fn has_building_wall(&self, tile: Option<&Tile>) -> bool {
        tile.is_some_and(|tile| self.find_structural_wall(tile).is_some())
    }

    /// The railing row's icon (`updateRailings`): the new
    /// style's horizontal piece when it has a railing, else the
    /// last scanned railing piece. A railing style without a
    /// horizontal piece shows no icon rather than the sample.
    pub fn railing_icon_item(&self, plan: &WallReplacementPlan) -> Option<u16> {
        match &plan.railing {
            Some(railing) => self
                .walls
                .wall_item_id(railing, WallAlignment::Horizontal, 0),
            None => (plan.railing_sample != 0).then_some(plan.railing_sample),
        }
    }

    fn read_walls(&self, map: &Map, position: Position, walls: &mut Vec<BuildingWall>) {
        let Some(tile) = map.tiles.get(&position) else {
            return;
        };
        for item in &tile.items {
            let Some(hit) = self.structural_wall(item.id) else {
                continue;
            };
            let (opening, open) = match hit.door {
                Some((kind, open)) => (kind, open),
                None => (DoorKind::Undefined, false),
            };
            let low = opening == DoorKind::Undefined
                && (!self.block_missiles(item.id) || self.walls.is_railing(&hit.brush));
            walls.push(BuildingWall {
                position,
                brush: hit.brush,
                alignment: hit.alignment,
                item_id: item.id,
                opening,
                open,
                shared: false,
                low,
            });
        }
        if let Some(archway) = self.find_loose_archway(tile) {
            if let Some((brush, alignment)) = self.find_loose_archway_brush(map, position) {
                walls.push(BuildingWall {
                    position,
                    brush,
                    alignment,
                    item_id: archway,
                    opening: DoorKind::Archway,
                    open: false,
                    shared: false,
                    low: false,
                });
            }
        }
    }

    fn find_loose_archway_brush(
        &self,
        map: &Map,
        position: Position,
    ) -> Option<(String, WallAlignment)> {
        let wall_at = |offset: (i32, i32)| {
            map.tiles
                .get(&position.offset(offset.0, offset.1, 0))
                .and_then(|tile| self.find_structural_wall(tile))
        };
        if let (Some(west), Some(east)) = (wall_at((-1, 0)), wall_at((1, 0))) {
            if west.brush == east.brush {
                return Some((west.brush, WallAlignment::Horizontal));
            }
        }
        if let (Some(north), Some(south)) = (wall_at((0, -1)), wall_at((0, 1))) {
            if north.brush == south.brush {
                return Some((north.brush, WallAlignment::Vertical));
            }
        }
        None
    }

    fn is_unknown_wall(&self, tile: Option<&Tile>) -> bool {
        let Some(tile) = tile else {
            return false;
        };
        if self.find_structural_wall(tile).is_some() {
            return false;
        }
        tile.items.iter().any(|item| {
            self.is_blocking(item.id) && self.block_missiles(item.id) && !self.is_moveable(item.id)
        })
    }

    fn find_connected_walls(
        &self,
        map: &Map,
        seed: Position,
        brush: &str,
        stop_at_houses: bool,
    ) -> Vec<BuildingWall> {
        let mut houses = HouseStyles::new(self, map);
        let mut walls = Vec::new();
        let mut visited = BTreeSet::new();
        let mut pending = VecDeque::from([seed]);
        while let Some(position) = pending.pop_front() {
            if !position.is_valid() || !visited.insert(position) {
                continue;
            }
            let mut found = Vec::new();
            self.read_walls(map, position, &mut found);
            let matches = found.iter().any(|wall| wall.brush == brush);
            if !matches
                || (stop_at_houses && position != seed && houses.is_house_wall(position, brush))
            {
                continue;
            }
            // Another style on the same tile belongs to whatever else
            // stands there.
            walls.extend(found.into_iter().filter(|wall| wall.brush == brush));
            if stop_at_houses && walls.len() >= MAX_LOOSE_WALLS {
                break;
            }
            for (dx, dy) in CARDINAL {
                pending.push_back(position.offset(dx, dy, 0));
            }
        }
        walls
    }

    fn choose_side(&self, map: &Map, wall: Position, rooms: &[BTreeSet<Position>]) -> usize {
        let house = map
            .tiles
            .get(&wall)
            .and_then(|tile| tile.house_id)
            .unwrap_or(0);
        // The house of this wall, then any house, then what has a
        // roof, because streets between houses are closed too. The
        // smallest area last; a street is bigger than what it surrounds.
        let rank = |room: &BTreeSet<Position>| {
            let mut same_house = 0usize;
            let mut any_house = 0usize;
            for position in room {
                let id = map
                    .tiles
                    .get(position)
                    .and_then(|tile| tile.house_id)
                    .unwrap_or(0);
                same_house += usize::from(house != 0 && id == house);
                any_house += usize::from(id != 0);
            }
            (
                same_house != 0,
                any_house * 2 >= room.len(),
                Self::is_mostly_roofed(map, room),
                -(room.len() as i64),
            )
        };
        let mut best = 0;
        for index in 1..rooms.len() {
            if rank(&rooms[index]) > rank(&rooms[best]) {
                best = index;
            }
        }
        best
    }

    fn mark_shared_walls(
        &self,
        map: &Map,
        finder: &mut RoomFinder<'_, 'a>,
        interior: &BTreeSet<Position>,
        walls: &mut [BuildingWall],
    ) {
        let mut other_rooms = BTreeSet::new();
        for wall in walls.iter_mut() {
            for (dx, dy) in CARDINAL {
                let neighbour = wall.position.offset(dx, dy, 0);
                if interior.contains(&neighbour) || self.is_room_limit(map.tiles.get(&neighbour)) {
                    continue;
                }
                if !other_rooms.contains(&neighbour) {
                    let room = finder.find_room(neighbour);
                    other_rooms.extend(room);
                }
                if other_rooms.contains(&neighbour) {
                    wall.shared = true;
                    break;
                }
            }
        }
    }

    fn collect_room_walls(&self, map: &Map, scan: &mut FloorScan) -> BTreeSet<Position> {
        let mut visited = BTreeSet::new();
        let rooms: Vec<Position> = scan.rooms.iter().copied().collect();
        for position in rooms {
            for adjacent in with_neighbours(position) {
                // Railings are part of the rooms they stand in, but
                // they are walls all the same.
                let inside =
                    scan.rooms.contains(&adjacent) && !self.is_furniture(map.tiles.get(&adjacent));
                if inside || !visited.insert(adjacent) {
                    continue;
                }
                self.read_walls(map, adjacent, &mut scan.walls);
                let tile = map.tiles.get(&adjacent);
                if self.is_unknown_wall(tile)
                    || (self.is_furniture(tile) && self.is_in_wall_line(map, adjacent))
                {
                    scan.unknown_walls += 1;
                }
            }
        }
        visited
    }

    /// Finds the rooms around a wall and takes the one on the
    /// requested side.
    #[allow(clippy::too_many_arguments)]
    fn find_floor_rooms(
        &self,
        map: &Map,
        finder: &mut RoomFinder<'_, 'a>,
        seed: Position,
        requested_side: i32,
        origin_brush: &str,
        follow_walls: bool,
        scan: &mut FloorScan,
    ) {
        let find_sides = |finder: &mut RoomFinder<'_, 'a>, scan: &mut FloorScan, wall: Position| {
            let mut rooms = finder.find_rooms_around(wall);
            if rooms.is_empty() {
                rooms = finder.find_roofed_areas_around(wall);
                scan.open_to_street = !rooms.is_empty();
            }
            rooms
        };
        let mut start = seed;
        let mut rooms = find_sides(finder, scan, start);
        // A wall over a void touches no room, but the walls it
        // connects to do.
        if rooms.is_empty() && follow_walls {
            for wall in self.find_connected_walls(map, seed, origin_brush, false) {
                start = wall.position;
                rooms = find_sides(finder, scan, start);
                if !rooms.is_empty() {
                    break;
                }
            }
        }
        if !rooms.is_empty() {
            scan.enclosed = true;
            scan.side_count = rooms.len() as i32;
            scan.side = if requested_side >= 0 {
                requested_side % scan.side_count
            } else {
                self.choose_side(map, start, &rooms) as i32
            };
            scan.rooms = rooms.swap_remove(scan.side as usize);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_floor(
        &self,
        map: &Map,
        finder: &mut RoomFinder<'_, 'a>,
        seed: Position,
        scope: BuildingScope,
        requested_side: i32,
        origin_brush: &str,
        follow_walls: bool,
    ) -> FloorScan {
        let mut scan = FloorScan::default();
        if scope != BuildingScope::ConnectedWalls {
            self.find_floor_rooms(
                map,
                finder,
                seed,
                requested_side,
                origin_brush,
                follow_walls,
                &mut scan,
            );
        }
        if !scan.enclosed {
            if follow_walls {
                scan.walls = self.find_connected_walls(
                    map,
                    seed,
                    origin_brush,
                    scope != BuildingScope::ConnectedWalls,
                );
            }
            return scan;
        }
        scan.rooms = finder.expand_rooms(
            std::mem::take(&mut scan.rooms),
            scope == BuildingScope::Building,
        );
        // A counter can close a corner of an open building into a
        // room of its own.
        if scope == BuildingScope::Building && !scan.open_to_street {
            if let Some(first) = scan.rooms.iter().next().copied() {
                let area = finder.find_roofed_area(first);
                if area.len() >= scan.rooms.len() * 2 {
                    scan.open_to_street = true;
                    scan.rooms = finder.expand_rooms(area, true);
                }
            }
        }
        let visited = self.collect_room_walls(map, &mut scan);
        // Parts of an open building can have an entrance of their
        // own, but its walls lead to them.
        if scan.open_to_street && scope == BuildingScope::Building {
            let mut visited = visited;
            for wall in self.find_connected_walls(map, seed, origin_brush, true) {
                if visited.insert(wall.position) {
                    scan.walls.push(wall);
                }
            }
        }
        let rooms = scan.rooms.clone();
        self.mark_shared_walls(map, finder, &rooms, &mut scan.walls);
        scan
    }

    fn add_floor(&self, scan: &mut BuildingScan, z: i32, mut floor: FloorScan) {
        // Besides railings, low pieces like store counters have
        // nothing to do with a wall style.
        let origin_brush = scan.origin_brush.clone().unwrap_or_default();
        let low_origin = self.is_low_wall_style(&origin_brush);
        // The floors of a building can use different styles, so each
        // one also goes by its most used style.
        let mut style_counts: Vec<(String, usize)> = Vec::new();
        for wall in &floor.walls {
            if !wall.low {
                match style_counts
                    .iter_mut()
                    .find(|(name, _)| *name == wall.brush)
                {
                    Some((_, count)) => *count += 1,
                    None => style_counts.push((wall.brush.clone(), 1)),
                }
            }
        }
        // First most-used style wins a tie (the original's
        // `max_element` over a pointer-keyed map; encounter order
        // is the deterministic stand-in for pointer order).
        let floor_style = style_counts
            .iter()
            .fold(None::<&(String, usize)>, |best, entry| match best {
                Some(best) if best.1 >= entry.1 => Some(best),
                _ => Some(entry),
            })
            .map(|(name, _)| name.clone())
            .unwrap_or_else(|| origin_brush.clone());
        let is_own_style =
            |wall: &BuildingWall| wall.brush == origin_brush || wall.brush == floor_style;
        // Two buildings that touch can keep their walls on the same tile.
        let own_tiles: BTreeSet<Position> = floor
            .walls
            .iter()
            .filter(|wall| is_own_style(wall))
            .map(|wall| wall.position)
            .collect();
        // A roof can reach over an alley to the walls of the next
        // building, unlike a closed room.
        let open_to_street = floor.open_to_street;
        floor.walls.retain(|wall| {
            let neighbour = !is_own_style(wall)
                && (own_tiles.contains(&wall.position) || (open_to_street && !wall.low));
            !neighbour
                && (wall.low == low_origin || (wall.low && self.walls.is_railing(&wall.brush)))
        });
        scan.tiles.extend(floor.rooms.iter().copied());
        for wall in &floor.walls {
            scan.tiles.insert(wall.position);
        }
        scan.unknown_walls += floor.unknown_walls;
        scan.floors.push(BuildingFloor {
            z,
            walls: floor.walls,
        });
    }

    fn has_stairs(&self, map: &Map, rooms: &BTreeSet<Position>) -> bool {
        rooms.iter().any(|position| {
            let Some(tile) = map.tiles.get(position) else {
                return false;
            };
            tile.ground
                .as_ref()
                .is_some_and(|ground| self.is_floor_change(ground.id))
                || tile.items.iter().any(|item| self.is_floor_change(item.id))
        })
    }

    /// What overlaps the most with the floor next to it, and closes
    /// rooms unless the scope follows the walls.
    fn find_best_floor(
        &self,
        map: &Map,
        origin_brush: &str,
        projection: &BTreeSet<Position>,
        scope: BuildingScope,
    ) -> (FloorScan, usize) {
        let mut best = FloorScan::default();
        let mut best_overlap = 0usize;
        let mut finder = RoomFinder::new(self, map);
        let mut visited = BTreeSet::new();
        for &seed in projection {
            let Some(tile) = map.tiles.get(&seed) else {
                continue;
            };
            if visited.contains(&seed) || self.find_structural_wall(tile).is_none() {
                continue;
            }
            let candidate = self.scan_floor(
                map,
                &mut finder,
                seed,
                scope,
                -1,
                origin_brush,
                scope == BuildingScope::ConnectedWalls,
            );
            let mut overlap = 0usize;
            for wall in &candidate.walls {
                visited.insert(wall.position);
                overlap += usize::from(projection.contains(&wall.position));
            }
            if overlap > best_overlap {
                best_overlap = overlap;
                best = candidate;
            }
        }
        (best, best_overlap)
    }

    /// A building continues on the floor whose walls overlap the most
    /// with the floor next to it.
    #[allow(clippy::too_many_arguments)]
    fn scan_floors_in_direction(
        &self,
        map: &Map,
        scan: &mut BuildingScan,
        start: &[BuildingWall],
        start_rooms: &BTreeSet<Position>,
        origin_z: i32,
        step: i32,
        scope: BuildingScope,
    ) {
        let origin_brush = scan.origin_brush.clone().unwrap_or_default();
        let mut previous: Vec<BuildingWall> = start.to_vec();
        let mut previous_rooms = start_rooms.clone();
        let mut z = origin_z + step;
        while (MAP_MIN_LAYER..=MAP_MAX_LAYER).contains(&z) {
            let mut projection = BTreeSet::new();
            for wall in &previous {
                let projected = Position::new(wall.position.x, wall.position.y, z);
                projection.insert(projected);
                for (dx, dy) in CARDINAL {
                    projection.insert(projected.offset(dx, dy, 0));
                }
            }
            let (mut best, mut best_overlap) =
                self.find_best_floor(map, &origin_brush, &projection, scope);
            // Only rooms say which walls belong together, so walls
            // that reach a neighbour are the last resort.
            let (connected, connected_overlap) = self.find_best_floor(
                map,
                &origin_brush,
                &projection,
                BuildingScope::ConnectedWalls,
            );
            if best_overlap * 100 < connected_overlap * FLOOR_OVERLAP_PERCENT {
                best = connected;
                best_overlap = connected_overlap;
            }
            // Past this size the walls and rooms around are a cave or
            // a whole town, not a building.
            let pieces = best.walls.len() + scan.wall_count();
            if pieces > MAX_LOOSE_WALLS {
                return;
            }
            // A small room under a big building proves nothing by
            // itself. Stairs can tell, as long as they neither lead
            // underground nor into something bigger.
            let smallest = previous.len().min(best.walls.len());
            let largest = previous.len().max(best.walls.len());
            let same_shape = best_overlap * 100 >= largest * FLOOR_OVERLAP_PERCENT;
            let same_level = (z <= GROUND_LAYER) == (z - step <= GROUND_LAYER);
            let not_bigger = best.walls.len() * 2 <= previous.len() * 3;
            let linked = same_level
                && not_bigger
                && best_overlap * 100 >= smallest * FLOOR_OVERLAP_PERCENT
                && (self.has_stairs(map, &previous_rooms) || self.has_stairs(map, &best.rooms));
            if smallest == 0 || (!same_shape && !linked) {
                return;
            }
            previous = best.walls.clone();
            previous_rooms = best.rooms.clone();
            self.add_floor(scan, z, best);
            z += step;
        }
    }

    /// A wall standing on a wall of the building is part of it, even
    /// over a void where no room finds it.
    fn add_stacked_walls(&self, map: &Map, scan: &mut BuildingScan) {
        let origin_brush = scan.origin_brush.clone().unwrap_or_default();
        for pass in 0..2 {
            let indices: Vec<usize> = if pass == 0 {
                (1..scan.floors.len()).collect()
            } else {
                (1..scan.floors.len()).rev().collect()
            };
            for index in indices {
                let (from_index, to_index) = if pass == 0 {
                    (index - 1, index)
                } else {
                    (index, index - 1)
                };
                if (scan.floors[from_index].z - scan.floors[to_index].z).abs() != 1 {
                    continue;
                }
                let from_walls = scan.floors[from_index].walls.clone();
                let to_z = scan.floors[to_index].z;
                let mut known: BTreeSet<Position> = scan.floors[to_index]
                    .walls
                    .iter()
                    .map(|wall| wall.position)
                    .collect();
                let mut houses = HouseStyles::new(self, map);
                let mut added = Vec::new();
                for wall in &from_walls {
                    let stacked = Position::new(wall.position.x, wall.position.y, to_z);
                    // What stands on a wall shared with a neighbour
                    // can just as well be theirs.
                    if wall.low
                        || wall.shared
                        || wall.brush != origin_brush
                        || !known.insert(stacked)
                    {
                        continue;
                    }
                    let mut found = Vec::new();
                    self.read_walls(map, stacked, &mut found);
                    // Another style on top of a wall is the next
                    // building, whose floor can reach over this one.
                    for piece in found {
                        if piece.brush == wall.brush && !houses.is_house_wall(stacked, &piece.brush)
                        {
                            scan.tiles.insert(stacked);
                            added.push(piece);
                        }
                    }
                }
                scan.floors[to_index].walls.extend(added);
            }
        }
    }

    fn house_tiles(map: &Map, house: u32) -> Vec<Position> {
        map.tiles
            .iter()
            .filter(|(_, tile)| tile.house_id == Some(house))
            .map(|(position, _)| *position)
            .collect()
    }

    fn find_main_house(map: &Map, rooms: &BTreeSet<Position>) -> Option<u32> {
        let mut counts: Vec<(u32, usize)> = Vec::new();
        for position in rooms {
            let id = map
                .tiles
                .get(position)
                .and_then(|tile| tile.house_id)
                .unwrap_or(0);
            if id != 0 {
                match counts.iter_mut().find(|(house, _)| *house == id) {
                    Some((_, count)) => *count += 1,
                    None => counts.push((id, 1)),
                }
            }
        }
        // `std::map<uint32_t, size_t>` + `max_element`: the
        // smallest house id wins a tie.
        let (house, count) =
            counts
                .iter()
                .fold(None::<&(u32, usize)>, |best, entry| match best {
                    Some(best) if best.1 > entry.1 || (best.1 == entry.1 && best.0 < entry.0) => {
                        Some(best)
                    }
                    _ => Some(entry),
                })?;
        if count * 2 < rooms.len() {
            return None;
        }
        let known = map.houses.iter().any(|entry| entry.id == *house);
        (known && !Self::house_tiles(map, *house).is_empty()).then_some(*house)
    }

    /// The house right behind the wall, or else the one most of these
    /// tiles belong to.
    fn find_house(
        map: &Map,
        rooms: &BTreeSet<Position>,
        wall: Position,
        open_area: bool,
    ) -> Option<u32> {
        // `map.houses.getHouse(id)`: a tile whose house id is not
        // registered finds no house and the search moves on.
        let registered = |house: u32| {
            (house != 0 && map.houses.iter().any(|entry| entry.id == house)).then_some(house)
        };
        let mut touches_rooms = false;
        let mut house_behind = |direction: (i32, i32)| -> Option<u32> {
            let position = wall.offset(direction.0, direction.1, 0);
            if !rooms.contains(&position) {
                return None;
            }
            touches_rooms = true;
            map.tiles
                .get(&position)
                .and_then(|tile| tile.house_id)
                .and_then(registered)
        };
        for direction in CARDINAL.iter().chain(&DIAGONAL) {
            if let Some(house) = house_behind(*direction) {
                if house != 0 {
                    return Some(house);
                }
            }
        }
        // Seen from a covered alley a thick wall hides the house
        // behind its second layer, and the walls of a terrace close
        // no room at all, so the tiles around them have to tell.
        if open_area || !touches_rooms {
            for direction in CARDINAL.iter().chain(&DIAGONAL) {
                let position = wall.offset(direction.0, direction.1, 0);
                if let Some(house) = map
                    .tiles
                    .get(&position)
                    .and_then(|tile| tile.house_id)
                    .and_then(registered)
                {
                    return Some(house);
                }
            }
        }
        Self::find_main_house(map, rooms)
    }

    /// Houses that stand on each other are floors of one building;
    /// houses side by side are not.
    fn find_building_houses(map: &Map, house: u32) -> BTreeSet<u32> {
        let mut found = BTreeSet::from([house]);
        let mut pending = vec![house];
        while let Some(current) = pending.pop() {
            for position in Self::house_tiles(map, current) {
                for z in [position.z - 1, position.z + 1] {
                    if !(MAP_MIN_LAYER..=MAP_MAX_LAYER).contains(&z) {
                        continue;
                    }
                    let other = map
                        .tiles
                        .get(&Position::new(position.x, position.y, z))
                        .and_then(|tile| tile.house_id)
                        .filter(|other| {
                            *other != 0 && map.houses.iter().any(|entry| entry.id == *other)
                        });
                    if let Some(other) = other {
                        if found.insert(other) {
                            pending.push(other);
                        }
                    }
                }
            }
        }
        found
    }

    /// A house knows its tiles on every floor, which beats any guess
    /// from the shape of its walls.
    fn scan_houses(
        &self,
        map: &Map,
        houses: &BTreeSet<u32>,
        origin: Position,
        scan: &mut BuildingScan,
    ) {
        let mut floors: BTreeMap<i32, BTreeSet<Position>> = BTreeMap::new();
        for house in houses {
            for position in Self::house_tiles(map, *house) {
                let nearby = (position.x - origin.x).abs() <= MAX_HOUSE_REACH
                    && (position.y - origin.y).abs() <= MAX_HOUSE_REACH;
                if nearby && !self.has_solid_wall(map.tiles.get(&position)) {
                    floors.entry(position.z).or_default().insert(position);
                }
            }
        }
        let mut finder = RoomFinder::new(self, map);
        for (z, rooms) in floors {
            let mut floor = FloorScan {
                enclosed: true,
                rooms,
                ..FloorScan::default()
            };
            self.collect_room_walls(map, &mut floor);
            let rooms = floor.rooms.clone();
            self.mark_shared_walls(map, &mut finder, &rooms, &mut floor.walls);
            self.add_floor(scan, z, floor);
        }
    }

    /// `scanBuilding`. A negative side lets the scan choose the most
    /// likely room around the wall.
    pub fn scan(
        &self,
        map: &Map,
        origin: Position,
        scope: BuildingScope,
        side: i32,
    ) -> BuildingScan {
        let mut scan = BuildingScan::default();
        let Some(wall) = map
            .tiles
            .get(&origin)
            .and_then(|tile| self.find_structural_wall(tile))
        else {
            return scan;
        };
        scan.origin_brush = Some(wall.brush.clone());

        // A wall that belongs to no house falls back on the building
        // around it.
        let only_house = scope == BuildingScope::House;
        let scope = if only_house {
            BuildingScope::Building
        } else {
            scope
        };

        let mut finder = RoomFinder::new(self, map);
        let floor = self.scan_floor(map, &mut finder, origin, scope, side, &wall.brush, true);
        scan.enclosed = floor.enclosed;
        scan.open_to_street = floor.open_to_street;
        scan.side_count = floor.side_count;
        scan.side = floor.side;

        if let Some(house) = Self::find_house(map, &floor.rooms, origin, floor.open_to_street) {
            scan.house = house;
            scan.house_name = map
                .houses
                .iter()
                .find(|entry| entry.id == house)
                .map(|entry| entry.name.clone())
                .unwrap_or_default();
            if scope == BuildingScope::Building {
                let houses = if only_house {
                    BTreeSet::from([house])
                } else {
                    Self::find_building_houses(map, house)
                };
                self.scan_houses(map, &houses, origin, &mut scan);
                return scan;
            }
        }

        let origin_walls = floor.walls.clone();
        let origin_rooms = floor.rooms.clone();
        self.add_floor(&mut scan, origin.z, floor);

        // A room is one floor by definition, and walls that close no
        // room are no building to go up.
        if scope == BuildingScope::ConnectedWalls
            || (scope == BuildingScope::Building && scan.enclosed)
        {
            self.scan_floors_in_direction(
                map,
                &mut scan,
                &origin_walls,
                &origin_rooms,
                origin.z,
                -1,
                scope,
            );
            self.scan_floors_in_direction(
                map,
                &mut scan,
                &origin_walls,
                &origin_rooms,
                origin.z,
                1,
                scope,
            );
        }
        scan.floors.sort_by_key(|floor| floor.z);
        if scope == BuildingScope::Building {
            self.add_stacked_walls(map, &mut scan);
        }
        scan
    }

    /// Adds a wall the scan left out; false when the position has none
    /// (or its floor is not in the scan).
    pub fn add_wall_to_scan(&self, scan: &mut BuildingScan, map: &Map, position: Position) -> bool {
        for floor in &mut scan.floors {
            if floor.z != position.z {
                continue;
            }
            let mut walls = Vec::new();
            self.read_walls(map, position, &mut walls);
            if walls.is_empty() {
                return false;
            }
            floor.walls.extend(walls);
            scan.tiles.insert(position);
            return true;
        }
        false
    }

    /// The wall brushes that can replace walls like the ones of this
    /// brush (`collectWallStyles`).
    pub fn collect_wall_styles(&self, source: &str) -> Vec<WallStyle> {
        let low_source = self.is_low_wall_style(source);
        let mut styles = Vec::new();
        let mut names = BTreeSet::new();
        // `g_brushes.getMap()` is a multimap keyed by exact name,
        // so the first of two names differing only in case is the
        // ASCII-first one, not the first defined.
        let mut brushes: Vec<&str> = self.walls.brush_names().collect();
        brushes.sort_unstable();
        for brush in brushes {
            if self.walls.is_decoration(brush) || !self.walls.visible_in_palette(brush) {
                continue;
            }
            let Some(run) = self.walls.wall_item_id(brush, WallAlignment::Horizontal, 0) else {
                continue;
            };
            if self
                .walls
                .wall_item_id(brush, WallAlignment::Vertical, 0)
                .is_none()
                || self.is_low_wall_style(brush) != low_source
            {
                continue;
            }
            if names.insert(brush.to_ascii_lowercase()) {
                let corner = self
                    .walls
                    .wall_item_id(brush, WallAlignment::NorthwestDiagonal, 0)
                    .unwrap_or(run);
                styles.push(WallStyle {
                    brush: brush.to_owned(),
                    corner_item: corner,
                    run_item: run,
                });
            }
        }
        styles.sort_by_key(|style| style.brush.to_ascii_lowercase());
        styles
    }

    fn find_opening_item(&self, target: &str, wall: &BuildingWall, kind: DoorKind) -> Option<u16> {
        self.walls
            .door_item_id(target, wall.alignment, kind, wall.open)
            .or_else(|| {
                self.walls
                    .door_item_id(target, wall.alignment, kind, !wall.open)
            })
    }

    fn find_wall_item(&self, target: &str, wall: &BuildingWall) -> Option<u16> {
        // Deterministic per position, so previews do not flicker
        // between variants.
        let seed = (wall.position.x as u32).wrapping_mul(73_856_093)
            ^ (wall.position.y as u32).wrapping_mul(19_349_663)
            ^ (wall.position.z as u32).wrapping_mul(83_492_791);
        self.walls
            .wall_item_id(target, wall.alignment, seed)
            .or_else(|| {
                self.walls
                    .wall_item_id(target, simplified_alignment(wall.alignment), seed)
            })
    }

    /// `planWallReplacement`.
    pub fn plan(
        &self,
        scan: &BuildingScan,
        request: &WallReplacementRequest,
    ) -> WallReplacementPlan {
        let mut plan = WallReplacementPlan::default();
        if request.target.is_empty() || !self.walls.has_brush(&request.target) {
            return plan;
        }
        // Canonical brush name, so source/target identity is exact.
        let target = self
            .walls
            .brush_names()
            .find(|name| name.eq_ignore_ascii_case(&request.target))
            .unwrap_or(&request.target)
            .to_owned();
        let mut groups: BTreeMap<DoorKind, OpeningGroup> = BTreeMap::new();
        let mut changed_floors = BTreeSet::new();
        let low_target = self.is_low_wall_style(&target);
        plan.railing = if low_target {
            None
        } else {
            self.walls.railing_of(&target).map(str::to_owned)
        };

        for floor in &scan.floors {
            if !request.floors.contains(&floor.z) {
                continue;
            }
            for wall in &floor.walls {
                if request.excluded.contains(&wall.position)
                    || (wall.shared && !request.include_shared)
                {
                    continue;
                }
                let replacement = if wall.low != low_target {
                    if wall.low {
                        self.plan_railing(request, wall, &mut plan)
                    } else {
                        None
                    }
                } else if !request.sources.contains(&wall.brush) || wall.brush == target {
                    continue;
                } else if wall.opening != DoorKind::Undefined {
                    self.plan_opening(request, &target, wall, &mut groups, &mut plan)
                } else {
                    match self.find_wall_item(&target, wall) {
                        Some(id) => {
                            plan.wall_count += 1;
                            Some(id)
                        }
                        None => {
                            plan.problem = Some(format!(
                                "This style has no piece for a wall shape used on floor {}.",
                                wall.position.z
                            ));
                            plan.changes.clear();
                            return plan;
                        }
                    }
                };
                if let Some(to_item) = replacement {
                    plan.changes.push(WallChange {
                        position: wall.position,
                        from_item: wall.item_id,
                        to_item,
                    });
                    changed_floors.insert(wall.position.z);
                }
            }
        }
        plan.floor_count = changed_floors.len();
        plan.openings = groups.into_values().collect();
        plan
    }

    fn plan_opening(
        &self,
        request: &WallReplacementRequest,
        target: &str,
        wall: &BuildingWall,
        groups: &mut BTreeMap<DoorKind, OpeningGroup>,
        plan: &mut WallReplacementPlan,
    ) -> Option<u16> {
        let group = groups.entry(wall.opening).or_insert(OpeningGroup {
            kind: wall.opening,
            count: 0,
            sample_item: 0,
            missing: false,
            closest_type: DoorKind::Undefined,
        });
        group.count += 1;
        let mut replacement = self.find_opening_item(target, wall, wall.opening);
        if replacement.is_none() {
            plan.missing_openings += 1;
            replacement = self.resolve_missing_opening(request, target, wall, group);
        }
        group.sample_item = replacement.unwrap_or(wall.item_id);
        if replacement.is_some() {
            if wall.opening.is_window() {
                plan.window_count += 1;
            } else {
                plan.door_count += 1;
            }
        }
        replacement
    }

    /// The new item of an opening the style has no match for; `None`
    /// when it stays as it is.
    fn resolve_missing_opening(
        &self,
        request: &WallReplacementRequest,
        target: &str,
        wall: &BuildingWall,
        group: &mut OpeningGroup,
    ) -> Option<u16> {
        group.missing = true;
        for alternative in opening_alternatives(wall.opening) {
            if group.closest_type == DoorKind::Undefined
                && self.find_opening_item(target, wall, *alternative).is_some()
            {
                group.closest_type = *alternative;
            }
        }
        let action = request
            .opening_actions
            .get(&wall.opening)
            .copied()
            .unwrap_or_default();
        match action {
            OpeningAction::UseClosest if group.closest_type != DoorKind::Undefined => {
                self.find_opening_item(target, wall, group.closest_type)
            }
            OpeningAction::ReplaceWithWall => self.find_wall_item(target, wall),
            _ => None,
        }
    }

    /// A railing never grows into a wall: it takes the railing of the
    /// new style, or it stays.
    fn plan_railing(
        &self,
        request: &WallReplacementRequest,
        wall: &BuildingWall,
        plan: &mut WallReplacementPlan,
    ) -> Option<u16> {
        plan.railing_count += 1;
        plan.railing_sample = wall.item_id;
        let replaced = plan
            .railing
            .as_deref()
            .filter(|railing| request.replace_railings && wall.brush != *railing);
        let railing = replaced.and_then(|railing| self.find_wall_item(railing, wall));
        if railing.is_some() {
            plan.railings_changed += 1;
        }
        railing
    }

    fn apply_change(&self, tile: &mut Tile, change: &WallChange) {
        for item in &mut tile.items {
            if item.id == change.from_item {
                // Keeps the door, action and unique ids of the item.
                transform_item(item, change.to_item, self.items);
                return;
            }
        }
    }

    /// The tiles the preview shows instead of the map's
    /// (`writeWallPreview`): changed tiles only, in position order.
    pub fn preview_tiles(&self, map: &Map, plan: &WallReplacementPlan) -> Vec<(Position, Tile)> {
        let mut tiles: BTreeMap<Position, Tile> = BTreeMap::new();
        for change in &plan.changes {
            // The original dereferences the tile; a stale plan
            // whose tile is gone simply has nothing to preview.
            let Some(original) = map.tiles.get(&change.position) else {
                continue;
            };
            let tile = tiles
                .entry(change.position)
                .or_insert_with(|| original.clone());
            self.apply_change(tile, change);
        }
        tiles.into_iter().collect()
    }

    /// Applies the plan as one undoable action
    /// (`commitWallReplacement`); empty when there is nothing to do.
    pub fn commit(&self, map: &mut Map, plan: &WallReplacementPlan) -> Action {
        let mut builder = ActionBuilder::new("Replace Building Walls")
            .with_kind(ActionKind::ReplaceBuildingWalls);
        for change in &plan.changes {
            if !map.tiles.contains_key(&change.position) {
                continue;
            }
            // The original adds a `Change` per deep-copied tile
            // even when the replacement is the same item or no
            // longer matches, so the action exists (and the map
            // counts as changed) whenever the plan has tiles.
            builder.record_unchanged_tile(map, change.position);
            let tile = builder.tile_mut(map, change.position);
            self.apply_change(tile, change);
        }
        builder.finish(map)
    }
}

fn opening_alternatives(kind: DoorKind) -> &'static [DoorKind] {
    use DoorKind as D;
    match kind {
        D::Normal => &[D::Locked, D::Quest, D::Magic],
        D::Locked => &[D::Normal, D::Quest, D::Magic],
        D::Quest => &[D::Magic, D::Locked, D::Normal],
        D::Magic => &[D::Quest, D::Locked, D::Normal],
        D::Archway => &[D::Normal],
        D::Window => &[D::HatchWindow],
        D::HatchWindow => &[D::Window],
        D::Undefined => &[],
    }
}

/// A wall of one style against a house of another belongs to whatever
/// else it closes, but a wall that touches a house made of that same
/// style is the house itself.
struct HouseStyles<'m, 'a> {
    engine: &'m BuildingWalls<'a>,
    map: &'m Map,
    styles: HashMap<u32, Option<String>>,
}

impl<'m, 'a> HouseStyles<'m, 'a> {
    fn new(engine: &'m BuildingWalls<'a>, map: &'m Map) -> Self {
        Self {
            engine,
            map,
            styles: HashMap::new(),
        }
    }

    fn is_house_wall(&mut self, position: Position, brush: &str) -> bool {
        with_neighbours(position).into_iter().any(|neighbour| {
            let house = self
                .map
                .tiles
                .get(&neighbour)
                .and_then(|tile| tile.house_id)
                .unwrap_or(0);
            house != 0 && self.style(house).as_deref() == Some(brush)
        })
    }

    fn style(&mut self, house: u32) -> Option<String> {
        if let Some(style) = self.styles.get(&house) {
            return style.clone();
        }
        // An unregistered house id has no tile list to count, so
        // its style is none and no wall is its house wall.
        if !self.map.houses.iter().any(|entry| entry.id == house) {
            self.styles.insert(house, None);
            return None;
        }
        let mut counts: Vec<(String, usize)> = Vec::new();
        let mut visited = BTreeSet::new();
        for tile in BuildingWalls::house_tiles(self.map, house) {
            for adjacent in with_neighbours(tile) {
                if !visited.insert(adjacent) {
                    continue;
                }
                if let Some(wall) = self
                    .map
                    .tiles
                    .get(&adjacent)
                    .and_then(|tile| self.engine.find_structural_wall(tile))
                {
                    match counts.iter_mut().find(|(name, _)| *name == wall.brush) {
                        Some((_, count)) => *count += 1,
                        None => counts.push((wall.brush, 1)),
                    }
                }
            }
        }
        // First most-used style wins a tie (encounter order
        // standing in for the original's pointer order).
        let style = counts
            .iter()
            .fold(None::<&(String, usize)>, |best, entry| match best {
                Some(best) if best.1 >= entry.1 => Some(best),
                _ => Some(entry),
            })
            .map(|(name, _)| name.clone());
        self.styles.insert(house, style.clone());
        style
    }
}

struct RoomFinder<'m, 'a> {
    engine: &'m BuildingWalls<'a>,
    map: &'m Map,
    outdoors: BTreeSet<Position>,
}

impl<'m, 'a> RoomFinder<'m, 'a> {
    fn new(engine: &'m BuildingWalls<'a>, map: &'m Map) -> Self {
        Self {
            engine,
            map,
            outdoors: BTreeSet::new(),
        }
    }

    /// The tiles of the room around a position; empty when the search
    /// reaches the outside.
    fn find_room(&mut self, start: Position) -> BTreeSet<Position> {
        let mut room = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut pending = VecDeque::from([start]);
        while let Some(position) = pending.pop_front() {
            if !visited.insert(position) {
                continue;
            }
            let tile = if position.is_valid() {
                self.map.tiles.get(&position)
            } else {
                None
            };
            if self.engine.is_room_limit(tile) {
                continue;
            }
            if tile.map_or(true, |tile| tile.ground.is_none())
                || self.outdoors.contains(&position)
                || room.len() >= MAX_ROOM_TILES
            {
                self.outdoors.insert(position);
                self.outdoors.extend(room.iter().copied());
                return BTreeSet::new();
            }
            room.insert(position);
            for (dx, dy) in CARDINAL {
                pending.push_back(position.offset(dx, dy, 0));
            }
        }
        room
    }

    fn collect_sides(
        &mut self,
        wall: Position,
        mut search: impl FnMut(&mut Self, Position, (i32, i32)) -> BTreeSet<Position>,
    ) -> Vec<BTreeSet<Position>> {
        let mut rooms: Vec<BTreeSet<Position>> = Vec::new();
        for direction in CARDINAL.iter().chain(&DIAGONAL) {
            let start = wall.offset(direction.0, direction.1, 0);
            let room = search(self, start, *direction);
            let known = rooms.iter().any(|other| {
                room.iter()
                    .next()
                    .is_some_and(|first| other.contains(first))
            });
            if !room.is_empty() && !known {
                rooms.push(room);
            }
        }
        rooms
    }

    fn find_rooms_around(&mut self, wall: Position) -> Vec<BTreeSet<Position>> {
        self.collect_sides(wall, |finder, start, direction| {
            // Lockers against a wall do not hide the room they stand in.
            let mut position = start;
            while finder.stands_in_room(position) {
                position = position.offset(direction.0, direction.1, 0);
            }
            let mut room = finder.find_room(position);
            // Under an open sky this is a terrace, a roof or a street
            // between the houses.
            if position.z <= GROUND_LAYER && !BuildingWalls::is_mostly_roofed(finder.map, &room) {
                room.clear();
            }
            room
        })
    }

    /// A building can stand open to the street, like a gate without a
    /// door. Its roof still shows where it ends, which says nothing
    /// underground because rock covers all of it.
    fn find_roofed_area(&self, start: Position) -> BTreeSet<Position> {
        let mut area = BTreeSet::new();
        if start.z > GROUND_LAYER {
            return area;
        }
        let mut visited = BTreeSet::new();
        let mut pending = VecDeque::from([start]);
        while let Some(position) = pending.pop_front() {
            if !position.is_valid() || !visited.insert(position) {
                continue;
            }
            let tile = self.map.tiles.get(&position);
            if tile.map_or(true, |tile| tile.ground.is_none())
                || !BuildingWalls::is_under_roof(self.map, position)
                || (self.engine.is_room_limit(tile) && !self.stands_in_room(position))
            {
                continue;
            }
            area.insert(position);
            if area.len() >= MAX_ROOM_TILES {
                return BTreeSet::new();
            }
            for (dx, dy) in CARDINAL {
                pending.push_back(position.offset(dx, dy, 0));
            }
        }
        area
    }

    fn find_roofed_areas_around(&mut self, wall: Position) -> Vec<BTreeSet<Position>> {
        self.collect_sides(wall, |finder, start, _| finder.find_roofed_area(start))
    }

    /// Rooms that open into each other are one building, and what
    /// stands in a room does not divide it.
    fn expand_rooms(
        &mut self,
        mut interior: BTreeSet<Position>,
        through_doors: bool,
    ) -> BTreeSet<Position> {
        let indoors = BuildingWalls::is_mostly_roofed(self.map, &interior);
        let houses = self.find_houses(&interior);
        let mut rejected = BTreeSet::new();
        let mut pending: Vec<Position> = interior.iter().copied().collect();
        while let Some(position) = pending.pop() {
            for (dx, dy) in CARDINAL {
                let next = position.offset(dx, dy, 0);
                if interior.contains(&next) || rejected.contains(&next) {
                    continue;
                }
                if self.stands_in_room(next) {
                    interior.insert(next);
                    pending.push(next);
                    continue;
                }
                let Some(start) = self.find_room_start(next, (dx, dy), through_doors) else {
                    continue;
                };
                if interior.contains(&start) || rejected.contains(&start) {
                    continue;
                }
                let room = self.find_room(start);
                // A way out of a roofed building leads to the street,
                // even when walls enclose it.
                if room.is_empty()
                    || room.len() > MAX_ROOM_BEHIND_DOOR
                    || (indoors && !BuildingWalls::is_mostly_roofed(self.map, &room))
                    || self.leaves_houses(&room, &houses)
                {
                    rejected.insert(start);
                    rejected.extend(room);
                    continue;
                }
                pending.extend(room.iter().copied());
                interior.extend(room);
            }
        }
        interior
    }

    fn find_houses(&self, tiles: &BTreeSet<Position>) -> BTreeSet<u32> {
        tiles
            .iter()
            .filter_map(|position| {
                self.map
                    .tiles
                    .get(position)
                    .and_then(|tile| tile.house_id)
                    .filter(|house| *house != 0)
            })
            .collect()
    }

    fn leaves_houses(&self, room: &BTreeSet<Position>, houses: &BTreeSet<u32>) -> bool {
        let inside = room
            .iter()
            .filter(|position| {
                self.map
                    .tiles
                    .get(position)
                    .and_then(|tile| tile.house_id)
                    .is_some_and(|house| houses.contains(&house))
            })
            .count();
        !houses.is_empty() && inside * 2 < room.len()
    }

    /// Where a room can go on from the tile next to it.
    fn find_room_start(
        &self,
        next: Position,
        direction: (i32, i32),
        through_doors: bool,
    ) -> Option<Position> {
        let tile = if next.is_valid() {
            self.map.tiles.get(&next)
        } else {
            None
        };
        if tile.is_some() && !self.engine.is_room_limit(tile) {
            return Some(next);
        }
        if through_doors && self.engine.is_doorway(tile) {
            return Some(next.offset(direction.0, direction.1, 0));
        }
        None
    }

    fn stands_in_room(&self, position: Position) -> bool {
        position.is_valid()
            && self.engine.is_furniture(self.map.tiles.get(&position))
            && !self.engine.is_in_wall_line(self.map, position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;
    use rme_core::{House, Item, ItemAttribute};
    use rme_data::appearances::{Appearance, AppearanceFlags};
    use rme_data::{Appearances, MaterialsDatabase};

    fn materials() -> MaterialsDatabase {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("rme-building-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("materials.xml"),
            br#"<materials>
              <brush name="stone railing" type="wall">
                <wall type="horizontal"><item id="200" chance="100"/></wall>
                <wall type="vertical"><item id="201" chance="100"/></wall>
                <wall type="corner"><item id="202" chance="100"/></wall>
              </brush>
              <brush name="wooden railing" type="wall">
                <wall type="horizontal"><item id="400" chance="100"/></wall>
                <wall type="vertical"><item id="401" chance="100"/></wall>
                <wall type="corner"><item id="402" chance="100"/></wall>
              </brush>
              <brush name="stone wall" type="wall">
                <railing name="stone railing"/>
                <wall type="horizontal"><item id="100" chance="100"/>
                  <door id="110" type="normal" open="false"/>
                  <door id="111" type="normal" open="true"/>
                  <door id="112" type="window"/>
                  <door id="115" type="locked" open="false"/></wall>
                <wall type="vertical"><item id="101" chance="100"/>
                  <door id="113" type="normal" open="false"/>
                  <door id="114" type="normal" open="true"/></wall>
                <wall type="corner"><item id="102" chance="100"/></wall>
                <wall type="northeast diagonal"><item id="104" chance="100"/></wall>
                <wall type="southwest diagonal"><item id="105" chance="100"/></wall>
                <wall type="southeast diagonal"><item id="106" chance="100"/></wall>
                <wall type="pole"><item id="103" chance="100"/></wall>
              </brush>
              <brush name="wooden wall" type="wall">
                <railing name="wooden railing"/>
                <wall type="horizontal"><item id="300" chance="100"/>
                  <door id="310" type="normal" open="false"/>
                  <door id="311" type="normal" open="true"/></wall>
                <wall type="vertical"><item id="301" chance="100"/>
                  <door id="313" type="normal" open="false"/>
                  <door id="314" type="normal" open="true"/></wall>
                <wall type="corner"><item id="302" chance="100"/></wall>
                <wall type="northeast diagonal"><item id="304" chance="100"/></wall>
                <wall type="southwest diagonal"><item id="305" chance="100"/></wall>
                <wall type="southeast diagonal"><item id="306" chance="100"/></wall>
                <wall type="pole"><item id="303" chance="100"/></wall>
              </brush>
              <brush name="partial wall" type="wall">
                <wall type="horizontal"><item id="600" chance="100"/></wall>
                <wall type="vertical"><item id="601" chance="100"/></wall>
              </brush>
              <tileset name="Walls"><terrain>
                <brush name="stone wall"/><brush name="wooden wall"/>
                <brush name="stone railing"/><brush name="wooden railing"/>
                <brush name="partial wall"/>
              </terrain></tileset>
            </materials>"#,
        )
        .unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        database
    }

    fn items() -> ItemDatabase {
        let object = |id: u32, name: &str, flags: AppearanceFlags| Appearance {
            id,
            name: name.to_owned(),
            flags: Some(flags),
            ..Appearance::default()
        };
        let solid = AppearanceFlags {
            unpass: true,
            unmove: true,
            unsight: true,
            ..AppearanceFlags::default()
        };
        let low = AppearanceFlags {
            unpass: true,
            unmove: true,
            ..AppearanceFlags::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects.push(object(
            4526,
            "grass",
            AppearanceFlags {
                bank_waypoints: Some(150),
                ..AppearanceFlags::default()
            },
        ));
        for id in [
            100, 101, 102, 103, 104, 105, 106, 112, 300, 301, 302, 303, 304, 305, 306, 600, 601,
        ] {
            appearances.objects.push(object(id, "wall", solid.clone()));
        }
        for id in [110, 111, 113, 114, 115, 310, 311, 313, 314] {
            appearances.objects.push(object(id, "door", low.clone()));
        }
        for id in [200, 201, 202, 400, 401, 402] {
            appearances.objects.push(object(id, "railing", low.clone()));
        }
        appearances
            .objects
            .push(object(900, "stone archway", low.clone()));
        appearances.objects.push(object(950, "counter", low));
        // The materials loader stamps isWall/isBrushDoor/isOpen/
        // border_alignment onto the types, as in the original
        // load order.
        let mut database = ItemDatabase::from_appearances(&appearances);
        database.apply_materials(&materials());
        database
    }

    fn pos(x: i32, y: i32) -> Position {
        Position::new(x, y, 8)
    }

    /// 5x4 stone building underground (no roof needed): door in the
    /// south wall, window in the north wall, railing inside.
    fn building_map() -> Map {
        let mut map = Map::default();
        for x in 101..=103 {
            for y in 101..=102 {
                map.tile_mut(pos(x, y)).ground = Some(Item::new(4526));
            }
        }
        let walls: [(i32, i32, u16); 14] = [
            (100, 100, 102),
            (101, 100, 100),
            (102, 100, 112),
            (103, 100, 100),
            (104, 100, 104),
            (100, 101, 101),
            (104, 101, 101),
            (100, 102, 101),
            (104, 102, 101),
            (100, 103, 105),
            (101, 103, 100),
            (102, 103, 110),
            (103, 103, 100),
            (104, 103, 106),
        ];
        for (x, y, id) in walls {
            let tile = map.tile_mut(pos(x, y));
            tile.ground = Some(Item::new(4526));
            tile.items.push(Item::new(id));
        }
        map.tile_mut(pos(101, 101)).items.push(Item::new(200));
        map
    }

    fn request(target: &str) -> WallReplacementRequest {
        WallReplacementRequest {
            target: target.to_owned(),
            floors: BTreeSet::from([8]),
            sources: BTreeSet::from(["stone wall".to_owned()]),
            include_shared: true,
            replace_railings: true,
            ..WallReplacementRequest::default()
        }
    }

    #[test]
    fn room_scan_plan_commit_undo() {
        let walls = WallBrushes::from_materials(&materials());
        let items = items();
        let engine = BuildingWalls::new(&walls, Some(&items));
        let mut map = building_map();
        // Door keeps its action id through the replacement.
        map.tile_mut(pos(102, 103)).items[0].attributes = vec![ItemAttribute::ActionId(77)];

        assert!(engine.has_building_wall(map.tiles.get(&pos(101, 103))));
        assert!(!engine.has_building_wall(map.tiles.get(&pos(102, 101))));
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::Room, -1);
        assert!(scan.is_valid());
        assert!(scan.enclosed && !scan.open_to_street);
        assert_eq!(scan.origin_brush.as_deref(), Some("stone wall"));
        assert_eq!(scan.floors.len(), 1);
        // 14 perimeter pieces (door + window included) + the railing.
        assert_eq!(scan.wall_count(), 15);
        assert_eq!(scan.unknown_walls, 0);

        let plan = engine.plan(&scan, &request("wooden wall"));
        assert!(plan.is_usable() && !plan.is_complete());
        assert_eq!(plan.wall_count, 12);
        assert_eq!(plan.door_count, 1);
        assert_eq!(plan.window_count, 0);
        assert_eq!(plan.missing_openings, 1);
        assert_eq!(plan.railing.as_deref(), Some("wooden railing"));
        assert_eq!(plan.railing_count, 1);
        assert_eq!(plan.railings_changed, 1);
        assert_eq!(plan.floor_count, 1);
        // 12 walls + door + railing; the window stays (no equivalent).
        assert_eq!(plan.changes.len(), 14);
        let window = plan
            .openings
            .iter()
            .find(|group| group.kind == DoorKind::Window)
            .unwrap();
        assert!(window.missing && window.sample_item == 112);
        assert_eq!(window.closest_type, DoorKind::Undefined);

        let preview = engine.preview_tiles(&map, &plan);
        assert_eq!(preview.len(), 14);
        assert_eq!(map.tiles[&pos(101, 103)].items[0].id, 100);

        let mut history = History::new();
        history.push(engine.commit(&mut map, &plan));
        assert_eq!(map.tiles[&pos(101, 103)].items[0].id, 300);
        assert_eq!(map.tiles[&pos(102, 103)].items[0].id, 310);
        assert_eq!(
            map.tiles[&pos(102, 103)].items[0].attributes,
            vec![ItemAttribute::ActionId(77)]
        );
        assert_eq!(map.tiles[&pos(102, 100)].items[0].id, 112);
        assert_eq!(map.tiles[&pos(101, 101)].items[0].id, 400);
        assert_eq!(map.tiles[&pos(100, 100)].items[0].id, 302);
        history.undo(&mut map);
        assert_eq!(map.tiles[&pos(101, 103)].items[0].id, 100);
        history.redo(&mut map);
        assert_eq!(map.tiles[&pos(101, 103)].items[0].id, 300);
    }

    #[test]
    fn missing_opening_actions_and_problem_style() {
        let walls = WallBrushes::from_materials(&materials());
        let items = items();
        let engine = BuildingWalls::new(&walls, Some(&items));
        let map = building_map();
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::Room, -1);

        // Window replaced with a plain wall piece on request.
        let mut req = request("wooden wall");
        req.opening_actions
            .insert(DoorKind::Window, OpeningAction::ReplaceWithWall);
        let plan = engine.plan(&scan, &req);
        assert!(plan
            .changes
            .iter()
            .any(|change| change.position == pos(102, 100) && change.to_item == 300));
        assert_eq!(plan.window_count, 1);

        // Excluded and shared handling, floor filter.
        let mut req = request("wooden wall");
        req.excluded.insert(pos(101, 103));
        let plan = engine.plan(&scan, &req);
        assert_eq!(plan.wall_count, 11);
        let mut req = request("wooden wall");
        req.floors.clear();
        assert!(engine.plan(&scan, &req).changes.is_empty());

        // A style without corner pieces cannot take this building.
        let plan = engine.plan(&scan, &request("partial wall"));
        assert!(!plan.is_usable());
        assert!(plan.changes.is_empty());
        assert!(plan.problem.unwrap().contains("floor 8"));

        // Unknown target: empty, unusable-by-emptiness plan.
        assert!(engine.plan(&scan, &request("nope")).changes.is_empty());
    }

    #[test]
    fn connected_walls_and_archway() {
        let walls = WallBrushes::from_materials(&materials());
        let items = items();
        let engine = BuildingWalls::new(&walls, Some(&items));
        let mut map = building_map();
        // Loose archway instead of the door: it belongs to the stone
        // walls on both sides.
        map.tile_mut(pos(102, 103)).items[0].id = 900;
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::ConnectedWalls, -1);
        assert!(scan.is_valid() && !scan.enclosed);
        assert_eq!(scan.wall_count(), 14);
        let archway = scan.floors[0]
            .walls
            .iter()
            .find(|wall| wall.item_id == 900)
            .unwrap();
        assert_eq!(archway.opening, DoorKind::Archway);
        assert_eq!(archway.alignment, WallAlignment::Horizontal);
        // Archway's closest alternative in wooden wall is a normal door.
        let mut req = request("wooden wall");
        req.opening_actions
            .insert(DoorKind::Archway, OpeningAction::UseClosest);
        let plan = engine.plan(&scan, &req);
        assert!(plan
            .changes
            .iter()
            .any(|change| change.from_item == 900 && change.to_item == 310));

        // add_wall_to_scan picks up the railing the connected scan
        // left out; empty positions and other floors refuse.
        let mut scan = scan;
        assert!(engine.add_wall_to_scan(&mut scan, &map, pos(101, 101)));
        assert!(!engine.add_wall_to_scan(&mut scan, &map, pos(102, 101)));
        assert!(!engine.add_wall_to_scan(&mut scan, &map, Position::new(101, 103, 7)));
    }

    #[test]
    fn house_scope_and_styles() {
        let walls = WallBrushes::from_materials(&materials());
        let items = items();
        let engine = BuildingWalls::new(&walls, Some(&items));
        let mut map = building_map();
        for x in 101..=103 {
            for y in 101..=102 {
                map.tile_mut(pos(x, y)).house_id = Some(5);
            }
        }
        map.houses.push(House {
            id: 5,
            name: "Stone House".to_owned(),
            ..House::default()
        });
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::House, -1);
        assert!(scan.is_valid() && scan.enclosed);
        assert_eq!(scan.house, 5);
        assert_eq!(scan.house_name, "Stone House");
        assert_eq!(scan.wall_count(), 15);

        // Full styles for a full source, low styles for a railing.
        let styles = engine.collect_wall_styles("stone wall");
        let names: Vec<&str> = styles.iter().map(|style| style.brush.as_str()).collect();
        assert_eq!(names, ["partial wall", "stone wall", "wooden wall"]);
        assert_eq!(styles[1].run_item, 100);
        assert_eq!(styles[1].corner_item, 102);
        let low = engine.collect_wall_styles("stone railing");
        let names: Vec<&str> = low.iter().map(|style| style.brush.as_str()).collect();
        assert_eq!(names, ["stone railing", "wooden railing"]);
        assert!(engine.is_low_wall_style("stone railing"));
        assert!(!engine.is_low_wall_style("stone wall"));
        assert_eq!(opening_name(DoorKind::Locked, true), "locked doors");
        assert_eq!(opening_name(DoorKind::Undefined, false), "opening");
    }

    #[test]
    fn audit_quirks() {
        // Header defaults: shared walls and railings included.
        let default = WallReplacementRequest::default();
        assert!(default.include_shared && default.replace_railings);

        let walls = WallBrushes::from_materials(&materials());
        let mut items = items();
        let engine = BuildingWalls::new(&walls, Some(&items));
        let mut map = building_map();

        // A tile house id with no registered house finds no house
        // (`getHouse` returns null) and the scan falls back to the
        // building instead of scanning the stray tiles as a house.
        for x in 101..=103 {
            for y in 101..=102 {
                map.tile_mut(pos(x, y)).house_id = Some(9);
            }
        }
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::House, -1);
        assert_eq!(scan.house, 0);
        assert_eq!(scan.wall_count(), 15);

        // `findMainHouse`: the smallest id wins a tie.
        let mut tie_map = Map::default();
        let mut rooms = BTreeSet::new();
        for (index, house) in [7_u32, 7, 3, 3].into_iter().enumerate() {
            let position = pos(101 + index as i32, 101);
            tie_map.tile_mut(position).house_id = Some(house);
            rooms.insert(position);
        }
        for id in [3, 7] {
            tie_map.houses.push(House {
                id,
                ..House::default()
            });
        }
        assert_eq!(BuildingWalls::find_main_house(&tie_map, &rooms), Some(3));

        // Sources are brush identities: a case-twin name matches
        // nothing.
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::Room, -1);
        let mut req = request("wooden wall");
        req.sources = BTreeSet::from(["Stone Wall".to_owned()]);
        assert_eq!(engine.plan(&scan, &req).wall_count, 0);

        // A no-op replacement still commits an action (the
        // original adds a Change per deep-copied tile), and a
        // stale plan previews nothing for a missing tile.
        let noop = WallReplacementPlan {
            changes: vec![WallChange {
                position: pos(101, 103),
                from_item: 100,
                to_item: 100,
            }],
            ..WallReplacementPlan::default()
        };
        let mut committed = map.clone();
        assert!(!engine.commit(&mut committed, &noop).is_empty());
        let stale = WallReplacementPlan {
            changes: vec![WallChange {
                position: pos(200, 200),
                from_item: 100,
                to_item: 300,
            }],
            ..WallReplacementPlan::default()
        };
        assert!(engine.preview_tiles(&map, &stale).is_empty());

        // With a database, the item-type stamps classify: an id
        // the database does not know is the dummy type (never a
        // wall), and `border_alignment` is the wall alignment.
        let empty = ItemDatabase::default();
        let dummy = BuildingWalls::new(&walls, Some(&empty));
        assert!(!dummy.has_building_wall(map.tiles.get(&pos(101, 103))));
        items.get_mut(100).unwrap().border_alignment = WallAlignment::Vertical as u8;
        let engine = BuildingWalls::new(&walls, Some(&items));
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::Room, -1);
        let wall = scan.floors[0]
            .walls
            .iter()
            .find(|wall| wall.position == pos(101, 103))
            .unwrap();
        assert_eq!(wall.alignment, WallAlignment::Vertical);
    }

    #[test]
    fn scan_without_items_or_wall() {
        let walls = WallBrushes::from_materials(&materials());
        let engine = BuildingWalls::new(&walls, None);
        let map = building_map();
        // No wall at the origin: invalid scan, no panic.
        let scan = engine.scan(&map, pos(102, 101), BuildingScope::Building, -1);
        assert!(!scan.is_valid());
        // Without an item database the room still scans (walls are
        // assumed blocking), and the plan still resolves.
        let scan = engine.scan(&map, pos(101, 103), BuildingScope::Room, -1);
        assert!(scan.is_valid() && scan.enclosed);
        let plan = engine.plan(&scan, &request("wooden wall"));
        assert_eq!(plan.wall_count, 12);
    }
}
