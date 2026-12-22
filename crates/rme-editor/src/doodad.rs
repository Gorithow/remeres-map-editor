//! Doodad brush, ported from `doodad_brush.cpp`, the preview-buffer
//! fill in `gui.cpp` (`GUI::FillDoodadPreviewBuffer`) and the doodad
//! branch of `Editor::drawInternal` in `editor.cpp`.
//!
//! [`DoodadBrushes`] resolves a [`MaterialsDatabase`] into the runtime
//! structures the original builds by mutating global item types: each
//! brush's alternatives (single/composite objects with chances) and
//! which brush claims each item id (`ItemType::doodad_brush`, last
//! brush to load an id wins). Painting first fills a preview buffer
//! relative to the brush centre — scattering `thickness`-density
//! objects over the brush area, or one object for size 0 /
//! `one_size` brushes — then merges it into the map under the
//! `on_blocking` / `on_duplicate` rules, as one undoable action.
//! Positions that need re-bordering (`redo_borders` + automagic) are
//! returned for the caller to borderize/wallize, mirroring the
//! original's second action in the batch.
//!
//! Deviations, all where the original needs data not ported yet or
//! is internally inconsistent:
//! - Whether a tile blocks (`TILESTATE_BLOCKING`, from item types'
//!   `unpassable`) and which items are wall pieces (for
//!   `removeDuplicateWalls` and the wall branch of
//!   `doSurroundingBorders`) come from the caller via
//!   [`DoodadBrushes::set_blocking_items`] /
//!   [`DoodadBrushes::set_wall_items`], like the other engines'
//!   caller-supplied classifications. An empty tile counts as
//!   blocking, as `Tile::update` marks it so.
//! - `remove_optional_border` clears the painted tile's
//!   optional-border state (the intent, for single-object draws). In
//!   the original the clearing happens on the preview-buffer tile —
//!   writing `statflags & ~TILESTATE_OP_BORDER` into its *map* flags
//!   (`setMapFlags(getStatFlags() & …)`) — and `Tile::merge` does not
//!   transfer it, so it never reaches the map at all.
//! - Item insertion order on a tile is append; the original inserts
//!   by `alwaysOnBottom`/`alwaysOnTopOrder` from the item database,
//!   which is not wired into the editor yet (same gap as ground/wall).
//! - A doodad item's `count`/`subtype` becomes a `Count` attribute
//!   when it differs from 1; the original only keeps a subtype for
//!   item types that have one. The shipped materials use neither.
//! - "Complex" for `ERASER_LEAVE_UNIQUE` is `Item::is_complex`
//!   (any attribute or container contents), as in the original.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rme_core::{Item, ItemAttribute, Map, Position, Tile};
use rme_data::{DoodadAlternative, MaterialsDatabase, TilesetCategoryType, TilesetEntry};

use crate::{Action, ActionBuilder, ActionKind};

/// Brush footprint shape (`BrushShape` in the original).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BrushShape {
    #[default]
    Square,
    Circle,
}

/// Options for one doodad paint, mirroring the GUI/editor state the
/// original reads: brush variation/size/shape, custom thickness
/// override (`use_custom_thickness` + modifier), Alt key and the
/// automagic setting.
#[derive(Debug, Clone, Copy)]
pub struct DoodadPaintOptions {
    pub variation: usize,
    pub size: i32,
    pub shape: BrushShape,
    pub custom_thickness: Option<f32>,
    pub alt: bool,
    pub automagic: bool,
}

impl Default for DoodadPaintOptions {
    fn default() -> Self {
        Self {
            variation: 0,
            size: 0,
            shape: BrushShape::Square,
            custom_thickness: None,
            alt: false,
            automagic: true,
        }
    }
}

#[derive(Debug, Clone)]
struct Resolved {
    name: String,
    alternatives: Vec<DoodadAlternative>,
    thickness: i32,
    thickness_ceiling: i32,
    draggable: bool,
    on_blocking: bool,
    on_duplicate: bool,
    one_size: bool,
    redo_borders: bool,
    remove_optional_border: bool,
    /// Every item id in any alternative (`ownsItem` by id).
    owned_ids: HashSet<u16>,
}

impl Resolved {
    fn alternative(&self, variation: usize) -> Option<&DoodadAlternative> {
        if self.alternatives.is_empty() {
            None
        } else {
            Some(&self.alternatives[variation % self.alternatives.len()])
        }
    }
}

