//! Carpet brush and table brush, ported from `carpet_brush.cpp`,
//! `table_brush.cpp` and their neighbour-mask tables in
//! `brush_tables.cpp` (see [`crate::shape_tables`]).
//!
//! [`CarpetBrushes`] / [`TableBrushes`] resolve a
//! [`MaterialsDatabase`] into the runtime structures the original
//! builds by mutating global item types: which brush/alignment each
//! piece item belongs to, and each brush's pieces per alignment.
//! Painting seeds a centre (carpet) or north-end (table) piece, then
//! reshapes the painted tiles and their 3x3 neighbourhood from the
//! same-brush neighbour mask, as `Editor::drawInternal` does — for
//! carpets only with automagic on, for tables unconditionally (the
//! original does not gate tables on `USE_AUTOMAGIC`).
//!
//! Deviations, all where the original needs data not ported yet or is
//! internally inconsistent:
//! - Item insertion order on a tile is append; the original inserts by
//!   `alwaysOnBottom`/`alwaysOnTopOrder` from the item database, which
//!   is not wired into the editor yet (same gap as ground/wall).
//! - Whether an item is also a ground border piece (`isBorder`, which
//!   the "(tiny)" carpets reuse) comes from the caller via
//!   [`CarpetBrushes::set_border_items`], like the ground engine's
//!   border-blocking wall list.
//! - A piece item already claimed by another brush of the same kind:
//!   for tables the rest of that brush's load aborts, as
//!   `TableBrush::load` returns false (pieces already read stay);
//!   for carpets an `<item>` child is skipped with a warning while
//!   the local-id form aborts the rest of the load, as
//!   `CarpetBrush::load` does. Id 0 is the one unknown id checked
//!   without the item database (`getRawItemType(0)` is always null).
//!   Cross-kind claims (carpet vs table vs wall) and other unknown
//!   item ids are not checked against the item database, as with the
//!   other engines — the original aborts/skips on those too.
//! - A carpet brush with no usable piece places nothing; the original
//!   would create item id 0.

use std::collections::{BTreeSet, HashMap, HashSet};

use rme_core::{Item, Map, Position, Tile};
use rme_data::{CarpetAlignment, MaterialsDatabase, TableAlignment};

use crate::shape_tables::{CARPET_TYPES, TABLE_TYPES};
use crate::{Action, ActionBuilder, ActionKind};

/// Neighbour offsets in mask-bit order: NW, N, NE, W, E, SW, S, SE.
const NEIGHBOURS: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Resolved<const N: usize> {
    name: String,
    /// `(item id, chance)` per alignment, definition order. Chance
    /// is signed, as in the original.
    pieces: [Vec<(u16, i32)>; N],
    /// `total_chance` per alignment as the original accumulates it:
    /// `<item>` children add their chance, a carpet local-id piece
    /// resets it to 1 (pieces already read stay in the scan).
    totals: [i32; N],
}

impl<const N: usize> Resolved<N> {
    fn new(name: String) -> Self {
        Self {
            name,
            pieces: std::array::from_fn(|_| Vec::new()),
            totals: [0; N],
        }
    }

    fn total_chance(&self, alignment: usize) -> i64 {
        i64::from(self.totals[alignment])
    }

    /// The original's pick scan: first piece whose chance reaches
    /// the remaining roll, subtracting each skipped chance (a
    /// negative chance therefore raises the remaining roll).
    fn scan(&self, alignment: usize, mut roll: i64) -> Option<u16> {
        for (id, chance) in &self.pieces[alignment] {
            if roll <= i64::from(*chance) {
                return Some(*id);
            }
            roll -= i64::from(*chance);
        }
        None
    }

    /// Weighted pick among one alignment's pieces, as the original
    /// seed paths (`TableBrush::draw`, `getRandomCarpet`): roll in
    /// `1..=total`, `None` at non-positive total chance.
    fn pick(&self, alignment: usize, roll: &mut dyn FnMut() -> u32) -> Option<u16> {
        let total = self.total_chance(alignment);
        if total <= 0 {
            return None;
        }
        let roll = (u64::from(roll()) % total as u64) as i64 + 1;
        self.scan(alignment, roll)
    }

    /// `TableBrush::doTables` pick: only a zero total aborts (the
    /// caller breaks, mirroring the original's `return`); a negative
    /// total still scans with `random(1, total) == 1`, and finding
    /// nothing leaves the item and moves on to the next.
    fn pick_reshape(&self, alignment: usize, roll: &mut dyn FnMut() -> u32) -> Option<Option<u16>> {
        let total = self.total_chance(alignment);
        if total == 0 {
            return None;
        }
        if total < 0 {
            return Some(self.scan(alignment, 1));
        }
        let roll = (u64::from(roll()) % total as u64) as i64 + 1;
        Some(self.scan(alignment, roll))
    }
}

/// Classification of one piece item id: owning brush index and the
/// alignment it was first defined under.
type ItemInfo = (usize, u8);

