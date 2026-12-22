//! Wall brush + wall decoration + door brush, ported from
//! `wall_brush.cpp`, the wall tables in `brush_tables.cpp`, the door
//! brush in `brush.cpp` and the wall parts of `tile.cpp`.
//!
//! [`WallBrushes`] resolves a [`MaterialsDatabase`] into the runtime
//! structures the original builds by mutating global item types: which
//! brush/alignment/door-kind each wall item belongs to, each brush's
//! pieces and doors per alignment, friend/redirect/railing links.
//!
//! Deviations, all where the original needs data not ported yet or is
//! internally inconsistent:
//! - Item insertion order on a tile is append; the original inserts by
//!   `alwaysOnBottom`/`alwaysOnTopOrder` from the item database, which
//!   is not wired into the editor yet (same gap as ground borders).
//! - Friend/redirect/railing references were resolved by exact name
//!   against earlier-defined brushes at materials load; a redirect
//!   cycle formed only through a later redefinition is rejected in
//!   definition order here, chronologically in the original, and
//!   `visible_in_palette` does not check tileset/brush load order.
//! - Classification comes from the materials pieces, not item-type
//!   stamps: an id with no item type, or already claimed by another
//!   brush, aborts the original's brush load at that entry, while
//!   here the whole node loads and the first brush keeps the
//!   classification (a warning is recorded). A wall-typed item with
//!   no classification survives `doWalls` here; the original's final
//!   `cleanWalls` deletes it. Pieces whose type is unknown or
//!   spriteless are placed here; `Item::Create` drops them there.
//! - `hasBorderBlockingWall` also counts non-door walls that block
//!   missiles; that flag lives in the item database, so
//!   [`WallBrushes::border_blocking_door_items`] covers the door half
//!   and the caller adds missile-blocking wall ids.
//! - Door auto-assign (`AUTO_ASSIGN_DOORID`) scans house tiles by
//!   door-id attribute; a house tile whose house is not registered
//!   still gets an id where the original dereferences the missing
//!   house.
//! - The editor/GUI layer around the brush (footprint perimeter,
//!   Alt isolated run, automagic borderize batch, the
//!   `cleanWalls(isWall())` clean-all before draw/undraw that makes
//!   GUI decoration painting a no-op in the original) lives in the
//!   editor/map_display modules and is not replicated here.

use std::collections::{BTreeSet, HashMap};

use rme_core::{Item, Map, Position, Tile};
use rme_data::{DoorKind, MaterialsDatabase, WallAlignment, WallTileAlignment};

use crate::{Action, ActionBuilder, ActionKind};

/// Neighbour bits in the wall tables (`WALLTILE_*`): north, west, east,
/// south — the order `doWalls` fills its `neighbours[4]`.
const NORTH: usize = WallTileAlignment::North.mask();
const WEST: usize = WallTileAlignment::West.mask();
const EAST: usize = WallTileAlignment::East.mask();
const SOUTH: usize = WallTileAlignment::South.mask();

use WallAlignment as W;

/// `WallBrush::full_border_types`: neighbour mask → exact shape.
const FULL_BORDER_TYPES: [WallAlignment; 16] = [
    W::Pole,              // -
    W::SouthEnd,          // N
    W::EastEnd,           // W
    W::NorthwestDiagonal, // N|W
    W::WestEnd,           // E
    W::NortheastDiagonal, // N|E
    W::Horizontal,        // W|E
    W::SouthT,            // N|W|E
    W::NorthEnd,          // S
    W::Vertical,          // N|S
    W::SouthwestDiagonal, // W|S
    W::EastT,             // N|W|S
    W::SoutheastDiagonal, // E|S
    W::WestT,             // N|E|S
    W::NorthT,            // W|E|S
    W::Intersection,      // N|W|E|S
];

/// `WallBrush::half_border_types`: neighbour mask → basic shape, tried
/// when the brush has no piece for the full shape.
const HALF_BORDER_TYPES: [WallAlignment; 16] = [
    W::Pole,              // -
    W::Vertical,          // N
    W::Horizontal,        // W
    W::NorthwestDiagonal, // N|W
    W::Pole,              // E
    W::Vertical,          // N|E
    W::Horizontal,        // W|E
    W::NorthwestDiagonal, // N|W|E
    W::Pole,              // S
    W::Vertical,          // N|S
    W::Horizontal,        // W|S
    W::NorthwestDiagonal, // N|W|S
    W::Pole,              // E|S
    W::Vertical,          // N|E|S
    W::Horizontal,        // W|E|S
    W::NorthwestDiagonal, // N|W|E|S
];

/// The basic shape a wall takes when a brush has no piece for the exact
/// one (`WallBrush::getSimplifiedAlignment`).
pub fn simplified_alignment(alignment: WallAlignment) -> WallAlignment {
    for mask in 0..16 {
        if FULL_BORDER_TYPES[mask] == alignment {
            return HALF_BORDER_TYPES[mask];
        }
    }
    alignment
}