/// `random(low, high)` from `common.cpp`: inclusive, and `low` itself
/// when `low >= high`. The roll source supplies the randomness, as in
/// the other engines; a constant 0 roll always yields `low`.
fn random(roll: &mut dyn FnMut() -> u32, low: i32, high: i32) -> i32 {
    if low >= high {
        low
    } else {
        low + (roll() % (high - low + 1) as u32) as i32
    }
}

fn make_item(id: u32, count: u32) -> Option<Item> {
    let id = u16::try_from(id).ok().filter(|id| *id != 0)?;
    let mut item = Item::new(id);
    if count != 1 {
        // The subtype is a `uint16_t` in the original; the map
        // model stores a byte count, clamped as in the raw brush.
        item.attributes
            .push(ItemAttribute::Count(count.min(0xFF) as u8));
    }
    Some(item)
}

#[derive(Debug, Default)]
pub struct DoodadBrushes {
    brushes: Vec<Resolved>,
    /// Item id → claiming brush index; the last brush to define the
    /// id wins, as `type->doodad_brush = this` overwrites on load.
    claimed: HashMap<u16, usize>,
    /// Item ids whose `doodad_brush` is their own raw brush:
    /// `TilesetCategory::loadBrush` claims it for an `<item>` in a
    /// non-trivial category (terrain/doodad/monster/npc) when no
    /// doodad brush has — and a doodad definition overwrites
    /// whenever it loads, so definitions always win over this.
    raw_claimed: HashSet<u16>,
    /// Unpassable item ids (`TILESTATE_BLOCKING`); see module docs.
    blocking_items: HashSet<u16>,
    /// Wall item id → wall brush name; see module docs.
    wall_items: HashMap<u16, String>,
    pub warnings: Vec<String>,
}