/// `(brush name, [(alignment, item id, chance, local-id form)])`
/// per brush. The local-id form is carpet-only (see
/// [`Resolved::totals`]); table pieces always pass `false`.
type BrushPieces<'a> = Vec<(&'a str, Vec<(u8, u32, i32, bool)>)>;

fn resolve<const N: usize>(
    defs: BrushPieces<'_>,
    abort_on_conflict: bool,
) -> (Vec<Resolved<N>>, HashMap<u16, ItemInfo>, Vec<String>) {
    let mut brushes: Vec<Resolved<N>> = Vec::new();
    let mut items: HashMap<u16, ItemInfo> = HashMap::new();
    let mut warnings = Vec::new();
    for (brush_index, (name, pieces)) in defs.into_iter().enumerate() {
        let mut resolved = Resolved::new(name.to_owned());
        for (alignment, id, chance, local) in pieces {
            // Both loads truncate the id to `uint16_t` before the
            // item-type lookup.
            let id = id as u16;
            let abort = abort_on_conflict || local;
            if id == 0 {
                warnings.push("There is no itemtype with id 0".to_owned());
                if abort {
                    break;
                }
                continue;
            }
            match items.get(&id) {
                Some(&(owner, _)) if owner != brush_index => {
                    warnings.push(format!("Itemtype id {id} already has a brush"));
                    if abort {
                        // The load returns false here: the rest of
                        // this brush's pieces never load, the ones
                        // already read stay.
                        break;
                    }
                    continue;
                }
                Some(_) => {}
                None => {
                    items.insert(id, (brush_index, alignment));
                }
            }
            if local {
                resolved.totals[usize::from(alignment)] = 1;
            } else {
                resolved.totals[usize::from(alignment)] =
                    resolved.totals[usize::from(alignment)].wrapping_add(chance);
            }
            resolved.pieces[usize::from(alignment)].push((id, chance));
        }
        brushes.push(resolved);
    }
    (brushes, items, warnings)
}

fn brush_index<const N: usize>(brushes: &[Resolved<N>], name: &str) -> Option<usize> {
    brushes
        .iter()
        .position(|brush| brush.name.eq_ignore_ascii_case(name))
}

/// Same-brush neighbour mask around `position` (bits in
/// [`NEIGHBOURS`] order), as `doCarpets`/`doTables` compute it.
fn neighbour_mask(
    map: &Map,
    position: Position,
    brush: usize,
    items: &HashMap<u16, ItemInfo>,
) -> usize {
    let mut mask = 0;
    for (bit, (dx, dy)) in NEIGHBOURS.iter().enumerate() {
        // The original hard-codes west/north neighbours of an x==0 /
        // y==0 tile as absent instead of looking past the map edge.
        if (position.x == 0 && *dx < 0) || (position.y == 0 && *dy < 0) {
            continue;
        }
        let neighbour = position.offset(*dx, *dy, 0);
        let matching = map.tiles.get(&neighbour).is_some_and(|tile| {
            tile.items.iter().any(|item| {
                items
                    .get(&item.id)
                    .is_some_and(|&(owner, _)| owner == brush)
            })
        });
        if matching {
            mask |= 1 << bit;
        }
    }
    mask
}

/// The editor's explicit `tilestoborder` list when supplied
/// (circle ring / rectangle frame, interior excluded), else
/// the painted positions plus their 3x3 neighbourhood.
fn border_or_neighbourhood(positions: &[Position], border: Option<&[Position]>) -> Vec<Position> {
    match border {
        Some(border) => border.to_vec(),
        None => neighbourhood(positions),
    }
}

/// Painted positions plus their 3x3 neighbourhood, sorted.
fn neighbourhood(positions: &[Position]) -> Vec<Position> {
    let mut set = BTreeSet::new();
    for &position in positions {
        set.insert(position);
        for (dx, dy) in NEIGHBOURS {
            set.insert(position.offset(dx, dy, 0));
        }
    }
    set.into_iter().collect()
}

// ---------------------------------------------------------------------------
// Carpet brush

#[derive(Debug, Default)]
pub struct CarpetBrushes {
    brushes: Vec<Resolved<14>>,
    items: HashMap<u16, ItemInfo>,
    /// Ground border piece ids (`isBorder`); see module docs.
    border_items: HashSet<u16>,
    pub warnings: Vec<String>,
}

impl CarpetBrushes {
    pub fn from_materials(database: &MaterialsDatabase) -> Self {
        let defs = database
            .brushes
            .iter()
            .filter(|brush| brush.is_carpet())
            .map(|brush| {
                (
                    brush.name.as_str(),
                    brush
                        .carpet_items
                        .iter()
                        .map(|(alignment, item, local)| {
                            (*alignment as u8, item.id, item.chance, *local)
                        })
                        .collect(),
                )
            })
            .collect();
        let (brushes, items, warnings) = resolve(defs, false);
        Self {
            brushes,
            items,
            border_items: HashSet::new(),
            warnings,
        }
    }

    /// Supplies the ground border piece ids, so undraw/carpetize can
    /// leave another "(tiny)" carpet's border pieces alone, as the
    /// original does via `isBorder`.
    pub fn set_border_items(&mut self, items: impl IntoIterator<Item = u16>) {
        self.border_items = items.into_iter().collect();
    }

