//! The copy buffer (`copybuffer.cpp`) plus selection deletion
//! (`Editor::destroySelection`) and drag-move
//! (`Editor::moveSelection`): copy/cut/paste/move of the selected
//! tiles as one undoable batch each. Whole-tile and entity-level
//! selections both work: only the selected items/monsters/NPCs/
//! spawns are copied, cut, deleted or moved, with house id and map
//! flags following the ground as in the original.
//!
//! Deviations from the original:
//! - Creatures live in the map's spawn lists, not on tiles. A
//!   selected spawn whose area still holds unselected creatures
//!   cannot be removed without orphaning them, so delete/cut keep
//!   such an area (its selected creatures still go); move splits
//!   the area instead. A pasted creature whose spawn was not
//!   copied gets a fresh area centred on it.
//! - Item order follows `Tile::addItem` when the caller supplies
//!   the item database (the GUI does); without one, or for ids the
//!   database does not know, items keep stored order and the
//!   snapshot ground stays ground, where the original would sort
//!   by type (a non-ground type in the ground slot would land in
//!   `items` there).
//! - Paste borderizing re-borders every pasted tile and its existing
//!   neighbours; the original skips neighbours that are still
//!   selected, but `PreparePaste` clears the selection first, so in
//!   the menu flow nothing is selected at paste time either.

use std::collections::{BTreeMap, BTreeSet};

use rme_core::{Item, Map, Position, SpawnArea, SpawnedCreature, Tile, TileFlags};
use rme_data::ItemDatabase;

use crate::raw::add_item_to_tile;
use crate::{Action, ActionBuilder, ActionKind, SelectedEntity, Selection};

/// Counts for the original status texts ("Copied N tiles, M items
/// and K monsters" / "Deleted N tiles (M items)").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopyOutcome {
    pub tiles: usize,
    pub items: usize,
    pub monsters: usize,
}

/// Re-borderizes `positions` into an existing builder: the
/// automagic half of cut/delete/paste (`Tile::borderize` +
/// `wallize`, plus `tableize`/`carpetize` for delete). The GUI
/// supplies the brush engines; headless callers may pass a no-op.
pub type Reborder<'a> = dyn FnMut(&mut ActionBuilder, &mut Map, &[Position]) + 'a;

/// `Editor::moveSelection`'s two reborder passes. `borderize`
/// is the original's flag: ground borders are only recomputed
/// when some moved storage tile ended up with a ground
/// (wallize/tableize/carpetize run regardless). `second_pass`
/// is the destination pass, which additionally skips tiles
/// with no ground or no ground brush entirely.
pub type MoveReborder<'a> = dyn FnMut(&mut ActionBuilder, &mut Map, &[Position], bool, bool) + 'a;

fn item_count(tile: &Tile) -> usize {
    tile.items.len() + usize::from(tile.ground.is_some())
}

/// One `Tile::addItem` into `tile`, returning where the item
/// landed (`None` = became the ground). With no database, or an id
/// it does not know, the item keeps its stored place: the snapshot
/// ground stays ground, everything else appends.
fn add_item(
    tile: &mut Tile,
    item: Item,
    from_ground_slot: bool,
    database: Option<&ItemDatabase>,
) -> Option<usize> {
    match database.and_then(|database| database.get(item.id).map(|t| (database, t))) {
        Some((database, item_type)) => add_item_to_tile(tile, item, item_type, database),
        None if from_ground_slot => {
            tile.ground = Some(item);
            None
        }
        None => {
            tile.items.push(item);
            Some(tile.items.len() - 1)
        }
    }
}

/// Where one selected/buffered item ended up after a rebuild or
/// merge: `None` = gone (a later ground replaced it),
/// `Some(None)` = it is the ground, `Some(Some(index))` = its
/// index in `items`. Move's selection remap reads these.
type Landed = Option<Option<usize>>;

/// Locate marked items in a finished tile and restore their
/// original `frame` (the mark rides in that editor-only field;
/// equality and serialization ignore it, and it is restored
/// before the tile is observable).
fn collect_landed(tile: &mut Tile, original_frames: &[i32]) -> Vec<Landed> {
    let mut landed = vec![None; original_frames.len()];
    if let Some(ground) = &mut tile.ground {
        if ground.frame >= i32::MAX - original_frames.len() as i32 {
            let order = (i32::MAX - ground.frame) as usize;
            if order < original_frames.len() {
                landed[order] = Some(None);
                ground.frame = original_frames[order];
            }
        }
    }
    for (index, item) in tile.items.iter_mut().enumerate() {
        if item.frame >= i32::MAX - original_frames.len() as i32 {
            let order = (i32::MAX - item.frame) as usize;
            if order < original_frames.len() {
                landed[order] = Some(Some(index));
                item.frame = original_frames[order];
            }
        }
    }
    landed
}

/// Rebuild a selected snapshot the way `CopyBuffer::copy` /
/// `Editor::moveSelection` build their buffer tile: a fresh tile,
/// the selected items `addItem`ed ground-first (so always-on-bottom
/// pieces sink, border pieces replace the ground with their ground
/// equivalent, ground types in `items` become the ground). House
/// id and flags are the caller's to set afterwards — copy/cut take
/// them when the original ground was selected, move only when the
/// rebuilt tile ended up with a ground. Returns the tile and where
/// each selected item landed, in ground-then-items order.
fn rebuild_snapshot(snapshot: &Tile, database: Option<&ItemDatabase>) -> (Tile, Vec<Landed>) {
    let mut tile = Tile::default();
    let mut frames = Vec::new();
    let mut order = 0;
    let mut marked = |item: &Item| {
        frames.push(item.frame);
        let mut item = item.clone();
        item.frame = i32::MAX - order;
        order += 1;
        item
    };
    if let Some(ground) = &snapshot.ground {
        let item = marked(ground);
        add_item(&mut tile, item, true, database);
    }
    for item in &snapshot.items {
        let item = marked(item);
        add_item(&mut tile, item, false, database);
    }
    let landed = collect_landed(&mut tile, &frames);
    (tile, landed)
}

/// The 3x3 neighbourhood of every position, deduplicated, in the
/// original's sort order (`PositionList::sort` + `unique`).
fn neighbourhood(positions: &[Position]) -> Vec<Position> {
    let mut all: Vec<Position> = positions
        .iter()
        .flat_map(|position| {
            (-1..=1).flat_map(move |dy| {
                (-1..=1).map(move |dx| Position::new(position.x + dx, position.y + dy, position.z))
            })
        })
        .collect();
    all.sort();
    all.dedup();
    all
}

/// Entities selected at `position`, resolving a whole-tile
/// selection to everything present there.
fn resolved_entities(map: &Map, selection: &Selection, position: Position) -> Vec<SelectedEntity> {
    if selection.is_whole_tile(position) {
        Selection::all_entities_at(map, position)
    } else {
        selection
            .entities_at(position)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default()
    }
}

/// One selected creature, with the spawn area it came from so paste
/// can re-attach it to a copied spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BufferedCreature {
    position: Position,
    npc: bool,
    center: Position,
    radius: i32,
    creature: SpawnedCreature,
}

fn selected_creatures(map: &Map, selection: &Selection) -> Vec<BufferedCreature> {
    let mut creatures = Vec::new();
    for position in selection.iter() {
        for entity in resolved_entities(map, selection, position) {
            let (npc, area, creature) = match entity {
                SelectedEntity::Monster { area, creature } => (false, area, creature),
                SelectedEntity::Npc { area, creature } => (true, area, creature),
                _ => continue,
            };
            let spawns = if npc {
                &map.npc_spawns
            } else {
                &map.monster_spawns
            };
            if let Some(spawn) = spawns.get(area) {
                if let Some(entry) = spawn.creatures.get(creature) {
                    // deepCopy of a selected creature keeps the
                    // selected flag in the original.
                    let mut copied = entry.clone();
                    copied.select();
                    creatures.push(BufferedCreature {
                        position,
                        npc,
                        center: spawn.center,
                        radius: spawn.radius,
                        creature: copied,
                    });
                }
            }
        }
    }
    creatures
}

