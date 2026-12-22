//! Ground brush + autoborders, ported from `ground_brush.cpp`,
//! `brush_tables.cpp` (the neighbour-mask table) and the ground-relevant
//! parts of `brush.cpp`/`tile.cpp`/`editor.cpp`.
//!
//! [`GroundBrushes`] resolves a [`MaterialsDatabase`] into the runtime
//! structures the original builds by mutating global item types: which
//! brush a ground item belongs to, which items are border pieces (with
//! alignment/group/optional flag), and each brush's border blocks with
//! their autoborders and specific cases resolved.
//!
//! `<specific>` cases are parsed (and their `with_id` items still
//! become border items, the loader's one live side effect) but never
//! applied: the C++ loader builds each case into a `unique_ptr` it
//! never registers, so the application loop is dead there too.
//! Friend/`to=` brush references resolve by exact name against the
//! whole database, not only against brushes defined earlier in
//! include order (the data file's forward declarations make these
//! equivalent on the shipped materials). Border-cluster sorting is
//! stable; `std::sort` in the original leaves equal-z order
//! unspecified.
//!
//! Wall items that block bordering (`Tile::hasBorderBlockingWall`)
//! depend on wall-brush and item-type data that is not ported yet, so
//! the caller supplies those item ids via
//! [`GroundBrushes::set_border_blocking_items`]; the algorithm itself
//! (including preserving border pieces that face a wall) is complete.

use std::collections::{BTreeSet, HashMap, HashSet};

use rme_core::{Item, ItemAttribute, Map, Position, Tile};
use rme_data::{
    AutoBorderRef, BorderAlignment, BorderDef, BorderTarget, BrushDef, MaterialsDatabase,
    TileAlignment,
};