    pub fn brush_count(&self) -> usize {
        self.brushes.len()
    }

    pub fn brush_names(&self) -> impl Iterator<Item = &str> {
        self.brushes.iter().map(|brush| brush.name.as_str())
    }

    pub fn carpet_item_count(&self) -> usize {
        self.items.len()
    }

    pub fn has_brush(&self, name: &str) -> bool {
        brush_index(&self.brushes, name).is_some()
    }

    pub fn is_carpet_item(&self, item_id: u16) -> bool {
        self.items.contains_key(&item_id)
    }

    pub fn carpet_brush_of_item(&self, item_id: u16) -> Option<&str> {
        self.items
            .get(&item_id)
            .map(|&(brush, _)| self.brushes[brush].name.as_str())
    }

    pub fn alignment_of_item(&self, item_id: u16) -> Option<CarpetAlignment> {
        self.items
            .get(&item_id)
            .map(|&(_, alignment)| CarpetAlignment::from_value(alignment))
    }

    /// Whether the tile has a carpet item (`Tile::hasCarpet`).
    pub fn tile_has_carpet(&self, tile: &Tile) -> bool {
        tile.items.iter().any(|item| self.is_carpet_item(item.id))
    }

    /// `CarpetBrush::getRandomCarpet`: the requested alignment's
    /// pieces, else the centre's, else the first alignment (scanning
    /// 0..=11) that has any. The "(tiny)" carpets define no centre,
    /// so their seed piece comes from that scan.
    fn random_piece(
        &self,
        brush: usize,
        alignment: CarpetAlignment,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<u16> {
        let resolved = &self.brushes[brush];
        if resolved.total_chance(alignment as usize) > 0 {
            return resolved.pick(alignment as usize, roll);
        }
        if alignment != CarpetAlignment::Center {
            if let Some(id) = resolved.pick(CarpetAlignment::Center as usize, roll) {
                return Some(id);
            }
        }
        for candidate in 0..12 {
            if let Some(id) = resolved.pick(candidate, roll) {
                return Some(id);
            }
        }
        None
    }

    /// Paints a carpet brush over `positions` as one undoable action.
    /// With `automagic`, painted tiles and their 3x3 neighbourhood
    /// are re-carpetized (keeping other brushes' ground-border
    /// pieces, as the editor does); without it, centre pieces stay as
    /// placed. Returns `None` for an unknown brush.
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
    /// `tilestoborder` list: exactly those tiles are
    /// re-carpetized under automagic, so a circle's interior
    /// keeps its centre seed pieces.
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
        let brush = brush_index(&self.brushes, brush_name)?;
        let mut builder = ActionBuilder::new(format!("Paint {}", self.brushes[brush].name));
        for &position in positions {
            self.undraw_tile(map, position, brush, &mut builder);
            if let Some(id) = self.random_piece(brush, CarpetAlignment::Center, roll) {
                builder.tile_mut(map, position).items.push(Item::new(id));
            }
        }
        if automagic {
            for position in border_or_neighbourhood(positions, border) {
                self.do_carpets(map, position, true, Some(brush), &mut builder, roll);
            }
        }
        Some(builder.finish(map))
    }