/// Classification of one wall item id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WallItemInfo {
    brush: usize,
    alignment: WallAlignment,
    /// `Some((kind, open))` for door/window pieces.
    door: Option<(DoorKind, bool)>,
    hate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DoorEntry {
    id: u16,
    kind: DoorKind,
    open: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ResolvedWall {
    name: String,
    decoration: bool,
    /// `(item id, chance)` per alignment, definition order.
    pieces: [Vec<(u16, i32)>; 17],
    doors: [Vec<DoorEntry>; 17],
    friends: Vec<String>,
    hate_friends: bool,
    redirect: Option<usize>,
    railing: Option<usize>,
    is_railing: bool,
    /// Listed in a tileset (`Brush::flagAsVisible`): shown in palettes
    /// and offered as a replacement wall style.
    visible: bool,
}

impl ResolvedWall {
    fn total_chance(&self, alignment: WallAlignment) -> i64 {
        self.pieces[alignment as usize]
            .iter()
            .map(|(_, chance)| i64::from(*chance))
            .sum()
    }

    fn friend_of(&self, other_name: &str) -> bool {
        // Exact names, as `Brushes::getBrush` resolves the list at
        // load, and no `all` wildcard: `WallBrush::load` has the
        // generic-friend push commented out, unlike ground.
        let listed = self.friends.iter().any(|name| name == other_name);
        listed != self.hate_friends
    }

    /// Weighted pick among one alignment's pieces, as the original:
    /// roll in `1..=total`, first cumulative chance reaching it.
    /// `None` when the alignment has no pieces or non-positive total
    /// chance (the original's `total_chance <= 0` guard; callers
    /// decide between first-piece fallback and redirect).
    fn pick_piece(&self, alignment: WallAlignment, roll: &mut dyn FnMut() -> u32) -> Option<u16> {
        let total = self.total_chance(alignment);
        if total <= 0 {
            return None;
        }
        let roll = (u64::from(roll()) % total as u64) as i64 + 1;
        let mut cumulative: i64 = 0;
        for (id, chance) in &self.pieces[alignment as usize] {
            cumulative += i64::from(*chance);
            if roll <= cumulative {
                return Some(*id);
            }
        }
        None
    }
}

#[derive(Debug, Default)]
pub struct WallBrushes {
    brushes: Vec<ResolvedWall>,
    items: HashMap<u16, WallItemInfo>,
    pub warnings: Vec<String>,
}

impl WallBrushes {
    pub fn from_materials(database: &MaterialsDatabase) -> Self {
        let mut engine = WallBrushes::default();
        let defs: Vec<_> = database
            .brushes
            .iter()
            .filter(|brush| brush.is_wall())
            .collect();
        // Friend/redirect/railing names were resolved through
        // `getBrush` at load: exact case, already-defined brushes.
        let index: HashMap<&str, usize> = defs
            .iter()
            .enumerate()
            .map(|(i, brush)| (brush.name.as_str(), i))
            .collect();

        let visible: std::collections::HashSet<&str> = database
            .tilesets
            .iter()
            .flat_map(|tileset| tileset.terrain_brushes.iter().map(String::as_str))
            .collect();
        for (brush_index, def) in defs.iter().enumerate() {
            let mut resolved = ResolvedWall {
                name: def.name.clone(),
                decoration: def.is_wall_decoration(),
                visible: visible.contains(def.name.as_str()),
                friends: def.friends.clone(),
                hate_friends: def.hate_friends,
                ..ResolvedWall::default()
            };
            for (alignment, item) in &def.wall_items {
                let Ok(id) = u16::try_from(item.id) else {
                    continue;
                };
                resolved.pieces[*alignment as usize].push((id, item.chance));
            }
            for door in &def.wall_doors {
                let Ok(id) = u16::try_from(door.id) else {
                    continue;
                };
                resolved.doors[door.alignment as usize].push(DoorEntry {
                    id,
                    kind: door.kind,
                    open: door.open,
                });
            }
            // Classification follows the loader's stamp order (last
            // stamp wins); manually built defs without stamps fall
            // back to items-then-doors.
            if def.wall_stamps.is_empty() {
                for (alignment, item) in &def.wall_items {
                    if let Ok(id) = u16::try_from(item.id) {
                        engine.classify(
                            id,
                            WallItemInfo {
                                brush: brush_index,
                                alignment: *alignment,
                                door: None,
                                hate: false,
                            },
                            &defs,
                        );
                    }
                }
                for door in &def.wall_doors {
                    if let Ok(id) = u16::try_from(door.id) {
                        engine.classify(
                            id,
                            WallItemInfo {
                                brush: brush_index,
                                alignment: door.alignment,
                                door: Some((door.kind, door.open)),
                                hate: door.hate,
                            },
                            &defs,
                        );
                    }
                }
            } else {
                for stamp in &def.wall_stamps {
                    if let Ok(id) = u16::try_from(stamp.id) {
                        engine.classify(
                            id,
                            WallItemInfo {
                                brush: brush_index,
                                alignment: stamp.alignment,
                                door: stamp.door,
                                hate: stamp.hate,
                            },
                            &defs,
                        );
                    }
                }
            }
            engine.brushes.push(resolved);
        }

        // Redirect and railing links, resolved by name. A redirect that
        // would form a cycle is dropped with a warning, as in the
        // original loader.
        for (brush_index, def) in defs.iter().enumerate() {
            if let Some(redirect) = &def.redirect {
                match index.get(redirect.as_str()) {
                    Some(&target) => {
                        let mut next = Some(target);
                        let mut cycle = false;
                        while let Some(current) = next {
                            if current == brush_index {
                                cycle = true;
                                break;
                            }
                            next = engine.brushes[current].redirect;
                        }
                        if cycle {
                            engine.warnings.push(format!(
                                "wall brush {} would create a redirect cycle through {redirect}",
                                def.name
                            ));
                        } else {
                            engine.brushes[brush_index].redirect = Some(target);
                        }
                    }
                    None => engine.warnings.push(format!(
                        "wall brush {} redirects to unknown brush {redirect}",
                        def.name
                    )),
                }
            }
            if let Some(railing) = &def.railing {
                match index.get(railing.as_str()) {
                    Some(&target) => {
                        engine.brushes[brush_index].railing = Some(target);
                    }
                    None => engine.warnings.push(format!(
                        "wall brush {} railing {railing:?} is not a wall brush",
                        def.name
                    )),
                }
            }
            // Every railing link ever loaded marks its target, even
            // one a later link replaced (`railingOfWall` is never
            // cleared in the original).
            for railing in &def.railing_targets {
                if let Some(&target) = index.get(railing.as_str()) {
                    engine.brushes[target].is_railing = true;
                }
            }
        }
        engine
    }

    fn classify(&mut self, id: u16, info: WallItemInfo, defs: &[&rme_data::BrushDef]) {
        match self.items.get_mut(&id) {
            Some(existing) if existing.brush != info.brush => {
                self.warnings.push(format!(
                    "wall item {id} in two brushes: {} and {}",
                    defs[existing.brush].name, defs[info.brush].name
                ));
            }
            Some(existing) => {
                // Same brush re-listing the id: the loader restamps
                // the type, so the last alignment wins and a door
                // entry restamps open/hate, but a plain entry does
                // not clear `isBrushDoor`/`isOpen`/`wall_hate_me`.
                // The door kind keeps the first entry's, as
                // `getDoorTypeFromID` scans the door lists in order
                // (an `any` expansion reads back as `Window`).
                existing.alignment = info.alignment;
                if let Some((kind, open)) = info.door {
                    existing.door = Some((existing.door.map_or(kind, |(kind, _)| kind), open));
                    existing.hate = info.hate;
                }
            }
            None => {
                self.items.insert(id, info);
            }
        }
    }

    pub fn brush_count(&self) -> usize {
        self.brushes.len()
    }

    pub fn brush_names(&self) -> impl Iterator<Item = &str> {
        self.brushes.iter().map(|brush| brush.name.as_str())
    }

    pub fn wall_item_count(&self) -> usize {
        self.items.len()
    }

    fn brush_index(&self, name: &str) -> Option<usize> {
        // Exact name first, as `Brushes::getBrush` resolves; the
        // case-insensitive fallback is for palette/CLI convenience.
        self.brushes
            .iter()
            .position(|brush| brush.name == name)
            .or_else(|| {
                self.brushes
                    .iter()
                    .position(|brush| brush.name.eq_ignore_ascii_case(name))
            })
    }

    pub fn has_brush(&self, name: &str) -> bool {
        self.brush_index(name).is_some()
    }

    pub fn is_decoration(&self, name: &str) -> bool {
        self.brush_index(name)
            .is_some_and(|index| self.brushes[index].decoration)
    }

    pub fn is_railing(&self, name: &str) -> bool {
        self.brush_index(name)
            .is_some_and(|index| self.brushes[index].is_railing)
    }

    pub fn railing_of(&self, name: &str) -> Option<&str> {
        let index = self.brush_index(name)?;
        self.brushes[index]
            .railing
            .map(|target| self.brushes[target].name.as_str())
    }

    /// `WallBrush::hasPole`, following the redirect chain.
    pub fn has_pole(&self, name: &str) -> bool {
        self.brush_index(name)
            .is_some_and(|index| self.chain_has_pole(index))
    }

    fn chain_has_pole(&self, brush: usize) -> bool {
        self.chain(brush)
            .any(|index| !self.brushes[index].pieces[W::Pole as usize].is_empty())
    }

    /// The brush and its redirect chain, cycle-safe.
    fn chain(&self, brush: usize) -> impl Iterator<Item = usize> + '_ {
        let mut seen = BTreeSet::new();
        let mut current = Some(brush);
        std::iter::from_fn(move || {
            let index = current?;
            if !seen.insert(index) {
                current = None;
                return None;
            }
            current = self.brushes[index].redirect;
            Some(index)
        })
    }

    pub fn is_wall_item(&self, item_id: u16) -> bool {
        self.items.contains_key(&item_id)
    }

    pub fn wall_item_ids(&self) -> impl Iterator<Item = u16> + '_ {
        self.items.keys().copied()
    }

    pub fn wall_brush_of_item(&self, item_id: u16) -> Option<&str> {
        self.items
            .get(&item_id)
            .map(|info| self.brushes[info.brush].name.as_str())
    }

    pub fn alignment_of_item(&self, item_id: u16) -> Option<WallAlignment> {
        self.items.get(&item_id).map(|info| info.alignment)
    }

    pub fn door_kind_of_item(&self, item_id: u16) -> Option<DoorKind> {
        self.items
            .get(&item_id)
            .and_then(|info| info.door.map(|(kind, _)| kind))
    }

    /// Open state of a door/window piece (`ItemType::isOpen`, stamped
    /// by the wall brush loader); `None` for plain wall pieces.
    pub fn door_open_of_item(&self, item_id: u16) -> Option<bool> {
        self.items
            .get(&item_id)
            .and_then(|info| info.door.map(|(_, open)| open))
    }

    /// The open state comparisons read: `ItemType::isOpen`, stamped
    /// by the last door entry for the id, which can differ from an
    /// individual door entry's own `open` attribute when an id is
    /// listed more than once.
    fn stamped_open(&self, door: &DoorEntry) -> bool {
        self.items
            .get(&door.id)
            .and_then(|info| info.door.map(|(_, open)| open))
            .unwrap_or(door.open)
    }

    /// `WallBrush::getDoorTypeFromID` for a named brush, following
    /// redirects; `Undefined` when the brush has no such door.
    pub fn door_kind_for_brush_item(&self, brush_name: &str, item_id: u16) -> DoorKind {
        self.brush_index(brush_name)
            .map_or(DoorKind::Undefined, |brush| {
                self.door_kind_in_chain(brush, item_id)
            })
    }

    /// Whether the brush is listed in a tileset (`visibleInPalette`).
    pub fn visible_in_palette(&self, name: &str) -> bool {
        self.brush_index(name)
            .is_some_and(|index| self.brushes[index].visible)
    }

    /// Door/window item ids of non-decoration walls: the half of
    /// `Tile::hasBorderBlockingWall` decidable without the item
    /// database (see module docs).
    pub fn border_blocking_door_items(&self) -> impl Iterator<Item = u16> + '_ {
        self.items.iter().filter_map(|(id, info)| {
            (info.door.is_some() && !self.brushes[info.brush].decoration).then_some(*id)
        })
    }

    /// `WallBrush::hasWall`: the item is a piece or door of this brush
    /// (or its redirect chain) at the item's own alignment.
    fn has_wall(&self, brush: usize, item_id: u16) -> bool {
        let Some(info) = self.items.get(&item_id) else {
            return false;
        };
        self.chain(brush).any(|index| {
            let resolved = &self.brushes[index];
            resolved.pieces[info.alignment as usize]
                .iter()
                .any(|(id, _)| *id == item_id)
                || resolved.doors[info.alignment as usize]
                    .iter()
                    .any(|door| door.id == item_id)
        })
    }

    /// `WallBrush::getWallItemID`: deterministic pick by seed, following
    /// redirects; first piece when total chance is zero.
    pub fn wall_item_id(
        &self,
        brush_name: &str,
        alignment: WallAlignment,
        seed: u32,
    ) -> Option<u16> {
        let brush = self.brush_index(brush_name)?;
        for index in self.chain(brush) {
            let resolved = &self.brushes[index];
            let pieces = &resolved.pieces[alignment as usize];
            if pieces.is_empty() {
                continue;
            }
            let total = resolved.total_chance(alignment);
            if total > 0 {
                let roll = (u64::from(seed) % total as u64) as i64 + 1;
                let mut cumulative: i64 = 0;
                for (id, chance) in pieces {
                    cumulative += i64::from(*chance);
                    if roll <= cumulative {
                        return Some(*id);
                    }
                }
            }
            return pieces.first().map(|(id, _)| *id);
        }
        None
    }

    /// `WallBrush::getDoorItemID`, following redirects.
    pub fn door_item_id(
        &self,
        brush_name: &str,
        alignment: WallAlignment,
        kind: DoorKind,
        open: bool,
    ) -> Option<u16> {
        let brush = self.brush_index(brush_name)?;
        self.door_item_id_in_chain(brush, alignment, kind, open)
    }

    fn door_item_id_in_chain(
        &self,
        brush: usize,
        alignment: WallAlignment,
        kind: DoorKind,
        open: bool,
    ) -> Option<u16> {
        for index in self.chain(brush) {
            for door in &self.brushes[index].doors[alignment as usize] {
                if door.kind == kind && self.stamped_open(door) == open {
                    return Some(door.id);
                }
            }
        }
        None
    }

    /// `WallBrush::getDoorTypeFromID`, following redirects. Note the
    /// original returns the first kind listed for the id, which for an
    /// `any`-expanded door is `Window`.
    fn door_kind_in_chain(&self, brush: usize, item_id: u16) -> DoorKind {
        for index in self.chain(brush) {
            for doors in &self.brushes[index].doors {
                for door in doors {
                    if door.id == item_id {
                        return door.kind;
                    }
                }
            }
        }
        DoorKind::Undefined
    }

    /// Paints a wall (or wall-decoration) brush over `positions` as one
    /// undoable action. With `automagic`, painted tiles and their
    /// cardinal neighbours are re-wallized (`doWalls`), as the editor
    /// does around a draw. Returns `None` for an unknown brush.
    pub fn paint(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.paint_inner(map, positions, None, brush_name, automagic, roll)
    }

    /// [`Self::paint`] with the editor's explicit
    /// `tilestoborder` list (the wall click/drag frame):
    /// with automagic, exactly those tiles are re-wallized,
    /// so a perimeter's deep interior keeps its seed pieces
    /// instead of being reshaped by a neighbourhood pass.
    pub fn paint_with_border(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: &[Position],
        brush_name: &str,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.paint_inner(map, positions, Some(border), brush_name, automagic, roll)
    }

    fn paint_inner(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: Option<&[Position]>,
        brush_name: &str,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        let brush = self.brush_index(brush_name)?;
        let mut builder = ActionBuilder::new(format!("Paint {}", self.brushes[brush].name));
        for &position in positions {
            if self.brushes[brush].decoration {
                self.draw_decoration(map, position, brush, &mut builder, roll);
            } else {
                self.draw_wall(map, position, brush, &mut builder, roll);
            }
        }
        if automagic && !self.brushes[brush].decoration {
            match border {
                Some(border) => {
                    for &position in border {
                        self.do_walls(map, position, &mut builder, roll);
                    }
                }
                None => {
                    for position in neighbourhood(positions) {
                        self.do_walls(map, position, &mut builder, roll);
                    }
                }
            }
        }
        Some(builder.finish(map))
    }

    /// Alt wall draw (`Editor::drawInternal` with `alt`): the
    /// drawn tiles are copied into the doodad buffer map, drawn
    /// and wallized there, and only those tiles commit — so the
    /// new pieces connect to each other but never to walls
    /// outside `positions`, those neighbours are not
    /// re-wallized, and automagic does not gate it. (The shift
    /// parameter that would cycle alignments exists only in
    /// the original's dead Alt-click branch, since Alt+left is
    /// the camera; Alt reaches here only pressed mid-drag or
    /// on a `dragging_draw` release.) Decoration brushes draw
    /// as in `paint` without automagic. Returns `None` for an
    /// unknown brush.
    pub fn paint_isolated(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        let brush = self.brush_index(brush_name)?;
        let mut builder = ActionBuilder::new(format!("Paint {}", self.brushes[brush].name));
        if self.brushes[brush].decoration {
            for &position in positions {
                self.draw_decoration(map, position, brush, &mut builder, roll);
            }
            return Some(builder.finish(map));
        }
        // The buffer map holds only the drawn tiles: stash the
        // neighbouring tiles so `do_walls` cannot see (or
        // reshape) walls outside the footprint, then restore
        // them untouched.
        let drawn: BTreeSet<Position> = positions.iter().copied().collect();
        let mut stashed: Vec<(Position, Tile)> = Vec::new();
        for &position in positions {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let neighbour = position.offset(dx, dy, 0);
                    if !drawn.contains(&neighbour) {
                        if let Some(tile) = map.tiles.remove(&neighbour) {
                            stashed.push((neighbour, tile));
                        }
                    }
                }
            }
        }
        for &position in positions {
            self.draw_wall(map, position, brush, &mut builder, roll);
        }
        for &position in positions {
            self.do_walls(map, position, &mut builder, roll);
        }
        for (position, tile) in stashed {
            map.tiles.insert(position, tile);
        }
        Some(builder.finish(map))
    }

    /// `WallBrush::draw` with the shift parameter (Alt-click): cycles
    /// the alignment of this brush's wall on the tile to the next shape
    /// the brush (or its redirect chain) has a piece for. When the tile
    /// has no wall of this brush, falls through to a normal draw, as in
    /// the original. No wallizing: the shifted shape is the point.
    pub fn shift_or_paint(
        &self,
        map: &mut Map,
        position: Position,
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        let brush = self.brush_index(brush_name)?;
        let mut builder = ActionBuilder::new(format!("Paint {}", self.brushes[brush].name));
        if self.brushes[brush].decoration {
            // `WallDecorationBrush::draw` ignores the shift parameter.
            self.draw_decoration(map, position, brush, &mut builder, roll);
            return Some(builder.finish(map));
        }
        let existing = map.tiles.get(&position).and_then(|tile| {
            tile.items.iter().position(|item| {
                self.items
                    .get(&item.id)
                    .is_some_and(|info| info.brush == brush)
            })
        });
        match existing {
            Some(item_index) => {
                let alignment = self.items[&map.tiles[&position].items[item_index].id].alignment;
                let mut new_id = None;
                'chain: for index in self.chain(brush) {
                    for step in 1..16u8 {
                        let candidate = WallAlignment::from_value((alignment as u8 + step) % 16);
                        if let Some(id) = self.brushes[index].pick_piece(candidate, roll) {
                            new_id = Some(id);
                            break 'chain;
                        }
                    }
                }
                if let Some(id) = new_id {
                    builder.tile_mut(map, position).items[item_index].id = id;
                }
            }
            None => self.draw_wall(map, position, brush, &mut builder, roll),
        }
        Some(builder.finish(map))
    }

    /// `WallBrush::undraw`: removes this brush's wall pieces (including
    /// redirect-chain pieces) from `positions`, re-wallizing the
    /// neighbourhood when `automagic` is on.
    pub fn undraw(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.undraw_inner(map, positions, None, brush_name, automagic, roll)
    }

    /// [`Self::undraw`] with the editor's explicit
    /// `tilestoborder` list: exactly those tiles are
    /// re-wallized under automagic (no footprint push, as
    /// in `Editor::drawInternal`'s wall branch).
    pub fn undraw_with_border(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: &[Position],
        brush_name: &str,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.undraw_inner(map, positions, Some(border), brush_name, automagic, roll)
    }

    fn undraw_inner(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: Option<&[Position]>,
        brush_name: &str,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        let brush = self.brush_index(brush_name)?;
        // Single-tile wall undraw is `ACTION_ERASE`; the vector
        // overload always batches as `ACTION_DRAW`.
        let kind = if positions.len() == 1 {
            ActionKind::Erase
        } else {
            ActionKind::Draw
        };
        let mut builder =
            ActionBuilder::new(format!("Erase {}", self.brushes[brush].name)).with_kind(kind);
        for &position in positions {
            if map.tiles.contains_key(&position) {
                let tile = builder.tile_mut(map, position);
                tile.items.retain(|item| !self.has_wall(brush, item.id));
            }
        }
        if automagic {
            match border {
                Some(border) => {
                    for &position in border {
                        self.do_walls(map, position, &mut builder, roll);
                    }
                }
                None => {
                    for position in neighbourhood(positions) {
                        self.do_walls(map, position, &mut builder, roll);
                    }
                }
            }
        }
        Some(builder.finish(map))
    }

    /// Recomputes wall shapes on `positions` (`Tile::wallize` /
    /// `WallBrush::doWalls`).
    pub fn wallize(
        &self,
        map: &mut Map,
        positions: &[Position],
        roll: &mut dyn FnMut() -> u32,
    ) -> Action {
        let mut builder = ActionBuilder::new("Wallize").with_kind(ActionKind::Borderize);
        self.wallize_into(&mut builder, map, positions, roll);
        builder.finish(map)
    }

    /// `wallize` into an existing builder (cut/paste/delete
    /// automagic shares the batch).
    pub fn wallize_into(
        &self,
        builder: &mut ActionBuilder,
        map: &mut Map,
        positions: &[Position],
        roll: &mut dyn FnMut() -> u32,
    ) {
        for &position in positions {
            self.do_walls(map, position, builder, roll);
        }
    }

    /// `WallBrush::draw`: clean this brush's walls off the tile, place
    /// one seed piece (pole if the brush has one, else horizontal,
    /// scanning alignments), leaving the exact shape to `doWalls`. A
    /// brush with no pieces at all (e.g. `broken wall`, whose
    /// `<alternate>` items the original ignores) places nothing.
    fn draw_wall(
        &self,
        map: &mut Map,
        position: Position,
        brush: usize,
        builder: &mut ActionBuilder,
        roll: &mut dyn FnMut() -> u32,
    ) {
        let mut id = None;
        'chain: for index in self.chain(brush) {
            let resolved = &self.brushes[index];
            let first = if resolved.total_chance(W::Pole) > 0 {
                W::Pole
            } else {
                W::Horizontal
            };
            for step in 0..16u8 {
                let alignment = WallAlignment::from_value((first as u8 + step) % 16);
                if let Some(picked) = resolved.pick_piece(alignment, roll) {
                    id = Some(picked);
                    break 'chain;
                }
            }
        }
        let tile = builder.tile_mut(map, position);
        tile.items.retain(|item| !self.has_wall(brush, item.id));
        if let Some(id) = id {
            tile.items.push(Item::new(id));
        }
    }

    /// `WallDecorationBrush::draw`: above every non-decoration wall on
    /// the tile, insert a decoration piece of the same alignment (door
    /// pieces matched by door kind, preferring the same open state).
    fn draw_decoration(
        &self,
        map: &mut Map,
        position: Position,
        brush: usize,
        builder: &mut ActionBuilder,
        roll: &mut dyn FnMut() -> u32,
    ) {
        if !map.tiles.contains_key(&position) {
            return;
        }
        let tile = builder.tile_mut(map, position);
        tile.items.retain(|item| !self.has_wall(brush, item.id));
        let mut index = 0;
        while index < tile.items.len() {
            let item_id = tile.items[index].id;
            let Some(info) = self.items.get(&item_id).copied() else {
                index += 1;
                continue;
            };
            if self.brushes[info.brush].decoration {
                index += 1;
                continue;
            }
            let decoration = &self.brushes[brush];
            let id = if let Some((_, open)) = info.door {
                let kind = self.door_kind_in_chain(info.brush, item_id);
                let mut discarded = None;
                let mut picked = None;
                for door in &decoration.doors[info.alignment as usize] {
                    if door.kind == kind {
                        if self.stamped_open(door) == open {
                            picked = Some(door.id);
                            break;
                        }
                        // Last wrong-open piece wins in
                        // `WallDecorationBrush::draw` (unlike
                        // `DoorBrush`, which keeps the first).
                        discarded = Some(door.id);
                    }
                }
                picked.or(discarded)
            } else {
                decoration.pick_piece(info.alignment, roll)
            };
            if let Some(id) = id {
                tile.items.insert(index + 1, Item::new(id));
                index += 1;
            }
            index += 1;
        }
    }

    /// Door brush (`DoorBrush::draw`): turn the first wall on each
    /// tile into a door/window of `kind`, preferring the requested
    /// open state (an existing door keeps its own), following the
    /// redirect chain, with the first wrong-open piece as fallback.
    /// Decorations directly above the wall follow, sharing the
    /// original's match state across the whole tile: once the wall
    /// matched perfectly a decoration's wrong-open piece is *not*
    /// used, and when the wall only close-matched the decoration is
    /// transformed to the wall's discarded piece. Decoration
    /// brushes are not redirect-followed. With
    /// `auto_assign_door_id` (`AUTO_ASSIGN_DOORID`) a door on a
    /// house tile is renumbered to the house's lowest free door id
    /// (its current id counts as taken), even when no piece of
    /// `kind` matched; only an `ITEM_TYPE_DOOR` piece counts as a
    /// door for this (`is_type_door`, from the item database —
    /// windows and archways are not renumbered).
    /// `transformItem` preserves attributes, except that a
    /// non-door becoming a door starts at door id 0.
    pub fn paint_door(
        &self,
        map: &mut Map,
        positions: &[Position],
        kind: DoorKind,
        open: bool,
        auto_assign_door_id: bool,
        is_type_door: &dyn Fn(u16) -> bool,
    ) -> Action {
        let mut builder = ActionBuilder::new("Paint door");
        for &position in positions {
            let Some(tile) = map.tiles.get(&position) else {
                continue;
            };
            let Some(wall_index) = tile
                .items
                .iter()
                .position(|item| self.items.contains_key(&item.id))
            else {
                continue;
            };
            let info = self.items[&tile.items[wall_index].id];
            let open = info.door.map(|(_, open)| open).unwrap_or(open);
            let house_id = tile.house_id;
            // Plan the transforms first: the match state is shared
            // between the wall and its decorations.
            let mut discarded_id = 0u16;
            let mut close_match = false;
            let mut perfect_match = false;
            let mut transforms: Vec<(usize, u16)> = Vec::new();
            'wall: for index in self.chain(info.brush) {
                for door in &self.brushes[index].doors[info.alignment as usize] {
                    if door.kind != kind {
                        continue;
                    }
                    if self.stamped_open(door) == open {
                        transforms.push((wall_index, door.id));
                        perfect_match = true;
                        break 'wall;
                    } else if !close_match {
                        discarded_id = door.id;
                        close_match = true;
                    }
                }
            }
            if !perfect_match && discarded_id != 0 {
                transforms.push((wall_index, discarded_id));
            }
            let mut index = wall_index + 1;
            while index < tile.items.len() {
                let Some(decoration) = self.items.get(&tile.items[index].id).copied() else {
                    break;
                };
                if !self.brushes[decoration.brush].decoration {
                    break;
                }
                for door in &self.brushes[decoration.brush].doors[info.alignment as usize] {
                    if door.kind != kind {
                        continue;
                    }
                    if self.stamped_open(door) == open {
                        transforms.push((index, door.id));
                        perfect_match = true;
                        break;
                    } else if !close_match {
                        discarded_id = door.id;
                        close_match = true;
                    }
                }
                if !perfect_match && discarded_id != 0 {
                    // The original reuses the shared discarded id
                    // here, which may be the wall's piece.
                    if transforms.last().map_or(true, |(at, _)| *at != index) {
                        transforms.push((index, discarded_id));
                    }
                }
                index += 1;
            }
            // The wall transform (if any) lands before the door-id
            // assignment, the decorations after it, as in the
            // original; the assignment scans the house with the
            // pending tile as it then stands.
            let (wall_transform, decoration_transforms) = match transforms.split_first() {
                Some((first, rest)) if first.0 == wall_index => (Some(*first), rest),
                _ => (None, transforms.as_slice()),
            };
            if let Some((at, id)) = wall_transform {
                self.transform_item(&mut builder, map, position, at, id);
            }
            if auto_assign_door_id {
                if let Some(house_id) = house_id {
                    let is_door = map
                        .tiles
                        .get(&position)
                        .is_some_and(|tile| is_type_door(tile.items[wall_index].id));
                    if is_door {
                        let mut taken = [false; 256];
                        for tile in map.tiles.values() {
                            if tile.house_id != Some(house_id) {
                                continue;
                            }
                            for item in &tile.items {
                                if is_type_door(item.id)
                                    && item.attributes.iter().any(|attr| {
                                        matches!(attr, rme_core::ItemAttribute::HouseDoorId(_))
                                    })
                                {
                                    taken[item.door_id() as usize] = true;
                                }
                            }
                        }
                        let empty = (1..256).find(|id| !taken[*id]).map_or(0, |id| id as u8);
                        builder.tile_mut(map, position).items[wall_index].set_door_id(empty);
                    }
                }
            }
            for &(at, id) in decoration_transforms {
                self.transform_item(&mut builder, map, position, at, id);
            }
        }
        builder.finish(map)
    }

    /// `transformItem` on one tile item: swap the id in place,
    /// keeping attributes; a non-door becoming a door loses any
    /// stale door-id attribute (the new `Door` starts at 0).
    fn transform_item(
        &self,
        builder: &mut ActionBuilder,
        map: &mut Map,
        position: Position,
        index: usize,
        id: u16,
    ) {
        let was_door = map.tiles.get(&position).is_some_and(|tile| {
            self.items
                .get(&tile.items[index].id)
                .is_some_and(|info| info.door.is_some())
        });
        let item = &mut builder.tile_mut(map, position).items[index];
        item.id = id;
        if !was_door {
            item.attributes
                .retain(|attr| !matches!(attr, rme_core::ItemAttribute::HouseDoorId(_)));
        }
    }

    /// Exact open-state match first, then any piece of the kind,
    /// following the redirect chain (`DoorBrush::draw`'s two passes).
    fn door_match(
        &self,
        brush: usize,
        alignment: WallAlignment,
        kind: DoorKind,
        open: bool,
    ) -> Option<u16> {
        let mut discarded = None;
        for index in self.chain(brush) {
            for door in &self.brushes[index].doors[alignment as usize] {
                if door.kind == kind {
                    if self.stamped_open(door) == open {
                        return Some(door.id);
                    }
                    discarded.get_or_insert(door.id);
                }
            }
        }
        discarded
    }

    /// `DoorBrush::canDraw`: the tile's first wall can become `kind`.
    pub fn can_paint_door(&self, map: &Map, position: Position, kind: DoorKind) -> bool {
        let Some(tile) = map.tiles.get(&position) else {
            return false;
        };
        let Some(info) = tile
            .items
            .iter()
            .find_map(|item| self.items.get(&item.id).copied())
        else {
            return false;
        };
        let open = info.door.map(|(_, open)| open).unwrap_or(false);
        self.door_match(info.brush, info.alignment, kind, open)
            .is_some()
    }

    /// `DoorBrush::undraw`: replace the first door on each tile with a
    /// plain wall piece of its brush, then wallize the tile when
    /// `automagic` is on.
    pub fn undraw_door(
        &self,
        map: &mut Map,
        positions: &[Position],
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Action {
        // Door batches are `ACTION_DRAW` even when undrawing.
        let mut builder = ActionBuilder::new("Erase door");
        for &position in positions {
            let Some(tile) = map.tiles.get(&position) else {
                continue;
            };
            let Some(door_index) = tile.items.iter().position(|item| {
                self.items
                    .get(&item.id)
                    .is_some_and(|info| info.door.is_some())
            }) else {
                continue;
            };
            let brush = self.items[&tile.items[door_index].id].brush;
            // `DoorBrush::undraw` calls the owning brush's draw: a
            // plain wall brush cleans its walls (the door included)
            // and places a seed piece, a decoration brush redraws
            // its decoration over the wall; wallize then shapes it.
            if self.brushes[brush].decoration {
                self.draw_decoration(map, position, brush, &mut builder, roll);
            } else {
                self.draw_wall(map, position, brush, &mut builder, roll);
            }
            if automagic {
                self.do_walls(map, position, &mut builder, roll);
            }
        }
        builder.finish(map)
    }

    /// `DoorBrush::switchDoor` on the tile's first door (the GUI's
    /// tile-level selection cannot name a later one).
    pub fn switch_door(&self, map: &mut Map, position: Position) -> Action {
        let door_index = map.tiles.get(&position).and_then(|tile| {
            tile.items.iter().position(|item| {
                self.items
                    .get(&item.id)
                    .is_some_and(|info| info.door.is_some())
            })
        });
        match door_index {
            Some(index) => self.switch_door_at(map, position, index),
            None => ActionBuilder::new("Switch door")
                .with_kind(ActionKind::SwitchDoor)
                .finish(map),
        }
    }

    /// `DoorBrush::switchDoor(item)`: toggle open/closed of the
    /// door at `item_index`, if its owning brush (no redirect) has
    /// the other state of the same kind at that alignment. A
    /// non-door index does nothing (the original asserts).
    pub fn switch_door_at(&self, map: &mut Map, position: Position, item_index: usize) -> Action {
        let mut builder = ActionBuilder::new("Switch door").with_kind(ActionKind::SwitchDoor);
        if let Some(tile) = map.tiles.get(&position) {
            if let Some(door_index) = tile
                .items
                .get(item_index)
                .filter(|item| {
                    self.items
                        .get(&item.id)
                        .is_some_and(|info| info.door.is_some())
                })
                .map(|_| item_index)
            {
                let item_id = tile.items[door_index].id;
                let info = self.items[&item_id];
                // switchDoor only looks at the owning brush, no redirect.
                let kind = self.brushes[info.brush].doors[info.alignment as usize]
                    .iter()
                    .find(|door| door.id == item_id)
                    .map(|door| door.kind);
                if let (Some(kind), Some((_, open))) = (kind, info.door) {
                    if let Some(id) = self.brushes[info.brush].doors[info.alignment as usize]
                        .iter()
                        .find(|door| door.kind == kind && self.stamped_open(door) != open)
                        .map(|door| door.id)
                    {
                        builder.tile_mut(map, position).items[door_index].id = id;
                    }
                }
            }
        }
        builder.finish(map)
    }

    /// Whether the first wall item on the neighbour tile connects to
    /// `brush` (`hasMatchingWallBrushAtTile`): same brush, or friends
    /// either way, unless that piece hates its neighbours.
    fn neighbour_connects(&self, map: &Map, position: Position, brush: usize) -> bool {
        let Some(tile) = map.tiles.get(&position) else {
            return false;
        };
        for item in &tile.items {
            if let Some(info) = self.items.get(&item.id) {
                let other = info.brush;
                let matches = other == brush
                    || self.brushes[brush].friend_of(&self.brushes[other].name)
                    || self.brushes[other].friend_of(&self.brushes[brush].name);
                if matches {
                    return !info.hate;
                }
            }
        }
        false
    }

    /// `WallBrush::doWalls` on one tile. Wall items are reshaped to
    /// their neighbour mask (full shape, then half shape), doors keep
    /// their kind/open state, decorations following a wall follow its
    /// shape, and everything wall-classified is re-appended after the
    /// tile's other items (`cleanWalls` + `addWallItem`).
    fn do_walls(
        &self,
        map: &mut Map,
        position: Position,
        builder: &mut ActionBuilder,
        roll: &mut dyn FnMut() -> u32,
    ) {
        let Some(tile) = map.tiles.get(&position) else {
            return;
        };
        if !tile
            .items
            .iter()
            .any(|item| self.items.contains_key(&item.id))
        {
            return;
        }
        let mut items = tile.items.clone();
        let mut to_add: Vec<Item> = Vec::new();
        let mut index = 0;
        while index < items.len() {
            let item_id = items[index].id;
            let Some(info) = self.items.get(&item_id).copied() else {
                index += 1;
                continue;
            };
            if self.brushes[info.brush].decoration {
                to_add.push(items.remove(index));
                continue;
            }
            let mut mask = 0usize;
            if position.y > 0 && self.neighbour_connects(map, position.offset(0, -1, 0), info.brush)
            {
                mask |= NORTH;
            }
            if position.x > 0 && self.neighbour_connects(map, position.offset(-1, 0, 0), info.brush)
            {
                mask |= WEST;
            }
            if self.neighbour_connects(map, position.offset(1, 0, 0), info.brush) {
                mask |= EAST;
            }
            if self.neighbour_connects(map, position.offset(0, 1, 0), info.brush) {
                mask |= SOUTH;
            }

            let mut done = false;
            for pass in 0..2 {
                if done {
                    break;
                }
                let mut alignment = if pass == 0 {
                    FULL_BORDER_TYPES[mask]
                } else {
                    HALF_BORDER_TYPES[mask]
                };
                if pass == 1 && alignment == W::Pole && !self.chain_has_pole(info.brush) {
                    // Railings have no poles: their ends continue the run.
                    let upright = if mask == 0 {
                        info.alignment == W::Vertical
                    } else {
                        mask & (EAST | WEST) == 0
                    };
                    alignment = if upright { W::Vertical } else { W::Horizontal };
                }

                if info.alignment == W::Untouchable {
                    to_add.push(items.remove(index));
                    done = true;
                } else if info.alignment == alignment {
                    to_add.push(items.remove(index));
                    self.realign_decorations(
                        &mut items,
                        &mut index,
                        alignment,
                        false,
                        &mut to_add,
                        roll,
                    );
                    done = true;
                } else {
                    let new_id = if let Some((_, open)) = info.door {
                        let kind = self.door_kind_in_chain(info.brush, item_id);
                        self.door_item_id_in_chain(info.brush, alignment, kind, open)
                    } else {
                        self.pick_for_shape(info.brush, alignment, roll)
                    };
                    match new_id {
                        Some(id) => {
                            let mut new_item = if info.door.is_some() {
                                // Door keeps its ids/attributes
                                // (`deepCopy`: fresh frame, selection
                                // and attributes carried over).
                                let mut item = items[index].deep_copy();
                                item.id = id;
                                item
                            } else {
                                let mut item = Item::new(id);
                                item.selected = items[index].selected;
                                item
                            };
                            new_item.legacy_subtype = None;
                            to_add.push(new_item);
                            index += 1; // original is cleaned below
                            self.realign_decorations(
                                &mut items,
                                &mut index,
                                alignment,
                                true,
                                &mut to_add,
                                roll,
                            );
                            done = true;
                        }
                        None => {
                            if pass == 1 {
                                // No piece for either shape: keep as is.
                                to_add.push(items.remove(index));
                            }
                        }
                    }
                }
            }
        }

        let tile = builder.tile_mut(map, position);
        tile.items.retain(|item| !self.items.contains_key(&item.id));
        tile.items.extend(to_add);
    }

    /// Pick a piece for `alignment` following redirects, with the
    /// original's zero-chance rule: pieces with no chance still count
    /// (first one), an alignment with no pieces falls to the redirect.
    fn pick_for_shape(
        &self,
        brush: usize,
        alignment: WallAlignment,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<u16> {
        for index in self.chain(brush) {
            let resolved = &self.brushes[index];
            let pieces = &resolved.pieces[alignment as usize];
            if pieces.is_empty() {
                continue;
            }
            // Total chance <= 0 still yields the first piece; a
            // positive total whose roll lands past the cumulative
            // chances (negative chances) yields nothing, and the
            // caller keeps the current wall.
            if resolved.total_chance(alignment) <= 0 {
                return pieces.first().map(|(id, _)| *id);
            }
            return resolved.pick_piece(alignment, roll);
        }
        None
    }

    /// Decorations directly following a wall (at `*index` in `items`)
    /// are reshaped to the wall's alignment; one with no piece for the
    /// shape is dropped, as the original's `cleanWalls` deletes it.
    /// When the wall itself changed shape (`wall_changed`) every
    /// decoration is re-picked, even one already at the alignment;
    /// when it did not, a matching decoration is kept as is.
    /// Advances `*index` past the consumed decorations.
    fn realign_decorations(
        &self,
        items: &mut [Item],
        index: &mut usize,
        alignment: WallAlignment,
        wall_changed: bool,
        to_add: &mut Vec<Item>,
        roll: &mut dyn FnMut() -> u32,
    ) {
        while *index < items.len() {
            let item_id = items[*index].id;
            let Some(info) = self.items.get(&item_id).copied() else {
                break;
            };
            if !self.brushes[info.brush].decoration {
                break;
            }
            if !wall_changed && info.alignment == alignment {
                to_add.push(items[*index].clone());
            } else {
                let resolved = &self.brushes[info.brush];
                let pieces = &resolved.pieces[alignment as usize];
                let id = if pieces.is_empty() {
                    None
                } else if resolved.total_chance(alignment) <= 0 {
                    pieces.first().map(|(id, _)| *id)
                } else {
                    resolved.pick_piece(alignment, roll)
                };
                if let Some(id) = id {
                    let mut item = Item::new(id);
                    item.selected = items[*index].selected;
                    to_add.push(item);
                }
            }
            *index += 1;
        }
    }
}

/// Painted positions plus their cardinal neighbours, deduplicated.
fn neighbourhood(positions: &[Position]) -> Vec<Position> {
    let mut set = BTreeSet::new();
    for &position in positions {
        set.insert(position);
        for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
            set.insert(position.offset(dx, dy, 0));
        }
    }
    set.into_iter().collect()
}