/// Selected spawn areas as (npc, area index, area without
/// creatures — creatures travel separately, as in the original).
fn selected_spawns(map: &Map, selection: &Selection) -> Vec<(bool, usize, SpawnArea)> {
    let mut spawns = Vec::new();
    for position in selection.iter() {
        for entity in resolved_entities(map, selection, position) {
            let (npc, area) = match entity {
                SelectedEntity::MonsterSpawn(area) => (false, area),
                SelectedEntity::NpcSpawn(area) => (true, area),
                _ => continue,
            };
            let list = if npc {
                &map.npc_spawns
            } else {
                &map.monster_spawns
            };
            if let Some(spawn) = list.get(area) {
                spawns.push((
                    npc,
                    area,
                    SpawnArea {
                        center: spawn.center,
                        radius: spawn.radius,
                        creatures: Vec::new(),
                        // `deepCopy` of a selected spawn keeps the
                        // selected flag in the original.
                        selected: true,
                    },
                ));
            }
        }
    }
    spawns
}

/// Remove the selected items from a tile in place
/// (`Tile::popSelectedItems`). House id and map flags go with the
/// ground when `clear_house_flags` (cut/move; delete keeps them,
/// as `destroySelection` does). Zones and unknown data stay.
fn remove_selected_items(tile: &mut Tile, entities: &[SelectedEntity], clear_house_flags: bool) {
    let ground_selected = entities.contains(&SelectedEntity::Ground);
    if ground_selected {
        tile.ground = None;
        if clear_house_flags {
            tile.house_id = None;
            tile.flags = TileFlags::NONE;
        }
    }
    let indices: BTreeSet<usize> = entities
        .iter()
        .filter_map(|entity| match entity {
            SelectedEntity::Item(index) => Some(*index),
            _ => None,
        })
        .collect();
    if !indices.is_empty() {
        let mut index = 0;
        tile.items.retain(|_| {
            let keep = !indices.contains(&index);
            index += 1;
            keep
        });
    }
}

/// Remove selected creatures and spawns from the map lists.
/// Creatures go first (indices stay valid), then spawn areas that
/// are empty afterwards; an area still holding unselected
/// creatures stays (see module docs).
fn remove_selected_creatures(map: &mut Map, selection: &Selection) {
    let mut monster_creatures: Vec<(usize, usize)> = Vec::new();
    let mut npc_creatures: Vec<(usize, usize)> = Vec::new();
    let mut monster_spawns: Vec<usize> = Vec::new();
    let mut npc_spawns: Vec<usize> = Vec::new();
    for position in selection.iter() {
        for entity in resolved_entities(map, selection, position) {
            match entity {
                SelectedEntity::Monster { area, creature } => {
                    monster_creatures.push((area, creature))
                }
                SelectedEntity::Npc { area, creature } => npc_creatures.push((area, creature)),
                SelectedEntity::MonsterSpawn(area) => monster_spawns.push(area),
                SelectedEntity::NpcSpawn(area) => npc_spawns.push(area),
                _ => {}
            }
        }
    }
    let remove_creatures = |spawns: &mut Vec<SpawnArea>, mut entries: Vec<(usize, usize)>| {
        entries.sort_unstable_by(|a, b| b.cmp(a));
        entries.dedup();
        for (area, creature) in entries {
            if let Some(spawn) = spawns.get_mut(area) {
                if creature < spawn.creatures.len() {
                    spawn.creatures.remove(creature);
                }
            }
        }
    };
    remove_creatures(&mut map.monster_spawns, monster_creatures);
    remove_creatures(&mut map.npc_spawns, npc_creatures);
    let remove_spawns = |spawns: &mut Vec<SpawnArea>, mut areas: Vec<usize>| {
        areas.sort_unstable_by(|a, b| b.cmp(a));
        areas.dedup();
        for area in areas {
            if spawns
                .get(area)
                .is_some_and(|spawn| spawn.creatures.is_empty())
            {
                spawns.remove(area);
            }
        }
    };
    remove_spawns(&mut map.monster_spawns, monster_spawns);
    remove_spawns(&mut map.npc_spawns, npc_spawns);
}

/// `CopyBuffer`: copied tiles at their original absolute positions
/// plus the upper-left corner they paste relative to, and the
/// selected spawns/creatures that rode along.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyBuffer {
    tiles: BTreeMap<Position, Tile>,
    spawns: Vec<(bool, SpawnArea)>,
    creatures: Vec<BufferedCreature>,
    copy_pos: Option<Position>,
}