    /// `CarpetBrush::undraw` over `positions`: removes carpet items
    /// except other brushes' ground-border pieces, re-carpetizing the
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
    /// `tilestoborder` list.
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
        let brush = brush_index(&self.brushes, brush_name)?;
        // Table/carpet batches are `ACTION_DRAW` even undrawing.
        let mut builder = ActionBuilder::new(format!("Erase {}", self.brushes[brush].name));
        for &position in positions {
            self.undraw_tile(map, position, brush, &mut builder);
        }
        if automagic {
            for position in border_or_neighbourhood(positions, border) {
                self.do_carpets(map, position, true, Some(brush), &mut builder, roll);
            }
        }
        Some(builder.finish(map))
    }

    fn undraw_tile(
        &self,
        map: &mut Map,
        position: Position,
        brush: usize,
        builder: &mut ActionBuilder,
    ) {
        if !map.tiles.contains_key(&position) {
            return;
        }
        let tile = builder.tile_mut(map, position);
        tile.items.retain(|item| {
            match self.items.get(&item.id) {
                // Ground border pieces another "(tiny)" carpet reuses
                // stay; this brush's own pieces always go.
                Some(&(owner, _)) => owner != brush && self.border_items.contains(&item.id),
                None => true,
            }
        });
    }

    /// Recomputes carpet shapes on `positions` (`Tile::carpetize` /
    /// `CarpetBrush::doCarpets`). With `keep_ground_borders`, border
    /// pieces of brushes other than `painted_brush` are left for
    /// borderize to decide.
    pub fn carpetize(
        &self,
        map: &mut Map,
        positions: &[Position],
        keep_ground_borders: bool,
        painted_brush: Option<&str>,
        roll: &mut dyn FnMut() -> u32,
    ) -> Action {
        let mut builder = ActionBuilder::new("Carpetize").with_kind(ActionKind::Borderize);
        self.carpetize_into(
            &mut builder,
            map,
            positions,
            keep_ground_borders,
            painted_brush,
            roll,
        );
        builder.finish(map)
    }

    /// `carpetize` into an existing builder (delete automagic
    /// shares the batch).
    pub fn carpetize_into(
        &self,
        builder: &mut ActionBuilder,
        map: &mut Map,
        positions: &[Position],
        keep_ground_borders: bool,
        painted_brush: Option<&str>,
        roll: &mut dyn FnMut() -> u32,
    ) {
        let painted = painted_brush.and_then(|name| brush_index(&self.brushes, name));
        for &position in positions {
            self.do_carpets(map, position, keep_ground_borders, painted, builder, roll);
        }
    }

    fn do_carpets(
        &self,
        map: &mut Map,
        position: Position,
        keep_ground_borders: bool,
        painted: Option<usize>,
        builder: &mut ActionBuilder,
        roll: &mut dyn FnMut() -> u32,
    ) {
        let Some(tile) = map.tiles.get(&position) else {
            return;
        };
        // Decide every piece first: neighbour presence does not change
        // while reshaping, but the tile itself is borrowed mutably
        // below.
        let mut changes: Vec<(usize, u16)> = Vec::new();
        for (index, item) in tile.items.iter().enumerate() {
            let Some(&(brush, _)) = self.items.get(&item.id) else {
                continue;
            };
            if keep_ground_borders && self.border_items.contains(&item.id) && Some(brush) != painted
            {
                continue;
            }
            let mask = neighbour_mask(map, position, brush, &self.items);
            let alignment = CarpetAlignment::from_value(CARPET_TYPES[mask]);
            if let Some(id) = self.random_piece(brush, alignment, roll) {
                changes.push((index, id));
            }
        }
        if changes.is_empty() {
            return;
        }
        let tile = builder.tile_mut(map, position);
        for (index, id) in changes {
            tile.items[index].id = id;
        }
    }
}

// ---------------------------------------------------------------------------
// Table brush

#[derive(Debug, Default)]
pub struct TableBrushes {
    brushes: Vec<Resolved<7>>,
    items: HashMap<u16, ItemInfo>,
    pub warnings: Vec<String>,
}

impl TableBrushes {
    pub fn from_materials(database: &MaterialsDatabase) -> Self {
        let defs = database
            .brushes
            .iter()
            .filter(|brush| brush.is_table())
            .map(|brush| {
                (
                    brush.name.as_str(),
                    brush
                        .table_items
                        .iter()
                        .map(|(alignment, item)| (*alignment as u8, item.id, item.chance, false))
                        .collect(),
                )
            })
            .collect();
        let (brushes, items, warnings) = resolve(defs, true);
        Self {
            brushes,
            items,
            warnings,
        }
    }

    pub fn brush_count(&self) -> usize {
        self.brushes.len()
    }

    pub fn brush_names(&self) -> impl Iterator<Item = &str> {
        self.brushes.iter().map(|brush| brush.name.as_str())
    }

    pub fn table_item_count(&self) -> usize {
        self.items.len()
    }

    pub fn has_brush(&self, name: &str) -> bool {
        brush_index(&self.brushes, name).is_some()
    }

    pub fn is_table_item(&self, item_id: u16) -> bool {
        self.items.contains_key(&item_id)
    }

    pub fn table_brush_of_item(&self, item_id: u16) -> Option<&str> {
        self.items
            .get(&item_id)
            .map(|&(brush, _)| self.brushes[brush].name.as_str())
    }

    pub fn alignment_of_item(&self, item_id: u16) -> Option<TableAlignment> {
        self.items
            .get(&item_id)
            .map(|&(_, alignment)| TableAlignment::from_value(alignment))
    }

    /// Whether the tile has a table item (`Tile::hasTable`).
    pub fn tile_has_table(&self, tile: &Tile) -> bool {
        tile.items.iter().any(|item| self.is_table_item(item.id))
    }

    /// Paints a table brush over `positions` as one undoable action:
    /// seeds a north-end piece per tile, then tableizes the painted
    /// tiles and their 3x3 neighbourhood. The original reshapes
    /// tables regardless of the automagic setting, so there is no
    /// flag. Returns `None` for an unknown brush.
    pub fn paint(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.paint_inner(map, positions, None, brush_name, roll)
    }

    /// [`Self::paint`] with the editor's explicit
    /// `tilestoborder` list: exactly those tiles are
    /// tableized, so a circle's interior keeps its
    /// north-end seed pieces.
    pub fn paint_with_border(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: &[Position],
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.paint_inner(map, positions, Some(border), brush_name, roll)
    }

    fn paint_inner(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: Option<&[Position]>,
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        let brush = brush_index(&self.brushes, brush_name)?;
        let mut builder = ActionBuilder::new(format!("Paint {}", self.brushes[brush].name));
        for &position in positions {
            self.undraw_tile(map, position, brush, &mut builder);
            // `TableBrush::draw` seeds from table_items[0] (north end)
            // and places nothing when that alignment is empty.
            if let Some(id) = self.brushes[brush].pick(TableAlignment::NorthEnd as usize, roll) {
                builder.tile_mut(map, position).items.push(Item::new(id));
            }
        }
        for position in border_or_neighbourhood(positions, border) {
            self.do_tables(map, position, &mut builder, roll);
        }
        Some(builder.finish(map))
    }