impl WallBrushes {
    /// Whether the tile has a wall item (`Tile::getWall`).
    pub fn tile_has_wall(&self, tile: &Tile) -> bool {
        tile.items.iter().any(|item| self.is_wall_item(item.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_data::MaterialsDatabase;

    fn engine() -> WallBrushes {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rme-wall-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("materials.xml"),
            br#"<materials>
              <brush name="stone railing" type="wall">
                <wall type="horizontal"><item id="200" chance="100"/></wall>
                <wall type="vertical"><item id="201" chance="100"/></wall>
                <wall type="corner"><item id="202" chance="100"/></wall>
              </brush>
              <brush name="stone wall" type="wall">
                <railing name="stone railing"/>
                <wall type="horizontal">
                  <item id="100" chance="500"/><item id="101" chance="500"/>
                  <door id="110" type="normal" open="false"/>
                  <door id="111" type="normal" open="true"/>
                  <door id="112" type="window"/>
                </wall>
                <wall type="vertical">
                  <item id="102" chance="100"/>
                  <door id="113" type="normal" open="false"/>
                  <door id="114" type="normal" open="true"/>
                </wall>
                <wall type="corner"><item id="103" chance="100"/></wall>
                <wall type="pole"><item id="104" chance="100"/></wall>
              </brush>
              <brush name="wooden wall" type="wall">
                <friend name="stone wall"/>
                <wall type="horizontal"><item id="300" chance="100"/></wall>
                <wall type="vertical"><item id="301" chance="100"/></wall>
                <wall type="corner"><item id="302" chance="100"/></wall>
                <wall type="pole"><item id="303" chance="100"/></wall>
              </brush>
              <brush name="broken wall" type="wall">
                <alternate><item id="400" chance="10"/></alternate>
              </brush>
              <brush name="wall moss" type="wall decoration">
                <wall type="horizontal">
                  <item id="500" chance="100"/>
                  <door id="510" type="normal" open="true"/>
                </wall>
                <wall type="vertical"><item id="501" chance="100"/></wall>
                <wall type="corner"><item id="502" chance="100"/></wall>
                <wall type="pole"><item id="503" chance="100"/></wall>
              </brush>
            </materials>"#,
        )
        .unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        WallBrushes::from_materials(&database)
    }

    fn wall_ids(map: &Map, position: Position) -> Vec<u16> {
        map.tiles
            .get(&position)
            .map(|tile| tile.items.iter().map(|item| item.id).collect())
            .unwrap_or_default()
    }

    fn pos(x: i32, y: i32) -> Position {
        Position::new(x, y, 7)
    }

    #[test]
    fn paint_line_corner_and_pole() {
        let walls = engine();
        assert_eq!(walls.brush_count(), 5);
        assert_eq!(walls.railing_of("stone wall"), Some("stone railing"));
        assert!(walls.is_railing("stone railing"));
        assert!(walls.has_pole("stone wall"));
        assert!(!walls.has_pole("stone railing"));

        let mut map = Map::default();
        let mut roll = || 0;
        // Horizontal run of three: the middle is horizontal; the ends
        // have no end pieces, so the half table makes them poles
        // (east neighbour only -> pole, west only -> horizontal).
        walls.paint(
            &mut map,
            &[pos(100, 100), pos(101, 100), pos(102, 100)],
            "stone wall",
            true,
            &mut roll,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![104]);
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![100]);
        assert_eq!(wall_ids(&map, pos(102, 100)), vec![100]);
        // Bend with arms north+west is the one corner basic walls
        // define (northwest diagonal); other bends fall back to pole.
        walls.paint(
            &mut map,
            &[pos(110, 100), pos(109, 100), pos(110, 99)],
            "stone wall",
            true,
            &mut roll,
        );
        assert_eq!(wall_ids(&map, pos(110, 100)), vec![103]); // corner
        assert_eq!(wall_ids(&map, pos(110, 99)), vec![104]); // south-only end: pole
        walls.paint(&mut map, &[pos(100, 101)], "stone wall", true, &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![104]); // E+S bend: pole
        assert_eq!(wall_ids(&map, pos(100, 101)), vec![102]); // vertical
                                                              // Isolated wall is a pole; railing (no pole) stays horizontal.
        walls.paint(&mut map, &[pos(120, 110)], "stone wall", true, &mut roll);
        assert_eq!(wall_ids(&map, pos(120, 110)), vec![104]);
        walls.paint(&mut map, &[pos(130, 110)], "stone railing", true, &mut roll);
        assert_eq!(wall_ids(&map, pos(130, 110)), vec![200]);
        // Broken wall has no pieces: places nothing, like the original.
        walls.paint(&mut map, &[pos(140, 110)], "broken wall", true, &mut roll);
        assert!(wall_ids(&map, pos(140, 110)).is_empty());
    }

    #[test]
    fn paint_with_border_list_leaves_interior_seed_pieces() {
        let walls = engine();
        let mut map = Map::default();
        let mut roll = || 0;
        // A horizontal run whose middle tile is outside the
        // border list (circle interior / wall frame): the
        // ends are wallized, the middle keeps its pole seed
        // instead of turning horizontal.
        walls.paint_with_border(
            &mut map,
            &[pos(100, 100), pos(101, 100), pos(102, 100)],
            &[pos(100, 100), pos(102, 100)],
            "stone wall",
            true,
            &mut roll,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![104]);
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![104]); // seed pole
        assert_eq!(wall_ids(&map, pos(102, 100)), vec![100]);
        // Undraw with an empty border list reshapes nothing.
        walls.undraw_with_border(
            &mut map,
            &[pos(102, 100)],
            &[],
            "stone wall",
            true,
            &mut roll,
        );
        assert!(wall_ids(&map, pos(102, 100)).is_empty());
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![104]);
    }

    #[test]
    fn friend_walls_connect_and_undraw_reshapes() {
        let walls = engine();
        let mut map = Map::default();
        let mut roll = || 0;
        walls.paint(&mut map, &[pos(100, 100)], "stone wall", true, &mut roll);
        // Wooden wall is a friend of stone wall: they connect, so the
        // wooden piece turns horizontal (west neighbour) instead of
        // staying a pole, and the stone end is a pole.
        walls.paint(&mut map, &[pos(101, 100)], "wooden wall", true, &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![104]);
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![300]);
        // A non-friend wall next door does not connect: railing west of
        // the stone wall leaves both shapes untouched.
        walls.paint(&mut map, &[pos(99, 100)], "stone railing", true, &mut roll);
        assert_eq!(wall_ids(&map, pos(99, 100)), vec![200]);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![104]);
        // Undraw the wooden wall: stone is a pole again.
        walls.undraw(&mut map, &[pos(101, 100)], "wooden wall", true, &mut roll);
        assert!(wall_ids(&map, pos(101, 100)).is_empty());
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![104]);
    }

    #[test]
    fn door_paint_switch_wallize_undraw() {
        let walls = engine();
        let mut map = Map::default();
        let mut roll = || 0;
        walls.paint(
            &mut map,
            &[pos(100, 100), pos(101, 100), pos(102, 100)],
            "stone wall",
            true,
            &mut roll,
        );
        assert!(walls.can_paint_door(&map, pos(101, 100), DoorKind::Normal));
        assert!(!walls.can_paint_door(&map, pos(101, 100), DoorKind::Locked));
        walls.paint_door(
            &mut map,
            &[pos(101, 100)],
            DoorKind::Normal,
            false,
            false,
            &|_| true,
        );
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![110]);
        walls.switch_door(&mut map, pos(101, 100));
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![111]);
        // Turn the run vertical around the door: it must become its
        // vertical variant, keeping kind and open state.
        walls.paint(
            &mut map,
            &[pos(101, 99), pos(101, 101)],
            "stone wall",
            true,
            &mut roll,
        );
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![111]); // intersection: no door piece
        walls.undraw(
            &mut map,
            &[pos(100, 100), pos(102, 100)],
            "stone wall",
            true,
            &mut roll,
        );
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![114]);
        // Door undraw replaces with a plain wall, wallized vertical.
        walls.undraw_door(&mut map, &[pos(101, 100)], true, &mut roll);
        assert_eq!(wall_ids(&map, pos(101, 100)), vec![102]);
        assert!(walls
            .border_blocking_door_items()
            .collect::<Vec<_>>()
            .contains(&110));
    }

    #[test]
    fn door_paint_decoration_state_auto_assign_and_switch_at() {
        let walls = engine();
        let tile_with = |items: &[u16]| Tile {
            items: items.iter().map(|id| Item::new(*id)).collect(),
            ..Tile::default()
        };
        // Perfect wall match: the decoration's wrong-open piece is
        // not used (shared match state), so the moss stays plain.
        let mut map = Map::default();
        map.tiles.insert(pos(100, 100), tile_with(&[100, 500]));
        walls.paint_door(
            &mut map,
            &[pos(100, 100)],
            DoorKind::Normal,
            false,
            false,
            &|_| true,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![110, 500]);
        // Close-only wall match (window exists only open): the
        // decoration, with no window piece of its own, is
        // transformed to the wall's discarded piece.
        let mut map = Map::default();
        map.tiles.insert(pos(100, 100), tile_with(&[100, 500]));
        walls.paint_door(
            &mut map,
            &[pos(100, 100)],
            DoorKind::Window,
            false,
            false,
            &|_| true,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![112, 112]);
        // Auto-assign: lowest free house door id, renumbering on
        // every paint because the pending tile's own id is taken;
        // even a kind with no matching piece renumbers the door.
        let mut map = Map::default();
        let mut other = tile_with(&[110]);
        other.house_id = Some(1);
        other.items[0].set_door_id(1);
        map.tiles.insert(pos(99, 100), other);
        let mut house_tile = tile_with(&[100]);
        house_tile.house_id = Some(1);
        house_tile.items[0].set_door_id(9);
        map.tiles.insert(pos(100, 100), house_tile);
        walls.paint_door(
            &mut map,
            &[pos(100, 100)],
            DoorKind::Normal,
            false,
            true,
            &|_| true,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![110]);
        assert_eq!(map.tiles[&pos(100, 100)].items[0].door_id(), 2);
        walls.paint_door(
            &mut map,
            &[pos(100, 100)],
            DoorKind::Normal,
            false,
            true,
            &|_| true,
        );
        assert_eq!(map.tiles[&pos(100, 100)].items[0].door_id(), 3);
        walls.paint_door(
            &mut map,
            &[pos(100, 100)],
            DoorKind::Locked,
            false,
            true,
            &|_| true,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![110]);
        assert_eq!(map.tiles[&pos(100, 100)].items[0].door_id(), 2);
        // A window is not an ITEM_TYPE_DOOR piece: auto-assign
        // leaves it unnumbered even on a house tile.
        let mut map = Map::default();
        let mut house_tile = tile_with(&[100]);
        house_tile.house_id = Some(1);
        map.tiles.insert(pos(100, 100), house_tile);
        walls.paint_door(
            &mut map,
            &[pos(100, 100)],
            DoorKind::Window,
            false,
            true,
            &|id| id == 110,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![112]);
        assert_eq!(map.tiles[&pos(100, 100)].items[0].door_id(), 0);
        // Without auto-assign a wall becoming a door drops its
        // stale door-id attribute (the new Door starts at 0).
        let mut map = Map::default();
        let mut stale = tile_with(&[100]);
        stale.items[0].set_door_id(9);
        map.tiles.insert(pos(100, 100), stale);
        walls.paint_door(
            &mut map,
            &[pos(100, 100)],
            DoorKind::Normal,
            false,
            false,
            &|_| true,
        );
        assert_eq!(map.tiles[&pos(100, 100)].items[0].door_id(), 0);
        assert!(map.tiles[&pos(100, 100)].items[0].attributes.is_empty());
        // switchDoor acts on the named item, not the first door.
        let mut map = Map::default();
        map.tiles.insert(pos(100, 100), tile_with(&[110, 111]));
        walls.switch_door_at(&mut map, pos(100, 100), 1);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![110, 110]);
        walls.switch_door_at(&mut map, pos(100, 100), 0);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![111, 110]);
    }

    #[test]
    fn decoration_follows_wall_shape() {
        let walls = engine();
        let mut map = Map::default();
        let mut roll = || 0;
        // Northwest corner: arms west and north of the bend.
        walls.paint(
            &mut map,
            &[pos(100, 100), pos(99, 100), pos(100, 99)],
            "stone wall",
            true,
            &mut roll,
        );
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![103]);
        walls.paint(&mut map, &[pos(100, 100)], "wall moss", false, &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![103, 502]);
        // Straighten the wall eastwards and remove the north arm: the
        // bend becomes horizontal and the moss follows.
        walls.paint(&mut map, &[pos(101, 100)], "stone wall", true, &mut roll);
        walls.undraw(&mut map, &[pos(100, 99)], "stone wall", true, &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![100, 500]);
        // Shift cycles alignment in numeric order: pole(0) -> corner(3)
        // -> horizontal(6), the shapes stone wall has pieces for.
        walls.shift_or_paint(&mut map, pos(110, 110), "stone wall", &mut roll);
        assert_eq!(wall_ids(&map, pos(110, 110)), vec![104]); // pole seed
        walls.shift_or_paint(&mut map, pos(110, 110), "stone wall", &mut roll);
        assert_eq!(wall_ids(&map, pos(110, 110)), vec![103]); // corner
        walls.shift_or_paint(&mut map, pos(110, 110), "stone wall", &mut roll);
        assert_eq!(wall_ids(&map, pos(110, 110)), vec![100]); // horizontal
    }

    #[test]
    fn alt_paint_is_isolated_from_outside_walls() {
        let walls = engine();
        let mut roll = || 0;
        // A horizontal run east of the stamp: a normal paint
        // connects to it (horizontal piece, neighbour kept
        // horizontal), the Alt buffer-map paint sees no
        // neighbour and leaves a pole, neighbour untouched.
        let mut map = Map::default();
        for x in [101, 102] {
            map.tiles.insert(
                pos(x, 100),
                Tile {
                    items: vec![Item::new(100)],
                    ..Tile::default()
                },
            );
        }
        walls.paint_isolated(&mut map, &[pos(100, 100)], "stone wall", &mut roll);
        assert_eq!(
            wall_ids(&map, pos(100, 100)),
            vec![104],
            "pole, unconnected"
        );
        assert_eq!(
            wall_ids(&map, pos(101, 100)),
            vec![100],
            "neighbour untouched"
        );
        // Pieces inside one isolated stamp still connect.
        walls.paint_isolated(
            &mut map,
            &[pos(110, 110), pos(111, 110), pos(112, 110)],
            "stone wall",
            &mut roll,
        );
        assert_eq!(
            wall_ids(&map, pos(111, 110)),
            vec![100],
            "run connects inside"
        );
        // Unknown brush is None; decoration draws without wallizing.
        assert!(walls
            .paint_isolated(&mut map, &[pos(100, 100)], "nope", &mut roll)
            .is_none());
        walls.paint_isolated(&mut map, &[pos(111, 110)], "wall moss", &mut roll);
        assert_eq!(wall_ids(&map, pos(111, 110)), vec![100, 500]);
    }

    /// FNV-1a 64 over the discriminant bytes, computed from the
    /// `WallBrush::init()` assignments in the original
    /// `brush_tables.cpp` (all 16 masks each, entry-for-entry).
    #[test]
    fn wall_tables_match_original_tables() {
        fn fnv1a(entries: &[WallAlignment; 16]) -> u64 {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for &entry in entries {
                hash ^= entry as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            hash
        }
        assert_eq!(fnv1a(&FULL_BORDER_TYPES), 0x7c84_dc94_7785_1775);
        assert_eq!(fnv1a(&HALF_BORDER_TYPES), 0x765f_5b22_8c86_2c65);
        assert_eq!(FULL_BORDER_TYPES[0], W::Pole);
        assert_eq!(FULL_BORDER_TYPES[15], W::Intersection);
        // East-only has no half shape of its own: pole.
        assert_eq!(HALF_BORDER_TYPES[EAST], W::Pole);
    }

    #[test]
    fn simplified_alignment_matches_tables() {
        assert_eq!(simplified_alignment(W::SouthT), W::NorthwestDiagonal);
        assert_eq!(simplified_alignment(W::Intersection), W::NorthwestDiagonal);
        assert_eq!(simplified_alignment(W::EastEnd), W::Horizontal);
        assert_eq!(simplified_alignment(W::Untouchable), W::Untouchable);
    }

    #[test]
    fn load_stamps_truncation_railing_history_and_decoration_quirks() {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rme-wall-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("materials.xml"),
            br#"<materials>
              <brush name="railing a" type="wall">
                <wall type="horizontal"><item id="200" chance="100"/></wall>
              </brush>
              <brush name="railing b" type="wall">
                <wall type="horizontal"><item id="210" chance="100"/></wall>
              </brush>
              <brush name="stone wall" type="wall">
                <railing name="railing a"/>
                <railing name="railing b"/>
                <wall type="horizontal">
                  <item id="100" chance="100"/>
                  <door id="110" type="normal" open="false"/>
                  <door id="120" type="portcullis" open="false" hate="true"/>
                  <item id="121" chance="100"/>
                </wall>
                <wall type="vertical"><item id="102" chance="100"/></wall>
                <wall type="pole"><item id="104" chance="100"/></wall>
                <wall type="west end"><item id="107" chance="100"/></wall>
              </brush>
              <brush name="stamp wall" type="wall">
                <wall type="horizontal">
                  <door id="130" type="normal" open="false"/>
                  <item id="131" chance="100"/>
                  <door id="132" type="any" open="true"/>
                </wall>
                <wall type="vertical">
                  <item id="130" chance="100"/>
                  <door id="131" type="locked" open="true"/>
                </wall>
              </brush>
              <brush name="trunc wall" type="wall">
                <wall type="horizontal">
                  <item id="70000" chance="100"/>
                  <door id="65536" type="normal" open="false"/>
                  <item id="140" chance="100"/>
                </wall>
              </brush>
              <brush name="wall moss" type="wall decoration">
                <wall type="horizontal">
                  <item id="500" chance="1"/><item id="501" chance="1"/>
                  <door id="510" type="normal" open="true"/>
                </wall>
                <wall type="vertical"><item id="502" chance="100"/></wall>
              </brush>
            </materials>"#,
        )
        .unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        // Exact original warning wording for the unknown door type
        // and the truncated-to-zero door id.
        assert!(database
            .warnings
            .iter()
            .any(|warning| warning == "Unknown door type 'portcullis'\n"));
        assert!(database
            .warnings
            .iter()
            .any(|warning| warning == "Could not read id tag of door node\n"));
        let walls = WallBrushes::from_materials(&database);
        // The second railing link wins, but both targets stay marked.
        assert_eq!(walls.railing_of("stone wall"), Some("railing b"));
        assert!(walls.is_railing("railing a"));
        assert!(walls.is_railing("railing b"));
        // Unknown door type: classified as a door of undefined kind,
        // and the break skips the rest of its block (121 never loads).
        assert_eq!(walls.door_kind_of_item(120), Some(DoorKind::Undefined));
        assert_eq!(walls.door_open_of_item(120), Some(false));
        assert!(!walls.is_wall_item(121));
        // Stamp order: the last entry restamps alignment; a plain
        // entry after a door keeps the door classification, and an
        // `any` door reads back as Window.
        assert_eq!(walls.alignment_of_item(130), Some(W::Vertical));
        assert_eq!(walls.door_kind_of_item(130), Some(DoorKind::Normal));
        assert_eq!(walls.door_open_of_item(130), Some(false));
        assert_eq!(walls.alignment_of_item(131), Some(W::Vertical));
        assert_eq!(walls.door_kind_of_item(131), Some(DoorKind::Locked));
        assert_eq!(walls.door_kind_of_item(132), Some(DoorKind::Window));
        // Ids truncate to uint16; the 65536 door breaks its block,
        // so 140 never loads.
        assert!(walls.is_wall_item(4464));
        assert!(!walls.is_wall_item(140));

        let tile_with = |items: &[u16]| Tile {
            items: items.iter().map(|id| Item::new(*id)).collect(),
            ..Tile::default()
        };
        // A neighbour tile whose first wall is foreign but which
        // also carries this brush still connects; the reshaped
        // wall keeps its selection.
        let mut map = Map::default();
        let mut centre = tile_with(&[104]);
        centre.items[0].selected = true;
        map.tiles.insert(pos(100, 100), centre);
        map.tiles.insert(pos(101, 100), tile_with(&[200, 100]));
        let mut roll = || 0;
        walls.wallize(&mut map, &[pos(100, 100)], &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![107]); // west end
        assert!(map.tiles[&pos(100, 100)].items[0].selected);
        // A wall changing shape re-picks its decoration even when
        // the decoration already has the new alignment, keeping
        // the decoration's selection.
        let mut map = Map::default();
        let mut centre = tile_with(&[102, 500]);
        centre.items[1].selected = true;
        map.tiles.insert(pos(100, 100), centre);
        map.tiles.insert(pos(99, 100), tile_with(&[100]));
        map.tiles.insert(pos(101, 100), tile_with(&[100]));
        let mut roll = || 1;
        walls.wallize(&mut map, &[pos(100, 100)], &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![100, 501]);
        assert!(map.tiles[&pos(100, 100)].items[1].selected);
        // Alt-click with a decoration brush draws the decoration
        // (the shift parameter is ignored), and undrawing a
        // decoration door redraws the decoration over the wall.
        let mut map = Map::default();
        map.tiles.insert(pos(100, 100), tile_with(&[100]));
        let mut roll = || 0;
        walls.shift_or_paint(&mut map, pos(100, 100), "wall moss", &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![100, 500]);
        map.tiles.insert(pos(100, 100), tile_with(&[100, 510]));
        walls.undraw_door(&mut map, &[pos(100, 100)], false, &mut roll);
        assert_eq!(wall_ids(&map, pos(100, 100)), vec![100, 500]);
    }
}