use crate::border_table::BORDER_TYPES;
use crate::{Action, ActionBuilder, ActionKind, Selection};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BorderItemInfo {
    pub alignment: BorderAlignment,
    pub group: u32,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AutoBorder {
    tiles: [u32; 13],
    group: u32,
    optional: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedTarget {
    All,
    None,
    Brush(usize),
    /// Named an existing non-ground brush; the original resolves it
    /// to that brush's id, which never equals a ground brush id, so
    /// the block is kept (and counts for `has_*_border`) but never
    /// matches. A name no brush has drops the block instead.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedBorderBlock {
    outer: bool,
    to: ResolvedTarget,
    autoborder: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedBrush {
    name: String,
    z_order: i32,
    items: Vec<(u32, i32)>,
    total_chance: i64,
    borders: Vec<ResolvedBorderBlock>,
    friends: Vec<String>,
    hate_friends: bool,
    optional_border: Option<usize>,
    solo_optional: bool,
    randomize: bool,
    has_outer: bool,
    has_inner: bool,
    has_outer_zilch: bool,
    has_inner_zilch: bool,
}

impl ResolvedBrush {
    fn friend_of(&self, other_name: &str) -> bool {
        // Exact names, as `Brushes::getBrush` resolves the list at
        // load: a differently-cased name warns and is not a friend.
        let listed = self
            .friends
            .iter()
            .any(|name| name == "all" || name == other_name);
        listed != self.hate_friends
    }

    /// The picked ground item id, truncated to `uint16_t` as the
    /// loader stores it; a pick truncating to 0 falls back to the
    /// first item, and 0 overall places nothing (`Item::Create(0)`
    /// is null in the original).
    fn pick_item(&self, roll: u32) -> Option<u16> {
        let mut cumulative: i64 = 0;
        let mut picked = None;
        for (id, chance) in &self.items {
            cumulative += i64::from(*chance);
            if i64::from(roll) < cumulative {
                picked = Some(*id as u16);
                break;
            }
        }
        let picked = match picked {
            Some(0) | None => self.items.first().map(|(id, _)| *id as u16)?,
            Some(id) => id,
        };
        (picked != 0).then_some(picked)
    }
}

/// How `GroundBrush::draw`'s parameter restricts painting (the editor's
/// Alt-key replace mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaintMode {
    /// Paint over anything.
    Normal,
    /// Only tiles without a ground brush.
    OnlyEmpty,
    /// Only tiles whose ground brush is the named one.
    ReplaceOnly(String),
}

#[derive(Debug, Default)]
pub struct GroundBrushes {
    brushes: Vec<ResolvedBrush>,
    autoborders: Vec<AutoBorder>,
    ground_item_brush: HashMap<u16, usize>,
    border_items: HashMap<u16, BorderItemInfo>,
    border_blocking_items: HashSet<u16>,
    pub warnings: Vec<String>,
}

impl GroundBrushes {
    pub fn from_materials(database: &MaterialsDatabase) -> Self {
        let mut engine = GroundBrushes::default();

        // Top-level autoborders first, as materials.xml includes
        // borders before brushes.
        let mut border_index: HashMap<u32, usize> = HashMap::new();
        for border in &database.borders {
            let index = engine.register_autoborder(border);
            border_index.insert(border.id, index);
        }

        let ground_defs: Vec<&BrushDef> = database
            .brushes
            .iter()
            .filter(|brush| brush.is_ground())
            .collect();
        // Exact names, as `Brushes::getBrush`: a differently-cased
        // `to=` warns and drops the block in the original.
        let brush_index: HashMap<&str, usize> = ground_defs
            .iter()
            .enumerate()
            .map(|(index, brush)| (brush.name.as_str(), index))
            .collect();

        for (index, def) in ground_defs.iter().enumerate() {
            for item in &def.items {
                // Stored truncated to `uint16_t` by the loader.
                let id = item.id as u16;
                if id != 0 {
                    match engine.ground_item_brush.get(&id) {
                        Some(&other) if other != index => engine.warnings.push(format!(
                            "item {id} in two ground brushes: {} and {}",
                            ground_defs[other].name, def.name
                        )),
                        _ => {
                            engine.ground_item_brush.entry(id).or_insert(index);
                        }
                    }
                }
            }

            let mut borders = Vec::new();
            for block in &def.borders {
                // An unknown border id drops the whole block (no
                // `has_*` flags, no suppressing a later valid block);
                // `id="0"` keeps a suppressing block with no autoborder.
                let Some(autoborder) =
                    engine.resolve_autoborder(block.autoborder.as_ref(), &border_index, &def.name)
                else {
                    continue;
                };
                let to = match &block.to {
                    BorderTarget::All => ResolvedTarget::All,
                    BorderTarget::None => ResolvedTarget::None,
                    BorderTarget::Brush(name) => {
                        if let Some(&target) = brush_index.get(name.as_str()) {
                            ResolvedTarget::Brush(target)
                        } else if database.brushes.iter().any(|brush| &brush.name == name) {
                            // An existing non-ground brush: kept, never
                            // matches a ground neighbour.
                            ResolvedTarget::Unknown
                        } else {
                            engine.warnings.push(format!(
                                "brush {} borders to unknown brush {name}",
                                def.name
                            ));
                            continue;
                        }
                    }
                };
                // Specific cases are dead in the original loader, but
                // parsing one still flags its replacement item as a
                // border item.
                for case in &block.specific_cases {
                    let id = case.with_id as u16;
                    if id != 0 {
                        engine.border_items.entry(id).or_default();
                    }
                }
                borders.push(ResolvedBorderBlock {
                    outer: block.outer,
                    to,
                    autoborder,
                });
            }
            // An unknown optional id leaves no optional border, so it
            // contributes nothing to the outer/zilch flags either.
            let optional_border = engine
                .resolve_autoborder(def.optional_border.as_ref(), &border_index, &def.name)
                .flatten();
            // Flags from the resolved blocks, plus the loader's
            // sticky flags (`clear_borders` does not reset them;
            // a block dropped here for an unknown border id still
            // set its flag in the original only when accepted at
            // load, which the sticky flags record).
            let has = |outer: bool, zilch: bool| {
                borders.iter().any(|block| {
                    block.outer == outer && (block.to == ResolvedTarget::None) == zilch
                })
            };
            let sticky = def.sticky_border_flags;
            let (has_outer, has_inner, has_outer_zilch, has_inner_zilch) = (
                sticky.0 || has(true, false) || optional_border.is_some(),
                sticky.1 || has(false, false),
                sticky.2 || has(true, true) || optional_border.is_some(),
                sticky.3 || has(false, true),
            );

            engine.brushes.push(ResolvedBrush {
                name: def.name.clone(),
                z_order: def.z_order.unwrap_or(0),
                items: def
                    .items
                    .iter()
                    .map(|item| (item.id, item.chance))
                    .collect(),
                total_chance: def.total_chance(),
                borders,
                friends: def.friends.clone(),
                hate_friends: def.hate_friends,
                optional_border,
                solo_optional: def.solo_optional,
                randomize: def.randomize,
                has_outer,
                has_inner,
                has_outer_zilch,
                has_inner_zilch,
            });
        }
        engine
    }

    fn register_autoborder(&mut self, border: &BorderDef) -> usize {
        for (alignment, id) in &border.items {
            // Stored truncated to `uint16_t` by the loader; an entry
            // with an unknown edge still registers the item as a
            // border piece, it just places no tile.
            let id = *id as u16;
            if id != 0 {
                let info = self.border_items.entry(id).or_default();
                // First alignment/group wins; optional only ever sets,
                // as in AutoBorder::load.
                if info.alignment == BorderAlignment::None {
                    info.alignment = *alignment;
                }
                if info.group == 0 {
                    info.group = border.group.unwrap_or(0);
                }
                info.optional |= border.optional;
            }
        }
        self.autoborders.push(AutoBorder {
            tiles: border.tiles(),
            group: border.group.unwrap_or(0),
            optional: border.optional,
        });
        self.autoborders.len() - 1
    }

    /// `None` for an unknown border id (the caller drops the block,
    /// as the loader does), `Some(None)` for `id="0"`/absent, and
    /// `Some(Some(index))` for a resolved autoborder.
    fn resolve_autoborder(
        &mut self,
        reference: Option<&AutoBorderRef>,
        border_index: &HashMap<u32, usize>,
        brush_name: &str,
    ) -> Option<Option<usize>> {
        match reference {
            None => Some(None),
            Some(AutoBorderRef::Id(id)) => match border_index.get(id) {
                Some(&index) => Some(Some(index)),
                None => {
                    self.warnings
                        .push(format!("brush {brush_name} uses unknown border id {id}"));
                    None
                }
            },
            Some(AutoBorderRef::Inline(border)) => Some(Some(self.register_autoborder(border))),
        }
    }

    pub fn brush_names(&self) -> impl Iterator<Item = &str> {
        self.brushes.iter().map(|brush| brush.name.as_str())
    }

    pub fn brush_count(&self) -> usize {
        self.brushes.len()
    }

    pub fn border_item_count(&self) -> usize {
        self.border_items.len()
    }

    fn brush_index(&self, name: &str) -> Option<usize> {
        self.brushes
            .iter()
            .position(|brush| brush.name.eq_ignore_ascii_case(name))
    }

    pub fn has_brush(&self, name: &str) -> bool {
        self.brush_index(name).is_some()
    }

    /// `Brushes::getBrush`: the original registry is a plain
    /// `std::map<std::string, Brush*>`, so lookup is exact and
    /// case-sensitive, unlike the palette-facing [`Self::has_brush`].
    /// The bitmap converter resolves mapping names this way, so a
    /// preset naming `Grass` does not find the `grass` brush.
    pub fn has_brush_exact(&self, name: &str) -> bool {
        self.brushes.iter().any(|brush| brush.name == name)
    }

    pub fn is_randomizable(&self, name: &str) -> bool {
        self.brush_index(name)
            .is_some_and(|index| self.brushes[index].randomize)
    }

    /// The ground brush a tile's ground item belongs to, if any.
    pub fn ground_brush_of_tile(&self, tile: &Tile) -> Option<&str> {
        self.ground_brush_index(tile)
            .map(|index| self.brushes[index].name.as_str())
    }

    fn ground_brush_index(&self, tile: &Tile) -> Option<usize> {
        tile.ground
            .as_ref()
            .and_then(|ground| self.ground_item_brush.get(&ground.id).copied())
    }

    pub fn border_item_info(&self, item_id: u16) -> Option<BorderItemInfo> {
        self.border_items.get(&item_id).copied()
    }

    pub fn is_border_item(&self, item_id: u16) -> bool {
        self.border_items.contains_key(&item_id)
    }

    /// All ground border piece ids (for the carpet engine's
    /// `isBorder` checks on "(tiny)" carpets).
    pub fn border_item_ids(&self) -> impl Iterator<Item = u16> + '_ {
        self.border_items.keys().copied()
    }

    /// Item ids of walls that keep grounds on either side from
    /// bordering each other (`Tile::hasBorderBlockingWall`: non-
    /// decoration walls that are doors or block missiles). Supplied by
    /// the caller until wall brushes/item types are ported.
    pub fn set_border_blocking_items(&mut self, items: impl IntoIterator<Item = u16>) {
        self.border_blocking_items = items.into_iter().collect();
    }

    fn tile_has_blocking_wall(&self, tile: &Tile) -> bool {
        tile.items
            .iter()
            .any(|item| self.border_blocking_items.contains(&item.id))
    }

    fn tile_has_optional_border(&self, tile: &Tile) -> bool {
        // The flag alone, as `Tile::hasOptionalBorder` reads the
        // statflag. Deriving it from the items here would misfire
        // after a borderize pass: normal mountain pieces share ids
        // with the optional gravel border, so a second pass would
        // invent gravel the first pass never asked for (measured on
        // canary.otbm: 3,753 tiles). The original derives the flag
        // in `Tile::update` on load; see `derive_optional_borders`.
        tile.optional_border
    }

    /// `Tile::update`'s optional-border derivation, run when a map
    /// (or the materials) is loaded: tiles carrying an optional
    /// border item get the gravel flag. Only ever sets it, like the
    /// original statflag update. Returns how many tiles were set.
    pub fn derive_optional_borders(&self, map: &mut Map) -> usize {
        let mut set = 0;
        for tile in map.tiles.values_mut() {
            if !tile.optional_border
                && tile.items.iter().any(|item| {
                    self.border_items
                        .get(&item.id)
                        .is_some_and(|info| info.optional)
                })
            {
                tile.optional_border = true;
                set += 1;
            }
        }
        set
    }

    /// Paints a ground brush over `positions` as one undoable action.
    /// With `automagic`, borders are cleaned before painting (unless a
    /// wall blocks them) and the painted tiles plus their neighbours
    /// are re-borderized, as in `Editor::drawInternal`. `roll` supplies
    /// randomness for the weighted item choice. Returns `None` for an
    /// unknown brush.
    pub fn paint(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        mode: &PaintMode,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.paint_inner(map, positions, brush_name, mode, automagic, None, roll)
    }

    /// [`Self::paint`] with the editor's explicit
    /// `tilestoborder` list: with automagic, exactly those
    /// tiles are re-borderized (the circle ring / rectangle
    /// frame excludes the footprint interior, which keeps
    /// whatever borders the pre-clean left), instead of the
    /// painted tiles plus their neighbourhood.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_with_border(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: &[Position],
        brush_name: &str,
        mode: &PaintMode,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.paint_inner(
            map,
            positions,
            brush_name,
            mode,
            automagic,
            Some(border),
            roll,
        )
    }

    /// The Ctrl+D flood fill's paint (`getTilesToDraw` with
    /// `fill`): the border list stays empty, so even with
    /// automagic on the painted tiles only get their borders
    /// cleaned, never re-borderized — the region keeps no new
    /// border pieces, exactly as in the original.
    pub fn paint_fill(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        mode: &PaintMode,
        automagic: bool,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        self.paint_inner(map, positions, brush_name, mode, automagic, Some(&[]), roll)
    }

    /// The tiles a Ctrl+D fill from `center` would paint with
    /// `brush_name` (`MapCanvas::getTilesToDraw` fill branch +
    /// `floodFill`): the 4-connected region of the centre
    /// tile's ground brush (or of groundless tiles when the
    /// centre has none), searched inside a 65x65 window
    /// centred on the click (`BLOCK_SIZE` 64, coordinates
    /// 0..=64) whose processed marks alias modulo 64, so the
    /// window's far edge shares marks with its near edge.
    /// Depth-first in the original's left/up/right/down order,
    /// marks set before the match test. Empty when the centre
    /// already carries the new brush, or its ground belongs to
    /// no brush; tiles on the map's outer rim (x or y 0, or
    /// the width/height edge) never join. The original reads
    /// out of bounds for neighbours past the window edge; here
    /// they simply do not recurse.
    pub fn flood_fill_positions(
        &self,
        map: &Map,
        center: Position,
        brush_name: &str,
    ) -> Vec<Position> {
        const BLOCK_SIZE: i32 = 64;
        let Some(new_brush) = self.brush_index(brush_name) else {
            return Vec::new();
        };
        let centre_tile = map.tiles.get(&center);
        let old_brush = centre_tile.and_then(|tile| self.ground_brush_index(tile));
        if old_brush == Some(new_brush) {
            return Vec::new();
        }
        if centre_tile.is_some_and(|tile| tile.ground.is_some()) && old_brush.is_none() {
            return Vec::new();
        }
        let mut processed = [[false; BLOCK_SIZE as usize]; BLOCK_SIZE as usize];
        let mut positions = Vec::new();
        // Explicit stack for the recursive floodFill; entries
        // are window coordinates, pushed in reverse visit
        // order so pops follow left/up/right/down.
        let mut stack = vec![(BLOCK_SIZE / 2, BLOCK_SIZE / 2)];
        while let Some((x, y)) = stack.pop() {
            if !(0..=BLOCK_SIZE).contains(&x) || !(0..=BLOCK_SIZE).contains(&y) {
                continue;
            }
            let mark = &mut processed[(y % BLOCK_SIZE) as usize][(x % BLOCK_SIZE) as usize];
            if *mark {
                continue;
            }
            *mark = true;
            let position = Position::new(
                center.x + x - BLOCK_SIZE / 2,
                center.y + y - BLOCK_SIZE / 2,
                center.z,
            );
            if position.x <= 0
                || position.y <= 0
                || position.x >= i32::from(map.width)
                || position.y >= i32::from(map.height)
            {
                continue;
            }
            let tile = map.tiles.get(&position);
            let matches = match old_brush {
                Some(old) => tile.is_some_and(|tile| self.ground_brush_index(tile) == Some(old)),
                None => !tile.is_some_and(|tile| tile.ground.is_some()),
            };
            if !matches {
                continue;
            }
            positions.push(position);
            // The original checks the processed mark before
            // recursing; the mark test at pop time above is
            // the same gate, one step later.
            stack.push((x, y + 1));
            stack.push((x + 1, y));
            stack.push((x, y - 1));
            stack.push((x - 1, y));
        }
        positions
    }

    /// `Editor::drawInternal` cleans leading borders (automagic, no
    /// blocking wall) on every existing target tile before the
    /// brush draws or undraws — including tiles the draw then
    /// rejects (Alt modes, another brush's ground, an item-less
    /// brush), which matters for the flood fill that never
    /// re-borderizes. Tiles that do not exist yet are not created
    /// here (the original creates and commits an empty tile).
    fn pre_clean(
        &self,
        builder: &mut ActionBuilder,
        map: &mut Map,
        positions: &[Position],
        automagic: bool,
    ) {
        if !automagic {
            return;
        }
        for &position in positions {
            if map.tiles.contains_key(&position) {
                let tile = builder.tile_mut(map, position);
                if !self.tile_has_blocking_wall(tile) {
                    self.clean_borders(tile);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_inner(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        mode: &PaintMode,
        automagic: bool,
        // `None` re-borderizes the painted neighbourhood;
        // `Some` is the editor's explicit `tilestoborder`
        // list (empty for the flood fill).
        border: Option<&[Position]>,
        roll: &mut dyn FnMut() -> u32,
    ) -> Option<Action> {
        let brush_index = self.brush_index(brush_name)?;
        let brush = &self.brushes[brush_index];
        let mut builder = ActionBuilder::new(format!("Paint {}", brush.name));
        self.pre_clean(&mut builder, map, positions, automagic);

        if !brush.items.is_empty() {
            for &position in positions {
                let existing = map
                    .tiles
                    .get(&position)
                    .and_then(|tile| self.ground_brush_index(tile));
                let allowed = match mode {
                    PaintMode::Normal => true,
                    PaintMode::OnlyEmpty => existing.is_none(),
                    PaintMode::ReplaceOnly(name) => existing
                        .is_some_and(|index| self.brushes[index].name.eq_ignore_ascii_case(name)),
                };
                if !allowed {
                    continue;
                }
                let roll = if brush.total_chance > 0 {
                    (u64::from(roll()) % brush.total_chance as u64) as u32 + 1
                } else {
                    1
                };
                let Some(item_id) = brush.pick_item(roll) else {
                    continue;
                };
                let tile = builder.tile_mut(map, position);
                tile.ground = Some(Item::new(item_id));
            }
        }

        if automagic {
            match border {
                Some(border) => {
                    for &position in border {
                        self.borderize_tile(map, position, &mut builder);
                    }
                }
                None => {
                    for position in neighbourhood(positions) {
                        self.borderize_tile(map, position, &mut builder);
                    }
                }
            }
        }
        Some(builder.finish(map))
    }

    /// One `GroundBrush::draw` without borderizing: clean leading
    /// borders (unless a wall blocks them) and set the ground item.
    /// Bitmap-to-map places every tile first and borderizes the
    /// neighbourhood afterwards, as the original converter does.
    pub(crate) fn draw_ground(
        &self,
        builder: &mut ActionBuilder,
        map: &mut Map,
        position: Position,
        brush_name: &str,
        roll: &mut dyn FnMut() -> u32,
    ) -> bool {
        // Exact lookup, as `Brushes::getBrush` in the converter.
        let Some(brush_index) = self
            .brushes
            .iter()
            .position(|brush| brush.name == brush_name)
        else {
            return false;
        };
        let brush = &self.brushes[brush_index];
        // The converter creates (or deep-copies) the tile and cleans
        // its borders before `GroundBrush::draw`, which then returns
        // without placing anything for a brush with no ground items:
        // the tile still exists afterwards and counts as placed.
        let tile = builder.tile_mut(map, position);
        if !self.tile_has_blocking_wall(tile) {
            self.clean_borders(tile);
        }
        if brush.items.is_empty() {
            return true;
        }
        let roll = if brush.total_chance > 0 {
            (u64::from(roll()) % brush.total_chance as u64) as u32 + 1
        } else {
            1
        };
        let Some(item_id) = brush.pick_item(roll) else {
            return true;
        };
        tile.ground = Some(Item::new(item_id));
        true
    }

    /// Borderizes `positions` into an existing builder
    /// (`Tile::borderize` over the converter's border set).
    pub fn borderize_into(
        &self,
        builder: &mut ActionBuilder,
        map: &mut Map,
        positions: &[Position],
    ) {
        for &position in positions {
            self.borderize_tile(map, position, builder);
        }
    }

    /// Removes this brush's ground from `positions`
    /// (`GroundBrush::undraw`), re-borderizing the neighbourhood when
    /// `automagic` is on.
    pub fn undraw(
        &self,
        map: &mut Map,
        positions: &[Position],
        brush_name: &str,
        automagic: bool,
    ) -> Option<Action> {
        self.undraw_inner(map, positions, None, brush_name, automagic)
    }

    /// [`Self::undraw`] with the editor's explicit
    /// `tilestoborder` list. `Editor::drawInternal` also
    /// pushes every undrawn tile onto that list, so the
    /// footprint is re-borderized after the ring (duplicates
    /// included, as in the original).
    pub fn undraw_with_border(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: &[Position],
        brush_name: &str,
        automagic: bool,
    ) -> Option<Action> {
        self.undraw_inner(map, positions, Some(border), brush_name, automagic)
    }

    fn undraw_inner(
        &self,
        map: &mut Map,
        positions: &[Position],
        border: Option<&[Position]>,
        brush_name: &str,
        automagic: bool,
    ) -> Option<Action> {
        let brush_index = self.brush_index(brush_name)?;
        let mut builder = ActionBuilder::new(format!("Erase {}", self.brushes[brush_index].name))
            .with_kind(ActionKind::Erase);
        self.pre_clean(&mut builder, map, positions, automagic);
        for &position in positions {
            let is_brush = map
                .tiles
                .get(&position)
                .is_some_and(|tile| self.ground_brush_index(tile) == Some(brush_index));
            if is_brush {
                builder.tile_mut(map, position).ground = None;
            }
        }
        if automagic {
            match border {
                Some(border) => {
                    for &position in border.iter().chain(positions) {
                        self.borderize_tile(map, position, &mut builder);
                    }
                }
                None => {
                    for position in neighbourhood(positions) {
                        self.borderize_tile(map, position, &mut builder);
                    }
                }
            }
        }
        Some(builder.finish(map))
    }

    /// Recomputes autoborders on `positions` (`Tile::borderize` /
    /// `GroundBrush::doBorders`), creating tiles where border pieces
    /// land on empty ground.
    pub fn borderize(&self, map: &mut Map, positions: &[Position]) -> Action {
        let mut builder = ActionBuilder::new("Borderize").with_kind(ActionKind::Borderize);
        for &position in positions {
            self.borderize_tile(map, position, &mut builder);
        }
        builder.finish(map)
    }

    /// `Editor::borderizeSelection`: every selected tile is
    /// deep-copied, borderized, whole-tile selected
    /// (`new_tile->select()`, a no-op on an empty tile) and
    /// queued as a change even when borderizing changed
    /// nothing, so the batch always marks the map changed.
    pub fn borderize_selection(&self, map: &mut Map, selection: &mut Selection) -> Action {
        let positions: Vec<Position> = selection.iter().collect();
        let mut builder = ActionBuilder::new("Borderize").with_kind(ActionKind::Borderize);
        builder.record_selection(selection);
        for &position in &positions {
            self.borderize_tile(map, position, &mut builder);
            builder.record_unchanged_tile(map, position);
            if Selection::has_selectable_entities(map, position) {
                selection.insert(position);
            }
        }
        builder.finish_with_selection(map, selection)
    }

    /// `Editor::borderizeMap`: recomputes autoborders on every
    /// existing tile, in place and without an undo action (the
    /// original warns the operation cannot be undone). Unlike the
    /// selection variant it creates no tiles on empty ground: the
    /// original only visits tiles the map already has. Returns how
    /// many tiles changed.
    pub fn borderize_map(&self, map: &mut Map) -> usize {
        let positions: Vec<Position> = map.tiles.keys().copied().collect();
        let mut changed = 0;
        for position in positions {
            let Some((items, optional_border)) = self.compute_borders(map, position) else {
                continue;
            };
            let tile = map.tiles.get_mut(&position).expect("existing tile");
            if tile.items != items || tile.optional_border != optional_border {
                tile.items = items;
                tile.optional_border = optional_border;
                changed += 1;
            }
        }
        changed
    }

    /// `Editor::randomizeSelection`: redraws the ground of the
    /// selected tiles whose brush is re-randomizable
    /// (`GroundBrush::isReRandomizable`), as one undoable action.
    /// The new ground item keeps only the old item's action/unique
    /// ids, as the original copies exactly those onto the fresh item.
    pub fn randomize(
        &self,
        map: &mut Map,
        positions: &[Position],
        roll: &mut dyn FnMut() -> u32,
    ) -> Action {
        let mut builder = ActionBuilder::new("Randomize").with_kind(ActionKind::Randomize);
        for &position in positions {
            let Some(brush_index) = map
                .tiles
                .get(&position)
                .and_then(|tile| self.ground_brush_index(tile))
            else {
                continue;
            };
            if !self.brushes[brush_index].randomize {
                continue;
            }
            let tile = builder.tile_mut(map, position);
            self.redraw_ground(brush_index, tile, roll);
        }
        builder.finish(map)
    }

    /// `Editor::randomizeSelection` with its selection side
    /// effects: only re-randomizable brushes are redrawn, and
    /// each such tile becomes whole-tile selected and queued
    /// even when the redraw lands on the same ground item.
    pub fn randomize_selection(
        &self,
        map: &mut Map,
        selection: &mut Selection,
        roll: &mut dyn FnMut() -> u32,
    ) -> Action {
        let positions: Vec<Position> = selection.iter().collect();
        let mut builder = ActionBuilder::new("Randomize").with_kind(ActionKind::Randomize);
        builder.record_selection(selection);
        for &position in &positions {
            let Some(brush_index) = map
                .tiles
                .get(&position)
                .and_then(|tile| self.ground_brush_index(tile))
            else {
                continue;
            };
            if !self.brushes[brush_index].randomize {
                continue;
            }
            let tile = builder.tile_mut(map, position);
            self.redraw_ground(brush_index, tile, roll);
            builder.record_unchanged_tile(map, position);
            if Selection::has_selectable_entities(map, position) {
                selection.insert(position);
            }
        }
        builder.finish_with_selection(map, selection)
    }

    /// `Editor::randomizeMap`: redraws the ground of every tile that
    /// has a ground brush, in place and without an undo action. The
    /// original does not check `isReRandomizable` here (unlike the
    /// selection variant), so fixed brushes are redrawn too. Returns
    /// how many tiles were redrawn.
    pub fn randomize_map(&self, map: &mut Map, roll: &mut dyn FnMut() -> u32) -> usize {
        let positions: Vec<Position> = map.tiles.keys().copied().collect();
        let mut redrawn = 0;
        for position in positions {
            let Some(brush_index) = map
                .tiles
                .get(&position)
                .and_then(|tile| self.ground_brush_index(tile))
            else {
                continue;
            };
            let tile = map.tiles.get_mut(&position).expect("existing tile");
            if self.redraw_ground(brush_index, tile, roll) {
                redrawn += 1;
            }
        }
        redrawn
    }

    /// One `GroundBrush::draw` onto a tile that already carries the
    /// brush: weighted-random ground item, preserving the old
    /// ground's action/unique ids. Borders are left alone, as in the
    /// original (the draw only replaces the ground item). Returns
    /// false when the brush has no ground items to draw.
    fn redraw_ground(
        &self,
        brush_index: usize,
        tile: &mut Tile,
        roll: &mut dyn FnMut() -> u32,
    ) -> bool {
        let brush = &self.brushes[brush_index];
        if brush.items.is_empty() {
            return false;
        }
        let roll = if brush.total_chance > 0 {
            (u64::from(roll()) % brush.total_chance as u64) as u32 + 1
        } else {
            1
        };
        let Some(item_id) = brush.pick_item(roll) else {
            return false;
        };
        let mut ground = Item::new(item_id);
        if let Some(old) = &tile.ground {
            if let Some(action_id) = old.action_id() {
                ground.attributes.push(ItemAttribute::ActionId(action_id));
            }
            if let Some(unique_id) = old.unique_id() {
                ground.attributes.push(ItemAttribute::UniqueId(unique_id));
            }
        }
        tile.ground = Some(ground);
        true
    }

    /// `OptionalBorderBrush::canDraw`: not on a tile whose own brush
    /// has an optional border, but next to one.
    pub fn can_draw_optional(&self, map: &Map, position: Position) -> bool {
        let has_optional = |tile: Option<&Tile>| {
            tile.and_then(|tile| self.ground_brush_index(tile))
                .is_some_and(|index| self.brushes[index].optional_border.is_some())
        };
        if has_optional(map.tiles.get(&position)) {
            return false;
        }
        neighbour_offsets()
            .iter()
            .any(|&(dx, dy)| has_optional(map.tiles.get(&position.offset(dx, dy, 0))))
    }

    /// Sets/clears the optional-border flag on `positions` and
    /// re-borderizes those tiles (`OptionalBorderBrush` draw/undraw).
    /// Undraw only touches tiles whose flag is set: it clears the
    /// flag and borderizes, which recomputes the leading gravel
    /// pieces away (a wall-facing piece the borderize preserves
    /// stays, as in the original). A tile created by the draw that
    /// borderizes to nothing (no ground, no items) is discarded
    /// with its flag, as `Editor::drawInternal` drops size-0 tiles.
    pub fn set_optional_border(
        &self,
        map: &mut Map,
        positions: &[Position],
        enabled: bool,
    ) -> Action {
        let mut builder = ActionBuilder::new(if enabled {
            "Optional border"
        } else {
            "Remove optional border"
        })
        .with_kind(if enabled {
            ActionKind::Draw
        } else {
            ActionKind::Erase
        });
        let mut touched = Vec::new();
        let mut created = Vec::new();
        for &position in positions {
            if enabled {
                if !map.tiles.contains_key(&position) {
                    created.push(position);
                }
                builder.tile_mut(map, position).optional_border = true;
                touched.push(position);
            } else if map
                .tiles
                .get(&position)
                .is_some_and(|tile| tile.optional_border)
            {
                builder.tile_mut(map, position).optional_border = false;
                touched.push(position);
            }
        }
        for &position in &touched {
            self.borderize_tile(map, position, &mut builder);
        }
        for position in created {
            if map
                .tiles
                .get(&position)
                .is_some_and(|tile| tile.ground.is_none() && tile.items.is_empty())
            {
                builder.remove_tile(map, position);
            }
        }
        builder.finish(map)
    }

    /// Removes leading border items (`Tile::cleanBorders`).
    fn clean_borders(&self, tile: &mut Tile) {
        let leading = tile
            .items
            .iter()
            .take_while(|item| self.is_border_item(item.id))
            .count();
        tile.items.drain(..leading);
    }

    /// `GroundBrush::getBrushTo`: the border block governing the edge
    /// from a tile of brush `first` towards a neighbour of brush
    /// `second` (either may be absent = no ground brush).
    fn brush_to(&self, first: Option<usize>, second: Option<usize>) -> Option<(usize, usize)> {
        let find = |brush: usize, outer: bool, targets: &[ResolvedTarget]| {
            self.brushes[brush]
                .borders
                .iter()
                .position(|block| block.outer == outer && targets.contains(&block.to))
                .map(|block| (brush, block))
        };
        match (first, second) {
            (Some(first), Some(second)) => {
                if self.brushes[first].z_order < self.brushes[second].z_order
                    && self.brushes[second].has_outer
                {
                    if self.brushes[first].has_inner {
                        if let Some(found) = find(
                            first,
                            false,
                            &[ResolvedTarget::Brush(second), ResolvedTarget::All],
                        ) {
                            return Some(found);
                        }
                    }
                    find(
                        second,
                        true,
                        &[ResolvedTarget::Brush(first), ResolvedTarget::All],
                    )
                } else if self.brushes[first].has_inner {
                    find(
                        first,
                        false,
                        &[ResolvedTarget::Brush(second), ResolvedTarget::All],
                    )
                } else {
                    None
                }
            }
            (Some(first), None) if self.brushes[first].has_inner_zilch => {
                find(first, false, &[ResolvedTarget::None])
            }
            (None, Some(second)) if self.brushes[second].has_outer_zilch => {
                find(second, true, &[ResolvedTarget::None])
            }
            _ => None,
        }
    }

    fn borderize_tile(&self, map: &mut Map, position: Position, builder: &mut ActionBuilder) {
        let existed = map.tiles.contains_key(&position);
        let Some((items, optional_border)) = self.compute_borders(map, position) else {
            return;
        };
        if !existed && items.is_empty() {
            return;
        }
        let tile = builder.tile_mut(map, position);
        tile.items = items;
        tile.optional_border = optional_border;
    }

    /// The `doBorders` algorithm. Returns the tile's new item list and
    /// optional-border flag, or `None` when a border-blocking wall on
    /// the tile leaves it untouched.
    fn compute_borders(&self, map: &Map, position: Position) -> Option<(Vec<Item>, bool)> {
        let empty = Tile::default();
        let tile = map.tiles.get(&position).unwrap_or(&empty);
        if self.tile_has_blocking_wall(tile) {
            return None;
        }
        let border_brush = self.ground_brush_index(tile);
        let mut optional_flag = self.tile_has_optional_border(tile);

        // Neighbours in doBorders order: NW, N, NE, W, E, SW, S, SE.
        let mut neighbours: [Option<usize>; 8] = [None; 8];
        let mut walled = [false; 8];
        for (i, &(dx, dy)) in neighbour_offsets().iter().enumerate() {
            let (nx, ny) = (position.x + dx, position.y + dy);
            let neighbour = if nx >= 0 && ny >= 0 {
                map.tiles.get(&Position::new(nx, ny, position.z))
            } else {
                None
            };
            neighbours[i] = neighbour.and_then(|tile| self.ground_brush_index(tile));
            walled[i] = neighbour.is_some_and(|tile| self.tile_has_blocking_wall(tile));
        }
        // A diagonal is also out of reach when walls close both sides.
        walled[0] |= walled[1] && walled[3];
        walled[2] |= walled[1] && walled[4];
        walled[5] |= walled[3] && walled[6];
        walled[7] |= walled[4] && walled[6];

        let mut visited = walled;
        #[derive(Clone, Copy)]
        struct Cluster {
            alignment: u32,
            z: i32,
            autoborder: Option<usize>,
        }
        let mut clusters: Vec<Cluster> = Vec::new();

        for i in 0..8 {
            if visited[i] {
                continue;
            }
            let other = neighbours[i];
            match (border_brush, other) {
                (Some(own), Some(other)) if other != own => {
                    if self.brushes[other].has_outer || self.brushes[own].has_inner {
                        let mut only_mountain = false;
                        if self.brushes[other].friend_of(&self.brushes[own].name)
                            || self.brushes[own].friend_of(&self.brushes[other].name)
                        {
                            if self.brushes[other].optional_border.is_none() {
                                visited[i] = true;
                                continue;
                            }
                            only_mountain = true;
                        }
                        let mut tiledata = 0u32;
                        for j in i..8 {
                            if !visited[j] && neighbours[j] == Some(other) {
                                visited[j] = true;
                                tiledata |= TileAlignment::ALL[j].mask();
                            }
                        }
                        if tiledata != 0 {
                            if let Some(optional) = self.brushes[other].optional_border {
                                if optional_flag {
                                    clusters.push(Cluster {
                                        alignment: tiledata,
                                        z: i32::MAX,
                                        autoborder: Some(optional),
                                    });
                                    if self.brushes[other].solo_optional {
                                        only_mountain = true;
                                    }
                                }
                            }
                            if !only_mountain {
                                if let Some(found) = self.brush_to(Some(own), Some(other)) {
                                    let block = &self.brushes[found.0].borders[found.1];
                                    match clusters
                                        .iter_mut()
                                        .find(|cluster| cluster.autoborder == block.autoborder)
                                    {
                                        Some(cluster) => {
                                            cluster.alignment |= tiledata;
                                            cluster.z = cluster.z.max(self.brushes[other].z_order);
                                        }
                                        None => clusters.push(Cluster {
                                            alignment: tiledata,
                                            z: self.brushes[other].z_order,
                                            autoborder: block.autoborder,
                                        }),
                                    }
                                }
                            }
                        }
                    }
                }
                (Some(own), None) if self.brushes[own].has_inner_zilch => {
                    let mut tiledata = 0u32;
                    for j in i..8 {
                        if !visited[j] && neighbours[j].is_none() {
                            visited[j] = true;
                            tiledata |= TileAlignment::ALL[j].mask();
                        }
                    }
                    if tiledata != 0 {
                        if let Some(found) = self.brush_to(Some(own), None) {
                            let block = &self.brushes[found.0].borders[found.1];
                            if block.autoborder.is_some() {
                                clusters.push(Cluster {
                                    alignment: tiledata,
                                    z: 5000,
                                    autoborder: block.autoborder,
                                });
                            }
                        }
                    }
                }
                (None, Some(other)) if self.brushes[other].has_outer_zilch => {
                    let mut tiledata = 0u32;
                    for j in i..8 {
                        if !visited[j] && neighbours[j] == Some(other) {
                            visited[j] = true;
                            tiledata |= TileAlignment::ALL[j].mask();
                        }
                    }
                    if tiledata != 0 {
                        if let Some(found) = self.brush_to(None, Some(other)) {
                            let block = &self.brushes[found.0].borders[found.1];
                            if block.autoborder.is_some() {
                                clusters.push(Cluster {
                                    alignment: tiledata,
                                    z: self.brushes[other].z_order,
                                    autoborder: block.autoborder,
                                });
                            }
                        }
                        if let Some(optional) = self.brushes[other].optional_border {
                            if optional_flag {
                                clusters.push(Cluster {
                                    alignment: tiledata,
                                    z: i32::MAX,
                                    autoborder: Some(optional),
                                });
                            } else {
                                optional_flag = false;
                            }
                        } else {
                            optional_flag = false;
                        }
                    }
                }
                _ => {}
            }
            visited[i] = true;
        }

        clusters.sort_by_key(|cluster| cluster.z);

        // Border pieces facing a wall stay; the rest are recomputed.
        let mut items: Vec<Item> = tile.items.clone();
        let mut wall_borders: Vec<Item> = Vec::new();
        let mut index = 0;
        while index < items.len() && self.is_border_item(items[index].id) {
            let alignment = self
                .border_items
                .get(&items[index].id)
                .map(|info| info.alignment)
                .unwrap_or_default();
            if looks_at_wall(alignment, &walled) {
                wall_borders.push(items.remove(index));
            } else {
                index += 1;
            }
        }
        let leading = items
            .iter()
            .take_while(|item| self.is_border_item(item.id))
            .count();
        items.drain(..leading);
        for item in wall_borders.into_iter().rev() {
            items.insert(0, item);
        }

        while let Some(cluster) = clusters.pop() {
            let Some(autoborder) = cluster.autoborder else {
                continue;
            };
            let tiles = self.autoborders[autoborder].tiles;
            let packed = BORDER_TYPES[cluster.alignment as usize & 0xFF];
            for shift in [0, 8, 16, 24] {
                let direction = BorderAlignment::from_value((packed >> shift) as u8);
                if direction == BorderAlignment::None {
                    break;
                }
                let add = |alignment: BorderAlignment, items: &mut Vec<Item>| {
                    // `Item::Create` takes a `uint16_t`; 0 places
                    // nothing.
                    let id = tiles[alignment as usize] as u16;
                    if id != 0 {
                        items.insert(0, Item::new(id));
                    }
                };
                if tiles[direction as usize] != 0 {
                    add(direction, &mut items);
                } else {
                    // Missing diagonal piece: fall back to the two
                    // straight pieces, as in the original.
                    let (first, second) = match direction {
                        BorderAlignment::NorthwestDiagonal => {
                            (BorderAlignment::West, BorderAlignment::North)
                        }
                        BorderAlignment::NortheastDiagonal => {
                            (BorderAlignment::East, BorderAlignment::North)
                        }
                        BorderAlignment::SouthwestDiagonal => {
                            (BorderAlignment::South, BorderAlignment::West)
                        }
                        BorderAlignment::SoutheastDiagonal => {
                            (BorderAlignment::South, BorderAlignment::East)
                        }
                        _ => continue,
                    };
                    add(first, &mut items);
                    add(second, &mut items);
                }
            }
        }

        Some((items, optional_flag))
    }
}

fn neighbour_offsets() -> [(i32, i32); 8] {
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
}

/// Painted positions plus their 8-neighbourhood, deduplicated in
/// position order.
fn neighbourhood(positions: &[Position]) -> Vec<Position> {
    let mut set = BTreeSet::new();
    for &position in positions {
        set.insert(position);
        for (dx, dy) in neighbour_offsets() {
            set.insert(position.offset(dx, dy, 0));
        }
    }
    set.into_iter().collect()
}

/// Whether a border piece faces a walled neighbour (neighbour order as
/// in `doBorders`).
fn looks_at_wall(alignment: BorderAlignment, walled: &[bool; 8]) -> bool {
    match alignment {
        BorderAlignment::North => walled[1],
        BorderAlignment::East => walled[4],
        BorderAlignment::South => walled[6],
        BorderAlignment::West => walled[3],
        BorderAlignment::NorthwestCorner => walled[0],
        BorderAlignment::NortheastCorner => walled[2],
        BorderAlignment::SouthwestCorner => walled[5],
        BorderAlignment::SoutheastCorner => walled[7],
        BorderAlignment::NorthwestDiagonal => walled[1] || walled[3],
        BorderAlignment::NortheastDiagonal => walled[1] || walled[4],
        BorderAlignment::SouthwestDiagonal => walled[3] || walled[6],
        BorderAlignment::SoutheastDiagonal => walled[4] || walled[6],
        BorderAlignment::None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grass (outer border 2, inner zilch 1, optional 120) in a sea of
    /// earth (outer border 16), mirroring the shipped materials.
    fn engine() -> GroundBrushes {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rme-ground-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let border = |id: u32, base: u32, group: &str, kind: &str| {
            let edges = [
                "n", "e", "s", "w", "cnw", "cne", "csw", "cse", "dnw", "dne", "dse", "dsw",
            ];
            let items: String = edges
                .iter()
                .enumerate()
                .map(|(i, edge)| {
                    format!("<borderitem edge=\"{edge}\" item=\"{}\"/>", base + i as u32)
                })
                .collect();
            format!("<border id=\"{id}\" {group} {kind}>{items}</border>")
        };
        // border 2: grass pieces 4531..; border 16: earth 4600..;
        // border 1: mountain edge 4445..; border 120: optional 304..;
        // border 29: optional sharing the mountain ids, as the shipped
        // materials do (borders 29/51).
        let xml = format!(
            r#"<materials>
            {}
            {}
            {}
            {}
            {}
            <brush name="grass" type="ground" lookid="4515" z-order="3200">
                <item id="4515" chance="2500"/><item id="4526" chance="25"/>
                <border align="outer" id="2"/>
                <border align="inner" to="none" id="1"/>
                <optional id="120"/>
            </brush>
            <brush name="earth" type="ground" lookid="103" z-order="2100">
                <item id="103" chance="1"/>
                <border align="outer" id="16"/>
                <border align="inner" to="none" id="1"/>
            </brush>
            <brush name="mountain" type="ground" lookid="919" z-order="9000">
                <item id="919" chance="1"/>
                <border align="outer" to="none" id="1"/>
                <optional id="120"/>
            </brush>
            <brush name="fixed" type="ground" lookid="200" z-order="100" randomize="0">
                <item id="200" chance="1"/><item id="201" chance="1"/>
            </brush>
            </materials>"#,
            border(2, 4531, "group=\"1\"", ""),
            border(16, 4600, "", ""),
            border(1, 4445, "", ""),
            border(120, 304, "group=\"1\"", "type=\"optional\""),
            border(29, 4445, "", "type=\"optional\""),
        );
        std::fs::write(dir.join("materials.xml"), xml).unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        GroundBrushes::from_materials(&database)
    }

    fn filled_map(ground: u16) -> Map {
        let mut map = Map::default();
        for x in 98..=102 {
            for y in 98..=102 {
                map.tile_mut(Position::new(x, y, 7)).ground = Some(Item::new(ground));
            }
        }
        map
    }

    fn item_ids(map: &Map, x: i32, y: i32) -> Vec<u16> {
        map.tiles
            .get(&Position::new(x, y, 7))
            .map(|tile| tile.items.iter().map(|item| item.id).collect())
            .unwrap_or_default()
    }

    #[test]
    fn paint_grass_in_earth_borderizes_neighbours() {
        let engine = engine();
        assert!(engine.warnings.is_empty(), "{:?}", engine.warnings);
        let mut map = filled_map(103); // earth everywhere
        let mut roll = || 0;
        let action = engine
            .paint(
                &mut map,
                &[Position::new(100, 100, 7)],
                "grass",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        assert!(!action.is_empty());
        let centre = map.get_tile(Position::new(100, 100, 7)).unwrap();
        assert_eq!(centre.ground.as_ref().unwrap().id, 4515);
        // Grass z (3200) > earth z (2100) and grass has an outer border:
        // border pieces land on the earth neighbours, facing the grass.
        // North neighbour gets the south piece of border 2 (4531+2).
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);
        assert_eq!(item_ids(&map, 100, 101), vec![4531]);
        assert_eq!(item_ids(&map, 99, 100), vec![4532]);
        assert_eq!(item_ids(&map, 101, 100), vec![4534]);
        // Diagonal neighbours get corner pieces (cnw=4535 is the piece
        // for a NW neighbour of the grass, i.e. on the SE... check the
        // NW earth tile: grass is to its SE, so cse piece 4538).
        assert_eq!(item_ids(&map, 99, 99), vec![4538]);
        assert_eq!(item_ids(&map, 101, 101), vec![4535]);
        // The grass tile itself gets no border (earth has no inner
        // border towards grass and lower z).
        assert_eq!(item_ids(&map, 100, 100), Vec::<u16>::new());
        // Far tiles untouched.
        assert_eq!(item_ids(&map, 98, 98), Vec::<u16>::new());

        // Undo restores earth and removes borders.
        let mut history = crate::History::new();
        history.push(action);
        history.undo(&mut map);
        assert_eq!(
            map.get_tile(Position::new(100, 100, 7))
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            103
        );
        assert_eq!(item_ids(&map, 100, 99), Vec::<u16>::new());
    }

    #[test]
    fn paint_with_border_list_limits_borderize_to_the_ring() {
        let engine = engine();
        let mut roll = || 0;
        // Circle-ring style list: only the north neighbour is
        // re-borderized; the other neighbours keep no pieces
        // even though the grass tile touches them.
        let mut map = filled_map(103);
        engine
            .paint_with_border(
                &mut map,
                &[Position::new(100, 100, 7)],
                &[Position::new(100, 99, 7)],
                "grass",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);
        assert_eq!(item_ids(&map, 100, 101), Vec::<u16>::new());
        assert_eq!(item_ids(&map, 99, 100), Vec::<u16>::new());
        // Undraw pushes the footprint onto the border list:
        // with an empty ring the undrawn tile itself is still
        // re-borderized (earth borders against the grass
        // around it would need the neighbours, which stay
        // untouched), and no neighbour gains pieces.
        let mut map = filled_map(103);
        engine
            .paint(
                &mut map,
                &[Position::new(100, 100, 7)],
                "grass",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);
        engine
            .undraw_with_border(&mut map, &[Position::new(100, 100, 7)], &[], "grass", true)
            .unwrap();
        // Pre-clean removed the neighbours' pieces only on
        // the footprint; the north piece survives because
        // the ring never re-borderized it.
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);
        assert_eq!(
            map.get_tile(Position::new(100, 100, 7))
                .unwrap()
                .ground
                .as_ref()
                .map(|item| item.id),
            None
        );
    }

    #[test]
    fn flood_fill_positions_region_guards_and_window() {
        let engine = engine();
        // Earth 5x5 with a grass cross through the middle: the
        // fill from a corner quadrant stays inside it (the
        // cross blocks 4-connectivity), centre first.
        let mut map = filled_map(103);
        for i in 98..=102 {
            map.tile_mut(Position::new(100, i, 7)).ground = Some(Item::new(4526));
            map.tile_mut(Position::new(i, 100, 7)).ground = Some(Item::new(4526));
        }
        let positions = engine.flood_fill_positions(&map, Position::new(99, 99, 7), "grass");
        assert_eq!(positions.len(), 4);
        assert_eq!(positions[0], Position::new(99, 99, 7));
        assert!(positions.iter().all(|p| p.x < 100 && p.y < 100));

        // Guards: same brush, unknown brush, and a centre
        // ground belonging to no brush all fill nothing.
        assert!(engine
            .flood_fill_positions(&map, Position::new(99, 99, 7), "earth")
            .is_empty());
        assert!(engine
            .flood_fill_positions(&map, Position::new(99, 99, 7), "nope")
            .is_empty());
        map.tile_mut(Position::new(99, 99, 7)).ground = Some(Item::new(999));
        assert!(engine
            .flood_fill_positions(&map, Position::new(99, 99, 7), "grass")
            .is_empty());

        // Groundless centre: the region is groundless tiles
        // (absent or ground-free), bounded by the earth block
        // and the 65x65 window around the click.
        let map = filled_map(103);
        let positions = engine.flood_fill_positions(&map, Position::new(90, 100, 7), "grass");
        assert!(!positions.is_empty());
        assert!(positions
            .iter()
            .all(|p| (90 - 32..=90 + 32).contains(&p.x) && (100 - 32..=100 + 32).contains(&p.y)));
        assert!(positions
            .iter()
            .all(|p| !(98..=102).contains(&p.x) || !(98..=102).contains(&p.y)));

        // The map rim never joins: a fill centred at x=1
        // cannot reach x=0 (px <= 0 rejects), nor the
        // width edge.
        let map = Map {
            width: 10,
            height: 10,
            ..Map::default()
        };
        let positions = engine.flood_fill_positions(&map, Position::new(1, 5, 7), "grass");
        assert!(positions
            .iter()
            .all(|p| p.x >= 1 && p.x < 10 && p.y >= 1 && p.y < 10));
        assert!(positions.contains(&Position::new(9, 5, 7)));

        // paint_fill cleans borders but never re-borderizes:
        // grass over the earth block leaves neighbours bare,
        // where paint() would lay border pieces on them.
        let mut map = filled_map(103);
        let positions = engine.flood_fill_positions(&map, Position::new(100, 100, 7), "grass");
        assert_eq!(positions.len(), 25);
        let mut roll = || 0;
        engine
            .paint_fill(
                &mut map,
                &positions,
                "grass",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        assert_eq!(
            map.get_tile(Position::new(100, 100, 7))
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            4515
        );
        assert_eq!(item_ids(&map, 100, 98), Vec::<u16>::new());
        assert_eq!(item_ids(&map, 98, 98), Vec::<u16>::new());
    }

    #[test]
    fn paint_block_and_zilch_borders_on_empty_ground() {
        let engine = engine();
        let mut map = Map::default();
        let mut roll = || 0;
        // 2x2 mountain block on empty ground: outer zilch border lands
        // on the empty neighbours, creating tiles there.
        let positions = [
            Position::new(100, 100, 7),
            Position::new(101, 100, 7),
            Position::new(100, 101, 7),
            Position::new(101, 101, 7),
        ];
        engine
            .paint(
                &mut map,
                &positions,
                "mountain",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        // North of the block: south piece of border 1 (4445+2).
        assert_eq!(item_ids(&map, 100, 99), vec![4447]);
        assert_eq!(item_ids(&map, 101, 99), vec![4447]);
        // NW corner of the block: cse piece (4445+7).
        assert_eq!(item_ids(&map, 99, 99), vec![4452]);
        // Mountain tiles themselves: no inner border defined.
        assert_eq!(item_ids(&map, 100, 100), Vec::<u16>::new());
        assert!(map.tiles.contains_key(&Position::new(99, 99, 7)));
    }

    #[test]
    fn optional_border_gravel_next_to_mountain() {
        let engine = engine();
        let mut map = filled_map(103);
        let mut roll = || 0;
        engine
            .paint(
                &mut map,
                &[Position::new(100, 100, 7)],
                "mountain",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        let north = Position::new(100, 99, 7);
        assert!(engine.can_draw_optional(&map, north));
        assert!(!engine.can_draw_optional(&map, Position::new(100, 100, 7)));
        engine.set_optional_border(&mut map, &[north], true);
        // Gravel piece (optional border 120, south piece 304+2) plus
        // whatever normal border the earth tile already had.
        let ids = item_ids(&map, 100, 99);
        assert!(ids.contains(&306), "expected gravel 306 in {ids:?}");
        engine.set_optional_border(&mut map, &[north], false);
        assert!(!item_ids(&map, 100, 99).contains(&306));
        // Drawing on an absent tile far from any mountain creates
        // a size-0 tile, which the editor discards with its flag.
        let far = Position::new(50, 50, 7);
        engine.set_optional_border(&mut map, &[far], true);
        assert!(!map.tiles.contains_key(&far));
    }

    #[test]
    fn undraw_and_replace_modes() {
        let engine = engine();
        let mut map = filled_map(103);
        let mut roll = || 0;
        // ReplaceOnly grass: earth tiles are not painted.
        engine
            .paint(
                &mut map,
                &[Position::new(100, 100, 7)],
                "grass",
                &PaintMode::ReplaceOnly("grass".into()),
                true,
                &mut roll,
            )
            .unwrap();
        assert_eq!(
            map.get_tile(Position::new(100, 100, 7))
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            103
        );
        // Normal paint, then undraw removes only grass ground.
        engine
            .paint(
                &mut map,
                &[Position::new(100, 100, 7)],
                "grass",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        engine.undraw(&mut map, &[Position::new(100, 100, 7)], "earth", true);
        assert!(map
            .get_tile(Position::new(100, 100, 7))
            .unwrap()
            .ground
            .is_some());
        engine.undraw(&mut map, &[Position::new(100, 100, 7)], "grass", true);
        assert!(map
            .get_tile(Position::new(100, 100, 7))
            .unwrap()
            .ground
            .is_none());
        // Neighbour border pieces facing the now-empty tile are gone
        // (grass outer border no longer applies; earth inner zilch
        // border appears on the earth tiles instead).
        assert!(!item_ids(&map, 100, 99).contains(&4533));
    }

    #[test]
    fn wall_blocking_preserves_facing_borders() {
        let mut engine = engine();
        engine.set_border_blocking_items([1295]);
        let mut map = filled_map(103);
        let mut roll = || 0;
        engine
            .paint(
                &mut map,
                &[Position::new(100, 100, 7)],
                "grass",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);
        // Put a wall on the grass tile and re-borderize the north
        // neighbour: the piece facing the wall stays, even though the
        // grass behind the wall no longer counts.
        map.tile_mut(Position::new(100, 100, 7))
            .items
            .push(Item::new(1295));
        engine.borderize(&mut map, &[Position::new(100, 99, 7)]);
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);
        // The walled tile itself is left alone by borderize.
        let before = item_ids(&map, 100, 100);
        engine.borderize(&mut map, &[Position::new(100, 100, 7)]);
        assert_eq!(item_ids(&map, 100, 100), before);
    }

    #[test]
    fn randomize_selection_only_rerandomizable_and_keeps_ids() {
        let engine = engine();
        let mut map = filled_map(103);
        let grass = Position::new(100, 100, 7);
        let fixed = Position::new(101, 100, 7);
        let mut ground = Item::new(4515);
        ground.attributes.push(ItemAttribute::ActionId(77));
        ground.attributes.push(ItemAttribute::UniqueId(88));
        ground
            .attributes
            .push(ItemAttribute::Text(b"gone".to_vec()));
        map.tile_mut(grass).ground = Some(ground);
        map.tile_mut(fixed).ground = Some(Item::new(200));

        // Roll 2500 lands in the rare grass item's chance band.
        let mut roll = || 2500;
        let action = engine.randomize(&mut map, &[grass, fixed], &mut roll);
        assert_eq!(action.kind, ActionKind::Randomize);
        let redrawn = map.get_tile(grass).unwrap().ground.as_ref().unwrap();
        assert_eq!(redrawn.id, 4526);
        assert_eq!(redrawn.action_id(), Some(77));
        assert_eq!(redrawn.unique_id(), Some(88));
        // Only aid/uid survive, as in the original.
        assert_eq!(redrawn.attributes.len(), 2);
        // The fixed brush is not re-randomizable: selection skips it.
        assert_eq!(
            map.get_tile(fixed).unwrap().ground.as_ref().unwrap().id,
            200
        );

        let mut history = crate::History::new();
        history.push(action);
        history.undo(&mut map);
        assert_eq!(
            map.get_tile(grass).unwrap().ground.as_ref().unwrap().id,
            4515
        );
    }

    #[test]
    fn selection_variants_select_whole_tile_and_queue_unchanged() {
        let engine = engine();
        let mut map = filled_map(103);
        let grass = Position::new(100, 100, 7);
        map.tile_mut(grass).ground = Some(Item::new(4515));
        // Entity-level selection on the grass tile.
        let mut selection = Selection::new();
        selection.add_entity(grass, crate::SelectedEntity::Ground);
        let action = engine.borderize_selection(&mut map, &mut selection);
        assert!(selection.is_whole_tile(grass));
        assert!(!action.is_empty());
        // Borderizing again changes no tile, but the original
        // still queues the deep-copied change.
        let action = engine.borderize_selection(&mut map, &mut selection);
        assert_eq!(action.changes.len(), 1);
        assert_eq!(action.changes[0].before, action.changes[0].after);
        // Randomize likewise queues + whole-selects; undo
        // restores the entity selection.
        let mut selection = Selection::new();
        selection.add_entity(grass, crate::SelectedEntity::Ground);
        let mut roll = || 0;
        let action = engine.randomize_selection(&mut map, &mut selection, &mut roll);
        assert!(selection.is_whole_tile(grass));
        assert!(!action.is_empty());
        let mut history = crate::History::new();
        history.push(action);
        history.undo_with(&mut map, &mut selection);
        assert!(!selection.is_whole_tile(grass));
        assert!(selection.is_entity_selected(grass, crate::SelectedEntity::Ground));
    }

    #[test]
    fn borderize_and_randomize_map_are_in_place() {
        let engine = engine();
        let mut map = filled_map(103);
        map.tile_mut(Position::new(100, 100, 7)).ground = Some(Item::new(4515));
        map.tile_mut(Position::new(102, 102, 7)).ground = Some(Item::new(200));
        let tiles_before = map.tiles.len();

        // Whole-map borderize fixes the neighbours of the grass tile
        // but creates no tiles on empty ground.
        let changed = engine.borderize_map(&mut map);
        assert!(changed > 0);
        assert_eq!(map.tiles.len(), tiles_before);
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);
        // Idempotent: a second pass changes nothing.
        assert_eq!(engine.borderize_map(&mut map), 0);

        // Mountain pieces share ids with an optional border in the
        // shipped materials: borderizing an empty tile next to a
        // mountain must not invent gravel on the second pass.
        let mut mountain_map = Map::default();
        mountain_map.tile_mut(Position::new(100, 100, 7)).ground = Some(Item::new(919));
        mountain_map
            .tile_mut(Position::new(100, 99, 7))
            .items
            .push(Item::new(1114));
        assert_eq!(engine.derive_optional_borders(&mut mountain_map), 0);
        engine.borderize_map(&mut mountain_map);
        let north = item_ids(&mountain_map, 100, 99);
        assert_eq!(north.len(), 2, "{north:?}");
        assert_eq!(engine.borderize_map(&mut mountain_map), 0);
        assert_eq!(item_ids(&mountain_map, 100, 99), north);
        // But a loaded tile carrying gravel does derive the flag.
        mountain_map
            .tile_mut(Position::new(101, 99, 7))
            .items
            .push(Item::new(306));
        // Both the gravel tile and the north tile (mountain piece
        // sharing an optional id) derive the flag, as on map load.
        assert_eq!(engine.derive_optional_borders(&mut mountain_map), 2);
        assert!(mountain_map.tiles[&Position::new(101, 99, 7)].optional_border);

        // Whole-map randomize redraws even the fixed brush (the
        // original only checks re-randomizable for the selection).
        let mut roll = || 0;
        let redrawn = engine.randomize_map(&mut map, &mut roll);
        assert_eq!(redrawn, tiles_before);
        assert_eq!(
            map.get_tile(Position::new(102, 102, 7))
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            201
        );
    }
    #[test]
    fn load_drops_unknown_references_and_specific_cases_are_dead() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rme-ground-load-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let edges = [
            "n", "e", "s", "w", "cnw", "cne", "csw", "cse", "dnw", "dne", "dse", "dsw",
        ];
        let border = |id: u32, base: u32| {
            let items: String = edges
                .iter()
                .enumerate()
                .map(|(i, edge)| {
                    format!("<borderitem edge=\"{edge}\" item=\"{}\"/>", base + i as u32)
                })
                .collect();
            format!("<border id=\"{id}\">{items}</border>")
        };
        let xml = format!(
            r#"<materials>
            {}
            {}
            <border id="77"><borderitem edge="bogus" item="7777"/></border>
            <brush name="grass" type="ground" z-order="3200">
                <item id="4515" chance="1"/>
                <friend name="Earth"/>
                <border align="outer" id="999"/>
                <border align="outer" id="2">
                    <specific>
                        <conditions><match_item id="4533"/></conditions>
                        <actions><replace_item id="4533" with="4661"/></actions>
                    </specific>
                </border>
                <border align="inner" to="nope" id="2"/>
            </brush>
            <brush name="earth" type="ground" z-order="2100">
                <item id="103" chance="1"/>
                <border align="outer" id="16"/>
            </brush>
            <brush name="lonely" type="ground" z-order="5000">
                <item id="300" chance="1"/>
                <optional id="999"/>
            </brush>
            </materials>"#,
            border(2, 4531),
            border(16, 4600),
        );
        std::fs::write(dir.join("materials.xml"), xml).unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        let engine = GroundBrushes::from_materials(&database);

        // Unknown border id and unknown `to=` drop their blocks; the
        // valid outer block remains and is not suppressed.
        let grass = &engine.brushes[engine.brush_index("grass").unwrap()];
        assert_eq!(grass.borders.len(), 1);
        assert!(grass.has_outer && !grass.has_inner);
        // An unknown optional id contributes no outer/zilch flags.
        let lonely = &engine.brushes[engine.brush_index("lonely").unwrap()];
        assert!(lonely.optional_border.is_none());
        assert!(!lonely.has_outer && !lonely.has_outer_zilch);
        // Unknown edge still registers a border item, with no tile.
        assert!(engine.is_border_item(7777));
        assert_eq!(
            engine.border_item_info(7777).unwrap().alignment,
            BorderAlignment::None
        );
        // The dead specific case still flags its replacement item.
        assert!(engine.is_border_item(4661));

        // Painting grass in earth lays the normal piece: the
        // differently-cased friend name does not suppress borders,
        // and the specific case does not replace the piece.
        let mut map = filled_map(103);
        let mut roll = || 0;
        engine
            .paint(
                &mut map,
                &[Position::new(100, 100, 7)],
                "grass",
                &PaintMode::Normal,
                true,
                &mut roll,
            )
            .unwrap();
        assert_eq!(item_ids(&map, 100, 99), vec![4533]);

        // Fill pre-cleans borders even on tiles the Alt mode
        // rejects, and never re-borderizes them.
        let mut map = filled_map(103);
        map.tile_mut(Position::new(100, 100, 7))
            .items
            .push(Item::new(4533));
        engine
            .paint_fill(
                &mut map,
                &[Position::new(100, 100, 7)],
                "grass",
                &PaintMode::ReplaceOnly("grass".into()),
                true,
                &mut roll,
            )
            .unwrap();
        assert_eq!(item_ids(&map, 100, 100), Vec::<u16>::new());
        assert_eq!(
            map.get_tile(Position::new(100, 100, 7))
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            103
        );

        // Optional undraw leaves tiles whose flag is not set alone,
        // gravel pieces included.
        let mut map = filled_map(103);
        map.tile_mut(Position::new(100, 100, 7))
            .items
            .extend([Item::new(1114), Item::new(306)]);
        engine.set_optional_border(&mut map, &[Position::new(100, 100, 7)], false);
        assert_eq!(item_ids(&map, 100, 100), vec![1114, 306]);
    }
}