    /// `TableBrush::undraw` over `positions`: removes this brush's
    /// table pieces, then tableizes the neighbourhood.
    pub fn undraw(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.undraw_inner(map, positions, None, brush_name, roll)
    }

    /// [`Self::undraw`] with the editor's explicit
    /// `tilestoborder` list.
    pub fn undraw_with_border(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: &[Position],
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.undraw_inner(map, positions, Some(border), brush_name, roll)
    }

    fn undraw_inner(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: Option<&[Position]>,
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        let brush = brush_index(&self.brushes, brush_name)?;
        // Table/carpet batches are `ACTION_DRAW` even undrawing.
        let mut builder = ActionBuilder::new(format!("Erase {}", self.brushes[brush].name));
        for &position in positions {
            self.undraw_tile(map, position, brush, &mut builder);
        }
        for position in border_or_neighbourhood(positions, border) {
            self.do_tables(map, position, &mut builder, roll);
        }
        Some(builder.finish(map))
    }

    fn undraw_tile(
        &self,
        map: &mut Map,
        position: Position,
        brush: usize,
        builder: &mut ActionBuilder,
    ) {
        if !map.tiles.contains_key(&position) {
            return;
        }
        let tile = builder.tile_mut(map, position);
        tile.items.retain(|item| {
            self.items
                .get(&item.id)
                .map_or(true, |&(owner, _)| owner != brush)
        });
    }

    /// Recomputes table shapes on `positions` (`Tile::tableize` /
    /// `TableBrush::doTables`).
    pub fn tableize(
        &self,
        map: &mut Map,
        positions: &[Position],
        roll: &mut dyn FnMut() -> u32,
    ) -> Action {
        let mut builder = ActionBuilder::new("Tableize").with_kind(ActionKind::Borderize);
        self.tableize_into(&mut builder, map, positions, roll);
        builder.finish(map)
    }

    /// `tableize` into an existing builder (delete automagic
    /// shares the batch).
    pub fn tableize_into(
        &self,
        builder: &mut ActionBuilder,
        map: &mut Map,
        positions: &[Position],
        roll: &mut dyn FnMut() -> u32,
    ) {
        for &position in positions {
            self.do_tables(map, position, builder, roll);
        }
    }