impl CopyBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// `CopyBuffer::canPaste`.
    pub fn can_paste(&self) -> bool {
        !self.tiles.is_empty()
    }

    /// `CopyBuffer::GetTileCount`.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// Where `paste(to)` lands its tiles (valid positions only,
    /// in buffer order): the pasted entities keep their copied
    /// selected flags in the original, so these become the
    /// selection the paste press then drags.
    pub fn pasted_positions(&self, to: Position) -> Vec<Position> {
        let Some(copy_pos) = self.copy_pos else {
            return Vec::new();
        };
        self.tiles
            .keys()
            .map(|position| *position - copy_pos + to)
            .filter(|position| position.is_valid())
            .collect()
    }

    /// `CopyBuffer::getPosition`: the upper-left corner (minimum x
    /// and y over the copied tiles, on the floor copy/cut ran on).
    pub fn get_position(&self) -> Option<Position> {
        self.copy_pos
    }

    /// `CopyBuffer::clear`.
    pub fn clear(&mut self) {
        self.tiles.clear();
        self.spawns.clear();
        self.creatures.clear();
        self.copy_pos = None;
    }

    /// The buffered tiles at their original positions (the paste
    /// preview's secondary map).
    pub fn tiles(&self) -> impl Iterator<Item = (Position, &Tile)> {
        self.tiles.iter().map(|(position, tile)| (*position, tile))
    }

    /// `CopyBuffer::copy`: replaces the buffer with the selected
    /// tiles' selected contents. `None` (buffer untouched) when
    /// nothing is selected — the GUI reports "No tiles to copy."
    /// then.
    pub fn copy(
        &mut self,
        map: &Map,
        selection: &Selection,
        floor: i32,
        database: Option<&ItemDatabase>,
    ) -> Option<CopyOutcome> {
        if selection.is_empty() {
            return None;
        }
        self.clear();
        let mut outcome = CopyOutcome::default();
        let mut copy_pos = Position::new(0xFFFF, 0xFFFF, floor);
        for position in selection.iter() {
            // A creature/spawn-only selection may sit on a position
            // with no tile; the original always has the tile object,
            // so buffer an empty tile to keep the corner honest.
            let snapshot = selection
                .selected_snapshot(map, position)
                .unwrap_or_default();
            outcome.tiles += 1;
            outcome.items += item_count(&snapshot);
            copy_pos.x = copy_pos.x.min(position.x);
            copy_pos.y = copy_pos.y.min(position.y);
            // `addItem` order; house id / flags ride along when
            // the ground was selected (the snapshot carries them
            // exactly then), whatever the rebuild made of it.
            let (mut buffered, _) = rebuild_snapshot(&snapshot, database);
            buffered.house_id = snapshot.house_id;
            buffered.flags = snapshot.flags;
            self.tiles.insert(position, buffered);
        }
        self.creatures = selected_creatures(map, selection);
        outcome.monsters = self.creatures.iter().filter(|c| !c.npc).count();
        self.spawns = selected_spawns(map, selection)
            .into_iter()
            .map(|(npc, _, spawn)| (npc, spawn))
            .collect();
        self.copy_pos = Some(copy_pos);
        Some(outcome)
    }

    /// `CopyBuffer::cut`: like copy, then removes the selected
    /// contents as one `ACTION_CUT_TILES` batch; with automagic
    /// the 3x3 neighbourhood is re-borderized in the same batch.
    pub fn cut(
        &mut self,
        map: &mut Map,
        selection: &Selection,
        floor: i32,
        automagic: bool,
        database: Option<&ItemDatabase>,
        reborder: &mut Reborder<'_>,
    ) -> Option<(CopyOutcome, Action)> {
        let outcome = self.copy(map, selection, floor, database)?;
        let positions: Vec<Position> = self.tiles.keys().copied().collect();
        let mut builder = ActionBuilder::new("Cut").with_kind(ActionKind::CutTiles);
        builder.record_map_lists(map);
        for &position in &positions {
            let entities = resolved_entities(map, selection, position);
            if entities.iter().any(|entity| entity.is_item()) {
                remove_selected_items(builder.tile_mut(map, position), &entities, true);
            }
        }
        remove_selected_creatures(map, selection);
        if automagic {
            reborder(&mut builder, map, &neighbourhood(&positions));
        }
        Some((outcome, builder.finish(map)))
    }

    /// `CopyBuffer::paste`: places the buffer with its upper-left
    /// corner at `to`. With merge paste (or a buffered tile without
    /// ground) the destination tile is merged into (`Tile::merge`:
    /// PZ OR-ed, house id taken over, ground replaced, items
    /// appended); otherwise the buffered tile replaces the
    /// destination whole. Tiles landing outside the valid map area
    /// are skipped. `borderize` (automagic + `BORDERIZE_PASTE`)
    /// re-borders the pasted tiles and their existing neighbours
    /// in the same `ACTION_PASTE_TILES` batch. Copied spawns and
    /// creatures land offset by the same delta.
    pub fn paste(
        &self,
        map: &mut Map,
        to: Position,
        merge_paste: bool,
        database: Option<&ItemDatabase>,
        borderize: Option<&mut Reborder<'_>>,
    ) -> Action {
        let mut builder = ActionBuilder::new("Paste").with_kind(ActionKind::PasteTiles);
        let Some(copy_pos) = self.copy_pos else {
            return builder.finish(map);
        };
        builder.record_map_lists(map);
        let mut pasted: Vec<Position> = Vec::new();
        for (position, buffer_tile) in &self.tiles {
            let pos = *position - copy_pos + to;
            if !pos.is_valid() {
                continue;
            }
            if merge_paste || buffer_tile.ground.is_none() {
                let dest = builder.tile_mut(map, pos);
                merge_tile(dest, buffer_tile, database);
            } else {
                *builder.tile_mut(map, pos) = buffer_tile.clone();
            }
            pasted.push(pos);
        }
        let delta = to - copy_pos;
        for (npc, spawn) in &self.spawns {
            let center = spawn.center + delta;
            if center.is_valid() {
                let list = if *npc {
                    &mut map.npc_spawns
                } else {
                    &mut map.monster_spawns
                };
                list.push(SpawnArea {
                    center,
                    radius: spawn.radius,
                    creatures: Vec::new(),
                    ..Default::default()
                });
            }
        }
        for buffered in &self.creatures {
            let dest = buffered.position + delta;
            if !dest.is_valid() {
                continue;
            }
            let want_center = buffered.center + delta;
            let list = if buffered.npc {
                &mut map.npc_spawns
            } else {
                &mut map.monster_spawns
            };
            let mut creature = buffered.creature.clone();
            creature.z = dest.z;
            if let Some(spawn) = list
                .iter_mut()
                .rev()
                .find(|spawn| spawn.center == want_center)
            {
                creature.x = dest.x - spawn.center.x;
                creature.y = dest.y - spawn.center.y;
                spawn.creatures.push(creature);
            } else {
                creature.x = 0;
                creature.y = 0;
                list.push(SpawnArea {
                    center: dest,
                    radius: buffered.radius,
                    creatures: vec![creature],
                    ..Default::default()
                });
            }
        }
        if let Some(reborder) = borderize {
            // Pasted tiles plus their existing neighbours (the
            // original also materialises the neighbour tiles so
            // border pieces can land on empty ground; borderize
            // itself creates those, so only existing ones are
            // listed here).
            let mut positions: Vec<Position> = neighbourhood(&pasted)
                .into_iter()
                .filter(|position| map.tiles.contains_key(position))
                .collect();
            positions.sort();
            positions.dedup();
            reborder(&mut builder, map, &positions);
        }
        builder.finish(map)
    }
}

/// `Tile::merge` for the parts the model carries: PZ is OR-ed in,
/// a buffered house id wins, buffered ground replaces (directly,
/// not through `addItem`), buffered items go through `addItem`
/// (always-on-bottom sinks, a ground-equivalent border replaces
/// the ground just merged in, a ground type becomes the ground).
/// Zones and other flags stay the destination's, as in the
/// original. Returns where each buffered item landed, in stored
/// order (move's selection remap reads it).
fn merge_tile(dest: &mut Tile, other: &Tile, database: Option<&ItemDatabase>) -> Vec<Landed> {
    if other.flags.contains(TileFlags::PROTECTION_ZONE) {
        dest.flags.insert(TileFlags::PROTECTION_ZONE);
    }
    if other.house_id.is_some() {
        dest.house_id = other.house_id;
    }
    if let Some(ground) = &other.ground {
        dest.ground = Some(ground.clone());
    }
    let mut frames = Vec::new();
    for (order, item) in other.items.iter().enumerate() {
        frames.push(item.frame);
        let mut item = item.clone();
        item.frame = i32::MAX - order as i32;
        add_item(dest, item, false, database);
    }
    collect_landed(dest, &frames)
}

/// `Editor::destroySelection`: removes the selected contents as
/// one `ACTION_DELETE_TILES` batch, re-borderizing the 3x3
/// neighbourhood when automagic is on. `None` when nothing is
/// selected ("No selected items to delete.").
pub fn delete_selection(
    map: &mut Map,
    selection: &Selection,
    automagic: bool,
    reborder: &mut Reborder<'_>,
) -> Option<(CopyOutcome, Action)> {
    if selection.is_empty() {
        return None;
    }
    let mut outcome = CopyOutcome::default();
    let mut positions: Vec<Position> = Vec::new();
    for position in selection.iter() {
        outcome.tiles += 1;
        outcome.items += selection.selected_items(map, position).len();
        positions.push(position);
    }
    outcome.monsters = selected_creatures(map, selection)
        .iter()
        .filter(|c| !c.npc)
        .count();
    let mut builder = ActionBuilder::new("Delete").with_kind(ActionKind::DeleteTiles);
    builder.record_map_lists(map);
    for &position in &positions {
        let entities = resolved_entities(map, selection, position);
        if entities.iter().any(|entity| entity.is_item()) && map.tiles.contains_key(&position) {
            remove_selected_items(builder.tile_mut(map, position), &entities, false);
        }
    }
    remove_selected_creatures(map, selection);
    if automagic {
        reborder(&mut builder, map, &neighbourhood(&positions));
    }
    Some((outcome, builder.finish(map)))
}

/// `MapCanvas::RotateSelectedItems` (the 'z' key in selection
/// mode, and the canvas popup's Rotate item): every selected
/// item whose type is roteable (`Item::isRoteable`, a nonzero
/// `rotateTo`) gets its id replaced by `rotate_to(id)`
/// (`Item::doRotate` is a bare `setID`, so attributes and
/// children ride along), as one `ACTION_ROTATE_ITEM` batch.
/// Tiles with no roteable selected item record no change, as
/// in the original; ground counts when selected, whole-tile
/// selections cover every item. `None` with no selection, or
/// when nothing rotated (the original still queues its
/// action then, but the queue drops the empty batch; a
/// self-rotating type likewise records no change here where
/// the original queued an identical tile). No status text —
/// the original sets none.
pub fn rotate_selected_items(
    map: &mut Map,
    selection: &Selection,
    rotate_to: &dyn Fn(u16) -> u16,
) -> Option<Action> {
    if selection.is_empty() {
        return None;
    }
    let mut builder =
        ActionBuilder::new(ActionKind::RotateItem.label()).with_kind(ActionKind::RotateItem);
    for position in selection.iter() {
        let Some(tile) = map.tiles.get(&position) else {
            continue;
        };
        let ground_rotates = selection.is_entity_selected(position, SelectedEntity::Ground)
            && tile
                .ground
                .as_ref()
                .is_some_and(|item| rotate_to(item.id) != 0);
        let item_rotates: Vec<bool> = tile
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                selection.is_entity_selected(position, SelectedEntity::Item(index))
                    && rotate_to(item.id) != 0
            })
            .collect();
        if !ground_rotates && !item_rotates.iter().any(|rotates| *rotates) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if ground_rotates {
            if let Some(ground) = &mut tile.ground {
                ground.id = rotate_to(ground.id);
            }
        }
        for (item, rotates) in tile.items.iter_mut().zip(item_rotates) {
            if rotates {
                item.id = rotate_to(item.id);
            }
        }
    }
    let action = builder.finish(map);
    (!action.is_empty()).then_some(action)
}