impl DoodadBrushes {
    pub fn from_materials(database: &MaterialsDatabase) -> Self {
        let mut brushes = Vec::new();
        let mut claimed = HashMap::new();
        for def in database.brushes.iter().filter(|brush| brush.is_doodad()) {
            let index = brushes.len();
            let mut owned_ids = HashSet::new();
            for alternative in &def.doodad_alternatives {
                let ids = alternative.single_items.iter().map(|item| item.id).chain(
                    alternative.composite_items.iter().flat_map(|composite| {
                        composite
                            .tiles
                            .iter()
                            .flat_map(|tile| tile.items.iter().map(|item| item.id))
                    }),
                );
                for id in ids {
                    if let Ok(id) = u16::try_from(id) {
                        owned_ids.insert(id);
                        claimed.insert(id, index);
                    }
                }
            }
            brushes.push(Resolved {
                name: def.name.clone(),
                alternatives: def.doodad_alternatives.clone(),
                thickness: def.thickness,
                thickness_ceiling: def.thickness_ceiling,
                draggable: def.draggable,
                on_blocking: def.on_blocking,
                on_duplicate: def.on_duplicate,
                one_size: def.one_size,
                redo_borders: def.redo_borders,
                remove_optional_border: def.remove_optional_border,
                owned_ids,
            });
        }
        // Raw-brush doodad claims from tileset item entries in
        // non-trivial categories (`loadBrush`); trivial item/raw
        // sections never claim, and a doodad definition (above)
        // always wins.
        let mut raw_claimed = HashSet::new();
        for tileset in &database.tilesets {
            let entries = tileset
                .terrain_entries
                .iter()
                .chain(&tileset.doodad_entries)
                .chain(
                    tileset
                        .other_entries
                        .iter()
                        // Only monster/npc sections load items
                        // through `loadBrush` into other_entries;
                        // runtime `addToTileset` entries there do
                        // not claim.
                        .filter(|(category, _)| {
                            matches!(
                                category,
                                TilesetCategoryType::Monster | TilesetCategoryType::Npc
                            )
                        })
                        .map(|(_, entry)| entry),
                );
            for entry in entries {
                if let TilesetEntry::Item(id) = entry {
                    if !claimed.contains_key(id) {
                        raw_claimed.insert(*id);
                    }
                }
            }
        }
        Self {
            brushes,
            claimed,
            raw_claimed,
            blocking_items: HashSet::new(),
            wall_items: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    /// Supplies the unpassable item ids, so paint can honour
    /// `on_blocking` as the original does via `Tile::isBlocking`.
    pub fn set_blocking_items(&mut self, items: impl IntoIterator<Item = u16>) {
        self.blocking_items = items.into_iter().collect();
    }

    /// Supplies wall item ids with their wall brush names, for
    /// duplicate-wall removal and surrounding-border collection.
    pub fn set_wall_items(&mut self, items: impl IntoIterator<Item = (u16, String)>) {
        self.wall_items = items.into_iter().collect();
    }

    pub fn brush_count(&self) -> usize {
        self.brushes.len()
    }

    pub fn brush_names(&self) -> impl Iterator<Item = &str> {
        self.brushes.iter().map(|brush| brush.name.as_str())
    }

    pub fn doodad_item_count(&self) -> usize {
        self.claimed.len()
    }

    fn brush_index(&self, name: &str) -> Option<usize> {
        self.brushes
            .iter()
            .position(|brush| brush.name.eq_ignore_ascii_case(name))
    }

    pub fn has_brush(&self, name: &str) -> bool {
        self.brush_index(name).is_some()
    }

    pub fn is_doodad_item(&self, item_id: u16) -> bool {
        self.claimed.contains_key(&item_id)
    }

    /// The brush claiming this item id (last definition wins).
    pub fn doodad_brush_of_item(&self, item_id: u16) -> Option<&str> {
        self.claimed
            .get(&item_id)
            .map(|&brush| self.brushes[brush].name.as_str())
    }

    /// Whether the item's `doodad_brush` is its own raw brush
    /// (tileset claim, no doodad definition): `getDoodadBrush`
    /// returns the raw brush, flagged visible at load.
    pub fn doodad_raw_claim(&self, item_id: u16) -> bool {
        self.raw_claimed.contains(&item_id)
    }

    /// Whether `getDoodadBrush` returns anything for this item.
    pub fn has_doodad_brush(&self, item_id: u16) -> bool {
        self.claimed.contains_key(&item_id) || self.raw_claimed.contains(&item_id)
    }

    /// `DoodadBrush::ownsItem`: claimed by this brush, or the id
    /// appears in any of its alternatives.
    pub fn owns_item(&self, brush: &str, item_id: u16) -> bool {
        let Some(index) = self.brush_index(brush) else {
            return false;
        };
        self.claimed.get(&item_id) == Some(&index)
            || self.brushes[index].owned_ids.contains(&item_id)
    }

    /// `getMaxVariation`: the number of alternatives.
    pub fn max_variation(&self, brush: &str) -> usize {
        self.brush_index(brush)
            .map_or(0, |index| self.brushes[index].alternatives.len())
    }

    /// `(single, composite, total)` chance of one variation
    /// (`getSingleChance`/`getCompositeChance`/`getTotalChance`).
    pub fn chances(&self, brush: &str, variation: usize) -> (i32, i32, i32) {
        let Some(alternative) = self
            .brush_index(brush)
            .and_then(|index| self.brushes[index].alternative(variation))
        else {
            return (0, 0, 0);
        };
        (
            alternative.single_chance(),
            alternative.composite_chance(),
            alternative.total_chance(),
        )
    }

    /// `DoodadBrush::isEmpty`: no single or composite objects — but
    /// only reported empty when thickness is positive, as written.
    pub fn is_empty(&self, brush: &str, variation: usize) -> bool {
        let Some(index) = self.brush_index(brush) else {
            return false;
        };
        let resolved = &self.brushes[index];
        let Some(alternative) = resolved.alternative(variation) else {
            return resolved.thickness > 0;
        };
        alternative.composite_chance() <= 0
            && alternative.single_chance() <= 0
            && resolved.thickness > 0
    }

    /// `(thickness, thickness_ceiling)` scatter density.
    pub fn thickness(&self, brush: &str) -> (i32, i32) {
        self.brush_index(brush).map_or((0, 0), |index| {
            let resolved = &self.brushes[index];
            (resolved.thickness, resolved.thickness_ceiling)
        })
    }

    pub fn can_smear(&self, brush: &str) -> bool {
        self.brush_index(brush)
            .is_some_and(|index| self.brushes[index].draggable)
    }

    pub fn one_size_fits_all(&self, brush: &str) -> bool {
        self.brush_index(brush)
            .is_some_and(|index| self.brushes[index].one_size)
    }

    /// `DoodadBrush::draw` on one tile: weighted single pick, plus
    /// the optional-border clearing. Returns whether an item landed.
    fn draw_single(
        &self,
        resolved: &Resolved,
        variation: usize,
        tile: &mut Tile,
        roll: &mut dyn FnMut() -> u32,
    ) -> bool {
        let Some(alternative) = resolved.alternative(variation) else {
            return false;
        };
        let mut roll = random(roll, 1, alternative.single_chance());
        let mut placed = false;
        for single in &alternative.single_items {
            if roll <= single.chance {
                if let Some(item) = make_item(single.id, single.count) {
                    tile.items.push(item);
                    placed = true;
                }
                break;
            }
            roll = roll.wrapping_sub(single.chance);
        }
        if resolved.remove_optional_border {
            tile.optional_border = false;
        }
        placed
    }

    /// `DoodadBrush::getComposite`: weighted composite pick, as
    /// `(offset, items)` tiles. Empty when the roll falls past every
    /// cumulative chance (e.g. all chances are 0).
    fn pick_composite(
        &self,
        resolved: &Resolved,
        variation: usize,
        roll: &mut dyn FnMut() -> u32,
    ) -> Vec<(Position, Vec<Item>)> {
        let Some(alternative) = resolved.alternative(variation) else {
            return Vec::new();
        };
        let roll = random(roll, 1, alternative.composite_chance());
        let mut cumulative: i32 = 0;
        for composite in &alternative.composite_items {
            cumulative = cumulative.wrapping_add(composite.chance);
            if roll <= cumulative {
                return composite
                    .tiles
                    .iter()
                    .map(|tile| {
                        (
                            Position::new(tile.offset.0, tile.offset.1, tile.offset.2),
                            tile.items
                                .iter()
                                .filter_map(|item| make_item(item.id, item.count))
                                .collect(),
                        )
                    })
                    .collect();
            }
        }
        Vec::new()
    }

    /// `GUI::FillDoodadPreviewBuffer`: the buffer tiles relative to
    /// the brush centre `(0,0,0)`, in position order. A buffer tile
    /// may hold no items (a single draw that placed nothing), as in
    /// the original buffer map.
    pub fn preview_buffer(
        &self,
        brush: &str,
        options: &DoodadPaintOptions,
        roll: &mut dyn FnMut() -> u32,
    ) -> BTreeMap<Position, Vec<Item>> {
        self.preview_buffer_full(brush, options, roll).0
    }

    /// Preview buffer plus the buffer positions where a single draw
    /// asked to clear the optional border (see module docs). This
    /// is the layout the GUI shows and the next stamp merges
    /// verbatim (`GUI::doodad_buffer_map`); the caller refills it
    /// after stamping and on Ctrl+Space.
    pub fn preview_layout(
        &self,
        brush: &str,
        options: &DoodadPaintOptions,
        roll: &mut dyn FnMut() -> u32,
    ) -> (BTreeMap<Position, Vec<Item>>, BTreeSet<Position>) {
        self.preview_buffer_full(brush, options, roll)
    }

    fn preview_buffer_full(
        &self,
        brush: &str,
        options: &DoodadPaintOptions,
        roll: &mut dyn FnMut() -> u32,
    ) -> (BTreeMap<Position, Vec<Item>>, BTreeSet<Position>) {
        let mut buffer: BTreeMap<Position, Vec<Item>> = BTreeMap::new();
        let mut clear_optional_border = BTreeSet::new();
        let Some(index) = self.brush_index(brush) else {
            return (buffer, clear_optional_border);
        };
        let resolved = &self.brushes[index];
        if self.is_empty(brush, options.variation) {
            return (buffer, clear_optional_border);
        }
        let size = options.size;
        let area = match options.shape {
            BrushShape::Square => {
                let area = 2 * size;
                area * area + 1
            }
            BrushShape::Circle => {
                if size == 1 {
                    5
                } else {
                    (0.5 + f64::from(size * size) * std::f64::consts::PI) as i32
                }
            }
        };
        let object_range = match options.custom_thickness {
            Some(modifier) => (area as f32 * modifier) as i32,
            None => resolved.thickness * area / resolved.thickness_ceiling.max(1),
        };
        let final_object_count = (object_range + random(roll, 0, object_range)).max(1);
        let (single_chance, composite_chance, total_chance) =
            self.chances(brush, options.variation);

        if size > 0 && !resolved.one_size {
            let mut object_count = 0;
            while object_count < final_object_count {
                let mut retries = 0;
                let mut exit = false;
                while retries < 5 && !exit {
                    let (mut xpos, mut ypos) = (0, 0);
                    let mut found_pos = false;
                    if options.shape == BrushShape::Circle {
                        let mut pos_retries = 0;
                        while pos_retries < 5 && !found_pos {
                            xpos = random(roll, -size, size);
                            ypos = random(roll, -size, size);
                            let distance = ((xpos * xpos + ypos * ypos) as f32).sqrt();
                            if distance < size as f32 + 0.005 {
                                found_pos = true;
                            } else {
                                pos_retries += 1;
                            }
                        }
                    } else {
                        found_pos = true;
                        xpos = random(roll, -size, size);
                        ypos = random(roll, -size, size);
                    }
                    if !found_pos {
                        retries += 1;
                        continue;
                    }
                    // Composite or single, weighted by chance; the
                    // original rolls `random(0..=total)`, one value
                    // more than the total, biasing towards composite.
                    if random(roll, 0, total_chance) <= composite_chance {
                        let composites = self.pick_composite(resolved, options.variation, roll);
                        let fail = composites.iter().any(|(offset, _)| {
                            buffer
                                .get(&offset.offset(xpos, ypos, 0))
                                .is_some_and(|items| !items.is_empty())
                        });
                        if fail {
                            // The original counts a retry here,
                            // then breaks anyway.
                            break;
                        }
                        for (offset, items) in composites {
                            buffer
                                .entry(offset.offset(xpos, ypos, 0))
                                .or_default()
                                .extend(items);
                        }
                        exit = true;
                    } else if single_chance > 0 {
                        let position = Position::new(xpos, ypos, 0);
                        if buffer.get(&position).is_some_and(|items| !items.is_empty()) {
                            break;
                        }
                        let entry = buffer.entry(position).or_default();
                        let mut tile = Tile {
                            items: std::mem::take(entry),
                            ..Tile::default()
                        };
                        self.draw_single(resolved, options.variation, &mut tile, roll);
                        if resolved.remove_optional_border {
                            clear_optional_border.insert(position);
                        }
                        *entry = tile.items;
                        exit = true;
                    }
                    // Neither branch taken (no singles and the roll
                    // past composite): the original loops again
                    // without counting a retry.
                }
                object_count += 1;
            }
        } else if composite_chance > 0 && random(roll, 0, total_chance) <= composite_chance {
            for (offset, items) in self.pick_composite(resolved, options.variation, roll) {
                buffer.entry(offset).or_default().extend(items);
            }
        } else if single_chance > 0 {
            let mut tile = Tile::default();
            self.draw_single(resolved, options.variation, &mut tile, roll);
            if resolved.remove_optional_border {
                clear_optional_border.insert(Position::new(0, 0, 0));
            }
            buffer.insert(Position::new(0, 0, 0), tile.items);
        }
        (buffer, clear_optional_border)
    }

    fn tile_is_blocking(&self, tile: Option<&Tile>) -> bool {
        match tile {
            None => true,
            Some(tile) => {
                (tile.ground.is_none() && tile.items.is_empty())
                    || tile
                        .ground
                        .iter()
                        .chain(&tile.items)
                        .any(|item| self.blocking_items.contains(&item.id))
            }
        }
    }

    /// Paints the brush at `center`: fills the preview buffer and
    /// merges it into the map (`Editor::drawInternal` doodad branch)
    /// as one undoable action. Returns the action and the sorted,
    /// deduplicated positions to re-border afterwards
    /// (`redo_borders` + automagic), for the caller to borderize and
    /// wallize as the original's second batch action does.
    pub fn paint(
        &self,
        map: &mut Map,
        center: Position,
        brush: &str,
        options: &DoodadPaintOptions,
        roll: &mut dyn FnMut() -> u32,
    ) -> (Action, Vec<Position>) {
        let (buffer, clear_optional_border) = self.preview_buffer_full(brush, options, roll);
        self.paint_with_layout(map, center, brush, options, &buffer, &clear_optional_border)
    }

    /// Merges an already-filled preview layout into the map
    /// at `center` (`Editor::drawInternal` doodad branch
    /// over `GUI::doodad_buffer_map`): the stamped items are
    /// exactly the previewed ones, subject to the
    /// blocking/duplicate gates; no new rolls are made.
    pub fn paint_with_layout(
        &self,
        map: &mut Map,
        center: Position,
        brush: &str,
        options: &DoodadPaintOptions,
        buffer: &BTreeMap<Position, Vec<Item>>,
        clear_optional_border: &BTreeSet<Position>,
    ) -> (Action, Vec<Position>) {
        let mut builder = ActionBuilder::new(format!("Paint {brush}"));
        let mut tiles_to_border = BTreeSet::new();
        let Some(index) = self.brush_index(brush) else {
            return (builder.finish(map), Vec::new());
        };
        let resolved = &self.brushes[index];
        for (offset, items) in buffer {
            let position = center + *offset;
            if !position.is_valid() {
                continue;
            }
            let existing = map.tiles.get(&position);
            if !resolved.on_blocking && !options.alt && self.tile_is_blocking(existing) {
                // Without on_blocking/alt, only existing non-blocking
                // tiles receive doodads; empty space does not.
                continue;
            }
            if !resolved.on_duplicate && !options.alt {
                if let Some(tile) = existing {
                    if tile.items.iter().any(|item| self.owns_item(brush, item.id)) {
                        continue;
                    }
                }
            }
            if resolved.redo_borders && options.automagic {
                tiles_to_border.insert(position);
                // Buffer tiles never carry ground (draw/addItem only),
                // so the original's 3x3 ground branch is unreachable;
                // a wall item in the buffer adds the orthogonal
                // neighbours.
                if items
                    .iter()
                    .any(|item| self.wall_items.contains_key(&item.id))
                {
                    for (dx, dy) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
                        tiles_to_border.insert(position.offset(dx, dy, 0));
                    }
                }
            }
            // removeDuplicateWalls: wall pieces in the buffer replace
            // same-brush walls already on the tile.
            let duplicate_wall_brushes: HashSet<&str> = items
                .iter()
                .filter_map(|item| self.wall_items.get(&item.id).map(String::as_str))
                .collect();
            let tile = builder.tile_mut(map, position);
            if !duplicate_wall_brushes.is_empty() {
                tile.items.retain(|item| {
                    self.wall_items.get(&item.id).map_or(true, |owner| {
                        !duplicate_wall_brushes.contains(owner.as_str())
                    })
                });
            }
            if clear_optional_border.contains(offset) {
                tile.optional_border = false;
            }
            tile.items.extend(items.iter().cloned());
        }
        (builder.finish(map), tiles_to_border.into_iter().collect())
    }

    /// `DoodadBrush::undraw` over `positions`, as one undoable
    /// action: removes doodad-claimed items (only this brush's own
    /// when `erase_like`, the `DOODAD_BRUSH_ERASE_LIKE` setting),
    /// keeping complex items when `leave_unique`
    /// (`ERASER_LEAVE_UNIQUE`), and a doodad ground likewise.
    pub fn undraw(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush: &str,
        erase_like: bool,
        leave_unique: bool,
    ) -> Action {
        let mut builder = ActionBuilder::new(format!("Erase {brush}")).with_kind(ActionKind::Erase);
        if self.brush_index(brush).is_none() {
            return builder.finish(map);
        }
        for &position in positions {
            if !map.tiles.contains_key(&position) {
                continue;
            }
            let tile = builder.tile_mut(map, position);
            tile.items.retain(|item| {
                // `getDoodadBrush() != nullptr`: raw-brush claims
                // from tileset entries count too, not only ids a
                // doodad definition claims.
                if !self.has_doodad_brush(item.id) {
                    return true;
                }
                if leave_unique && item.is_complex() {
                    return true;
                }
                erase_like && !self.owns_item(brush, item.id)
            });
            if let Some(ground) = &tile.ground {
                if self.has_doodad_brush(ground.id)
                    && (!erase_like || self.owns_item(brush, ground.id))
                {
                    tile.ground = None;
                }
            }
        }
        builder.finish(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_data::MaterialsDatabase;

    fn engine() -> DoodadBrushes {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rme-doodad-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("materials.xml"),
            br#"<materials>
                <brush name="ice hut" type="doodad" on_blocking="true" thickness="12/100">
                    <composite chance="10">
                        <tile x="0" y="0"><item id="6752"/></tile>
                        <tile x="1" y="0"><item id="6753"/></tile>
                        <tile x="0" y="1"><item id="6751"/></tile>
                        <tile x="1" y="1"><item id="6754"/></tile>
                    </composite>
                    <item id="6756" chance="5"/>
                </brush>
                <brush name="hanging ice" type="doodad" on_blocking="true" on_duplicate="true">
                    <alternate><item id="6951" chance="10"/></alternate>
                    <alternate><item id="6952" chance="10"/></alternate>
                </brush>
                <brush name="grass tuft" type="doodad" thickness="100/100">
                    <item id="6216" chance="10"/>
                    <item id="6217" chance="10"/>
                </brush>
                <brush name="ramp" type="doodad" on_blocking="true" one_size="true"
                       redo_borders="true" remove_optional_border="true">
                    <item id="1957" chance="1"/>
                </brush>
                <brush name="shared rock" type="doodad" on_blocking="true">
                    <item id="6216" chance="1"/>
                </brush>
                <tileset name="Corpses"><doodad_and_raw>
                    <item id="269"/><item id="6216"/>
                </doodad_and_raw></tileset>
                <tileset name="Raw only"><raw><item id="300"/></raw>
                    <items><item id="301"/></items></tileset>
            </materials>"#,
        )
        .unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        DoodadBrushes::from_materials(&database)
    }

    fn ids(map: &Map, x: i32, y: i32) -> Vec<u16> {
        map.tiles
            .get(&Position::new(x, y, 7))
            .map(|tile| tile.items.iter().map(|item| item.id).collect())
            .unwrap_or_default()
    }

    #[test]
    fn composite_paint_and_duplicate_rules() {
        let engine = engine();
        assert_eq!(engine.brush_count(), 5);
        assert_eq!(engine.max_variation("hanging ice"), 2);
        assert_eq!(engine.chances("ice hut", 0), (5, 10, 15));
        // Last brush to claim an id owns the classification, but the
        // earlier brush still owns it by id.
        assert_eq!(engine.doodad_brush_of_item(6216), Some("shared rock"));
        assert!(engine.owns_item("grass tuft", 6216));
        // Tileset item in a non-trivial category claims the raw
        // brush as doodad brush; a doodad definition wins over the
        // claim, and trivial item/raw sections never claim.
        assert!(engine.doodad_raw_claim(269));
        assert!(engine.has_doodad_brush(269));
        assert!(!engine.doodad_raw_claim(6216));
        assert!(!engine.has_doodad_brush(300));
        assert!(!engine.has_doodad_brush(301));

        let mut map = Map::default();
        let mut roll = || 0;
        let center = Position::new(100, 100, 7);
        // Roll 0: random(0..=15)=0 <= composite 10, composite lands.
        let (action, border) = engine.paint(
            &mut map,
            center,
            "ice hut",
            &DoodadPaintOptions::default(),
            &mut roll,
        );
        assert_eq!(action.changes.len(), 4);
        assert!(border.is_empty());
        assert_eq!(ids(&map, 100, 100), vec![6752]);
        assert_eq!(ids(&map, 101, 101), vec![6754]);
        // on_duplicate is false: repainting over own items is refused
        // per tile, alt overrides.
        let (action, _) = engine.paint(
            &mut map,
            center,
            "ice hut",
            &DoodadPaintOptions::default(),
            &mut roll,
        );
        assert!(action.is_empty());
        let (action, _) = engine.paint(
            &mut map,
            center,
            "ice hut",
            &DoodadPaintOptions {
                alt: true,
                ..DoodadPaintOptions::default()
            },
            &mut roll,
        );
        assert_eq!(action.changes.len(), 4);
        assert_eq!(ids(&map, 100, 100), vec![6752, 6752]);
    }

    #[test]
    fn stamped_layout_is_the_preview_layout() {
        let engine = engine();
        let center = Position::new(100, 100, 7);
        // Fill the preview buffer once, then stamp it
        // verbatim: every previewed item lands, no re-roll.
        let mut roll = || 0;
        let (buffer, clear) =
            engine.preview_layout("ice hut", &DoodadPaintOptions::default(), &mut roll);
        assert_eq!(buffer.len(), 4);
        let mut map = Map::default();
        let (action, _) = engine.paint_with_layout(
            &mut map,
            center,
            "ice hut",
            &DoodadPaintOptions::default(),
            &buffer,
            &clear,
        );
        assert_eq!(action.changes.len(), 4);
        for (offset, items) in &buffer {
            let position = center + *offset;
            assert_eq!(
                ids(&map, position.x, position.y),
                items.iter().map(|item| item.id).collect::<Vec<_>>()
            );
        }
        // Stamping the same layout again is refused per tile
        // (on_duplicate false), so a reroll is what changes
        // the next stamp, not a hidden re-roll at stamp time.
        let (action, _) = engine.paint_with_layout(
            &mut map,
            center,
            "ice hut",
            &DoodadPaintOptions::default(),
            &buffer,
            &clear,
        );
        assert!(action.is_empty());
    }

    #[test]
    fn variation_blocking_and_scatter() {
        let engine = engine();
        let mut map = Map::default();
        let mut roll = || 0;
        // Variation wraps modulo the alternative count.
        engine.paint(
            &mut map,
            Position::new(100, 100, 7),
            "hanging ice",
            &DoodadPaintOptions {
                variation: 3,
                ..DoodadPaintOptions::default()
            },
            &mut roll,
        );
        assert_eq!(ids(&map, 100, 100), vec![6952]);

        // Without on_blocking, empty (blocking) space and blocking
        // tiles refuse; an existing non-blocking tile accepts.
        let center = Position::new(110, 110, 7);
        let (action, _) = engine.paint(
            &mut map,
            center,
            "grass tuft",
            &DoodadPaintOptions::default(),
            &mut roll,
        );
        assert!(action.is_empty());
        map.tile_mut(center).ground = Some(Item::new(4526));
        engine.paint(
            &mut map,
            center,
            "grass tuft",
            &DoodadPaintOptions::default(),
            &mut roll,
        );
        assert_eq!(ids(&map, 110, 110), vec![6216]);

        // Scatter: size 1 square, thickness 100/100, area 5, object
        // range 5 -> 5 objects all trying the same spot; only the
        // first lands, the rest fail on the occupied buffer tile.
        // (Roll 7, not 0: the scatter branch has no hasComposite
        // guard, so a 0 roll picks the empty composite, as in the
        // original.)
        let mut roll = || 7;
        let buffer = engine.preview_buffer(
            "grass tuft",
            &DoodadPaintOptions {
                size: 1,
                ..DoodadPaintOptions::default()
            },
            &mut roll,
        );
        assert_eq!(buffer.len(), 1);
        assert_eq!(
            buffer[&Position::new(0, 0, 0)]
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![6216]
        );
    }

    #[test]
    fn redo_borders_and_undraw() {
        let mut engine = engine();
        engine.set_wall_items([(1957, "ramp wall".to_owned())]);
        let mut map = Map::default();
        let center = Position::new(100, 100, 7);
        map.tile_mut(center).optional_border = true;
        map.tile_mut(center).items.push(Item::new(1957));
        map.tile_mut(center).items.push(Item::new(6216));
        let mut roll = || 0;
        // Buffer holds a wall item: centre + orthogonal neighbours
        // need re-bordering; duplicate same-brush wall is removed
        // before merging, the tuft stays. Alt, because the ramp
        // already on the tile would otherwise refuse the paint
        // (on_duplicate is false).
        let (_, border) = engine.paint(
            &mut map,
            center,
            "ramp",
            &DoodadPaintOptions {
                alt: true,
                ..DoodadPaintOptions::default()
            },
            &mut roll,
        );
        assert_eq!(border.len(), 5);
        assert!(border.contains(&center));
        assert_eq!(ids(&map, 100, 100), vec![6216, 1957]);
        assert!(!map.tiles[&center].optional_border);

        // Undraw erase-like removes only own items; plain undraw
        // removes every doodad-claimed item.
        engine.undraw(&mut map, &[center], "ramp", true, false);
        assert_eq!(ids(&map, 100, 100), vec![6216]);
        engine.undraw(&mut map, &[center], "ramp", false, false);
        assert!(ids(&map, 100, 100).is_empty());

        // A raw-claimed item (tileset claim, no doodad definition)
        // still has a doodad brush in the original, so plain
        // undraw removes it (and a raw-claimed ground), while
        // erase-like keeps it: it is not this brush's own.
        map.tile_mut(center).items.push(Item::new(269));
        map.tile_mut(center).ground = Some(Item::new(269));
        engine.undraw(&mut map, &[center], "ramp", true, false);
        assert_eq!(ids(&map, 100, 100), vec![269]);
        assert!(map.tiles[&center].ground.is_some());
        engine.undraw(&mut map, &[center], "ramp", false, false);
        assert!(ids(&map, 100, 100).is_empty());
        assert!(map.tiles[&center].ground.is_none());
    }
}