    fn do_tables(
        &self,
        map: &mut Map,
        position: Position,
        builder: &mut ActionBuilder,
        roll: &mut dyn FnMut() -> u32,
    ) {
        let Some(tile) = map.tiles.get(&position) else {
            return;
        };
        let mut changes: Vec<(usize, u16)> = Vec::new();
        for (index, item) in tile.items.iter().enumerate() {
            let Some(&(brush, _)) = self.items.get(&item.id) else {
                continue;
            };
            let mask = neighbour_mask(map, position, brush, &self.items);
            let alignment = usize::from(TABLE_TYPES[mask]);
            // The original returns (not continues) when the needed
            // alignment's total chance is zero, leaving later items
            // untouched; earlier changes on this tile stand.
            let Some(picked) = self.brushes[brush].pick_reshape(alignment, roll) else {
                break;
            };
            if let Some(id) = picked {
                changes.push((index, id));
            }
        }
        if changes.is_empty() {
            return;
        }
        let tile = builder.tile_mut(map, position);
        for (index, id) in changes {
            tile.items[index].id = id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_data::MaterialsDatabase;

    fn engines() -> (CarpetBrushes, TableBrushes) {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rme-carpet-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("materials.xml"),
            br#"<materials>
              <brush name="ice floe" type="carpet">
                <carpet align="n" id="107"/><carpet align="e" id="108"/>
                <carpet align="s" id="106"/><carpet align="w" id="109"/>
                <carpet align="cnw" id="112"/><carpet align="cne" id="113"/>
                <carpet align="cse" id="110"/><carpet align="csw" id="111"/>
                <carpet align="dnw" id="117"/><carpet align="dne" id="116"/>
                <carpet align="dse" id="114"/><carpet align="dsw" id="115"/>
                <carpet align="center" id="105"/>
              </brush>
              <brush name="sea (tiny)" type="carpet">
                <carpet align="n" id="207"/><carpet align="e" id="208"/>
                <carpet align="s" id="206"/><carpet align="w" id="209"/>
                <carpet align="cnw" id="212"/><carpet align="cne" id="213"/>
                <carpet align="cse" id="210"/><carpet align="csw" id="211"/>
                <carpet align="dnw" id="217"/><carpet align="dne" id="216"/>
                <carpet align="dse" id="214"/><carpet align="dsw" id="215"/>
              </brush>
              <brush name="log" type="table">
                <table align="north"><item id="330" chance="10"/></table>
                <table align="vertical"><item id="331" chance="10"/></table>
                <table align="south"><item id="337" chance="10"/></table>
                <table align="west"><item id="322" chance="10"/></table>
                <table align="horizontal"><item id="323" chance="10"/></table>
                <table align="east"><item id="329" chance="10"/></table>
                <table align="alone"><item id="324" chance="10"/></table>
              </brush>
              <brush name="counter" type="table">
                <table align="west"><item id="400" chance="10"/></table>
                <table align="alone"><item id="400" chance="10"/></table>
              </brush>
            </materials>"#,
        )
        .unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        (
            CarpetBrushes::from_materials(&database),
            TableBrushes::from_materials(&database),
        )
    }

    fn ids(map: &Map, position: Position) -> Vec<u16> {
        map.tiles
            .get(&position)
            .map(|tile| tile.items.iter().map(|item| item.id).collect())
            .unwrap_or_default()
    }

    fn pos(x: i32, y: i32) -> Position {
        Position::new(x, y, 7)
    }

    fn block(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Position> {
        (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| pos(x, y)))
            .collect()
    }

    #[test]
    fn carpet_block_shapes_and_undraw() {
        let (carpets, _) = engines();
        assert_eq!(carpets.brush_count(), 2);
        assert_eq!(carpets.carpet_brush_of_item(105), Some("ice floe"));
        assert_eq!(
            carpets.alignment_of_item(105),
            Some(CarpetAlignment::Center)
        );

        let mut map = Map::default();
        let mut roll = || 0;
        // Isolated carpet is the centre piece; a 3x3 block gets
        // corners/edges/centre from the neighbour table.
        carpets.paint(&mut map, &[pos(50, 50)], "ice floe", true, &mut roll);
        assert_eq!(ids(&map, pos(50, 50)), vec![105]);
        // Alignment names follow the border convention: the piece on
        // the block's north edge is the "s" piece (its same-brush
        // neighbours are to the south), the northwest corner tile
        // takes the "cse" piece, and so on.
        carpets.paint(
            &mut map,
            &block(100, 100, 102, 102),
            "ice floe",
            true,
            &mut roll,
        );
        assert_eq!(ids(&map, pos(100, 100)), vec![110]); // cse
        assert_eq!(ids(&map, pos(101, 100)), vec![106]); // s
        assert_eq!(ids(&map, pos(102, 100)), vec![111]); // csw
        assert_eq!(ids(&map, pos(100, 101)), vec![108]); // e
        assert_eq!(ids(&map, pos(101, 101)), vec![105]); // centre
        assert_eq!(ids(&map, pos(102, 101)), vec![109]); // w
        assert_eq!(ids(&map, pos(100, 102)), vec![113]); // cne
        assert_eq!(ids(&map, pos(101, 102)), vec![107]); // n
        assert_eq!(ids(&map, pos(102, 102)), vec![112]); // cnw

        // Removing the centre reshapes its neighbours per the table.
        carpets.undraw(&mut map, &[pos(101, 101)], "ice floe", true, &mut roll);
        assert!(ids(&map, pos(101, 101)).is_empty());
        assert_eq!(ids(&map, pos(100, 100)), vec![110]); // still cse (E+S neighbours)
        assert_eq!(ids(&map, pos(101, 100)), vec![106]); // still the s piece

        // Without automagic the centre seed stays unshaped.
        carpets.paint(
            &mut map,
            &[pos(60, 60), pos(70, 60)],
            "ice floe",
            false,
            &mut roll,
        );
        assert_eq!(ids(&map, pos(60, 60)), vec![105]);
        assert_eq!(ids(&map, pos(70, 60)), vec![105]);
    }

    #[test]
    fn paint_with_border_list_leaves_interior_seed_pieces() {
        let (carpets, tables) = engines();
        let mut roll = || 0;
        // 3x3 carpet block, border list = the frame only:
        // the centre keeps its centre seed (105) either way,
        // but a corner outside the list keeps its centre
        // seed instead of the corner piece.
        let mut map = Map::default();
        let frame: Vec<Position> = block(99, 99, 101, 101)
            .into_iter()
            .filter(|&position| position != pos(99, 99))
            .collect();
        carpets.paint_with_border(
            &mut map,
            &block(99, 99, 101, 101),
            &frame,
            "ice floe",
            true,
            &mut roll,
        );
        assert_eq!(ids(&map, pos(99, 99)), vec![105]); // seed, not cnw
        assert_ne!(ids(&map, pos(101, 101)), vec![105]);
        // Table run with the middle outside the list: it
        // keeps the north-end seed (330) instead of turning
        // vertical/horizontal.
        let mut map = Map::default();
        tables.paint_with_border(
            &mut map,
            &[pos(100, 100), pos(101, 100), pos(102, 100)],
            &[pos(100, 100), pos(102, 100)],
            "log",
            &mut roll,
        );
        assert_eq!(ids(&map, pos(101, 100)), vec![330]);
        assert_ne!(ids(&map, pos(102, 100)), vec![330]);
    }

    #[test]
    fn tiny_carpet_without_centre_and_border_pieces() {
        let (mut carpets, _) = engines();
        // Sea (tiny) pieces double as ground border pieces.
        carpets.set_border_items(206..=217);
        let mut map = Map::default();
        let mut roll = || 0;
        // No centre defined: seed falls back to the first alignment
        // with pieces (north), then carpetize shapes the block.
        carpets.paint(
            &mut map,
            &block(100, 100, 101, 101),
            "sea (tiny)",
            true,
            &mut roll,
        );
        assert_eq!(ids(&map, pos(100, 100)), vec![210]); // cse
        assert_eq!(ids(&map, pos(101, 101)), vec![212]); // cnw

        // Painting another carpet over a tiny piece keeps it (border
        // piece of another brush); painting the tiny brush itself
        // replaces it.
        carpets.paint(&mut map, &[pos(100, 100)], "ice floe", false, &mut roll);
        assert_eq!(ids(&map, pos(100, 100)), vec![210, 105]);
        carpets.paint(&mut map, &[pos(100, 100)], "sea (tiny)", false, &mut roll);
        assert_eq!(ids(&map, pos(100, 100)), vec![207]);

        // carpetize with keep_ground_borders leaves the tiny pieces
        // for borderize; without it they reshape.
        let mut map = Map::default();
        carpets.paint(&mut map, &[pos(100, 100)], "sea (tiny)", false, &mut roll);
        assert_eq!(ids(&map, pos(100, 100)), vec![207]);
        carpets.carpetize(&mut map, &[pos(100, 100)], true, None, &mut roll);
        assert_eq!(ids(&map, pos(100, 100)), vec![207]);
        carpets.carpetize(&mut map, &[pos(100, 100)], false, None, &mut roll);
        // Isolated: centre alignment requested, falls back to north.
        assert_eq!(ids(&map, pos(100, 100)), vec![207]);
    }

    #[test]
    fn table_runs_ends_and_alone() {
        let (_, tables) = engines();
        assert_eq!(tables.brush_count(), 2);
        assert_eq!(tables.table_brush_of_item(324), Some("log"));

        let mut map = Map::default();
        let mut roll = || 0;
        // Isolated table is the alone piece (seeded north, reshaped).
        tables.paint(&mut map, &[pos(50, 50)], "log", &mut roll);
        assert_eq!(ids(&map, pos(50, 50)), vec![324]);
        // Horizontal run: west end, horizontal, east end.
        tables.paint(
            &mut map,
            &[pos(100, 100), pos(101, 100), pos(102, 100)],
            "log",
            &mut roll,
        );
        assert_eq!(ids(&map, pos(100, 100)), vec![322]);
        assert_eq!(ids(&map, pos(101, 100)), vec![323]);
        assert_eq!(ids(&map, pos(102, 100)), vec![329]);
        // Vertical run below the west end: shapes follow the table
        // (diagonal neighbours count in the mask).
        tables.paint(&mut map, &[pos(100, 101), pos(100, 102)], "log", &mut roll);
        assert_eq!(ids(&map, pos(100, 102)), vec![337]); // south end
                                                         // Undrawing the middle of the horizontal run leaves two ends
                                                         // facing each other across the gap... they no longer touch,
                                                         // so each reshapes by its remaining neighbours.
        tables.undraw(&mut map, &[pos(101, 100)], "log", &mut roll);
        assert!(ids(&map, pos(101, 100)).is_empty());
        assert_eq!(ids(&map, pos(102, 100)), vec![324]); // alone now

        // A brush with no north-end piece seeds nothing (original
        // draw), even though it has west/alone pieces.
        tables.paint(&mut map, &[pos(60, 60)], "counter", &mut roll);
        assert!(ids(&map, pos(60, 60)).is_empty());
    }
    #[test]
    fn table_conflict_aborts_load_signed_chance_and_edge_mask() {
        use rme_data::{BrushDef, BrushItem};
        let brush = |name: &str, pieces: &[(TableAlignment, u32, i32)]| BrushDef {
            name: name.to_owned(),
            kind: "table".to_owned(),
            table_items: pieces
                .iter()
                .map(|(alignment, id, chance)| {
                    (
                        *alignment,
                        BrushItem {
                            id: *id,
                            chance: *chance,
                        },
                    )
                })
                .collect(),
            ..BrushDef::default()
        };
        use TableAlignment::*;
        let database = MaterialsDatabase {
            brushes: vec![
                brush("first", &[(Alone, 400, 10)]),
                // 400 already claimed: load aborts, 402 never loads,
                // 401 (read before the conflict) stays.
                brush(
                    "second",
                    &[(NorthEnd, 401, 10), (Alone, 400, 10), (WestEnd, 402, 10)],
                ),
                brush(
                    "signed",
                    &[
                        (NorthEnd, 410, -5),
                        (NorthEnd, 411, 10),
                        (NorthEnd, 412, 10),
                        (Alone, 413, 10),
                    ],
                ),
                brush("zero", &[(Alone, 414, 0)]),
                brush("reshapes", &[(NorthEnd, 415, 10), (Alone, 416, 10)]),
                brush(
                    "negative",
                    &[(NorthEnd, 417, 10), (Alone, 418, -5), (Alone, 419, -1)],
                ),
                brush(
                    "edge",
                    &[
                        (NorthEnd, 420, 10),
                        (EastEnd, 421, 10),
                        (WestEnd, 422, 10),
                        (Alone, 423, 10),
                    ],
                ),
            ],
            ..MaterialsDatabase::default()
        };
        let tables = TableBrushes::from_materials(&database);
        assert_eq!(tables.table_brush_of_item(401), Some("second"));
        assert_eq!(tables.table_brush_of_item(402), None);
        assert_eq!(tables.warnings.len(), 1);

        // Signed chance: north total is 15, a reshape roll of 10
        // scans past -5 (remaining 15) and 411, landing on 412.
        // Clamping the negative to 0 would pick 411 instead.
        let mut map = Map::default();
        map.tiles
            .entry(pos(50, 51))
            .or_default()
            .items
            .push(Item::new(413));
        let mut rolls = [0, 9].into_iter();
        tables.paint(&mut map, &[pos(50, 50)], "signed", &mut || {
            rolls.next().unwrap_or(0)
        });
        assert_eq!(ids(&map, pos(50, 50)), vec![412]);

        // doTables: a zero-total alignment returns, leaving later
        // items on the tile untouched; a negative total scans with
        // roll 1, finds nothing, and moves on.
        let mut map = Map::default();
        map.tiles
            .entry(pos(60, 60))
            .or_default()
            .items
            .extend([Item::new(414), Item::new(415)]);
        map.tiles
            .entry(pos(70, 60))
            .or_default()
            .items
            .extend([Item::new(417), Item::new(415)]);
        let mut roll = || 0;
        tables.tableize(&mut map, &[pos(60, 60), pos(70, 60)], &mut roll);
        assert_eq!(ids(&map, pos(60, 60)), vec![414, 415]);
        assert_eq!(ids(&map, pos(70, 60)), vec![417, 416]);

        // West of x==0 is hard-coded absent: the piece at (-1, 50)
        // does not make (0, 50) an east end.
        let mut map = Map::default();
        map.tiles
            .entry(pos(-1, 50))
            .or_default()
            .items
            .push(Item::new(423));
        tables.paint(&mut map, &[pos(0, 50)], "edge", &mut roll);
        assert_eq!(ids(&map, pos(0, 50)), vec![423]); // alone
    }

    #[test]
    fn carpet_load_local_reset_abort_and_id_zero() {
        use rme_data::{BrushDef, BrushItem};
        let brush = |name: &str, pieces: &[(CarpetAlignment, u32, i32, bool)]| BrushDef {
            name: name.to_owned(),
            kind: "carpet".to_owned(),
            carpet_items: pieces
                .iter()
                .map(|(alignment, id, chance, local)| {
                    (
                        *alignment,
                        BrushItem {
                            id: *id,
                            chance: *chance,
                        },
                        *local,
                    )
                })
                .collect(),
            ..BrushDef::default()
        };
        use CarpetAlignment::*;
        let database = MaterialsDatabase {
            brushes: vec![
                brush("first", &[(Center, 500, 10, false)]),
                // An <item> child claimed by "first" is skipped and
                // the load continues; a local-id conflict aborts it,
                // so 503 never loads.
                brush(
                    "second",
                    &[
                        (Center, 500, 10, false),
                        (Center, 501, 10, false),
                        (North, 500, 1, true),
                        (South, 503, 1, true),
                    ],
                ),
                // Local-id form resets the centre total to 1: the
                // seed roll is always 1 and the scan picks the first
                // piece (chance 10), never the local piece. Summing
                // chances (total 11) would let a high roll reach 505.
                brush("reset", &[(Center, 504, 10, false), (Center, 505, 1, true)]),
                // Id 0 as an <item> child is skipped; as a local id
                // it aborts, so 507 never loads. 70000 truncates to
                // 4464 before the lookup.
                brush(
                    "zero",
                    &[
                        (Center, 0, 10, false),
                        (Center, 70000, 10, false),
                        (North, 0, 1, true),
                        (South, 507, 1, true),
                    ],
                ),
            ],
            ..MaterialsDatabase::default()
        };
        let carpets = CarpetBrushes::from_materials(&database);
        assert_eq!(carpets.carpet_brush_of_item(501), Some("second"));
        assert_eq!(carpets.carpet_brush_of_item(503), Option::<&str>::None);
        assert_eq!(carpets.carpet_brush_of_item(4464), Some("zero"));
        assert_eq!(carpets.carpet_brush_of_item(507), Option::<&str>::None);
        assert_eq!(
            carpets.warnings,
            vec![
                "Itemtype id 500 already has a brush",
                "Itemtype id 500 already has a brush",
                "There is no itemtype with id 0",
                "There is no itemtype with id 0",
            ]
        );

        let mut map = Map::default();
        let mut roll = || 10;
        carpets.paint(&mut map, &[pos(50, 50)], "reset", false, &mut roll);
        assert_eq!(ids(&map, pos(50, 50)), vec![504]);
    }
}