/// Settings `Editor::moveSelection` reads: `MERGE_MOVE`,
/// automagic + `BORDERIZE_DRAG`, and `BORDERIZE_DRAG_THRESHOLD`
/// (borderizing is skipped once the selection reaches it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveOptions {
    pub merge_move: bool,
    pub create_borders: bool,
    pub drag_threshold: i32,
}

impl Default for MoveOptions {
    /// The shipped settings defaults (merge off, borderize drag
    /// on, threshold 6000).
    fn default() -> Self {
        Self {
            merge_move: false,
            create_borders: true,
            drag_threshold: 6000,
        }
    }
}

/// `Editor::moveSelection`: moves the selected contents by `delta`
/// (destination minus source; the original takes the negated
/// offset, `drag_start - release`) as one `ACTION_MOVE` batch,
/// and the selection follows what landed. With merge move (or a
/// groundless snapshot) the destination is merged into
/// (`Tile::merge`, as paste); otherwise the moved tile replaces
/// it whole. Tiles landing outside the valid map area are
/// dropped. With borderize drag under the threshold, the
/// unselected neighbourhood of the vacated tiles is
/// re-borderized before the moved tiles land, and the
/// destination neighbourhood (plus destination tiles touching an
/// unselected neighbour) after, as the original's two passes.
/// `None` when nothing is selected or `delta` is zero.
pub fn move_selection(
    map: &mut Map,
    selection: &mut Selection,
    delta: Position,
    options: MoveOptions,
    database: Option<&ItemDatabase>,
    reborder: &mut MoveReborder<'_>,
) -> Option<Action> {
    if selection.is_empty() || delta == Position::new(0, 0, 0) {
        return None;
    }
    // Storage snapshot first, so a move overlapping its own
    // selection does not clobber tiles still to move. The storage
    // tile is rebuilt through `addItem` like the original's, and
    // house id / map flags transfer only when the rebuilt tile
    // ended up with a ground (`if (storage_tile->ground)`) — a
    // selected border piece's ground equivalent counts, a selected
    // ground of non-ground type does not, unlike copy/cut.
    struct StorageTile {
        position: Position,
        tile: Tile,
        entities: Vec<SelectedEntity>,
        whole: bool,
        landed: Vec<Landed>,
    }
    let storage: Vec<StorageTile> = selection
        .iter()
        .map(|position| {
            let snapshot = selection
                .selected_snapshot(map, position)
                .unwrap_or_default();
            let (mut tile, landed) = rebuild_snapshot(&snapshot, database);
            if tile.ground.is_some() {
                if let Some(source) = map.tiles.get(&position) {
                    tile.house_id = source.house_id;
                    tile.flags = source.flags;
                }
            }
            StorageTile {
                position,
                tile,
                entities: resolved_entities(map, selection, position),
                whole: selection.is_whole_tile(position),
                landed,
            }
        })
        .collect();
    let sources: Vec<Position> = storage.iter().map(|entry| entry.position).collect();
    let creatures = selected_creatures(map, selection);
    let spawns = selected_spawns(map, selection);
    let borderize = options.create_borders
        && (options.drag_threshold < 0 || selection.len() < options.drag_threshold as usize);
    // The original's `borderize` flag: set only when a storage
    // tile ended up with a ground (house/flags transfer point).
    let ground_moved = storage.iter().any(|entry| entry.tile.ground.is_some());

    let mut builder = ActionBuilder::new("Move").with_kind(ActionKind::Move);
    builder.record_map_lists(map);
    // The selection follows the move; snapshot it so undoing the
    // batch puts it back where it was.
    builder.record_selection(selection);
    for entry in &storage {
        let (position, tile, entities) = (&entry.position, &entry.tile, &entry.entities);
        if entities.iter().any(|entity| entity.is_item()) && map.tiles.contains_key(position) {
            let dest = builder.tile_mut(map, *position);
            // House/flags leave the source exactly when they
            // transferred to the storage tile (ground present
            // after the rebuild), not merely when the ground
            // entity was selected.
            remove_selected_items(dest, entities, false);
            if tile.ground.is_some() {
                dest.house_id = None;
                dest.flags = TileFlags::NONE;
            }
        }
    }
    remove_selected_creatures(map, selection);
    if borderize {
        // First pass: existing unselected neighbours of the
        // vacated tiles (the vacated tiles themselves are still
        // "selected" at this point in the original).
        let positions: Vec<Position> = neighbourhood(&sources)
            .into_iter()
            .filter(|position| !selection.contains(*position) && map.tiles.contains_key(position))
            .collect();
        reborder(&mut builder, map, &positions, ground_moved, false);
    }

    // Land spawns and creatures first so the rebuilt selection can
    // name their new indices.
    let mut landed_creatures: Vec<(Position, SelectedEntity)> = Vec::new();
    let mut landed_spawns: Vec<(Position, SelectedEntity)> = Vec::new();
    for (npc, _, spawn) in &spawns {
        let center = spawn.center + delta;
        if !center.is_valid() {
            continue;
        }
        let list = if *npc {
            &mut map.npc_spawns
        } else {
            &mut map.monster_spawns
        };
        list.push(SpawnArea {
            center,
            radius: spawn.radius,
            creatures: Vec::new(),
            ..Default::default()
        });
        let area = list.len() - 1;
        landed_spawns.push((
            center,
            if *npc {
                SelectedEntity::NpcSpawn(area)
            } else {
                SelectedEntity::MonsterSpawn(area)
            },
        ));
    }
    for buffered in &creatures {
        let dest = buffered.position + delta;
        if !dest.is_valid() {
            continue;
        }
        let want_center = buffered.center + delta;
        let list = if buffered.npc {
            &mut map.npc_spawns
        } else {
            &mut map.monster_spawns
        };
        let mut creature = buffered.creature.clone();
        creature.z = dest.z;
        let (area, index) = if let Some((area, spawn)) = list
            .iter_mut()
            .enumerate()
            .rev()
            .find(|(_, spawn)| spawn.center == want_center)
        {
            creature.x = dest.x - spawn.center.x;
            creature.y = dest.y - spawn.center.y;
            spawn.creatures.push(creature);
            (area, spawn.creatures.len() - 1)
        } else {
            creature.x = 0;
            creature.y = 0;
            list.push(SpawnArea {
                center: dest,
                radius: buffered.radius,
                creatures: vec![creature],
                ..Default::default()
            });
            (list.len() - 1, 0)
        };
        landed_creatures.push((
            dest,
            if buffered.npc {
                SelectedEntity::Npc {
                    area,
                    creature: index,
                }
            } else {
                SelectedEntity::Monster {
                    area,
                    creature: index,
                }
            },
        ));
    }

    let mut landed: Vec<Position> = Vec::new();
    let mut new_selection = Selection::new();
    for entry in &storage {
        let (position, tile, entities, whole, storage_landed) = (
            &entry.position,
            &entry.tile,
            &entry.entities,
            &entry.whole,
            &entry.landed,
        );
        let dest = *position + delta;
        if !dest.is_valid() {
            continue;
        }
        let merge = options.merge_move || tile.ground.is_none();
        // Where the selected items ended up, in ground-then-items
        // order: the storage rebuild's landing spots for a
        // replace; for a merge, each selected item follows its
        // storage spot through the merge (storage ground stays
        // ground — merge assigns it directly — a storage item
        // takes its `addItem` spot in the destination).
        let landed_items: Vec<Landed> = if merge {
            let merged = merge_tile(builder.tile_mut(map, dest), tile, database);
            storage_landed
                .iter()
                .map(|spot| match spot {
                    None => None,
                    Some(None) => Some(None),
                    Some(Some(index)) => merged.get(*index).copied().unwrap_or(None),
                })
                .collect()
        } else {
            *builder.tile_mut(map, dest) = tile.clone();
            storage_landed.clone()
        };
        landed.push(dest);
        if *whole {
            new_selection.insert(dest);
        } else {
            // Remap the selected ground/items (in that order, as
            // `getSelectedItems` lists them) onto their landing
            // spots; an item that became the ground selects as
            // the ground.
            let mut order = 0;
            let mut remap = |new_selection: &mut Selection| {
                match landed_items.get(order) {
                    Some(Some(None)) => new_selection.add_entity(dest, SelectedEntity::Ground),
                    Some(Some(Some(index))) => {
                        new_selection.add_entity(dest, SelectedEntity::Item(*index))
                    }
                    // Gone (replaced by a later ground): selects
                    // nothing, as its selected flag died with it.
                    _ => {}
                }
                order += 1;
            };
            if entities.contains(&SelectedEntity::Ground) {
                remap(&mut new_selection);
            }
            let mut item_entities: Vec<usize> = entities
                .iter()
                .filter_map(|entity| match entity {
                    SelectedEntity::Item(index) => Some(*index),
                    _ => None,
                })
                .collect();
            item_entities.sort_unstable();
            for _ in item_entities {
                remap(&mut new_selection);
            }
        }
    }
    for (position, entity) in landed_spawns.into_iter().chain(landed_creatures) {
        if !new_selection.is_whole_tile(position) {
            new_selection.add_entity(position, entity);
        }
    }

    if borderize && !landed.is_empty() {
        // Second pass: existing unselected neighbours of the
        // landed tiles, plus landed tiles that touch one (the
        // original's `add_me`); the pass itself skips tiles
        // without a ground brush (see `MoveReborder`).
        let landed_set: BTreeSet<Position> = landed.iter().copied().collect();
        let mut positions: Vec<Position> = neighbourhood(&landed)
            .into_iter()
            .filter(|position| !landed_set.contains(position) && map.tiles.contains_key(position))
            .collect();
        for &position in &landed {
            let touches_unselected = (-1..=1).any(|dy| {
                (-1..=1).any(|dx| {
                    let neighbour = Position::new(position.x + dx, position.y + dy, position.z);
                    !landed_set.contains(&neighbour) && map.tiles.contains_key(&neighbour)
                })
            });
            if touches_unselected {
                positions.push(position);
            }
        }
        positions.sort();
        positions.dedup();
        reborder(&mut builder, map, &positions, ground_moved, true);
    }

    *selection = new_selection;
    Some(builder.finish_with_selection(map, selection))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{History, SelectionVisibility};
    use rme_core::{Item, SpawnArea, SpawnedCreature};

    fn pos(x: i32, y: i32) -> Position {
        Position::new(x, y, 7)
    }

    fn map_with_tiles() -> Map {
        let mut map = Map::default();
        let mut a = Tile {
            ground: Some(Item::new(4526)),
            ..Tile::default()
        };
        a.items.push(Item::new(1988));
        a.flags.insert(TileFlags::PROTECTION_ZONE);
        a.house_id = Some(3);
        map.tiles.insert(pos(100, 100), a);
        let b = Tile {
            ground: Some(Item::new(103)),
            ..Tile::default()
        };
        map.tiles.insert(pos(102, 101), b);
        map
    }

    fn selection_of(positions: &[Position]) -> Selection {
        let mut selection = Selection::new();
        for &position in positions {
            selection.insert(position);
        }
        selection
    }

    #[test]
    fn copy_paste_replace_and_corner() {
        let mut map = map_with_tiles();
        let selection = selection_of(&[pos(100, 100), pos(102, 101)]);
        let mut buffer = CopyBuffer::new();
        assert!(!buffer.can_paste());
        // Empty selection: buffer untouched.
        assert_eq!(buffer.copy(&map, &Selection::new(), 7, None), None);

        let outcome = buffer.copy(&map, &selection, 7, None).expect("copied");
        // Items count ground + items, as getSelectedItems does.
        assert_eq!(
            outcome,
            CopyOutcome {
                tiles: 2,
                items: 3,
                monsters: 0
            }
        );
        assert_eq!(buffer.tile_count(), 2);
        assert!(buffer.can_paste());
        // Upper-left corner: min x and min y independently.
        assert_eq!(buffer.get_position(), Some(pos(100, 100)));

        // Paste replaces destination tiles whole (merge off, ground
        // present), offset from the corner.
        map.tiles.insert(
            pos(200, 200),
            Tile {
                ground: Some(Item::new(999)),
                items: vec![Item::new(111)],
                ..Tile::default()
            },
        );
        let mut history = History::new();
        let action = buffer.paste(&mut map, pos(200, 200), false, None, None);
        assert_eq!(action.kind, ActionKind::PasteTiles);
        history.push(action);
        let pasted = map.get_tile(pos(200, 200)).expect("pasted");
        assert_eq!(pasted.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(pasted.items.len(), 1, "destination item replaced");
        assert_eq!(pasted.house_id, Some(3));
        assert_eq!(
            map.get_tile(pos(202, 201))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(103)
        );
        // Undo restores the destination.
        assert!(history.undo(&mut map).is_some());
        assert_eq!(
            map.get_tile(pos(200, 200))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(999)
        );
        assert!(map.get_tile(pos(202, 201)).is_none());
    }

    #[test]
    fn paste_merge_and_groundless_and_invalid() {
        let mut map = map_with_tiles();
        // Groundless buffered tile merges even with merge paste off.
        let mut buffer = CopyBuffer::new();
        let selection = selection_of(&[pos(100, 100)]);
        buffer.copy(&map, &selection, 7, None);
        buffer.tiles.get_mut(&pos(100, 100)).expect("tile").ground = None;

        map.tiles.insert(
            pos(200, 200),
            Tile {
                ground: Some(Item::new(999)),
                items: vec![Item::new(111)],
                ..Tile::default()
            },
        );
        buffer.paste(&mut map, pos(200, 200), false, None, None);
        let merged = map.get_tile(pos(200, 200)).expect("merged");
        assert_eq!(merged.ground.as_ref().map(|g| g.id), Some(999));
        assert_eq!(
            merged.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            [111, 1988]
        );
        assert!(merged.flags.contains(TileFlags::PROTECTION_ZONE));
        assert_eq!(merged.house_id, Some(3));

        // Merge paste with ground: ground replaced, items appended.
        let mut buffer = CopyBuffer::new();
        buffer.copy(&map, &selection, 7, None);
        buffer.paste(&mut map, pos(200, 200), true, None, None);
        let merged = map.get_tile(pos(200, 200)).expect("merged");
        assert_eq!(merged.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(merged.items.len(), 3);

        // Pasting partly off the map skips invalid positions
        // (x > 65000) instead of failing.
        let action = buffer.paste(&mut map, Position::new(65_001, 200, 7), false, None, None);
        assert!(action.is_empty());
        // Empty buffer pastes nothing.
        let action = CopyBuffer::new().paste(&mut map, pos(300, 300), false, None, None);
        assert!(action.is_empty());
    }

    #[test]
    fn cut_delete_and_reborder_neighbourhood() {
        let mut map = map_with_tiles();
        let selection = selection_of(&[pos(100, 100), pos(102, 101)]);
        let mut rebordered: Vec<Position> = Vec::new();
        let mut reborder =
            |_builder: &mut ActionBuilder, _map: &mut Map, positions: &[Position]| {
                rebordered = positions.to_vec();
            };
        let mut buffer = CopyBuffer::new();
        let (outcome, action) = buffer
            .cut(&mut map, &selection, 7, true, None, &mut reborder)
            .expect("cut");
        assert_eq!(outcome.tiles, 2);
        assert_eq!(action.kind, ActionKind::CutTiles);
        assert!(buffer.can_paste());
        // Tiles cleared in place, one undo restores them.
        assert!(map.get_tile(pos(100, 100)).expect("tile").is_empty());
        let mut history = History::new();
        history.push(action);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(
            map.get_tile(pos(100, 100))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(4526)
        );
        // Reborder set: deduplicated 3x3 around both tiles.
        assert_eq!(rebordered.len(), 18 - 2);
        assert!(rebordered.contains(&pos(99, 99)));
        assert!(rebordered.contains(&pos(103, 102)));

        // Delete without automagic: no reborder call.
        let called = std::cell::Cell::new(false);
        let mut reborder = |_b: &mut ActionBuilder, _m: &mut Map, _p: &[Position]| called.set(true);
        let (outcome, action) =
            delete_selection(&mut map, &selection, false, &mut reborder).expect("deleted");
        assert!(!called.get());
        assert_eq!(outcome.items, 3);
        assert_eq!(action.kind, ActionKind::DeleteTiles);
        assert!(map.get_tile(pos(102, 101)).expect("tile").is_empty());
        // Empty selection deletes nothing.
        assert!(delete_selection(&mut map, &Selection::new(), true, &mut reborder).is_none());
    }

    #[test]
    fn paste_borderize_covers_existing_neighbours() {
        let mut map = map_with_tiles();
        let selection = selection_of(&[pos(100, 100)]);
        let mut buffer = CopyBuffer::new();
        buffer.copy(&map, &selection, 7, None);
        map.tiles.insert(pos(201, 200), Tile::default());
        let mut rebordered: Vec<Position> = Vec::new();
        let mut reborder = |_b: &mut ActionBuilder, _m: &mut Map, positions: &[Position]| {
            rebordered = positions.to_vec();
        };
        buffer.paste(&mut map, pos(200, 200), false, None, Some(&mut reborder));
        // Pasted tile + the one existing neighbour; empty neighbour
        // positions are left for borderize to materialise.
        assert_eq!(rebordered, [pos(200, 200), pos(201, 200)]);
    }

    #[test]
    fn rotate_selected_items_rotates_only_selected_roteables() {
        // 100 <-> 101 rotate into each other, 200 is not
        // roteable (rotateTo 0), everything else unknown.
        let rotate_to = |id: u16| match id {
            100 => 101,
            101 => 100,
            _ => 0,
        };
        let mut map = Map::default();
        let a = pos(100, 100);
        let b = pos(101, 100);
        let c = pos(102, 100);
        map.tiles.insert(
            a,
            Tile {
                ground: Some(Item::new(100)),
                items: vec![Item::new(200), Item::new(101)],
                ..Tile::default()
            },
        );
        map.tiles.insert(
            b,
            Tile {
                ground: Some(Item::new(200)),
                items: vec![Item::new(100)],
                ..Tile::default()
            },
        );
        map.tiles.insert(
            c,
            Tile {
                items: vec![Item::new(100)],
                ..Tile::default()
            },
        );

        // No selection, and a selection with nothing roteable,
        // both record nothing.
        assert!(rotate_selected_items(&mut map, &Selection::new(), &rotate_to).is_none());
        let mut selection = Selection::new();
        selection.add_entity(b, SelectedEntity::Ground);
        assert!(rotate_selected_items(&mut map, &selection, &rotate_to).is_none());

        // Whole tile a (ground and items) plus only the item
        // on b; c is unselected and keeps its id. One
        // Rotate Item batch, undoable.
        let mut selection = selection_of(&[a]);
        selection.add_entity(b, SelectedEntity::Item(0));
        let action = rotate_selected_items(&mut map, &selection, &rotate_to)
            .expect("roteable items selected");
        assert_eq!(action.kind, ActionKind::RotateItem);
        assert_eq!(action.label, "Rotate Item");
        assert_eq!(action.changes.len(), 2);
        assert_eq!(map.tiles[&a].ground.as_ref().map(|item| item.id), Some(101));
        assert_eq!(
            map.tiles[&a]
                .items
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            [200, 100]
        );
        assert_eq!(map.tiles[&b].items[0].id, 101);
        assert_eq!(map.tiles[&c].items[0].id, 100);

        let mut history = History::new();
        history.push(action);
        assert_eq!(history.undo(&mut map), Some("Rotate Item"));
        assert_eq!(map.tiles[&a].ground.as_ref().map(|item| item.id), Some(100));
        assert_eq!(map.tiles[&b].items[0].id, 100);
        assert_eq!(history.redo(&mut map), Some("Rotate Item"));
        assert_eq!(map.tiles[&a].ground.as_ref().map(|item| item.id), Some(101));

        // Rotating again swaps back (100 <-> 101), entity
        // selection on a alone leaves its ground and the
        // non-roteable item alone.
        let mut selection = Selection::new();
        selection.add_entity(a, SelectedEntity::Item(1));
        assert!(rotate_selected_items(&mut map, &selection, &rotate_to).is_some());
        assert_eq!(map.tiles[&a].items[1].id, 101);
        assert_eq!(map.tiles[&a].ground.as_ref().map(|item| item.id), Some(101));
    }

    #[test]
    fn move_selection_replaces_merges_and_selection_follows() {
        let mut map = map_with_tiles();
        // Destination occupied: replace move overwrites it whole.
        map.tiles.insert(
            pos(110, 100),
            Tile {
                ground: Some(Item::new(999)),
                items: vec![Item::new(111)],
                ..Tile::default()
            },
        );
        let mut selection = selection_of(&[pos(100, 100), pos(102, 101)]);
        let mut reborder =
            |_b: &mut ActionBuilder, _m: &mut Map, _p: &[Position], _b2: bool, _s: bool| {};
        let options = MoveOptions {
            create_borders: false,
            ..MoveOptions::default()
        };
        let action = move_selection(
            &mut map,
            &mut selection,
            Position::new(10, 0, 0),
            options,
            None,
            &mut reborder,
        )
        .expect("moved");
        assert_eq!(action.kind, ActionKind::Move);
        assert_eq!(action.label, "Move");
        // Sources cleared in place, destinations replaced, the
        // selection now sits on the landed tiles.
        assert!(map.get_tile(pos(100, 100)).expect("tile").is_empty());
        let landed = map.get_tile(pos(110, 100)).expect("landed");
        assert_eq!(landed.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(landed.items.len(), 1, "destination item replaced");
        assert_eq!(landed.house_id, Some(3));
        assert_eq!(
            selection.iter().collect::<Vec<_>>(),
            [pos(110, 100), pos(112, 101)]
        );
        // One undo restores both ends and the overwritten tile.
        let mut history = History::new();
        history.push(action);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(
            map.get_tile(pos(100, 100))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(4526)
        );
        assert_eq!(
            map.get_tile(pos(110, 100))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(999)
        );

        // Merge move appends into the destination instead, and a
        // floor delta moves between floors.
        let mut selection = selection_of(&[pos(100, 100)]);
        move_selection(
            &mut map,
            &mut selection,
            Position::new(10, 0, -1),
            MoveOptions {
                merge_move: true,
                create_borders: false,
                ..MoveOptions::default()
            },
            None,
            &mut reborder,
        )
        .expect("merged");
        let merged = map.get_tile(Position::new(110, 100, 6)).expect("merged");
        assert_eq!(merged.ground.as_ref().map(|g| g.id), Some(4526));
        assert!(merged.flags.contains(TileFlags::PROTECTION_ZONE));
        assert_eq!(
            selection.iter().collect::<Vec<_>>(),
            [Position::new(110, 100, 6)]
        );

        // Zero delta and empty selection move nothing.
        assert!(move_selection(
            &mut map,
            &mut selection,
            Position::new(0, 0, 0),
            options,
            None,
            &mut reborder
        )
        .is_none());
        assert!(move_selection(
            &mut map,
            &mut Selection::new(),
            Position::new(1, 0, 0),
            options,
            None,
            &mut reborder
        )
        .is_none());
    }

    #[test]
    fn move_selection_overlap_invalid_and_borderize_passes() {
        // Overlapping move: shifting a 2-tile selection by one
        // must not lose the tile that lands on its neighbour.
        let mut map = Map::default();
        for (x, id) in [(100, 4526), (101, 103)] {
            map.tiles.insert(
                pos(x, 100),
                Tile {
                    ground: Some(Item::new(id)),
                    ..Tile::default()
                },
            );
        }
        // Unselected neighbours around source and destination.
        map.tiles.insert(pos(99, 100), Tile::default());
        map.tiles.insert(pos(103, 100), Tile::default());
        let mut selection = selection_of(&[pos(100, 100), pos(101, 100)]);
        let mut passes: Vec<(Vec<Position>, bool, bool)> = Vec::new();
        let mut reborder = |_b: &mut ActionBuilder,
                            _m: &mut Map,
                            positions: &[Position],
                            borderize: bool,
                            second: bool| {
            passes.push((positions.to_vec(), borderize, second));
        };
        move_selection(
            &mut map,
            &mut selection,
            Position::new(1, 0, 0),
            MoveOptions::default(),
            None,
            &mut reborder,
        )
        .expect("moved");
        assert!(map.get_tile(pos(100, 100)).expect("tile").is_empty());
        assert_eq!(
            map.get_tile(pos(101, 100))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(4526)
        );
        assert_eq!(
            map.get_tile(pos(102, 100))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(103)
        );
        // Two borderize passes: vacated neighbourhood first
        // (unselected existing only: 99,100), then destination
        // neighbourhood plus landed tiles touching it.
        assert_eq!(passes.len(), 2);
        assert_eq!(passes[0].0, [pos(99, 100)]);
        // Ground moved, so borderize is on; first then second pass.
        assert_eq!((passes[0].1, passes[0].2), (true, false));
        assert_eq!((passes[1].1, passes[1].2), (true, true));
        assert!(passes[1].0.contains(&pos(103, 100)));
        assert!(
            passes[1].0.contains(&pos(102, 100)),
            "landed tile touching neighbour"
        );
        assert!(!passes[1].0.contains(&pos(99, 100)));

        // At the drag threshold borderizing is skipped entirely
        // (selection.size() < threshold in the original).
        let mut selection = selection_of(&[pos(101, 100), pos(102, 100)]);
        let mut passes: Vec<Vec<Position>> = Vec::new();
        let mut reborder = |_b: &mut ActionBuilder,
                            _m: &mut Map,
                            positions: &[Position],
                            _borderize: bool,
                            _second: bool| {
            passes.push(positions.to_vec());
        };
        move_selection(
            &mut map,
            &mut selection,
            Position::new(0, 5, 0),
            MoveOptions {
                drag_threshold: 2,
                ..MoveOptions::default()
            },
            None,
            &mut reborder,
        )
        .expect("moved");
        assert!(passes.is_empty());

        // Landing off the map drops the tile and its selection.
        let mut selection = selection_of(&[pos(101, 105)]);
        let mut reborder =
            |_b: &mut ActionBuilder, _m: &mut Map, _p: &[Position], _b2: bool, _s: bool| {};
        move_selection(
            &mut map,
            &mut selection,
            Position::new(65_000, 0, 0),
            MoveOptions {
                create_borders: false,
                ..MoveOptions::default()
            },
            None,
            &mut reborder,
        )
        .expect("moved");
        assert!(selection.is_empty());
        assert!(map.get_tile(pos(101, 105)).expect("tile").is_empty());
    }
    fn creature(name: &str, x: i32, y: i32) -> SpawnedCreature {
        SpawnedCreature {
            name: name.to_owned(),
            x,
            y,
            z: 7,
            spawn_time: 60,
            direction: None,
            weight: None,
            ..SpawnedCreature::default()
        }
    }

    #[test]
    fn entity_selection_top_priority_and_toggle() {
        let mut map = map_with_tiles();
        map.monster_spawns.push(SpawnArea {
            center: pos(100, 100),
            radius: 3,
            creatures: vec![creature("Rat", 0, 0), creature("Orc", 1, 0)],
            ..Default::default()
        });
        map.npc_spawns.push(SpawnArea {
            center: pos(102, 101),
            radius: 2,
            creatures: vec![creature("Cipfried", 0, 0)],
            ..Default::default()
        });
        let vis = SelectionVisibility::default();
        // Spawn centre wins over monster and item; metaitem top
        // item is skipped for the one below.
        assert_eq!(
            Selection::top_entity_at(&map, pos(100, 100), vis, &[]),
            Some(SelectedEntity::MonsterSpawn(0))
        );
        assert_eq!(
            Selection::top_entity_at(
                &map,
                pos(100, 100),
                SelectionVisibility {
                    show_spawns_monster: false,
                    ..vis
                },
                &[]
            ),
            Some(SelectedEntity::Monster {
                area: 0,
                creature: 0
            })
        );
        assert_eq!(
            Selection::top_entity_at(
                &map,
                pos(100, 100),
                SelectionVisibility {
                    show_spawns_monster: false,
                    show_monsters: false,
                    show_spawns_npc: false,
                    show_npcs: false,
                },
                &[1988]
            ),
            Some(SelectedEntity::Ground)
        );
        assert_eq!(
            Selection::top_entity_at(&map, pos(102, 101), vis, &[]),
            Some(SelectedEntity::NpcSpawn(0))
        );
        assert_eq!(
            Selection::top_entity_at(&map, pos(500, 500), vis, &[]),
            None
        );

        // Ctrl-toggle on a whole tile expands, then drops one.
        let mut selection = selection_of(&[pos(100, 100)]);
        assert!(!selection.toggle_entity(&map, pos(100, 100), SelectedEntity::Item(0)));
        assert!(selection.contains(pos(100, 100)));
        assert!(!selection.is_whole_tile(pos(100, 100)));
        assert!(selection.is_entity_selected(pos(100, 100), SelectedEntity::Ground));
        assert_eq!(selection.selected_items(&map, pos(100, 100)).len(), 1);
        // Toggling the rest off empties the tile selection.
        for entity in [
            SelectedEntity::Ground,
            SelectedEntity::MonsterSpawn(0),
            SelectedEntity::Monster {
                area: 0,
                creature: 0,
            },
        ] {
            assert!(!selection.toggle_entity(&map, pos(100, 100), entity));
        }
        assert!(selection.is_empty());
        assert_eq!(selection.min_position(), None);
    }

    #[test]
    fn partial_copy_cut_delete_move_items_and_creatures() {
        let mut map = map_with_tiles();
        map.tiles
            .get_mut(&pos(100, 100))
            .expect("tile")
            .items
            .push(Item::new(2000));
        map.monster_spawns.push(SpawnArea {
            center: pos(100, 100),
            radius: 3,
            creatures: vec![creature("Rat", 0, 0), creature("Orc", 2, 0)],
            ..Default::default()
        });
        // Select only the second item and the Rat.
        let mut selection = Selection::new();
        selection.add_entity(pos(100, 100), SelectedEntity::Item(1));
        selection.add_entity(
            pos(100, 100),
            SelectedEntity::Monster {
                area: 0,
                creature: 0,
            },
        );
        let mut buffer = CopyBuffer::new();
        let outcome = buffer.copy(&map, &selection, 7, None).expect("copied");
        assert_eq!(
            outcome,
            CopyOutcome {
                tiles: 1,
                items: 1,
                monsters: 1
            }
        );
        let buffered = buffer.tiles().next().expect("buffered").1;
        assert!(buffered.ground.is_none(), "ground not selected");
        assert_eq!(buffered.items[0].id, 2000);
        // Paste: item merges, Rat gets a fresh area at destination.
        let action = buffer.paste(&mut map, pos(200, 200), false, None, None);
        assert_eq!(
            map.get_tile(pos(200, 200)).expect("pasted").items[0].id,
            2000
        );
        assert_eq!(map.monster_spawns.len(), 2);
        assert_eq!(map.monster_spawns[1].center, pos(200, 200));
        assert_eq!(map.monster_spawns[1].creatures[0].name, "Rat");
        let mut history = History::new();
        history.push(action);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(map.monster_spawns.len(), 1);

        // Delete removes only the selected item/creature; ground,
        // other item, house and flags stay.
        let mut reborder = |_b: &mut ActionBuilder, _m: &mut Map, _p: &[Position]| {};
        let (outcome, action) =
            delete_selection(&mut map, &selection, false, &mut reborder).expect("deleted");
        assert_eq!(outcome.items, 1);
        assert_eq!(outcome.monsters, 1);
        let tile = map.get_tile(pos(100, 100)).expect("tile");
        assert_eq!(tile.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(tile.items.iter().map(|i| i.id).collect::<Vec<_>>(), [1988]);
        assert_eq!(tile.house_id, Some(3));
        assert_eq!(map.monster_spawns[0].creatures[0].name, "Orc");
        history.push(action);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(map.monster_spawns[0].creatures.len(), 2);

        // Move the ground only: house/flags travel with it, the
        // items stay, selection follows as a ground entity.
        let mut move_reborder =
            |_b: &mut ActionBuilder, _m: &mut Map, _p: &[Position], _g: bool, _s: bool| {};
        let mut selection = Selection::new();
        selection.add_entity(pos(100, 100), SelectedEntity::Ground);
        let action = move_selection(
            &mut map,
            &mut selection,
            Position::new(10, 0, 0),
            MoveOptions {
                create_borders: false,
                ..MoveOptions::default()
            },
            None,
            &mut move_reborder,
        )
        .expect("moved");
        let source = map.get_tile(pos(100, 100)).expect("source");
        assert!(source.ground.is_none());
        assert_eq!(source.house_id, None);
        assert_eq!(source.items.len(), 2);
        let dest = map.get_tile(pos(110, 100)).expect("dest");
        assert_eq!(dest.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(dest.house_id, Some(3));
        assert!(selection.is_entity_selected(pos(110, 100), SelectedEntity::Ground));
        history.push(action);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(
            map.get_tile(pos(100, 100))
                .and_then(|t| t.ground.as_ref())
                .map(|g| g.id),
            Some(4526)
        );
    }

    #[test]
    fn add_item_order_ground_equivalent_and_move_remap() {
        use rme_data::appearances::{Appearance, AppearanceFlags};
        use rme_data::Appearances;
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
            object(
                6299,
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
            object(1988, AppearanceFlags::default()),
        ];
        let mut database = ItemDatabase::from_appearances(&appearances);
        database.get_mut(6299).unwrap().ground_equivalent = 4526;

        // Copy rebuilds through addItem: stored [common, bottom,
        // clip] buffers as [clip, bottom, common]; zones never
        // ride along, house/flags do (ground selected).
        let mut map = Map::default();
        let mut tile = Tile {
            ground: Some(Item::new(103)),
            items: vec![Item::new(1988), Item::new(6299), Item::new(6301)],
            house_id: Some(3),
            ..Tile::default()
        };
        tile.flags.insert(TileFlags::PROTECTION_ZONE);
        tile.zones.insert(9);
        map.tiles.insert(pos(100, 100), tile);
        // The border piece's ground equivalent replaces the
        // copied ground, as addItem does in the original.
        let selection = selection_of(&[pos(100, 100)]);
        let mut buffer = CopyBuffer::new();
        buffer.copy(&map, &selection, 7, Some(&database));
        let buffered = buffer.tiles().next().expect("buffered").1;
        assert_eq!(buffered.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(
            buffered.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            [6301, 6299, 1988]
        );
        assert_eq!(buffered.house_id, Some(3));
        assert!(buffered.zones.is_empty());

        // A groundless whole tile carries no house/flags.
        let mut groundless = Tile {
            items: vec![Item::new(1988)],
            house_id: Some(4),
            ..Tile::default()
        };
        groundless.flags.insert(TileFlags::NO_PVP);
        map.tiles.insert(pos(101, 100), groundless);
        let selection = selection_of(&[pos(101, 100)]);
        buffer.copy(&map, &selection, 7, Some(&database));
        let buffered = buffer.tiles().next().expect("buffered").1;
        assert_eq!(buffered.house_id, None);
        assert!(buffered.flags.is_empty());

        // Selecting only the border piece: copy keeps house/flags
        // behind (ground not selected) even though the buffer
        // gains a ground; move transfers them (storage ground
        // present) and clears them at the source.
        let mut selection = Selection::new();
        selection.add_entity(pos(100, 100), SelectedEntity::Item(1));
        buffer.copy(&map, &selection, 7, Some(&database));
        let buffered = buffer.tiles().next().expect("buffered").1;
        assert_eq!(buffered.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(buffered.house_id, None);

        let mut reborder =
            |_b: &mut ActionBuilder, _m: &mut Map, _p: &[Position], _b2: bool, _s: bool| {};
        move_selection(
            &mut map,
            &mut selection,
            Position::new(10, 0, 0),
            MoveOptions {
                create_borders: false,
                ..MoveOptions::default()
            },
            Some(&database),
            &mut reborder,
        )
        .expect("moved");
        let dest = map.get_tile(pos(110, 100)).expect("dest");
        assert_eq!(dest.ground.as_ref().map(|g| g.id), Some(4526));
        assert_eq!(dest.house_id, Some(3));
        assert!(dest.flags.contains(TileFlags::PROTECTION_ZONE));
        let source = map.get_tile(pos(100, 100)).expect("source");
        assert_eq!(source.house_id, None);
        assert!(source.flags.is_empty());
        // The moved border piece selects as an item, not the
        // ground it created.
        assert!(selection.is_entity_selected(pos(110, 100), SelectedEntity::Item(0)));
        assert!(!selection.is_entity_selected(pos(110, 100), SelectedEntity::Ground));

        // Move remap follows addItem landing spots through a
        // merge: source [common, bottom] onto dest [clip] lands
        // as [clip, bottom, common].
        let mut map = Map::default();
        map.tiles.insert(
            pos(100, 100),
            Tile {
                items: vec![Item::new(1988), Item::new(6299)],
                ..Tile::default()
            },
        );
        map.tiles.insert(
            pos(110, 100),
            Tile {
                items: vec![Item::new(6301)],
                ..Tile::default()
            },
        );
        // No ground equivalent here: the bottom piece must stay
        // groundless so the move merges.
        database.get_mut(6299).unwrap().ground_equivalent = 0;
        let mut selection = Selection::new();
        selection.add_entity(pos(100, 100), SelectedEntity::Item(0));
        selection.add_entity(pos(100, 100), SelectedEntity::Item(1));
        move_selection(
            &mut map,
            &mut selection,
            Position::new(10, 0, 0),
            MoveOptions {
                create_borders: false,
                ..MoveOptions::default()
            },
            Some(&database),
            &mut reborder,
        )
        .expect("moved");
        let dest = map.get_tile(pos(110, 100)).expect("dest");
        assert_eq!(
            dest.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            [6301, 6299, 1988]
        );
        assert!(selection.is_entity_selected(pos(110, 100), SelectedEntity::Item(1)));
        assert!(selection.is_entity_selected(pos(110, 100), SelectedEntity::Item(2)));
        assert!(!selection.is_entity_selected(pos(110, 100), SelectedEntity::Item(0)));
    }
}
