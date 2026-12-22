//! Port of `map_region.{h,cpp}`, `map_allocator.h` and `con_vector.h`.
//!
//! The original stores tiles in a 16-ary tree ("HexTree", despite the
//! `QTreeNode` name): each level consumes two bits of x and two of y, seven
//! levels deep, so a leaf covers a 4x4 block and holds one [`Floor`] per
//! z layer, each floor holding 16 [`TileLocation`]s. The Rust map itself
//! still uses a `BTreeMap<Position, Tile>`; this module ports the tree
//! behaviour headlessly (live-collaboration visibility/requested bits live
//! on the leaves) so it can be verified exactly, quirks included:
//!
//! - `set_visible(false, false)` (overground off) does `visible &= 1` in
//!   the original — it keeps bit 0 and clears everything else instead of
//!   clearing bit 0. Preserved.
//! - `clear_visible(mask)` on an internal node only recurses; the node's
//!   own bits are untouched. Only leaves do `visible &= mask`. Preserved.
//! - `clear_tile` replaces the tile with a fresh empty one and does not
//!   touch the tile count, even if there was no tile before. Preserved.
//! - `TileLocation::size` counts full spawn/waypoint counts when there is
//!   no tile, but only their presence (via `Tile::size`) when there is.
//! - Count decrements wrap (`size_t` underflow in the original), and so
//!   does the tile count: removing the uncounted tile `clear_tile`
//!   installed underflows it to `u64::MAX`.
//! - Coordinates alias modulo 65536 (only bits 15..2 steer the tree),
//!   so e.g. x = 65540 and x = 4 share a leaf whose floor locations
//!   keep the coordinates they were created with.
//!
//! Residual: the Rust `Map` storage is a `BTreeMap` (z/y/x order), not
//! this tree; live visibility is a per-peer set in `rme-live`, not the
//! leaf bits; `TileLocation::size` cannot count monster/npc/spawn
//! entities (they live in the map registries, not on the tile);
//! out-of-range z panics here instead of indexing out of bounds, and
//! per-client shifts of 32+ (undefined in the original) set no bit.

use crate::{Position, Tile};

/// `rme::MapLayers`.
pub const MAP_LAYERS: usize = 16;

/// `HouseExitList` (`rme_forward_declarations.h`): house ids whose exit
/// points at this location.
pub type HouseExitList = Vec<u32>;

/// `TileLocation`: everything anchored at one map position.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TileLocation {
    tile: Option<Tile>,
    position: Position,
    spawn_monster_count: usize,
    spawn_npc_count: usize,
    waypoint_count: usize,
    house_exits: Option<HouseExitList>,
}

impl TileLocation {
    pub fn new(position: Position) -> Self {
        Self {
            position,
            ..Self::default()
        }
    }

    pub fn get(&self) -> Option<&Tile> {
        self.tile.as_ref()
    }

    pub fn get_mut(&mut self) -> Option<&mut Tile> {
        self.tile.as_mut()
    }

    /// `TileLocation::size`. With a tile this is `Tile::size` (ground +
    /// items; the original also counts monsters/spawn/npc entities, which
    /// the Rust tile model keeps outside the tile) plus one per non-empty
    /// location counter. Without a tile the full counts are summed.
    pub fn size(&self) -> usize {
        if let Some(tile) = &self.tile {
            let mut size = usize::from(tile.ground.is_some()) + tile.items.len();
            if self.house_exits.is_some() {
                size += 1;
            }
            if self.spawn_monster_count > 0 {
                size += 1;
            }
            if self.spawn_npc_count > 0 {
                size += 1;
            }
            if self.waypoint_count > 0 {
                size += 1;
            }
            size
        } else {
            // Wrapping like the original's `size_t` sum (its `int`
            // return then truncates; here the full wrapped sum shows).
            self.spawn_monster_count
                .wrapping_add(self.spawn_npc_count)
                .wrapping_add(self.waypoint_count)
                .wrapping_add(usize::from(self.house_exits.is_some()))
        }
    }

    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    pub fn position(&self) -> Position {
        self.position
    }

    pub fn x(&self) -> i32 {
        self.position.x
    }

    pub fn y(&self) -> i32 {
        self.position.y
    }

    pub fn z(&self) -> i32 {
        self.position.z
    }

    pub fn spawn_monster_count(&self) -> usize {
        self.spawn_monster_count
    }

    pub fn increase_spawn_count(&mut self) {
        self.spawn_monster_count = self.spawn_monster_count.wrapping_add(1);
    }

    pub fn decrease_spawn_monster_count(&mut self) {
        self.spawn_monster_count = self.spawn_monster_count.wrapping_sub(1);
    }

    pub fn spawn_npc_count(&self) -> usize {
        self.spawn_npc_count
    }

    pub fn increase_spawn_npc_count(&mut self) {
        self.spawn_npc_count = self.spawn_npc_count.wrapping_add(1);
    }

    pub fn decrease_spawn_npc_count(&mut self) {
        self.spawn_npc_count = self.spawn_npc_count.wrapping_sub(1);
    }

    pub fn waypoint_count(&self) -> usize {
        self.waypoint_count
    }

    pub fn increase_waypoint_count(&mut self) {
        self.waypoint_count = self.waypoint_count.wrapping_add(1);
    }

    pub fn decrease_waypoint_count(&mut self) {
        self.waypoint_count = self.waypoint_count.wrapping_sub(1);
    }

    pub fn create_house_exits(&mut self) -> &mut HouseExitList {
        self.house_exits.get_or_insert_with(Vec::new)
    }

    pub fn house_exits(&self) -> Option<&HouseExitList> {
        self.house_exits.as_ref()
    }

    pub fn house_exits_mut(&mut self) -> Option<&mut HouseExitList> {
        self.house_exits.as_mut()
    }
}

/// `Floor`: the 4x4 block of locations at one z. Location `i` sits at
/// `(sx + (i >> 2), sy + (i & 3))` where `(sx, sy)` is the block origin
/// (`x & !3`, `y & !3`); lookup uses `(x & 3) * 4 + (y & 3)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Floor {
    pub locs: [TileLocation; MAP_LAYERS],
}

impl Floor {
    pub fn new(x: i32, y: i32, z: i32) -> Self {
        let sx = x & !3;
        let sy = y & !3;
        Self {
            locs: std::array::from_fn(|i| {
                TileLocation::new(Position::new(sx + (i as i32 >> 2), sy + (i as i32 & 3), z))
            }),
        }
    }

    fn index(x: i32, y: i32) -> usize {
        ((x & 3) * 4 + (y & 3)) as usize
    }

    pub fn location(&self, x: i32, y: i32) -> &TileLocation {
        &self.locs[Self::index(x, y)]
    }

    pub fn location_mut(&mut self, x: i32, y: i32) -> &mut TileLocation {
        &mut self.locs[Self::index(x, y)]
    }
}

#[derive(Debug, Clone, PartialEq)]
enum NodeKind {
    Internal(Box<[Option<Box<QTreeNode>>; MAP_LAYERS]>),
    Leaf(Box<[Option<Box<Floor>>; MAP_LAYERS]>),
}

/// `QTreeNode`. The original's union of `child[16]`/`array[16]` becomes an
/// enum; `visible` carries the over/underground bits (0/1), requested
/// bits (3 overground / 2 underground as values 8/4) and per-live-client
/// visibility (bit `client`, shifted by `MAP_LAYERS` underground).
#[derive(Debug, Clone, PartialEq)]
pub struct QTreeNode {
    visible: u32,
    kind: NodeKind,
}

impl Default for QTreeNode {
    fn default() -> Self {
        Self::new()
    }
}

fn child_index(cx: u32, cy: u32) -> usize {
    (((cx & 0xC000) >> 14) | ((cy & 0xC000) >> 12)) as usize
}

fn test_flags(flags: u32, test: u32) -> bool {
    flags & test == test
}

impl QTreeNode {
    pub fn new() -> Self {
        Self {
            visible: 0,
            kind: NodeKind::Internal(Box::new(std::array::from_fn(|_| None))),
        }
    }

    fn new_leaf() -> Self {
        Self {
            visible: 0,
            kind: NodeKind::Leaf(Box::new(std::array::from_fn(|_| None))),
        }
    }

    pub fn is_leaf(&self) -> bool {
        matches!(self.kind, NodeKind::Leaf(_))
    }

    pub fn visible_bits(&self) -> u32 {
        self.visible
    }

    /// `getLeaf`: descend by the top two bits of x/y, shifting left by two
    /// per level; `None` as soon as a child is missing.
    pub fn get_leaf(&self, x: i32, y: i32) -> Option<&QTreeNode> {
        let mut node = self;
        let (mut cx, mut cy) = (x as u32, y as u32);
        loop {
            match &node.kind {
                NodeKind::Leaf(_) => return Some(node),
                NodeKind::Internal(children) => {
                    node = children[child_index(cx, cy)].as_deref()?;
                    cx <<= 2;
                    cy <<= 2;
                }
            }
        }
    }

    pub fn get_leaf_mut(&mut self, x: i32, y: i32) -> Option<&mut QTreeNode> {
        let mut node = self;
        let (mut cx, mut cy) = (x as u32, y as u32);
        loop {
            if node.is_leaf() {
                return Some(node);
            }
            let index = child_index(cx, cy);
            let NodeKind::Internal(children) = &mut node.kind else {
                unreachable!()
            };
            node = children[index].as_deref_mut()?;
            cx <<= 2;
            cy <<= 2;
        }
    }

    /// `getLeafForce`: like `get_leaf` but creates missing nodes; the node
    /// created at level 0 (the seventh edge) is the leaf.
    pub fn get_leaf_force(&mut self, x: i32, y: i32) -> &mut QTreeNode {
        self.get_leaf_force_at(x as u32, y as u32, 6)
    }

    fn get_leaf_force_at(&mut self, cx: u32, cy: u32, level: i32) -> &mut QTreeNode {
        if self.is_leaf() {
            return self;
        }
        let index = child_index(cx, cy);
        let NodeKind::Internal(children) = &mut self.kind else {
            unreachable!()
        };
        let child = children[index].get_or_insert_with(|| {
            Box::new(if level == 0 {
                QTreeNode::new_leaf()
            } else {
                QTreeNode::new()
            })
        });
        if child.is_leaf() {
            return child;
        }
        child.get_leaf_force_at(cx << 2, cy << 2, level - 1)
    }

    /// `getFloors`: the leaf's floor array, indexed by z.
    pub fn floors(&self) -> &[Option<Box<Floor>>; MAP_LAYERS] {
        match &self.kind {
            NodeKind::Leaf(floors) => floors,
            NodeKind::Internal(_) => panic!("QTreeNode floor access on a non-leaf node"),
        }
    }

    /// `getFloors` (mutable): the leaf's floor array, indexed by z.
    pub fn floors_mut(&mut self) -> &mut [Option<Box<Floor>>; MAP_LAYERS] {
        match &mut self.kind {
            NodeKind::Leaf(floors) => floors,
            NodeKind::Internal(_) => panic!("QTreeNode floor access on a non-leaf node"),
        }
    }

    /// `createFloor`: existing floor for `z` is kept as-is.
    pub fn create_floor(&mut self, x: i32, y: i32, z: i32) -> &mut Floor {
        let floors = self.floors_mut();
        floors[z as usize].get_or_insert_with(|| Box::new(Floor::new(x, y, z)))
    }

    pub fn floor(&self, z: i32) -> Option<&Floor> {
        self.floors()[z as usize].as_deref()
    }

    pub fn floor_mut(&mut self, z: i32) -> Option<&mut Floor> {
        self.floors_mut()[z as usize].as_deref_mut()
    }

    /// `getTile` (the location, despite the name): `None` without a floor.
    pub fn tile_location(&self, x: i32, y: i32, z: i32) -> Option<&TileLocation> {
        self.floor(z).map(|floor| floor.location(x, y))
    }

    pub fn tile_location_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut TileLocation> {
        self.floor_mut(z).map(|floor| floor.location_mut(x, y))
    }

    /// `createTile`: creates the floor if needed, returns the location.
    pub fn create_tile_location(&mut self, x: i32, y: i32, z: i32) -> &mut TileLocation {
        self.create_floor(x, y, z).location_mut(x, y)
    }

    /// `setTile`: swaps the tile, adjusting the map tile count only on
    /// `None -> Some` / `Some -> None`, and returns the old tile.
    pub fn set_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        new_tile: Option<Tile>,
        tile_count: &mut u64,
    ) -> Option<Tile> {
        let location = self.create_tile_location(x, y, z);
        let old_tile = std::mem::replace(&mut location.tile, new_tile);
        match (&old_tile, &location.tile) {
            (None, Some(_)) => *tile_count = tile_count.wrapping_add(1),
            // Wraps when the removed tile was installed uncounted by
            // `clear_tile`, as the original's `uint64_t` count does.
            (Some(_), None) => *tile_count = tile_count.wrapping_sub(1),
            _ => {}
        }
        old_tile
    }

    /// `clearTile`: drops the tile and installs a fresh empty one; the
    /// tile count is not adjusted (original quirk).
    pub fn clear_tile(&mut self, x: i32, y: i32, z: i32) {
        let location = self.create_tile_location(x, y, z);
        location.tile = Some(Tile::default());
    }

    /// `isVisible(underground)`: bit 0 overground, bit 1 underground.
    pub fn is_visible(&self, underground: bool) -> bool {
        test_flags(self.visible, u32::from(underground) + 1)
    }

    /// `isRequested(underground)`: value 4 underground, 8 overground.
    pub fn is_requested(&self, underground: bool) -> bool {
        test_flags(self.visible, if underground { 4 } else { 8 })
    }

    /// `setVisible(underground, value)`, including the overground-off
    /// `visible &= 1` bug.
    pub fn set_visible(&mut self, underground: bool, value: bool) {
        if underground {
            if value {
                self.visible |= 2;
            } else {
                self.visible &= !2;
            }
        } else if value {
            self.visible |= 1;
        } else {
            self.visible &= 1;
        }
    }

    pub fn set_requested(&mut self, underground: bool, requested: bool) {
        let bit = if underground { 4 } else { 8 };
        if requested {
            self.visible |= bit;
        } else {
            self.visible &= !bit;
        }
    }

    /// Per-live-client visibility. The original shifts `1 << client` by
    /// `MAP_LAYERS` underground inside a `uint32_t` — by the client id
    /// *value*, although ids are themselves bits (1, 2, 4, ...), so the
    /// first clients land on bits 2, 4, 16, 256 overground. Shifts of
    /// 32+ are undefined there and are treated as no bit here.
    pub fn is_visible_to_client(&self, client: u32, underground: bool) -> bool {
        match client_bit(client, underground) {
            Some(bit) => test_flags(self.visible, bit),
            None => false,
        }
    }

    pub fn set_visible_to_client(&mut self, client: u32, underground: bool, value: bool) {
        if let Some(bit) = client_bit(client, underground) {
            if value {
                self.visible |= bit;
            } else {
                self.visible &= !bit;
            }
        }
    }

    /// `BaseMap::forEachTileLocation` order: children ascending (the
    /// child index packs y bits above x bits), then per leaf floors
    /// z ascending and locations in `(dx * 4 + dy)` order; only
    /// locations holding a tile are visited. This is also the
    /// `MapIterator` order — not the `BTreeMap` map's z/y/x order.
    pub fn for_each_tile_location(&self, visit: &mut impl FnMut(&TileLocation)) {
        match &self.kind {
            NodeKind::Leaf(floors) => {
                for floor in floors.iter().flatten() {
                    for location in &floor.locs {
                        if location.get().is_some() {
                            visit(location);
                        }
                    }
                }
            }
            NodeKind::Internal(children) => {
                for child in children.iter().flatten() {
                    child.for_each_tile_location(visit);
                }
            }
        }
    }

    /// `clearVisible(mask)`: leaves mask their own bits; internal nodes
    /// only recurse (their own bits survive).
    pub fn clear_visible(&mut self, mask: u32) {
        match &mut self.kind {
            NodeKind::Leaf(_) => self.visible &= mask,
            NodeKind::Internal(children) => {
                for child in children.iter_mut().flatten() {
                    child.clear_visible(mask);
                }
            }
        }
    }
}

fn client_bit(client: u32, underground: bool) -> Option<u32> {
    let shift = client + if underground { MAP_LAYERS as u32 } else { 0 };
    1u32.checked_shl(shift)
}

/// The tree plus the map tile count the original keeps on `BaseMap`
/// (`root` + `tilecount`), with the `BaseMap` location accessors that
/// belong to this module.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapRegion {
    root: QTreeNode,
    tile_count: u64,
}

impl MapRegion {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tile_count(&self) -> u64 {
        self.tile_count
    }

    pub fn root(&self) -> &QTreeNode {
        &self.root
    }

    pub fn get_leaf(&self, x: i32, y: i32) -> Option<&QTreeNode> {
        self.root.get_leaf(x, y)
    }

    pub fn get_leaf_mut(&mut self, x: i32, y: i32) -> Option<&mut QTreeNode> {
        self.root.get_leaf_mut(x, y)
    }

    pub fn get_leaf_force(&mut self, x: i32, y: i32) -> &mut QTreeNode {
        self.root.get_leaf_force(x, y)
    }

    /// `BaseMap::getTileL`.
    pub fn tile_location(&self, x: i32, y: i32, z: i32) -> Option<&TileLocation> {
        self.root.get_leaf(x, y)?.tile_location(x, y, z)
    }

    pub fn tile_location_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut TileLocation> {
        self.root.get_leaf_mut(x, y)?.tile_location_mut(x, y, z)
    }

    /// `BaseMap::createTileL`.
    pub fn create_tile_location(&mut self, x: i32, y: i32, z: i32) -> &mut TileLocation {
        self.root.get_leaf_force(x, y).create_tile_location(x, y, z)
    }

    /// Leaf-level `setTile` with this region's tile count.
    pub fn set_tile(&mut self, x: i32, y: i32, z: i32, new_tile: Option<Tile>) -> Option<Tile> {
        let Self { root, tile_count } = self;
        root.get_leaf_force(x, y)
            .set_tile(x, y, z, new_tile, tile_count)
    }

    pub fn clear_tile(&mut self, x: i32, y: i32, z: i32) {
        self.root.get_leaf_force(x, y).clear_tile(x, y, z);
    }

    /// `BaseMap::forEachTileLocation` over the whole tree; see
    /// [`QTreeNode::for_each_tile_location`] for the order.
    pub fn for_each_tile_location(&self, visit: &mut impl FnMut(&TileLocation)) {
        self.root.for_each_tile_location(visit);
    }

    /// `BaseMap::clearVisible`.
    pub fn clear_visible(&mut self, mask: u32) {
        self.root.clear_visible(mask);
    }
}

/// `MapAllocator`: in the original just `new`/`delete` wrappers (with the
/// pooled `Floor::operator new` underneath); here plain construction and
/// drop, kept as named operations for parity.
#[derive(Debug, Default, Clone, Copy)]
pub struct MapAllocator;

impl MapAllocator {
    pub fn allocate_tile(&self, _location: &TileLocation) -> Tile {
        Tile::default()
    }

    pub fn free_tile(&self, _tile: Tile) {}

    pub fn allocate_floor(&self, x: i32, y: i32, z: i32) -> Box<Floor> {
        Box::new(Floor::new(x, y, z))
    }

    // Boxed to mirror allocate_floor/freeFloor pairing in the original.
    #[allow(clippy::boxed_local)]
    pub fn free_floor(&self, _floor: Box<Floor>) {}

    pub fn allocate_node(&self) -> Box<QTreeNode> {
        Box::new(QTreeNode::new())
    }

    #[allow(clippy::boxed_local)]
    pub fn free_node(&self, _node: Box<QTreeNode>) {}
}

/// `contigous_vector<T>` (`con_vector.h`, spelling preserved in the doc):
/// a null-filled pointer array that grows by [`REALLOC_INCREASE`] slots
/// whenever `locate` touches an index past the end. Used in the original
/// as `ItemMap` (`contigous_vector<shared_ptr<ItemType>>`), so `T` is
/// typically an `Option`/shared pointer; slots start as `T::default()`
/// (the original memsets to null).
#[derive(Debug, Clone, PartialEq)]
pub struct ContiguousVector<T> {
    slots: Vec<T>,
}

/// `REALLOC_INCREASE`.
pub const REALLOC_INCREASE: usize = 600;

impl<T: Clone + Default> ContiguousVector<T> {
    /// Default start size 7, as in the original constructor.
    pub fn new() -> Self {
        Self::with_start_size(7)
    }

    pub fn with_start_size(start_size: usize) -> Self {
        Self {
            slots: vec![T::default(); start_size],
        }
    }

    /// `resize`: new slots are default-filled. Shrinking truncates; the
    /// original memsets a negative length there (undefined behaviour).
    pub fn resize(&mut self, new_size: usize) {
        self.slots.resize(new_size, T::default());
    }

    pub fn size(&self) -> usize {
        self.slots.len()
    }

    /// `locate`: grows by `REALLOC_INCREASE` at a time until `index`
    /// fits, then returns the slot.
    pub fn locate(&mut self, index: usize) -> &mut T {
        while index >= self.slots.len() {
            let new_size = self.slots.len() + REALLOC_INCREASE;
            self.resize(new_size);
        }
        &mut self.slots[index]
    }

    /// `at` / `operator[]`: `None` past the end (the original's nullptr).
    pub fn at(&self, index: usize) -> Option<&T> {
        self.slots.get(index)
    }

    /// `ptr`: same bounds rule as `at`.
    pub fn ptr(&self, index: usize) -> Option<&T> {
        self.slots.get(index)
    }

    pub fn set(&mut self, index: usize, value: T) {
        *self.locate(index) = value;
    }
}

impl<T: Clone + Default> Default for ContiguousVector<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Item;

    #[test]
    fn floor_locations_cover_the_4x4_block() {
        let floor = Floor::new(101, 202, 7);
        // Origin snapped down to a multiple of 4.
        assert_eq!(floor.locs[0].position(), Position::new(100, 200, 7));
        assert_eq!(floor.locs[1].position(), Position::new(100, 201, 7));
        assert_eq!(floor.locs[4].position(), Position::new(101, 200, 7));
        assert_eq!(floor.locs[15].position(), Position::new(103, 203, 7));
        // Lookup index (x & 3) * 4 + (y & 3) agrees with the layout.
        for x in 100..104 {
            for y in 200..204 {
                assert_eq!(floor.location(x, y).position(), Position::new(x, y, 7));
            }
        }
    }

    #[test]
    fn leaf_sharing_follows_the_hex_tree() {
        let mut region = MapRegion::new();
        assert!(region.get_leaf(100, 100).is_none());
        region.create_tile_location(100, 100, 7);
        // Same 4x4 block: same leaf, floor exists.
        assert!(region.tile_location(103, 103, 7).is_some());
        // Neighbouring block / other floor: no location yet.
        assert!(region.tile_location(104, 100, 7).is_none());
        assert!(region.tile_location(100, 100, 8).is_none());
        // Far corner of the 16-bit coordinate space gets its own leaf.
        region.create_tile_location(65_000, 65_000, 0);
        assert!(region.tile_location(65_000, 65_000, 0).is_some());
        assert!(region.tile_location(100, 100, 7).is_some());
        // Origin is a valid leaf too (all-zero indices).
        region.create_tile_location(0, 0, 0);
        assert_eq!(
            region.tile_location(0, 0, 0).unwrap().position(),
            Position::new(0, 0, 0)
        );
    }

    #[test]
    fn set_and_clear_tile_count_quirks() {
        let mut region = MapRegion::new();
        assert_eq!(region.tile_count(), 0);
        assert!(region.set_tile(10, 10, 7, Some(Tile::default())).is_none());
        assert_eq!(region.tile_count(), 1);
        // Replacing keeps the count and returns the old tile.
        let marked = Tile {
            ground: Some(Item::new(100)),
            ..Tile::default()
        };
        let old = region.set_tile(10, 10, 7, Some(marked)).unwrap();
        assert!(old.ground.is_none());
        assert_eq!(region.tile_count(), 1);
        // Removing decrements.
        assert!(region.set_tile(10, 10, 7, None).is_some());
        assert_eq!(region.tile_count(), 0);
        // clear_tile installs an empty tile without counting it, even
        // where none existed.
        region.clear_tile(20, 20, 7);
        assert_eq!(region.tile_count(), 0);
        assert!(region.tile_location(20, 20, 7).unwrap().get().is_some());
        region.clear_tile(10, 10, 7);
        assert_eq!(region.tile_count(), 0);
    }

    #[test]
    fn visibility_and_requested_bits_with_quirks() {
        let mut region = MapRegion::new();
        let leaf = region.get_leaf_force(100, 100);
        assert!(!leaf.is_visible(false));
        leaf.set_visible(false, true);
        leaf.set_visible(true, true);
        leaf.set_requested(false, true);
        leaf.set_requested(true, true);
        assert!(leaf.is_visible(false) && leaf.is_visible(true));
        assert!(leaf.is_requested(false) && leaf.is_requested(true));
        assert_eq!(leaf.visible_bits(), 1 | 2 | 8 | 4);
        // Underground off clears only bit 1.
        leaf.set_visible(true, false);
        assert_eq!(leaf.visible_bits(), 1 | 8 | 4);
        // Overground off is the original `visible &= 1` bug: bit 0 stays,
        // everything else goes.
        leaf.set_visible(false, false);
        assert_eq!(leaf.visible_bits(), 1);
        assert!(leaf.is_visible(false));
        assert!(!leaf.is_requested(false));

        // Per-client bits: overground at `client`, underground at
        // `client + 16`.
        let leaf = region.get_leaf_force(100, 100);
        leaf.set_visible_to_client(3, false, true);
        leaf.set_visible_to_client(3, true, true);
        assert!(leaf.is_visible_to_client(3, false));
        assert!(leaf.is_visible_to_client(3, true));
        assert!(!leaf.is_visible_to_client(4, false));
        assert_eq!(leaf.visible_bits(), 1 | (1 << 3) | (1 << 19));
        leaf.set_visible_to_client(3, false, false);
        assert!(!leaf.is_visible_to_client(3, false));
        assert!(leaf.is_visible_to_client(3, true));

        // clear_visible masks leaves only; internal nodes keep their bits
        // (they never get any through the public API, but the recursion
        // shape is the original's).
        region.clear_visible(1);
        let leaf = region.get_leaf(100, 100).unwrap();
        assert_eq!(leaf.visible_bits(), 1);
    }

    #[test]
    fn tile_location_size_asymmetry() {
        let mut location = TileLocation::new(Position::new(5, 5, 7));
        assert!(location.is_empty());
        location.increase_spawn_count();
        location.increase_spawn_count();
        location.increase_waypoint_count();
        location.create_house_exits().push(42);
        // No tile: full counts + 1 for house exits.
        assert_eq!(location.size(), 2 + 1 + 1);
        // With a tile: ground + items + presence of each counter.
        let mut region = MapRegion::new();
        let tile = Tile {
            ground: Some(Item::new(100)),
            items: vec![Item::new(200)],
            ..Tile::default()
        };
        region.set_tile(5, 5, 7, Some(tile));
        let location = region.tile_location_mut(5, 5, 7).unwrap();
        location.increase_spawn_count();
        location.increase_spawn_count();
        location.increase_spawn_npc_count();
        assert_eq!(location.size(), 1 + 1 + 1 + 1);
        // Decrements wrap like size_t.
        let mut fresh = TileLocation::new(Position::new(0, 0, 0));
        fresh.decrease_waypoint_count();
        assert_eq!(fresh.waypoint_count(), usize::MAX);
    }

    #[test]
    fn contiguous_vector_growth() {
        let mut vector: ContiguousVector<Option<u32>> = ContiguousVector::new();
        assert_eq!(vector.size(), 7);
        assert_eq!(vector.at(6), Some(&None));
        assert_eq!(vector.at(7), None);
        vector.set(6, Some(1));
        assert_eq!(vector.at(6), Some(&Some(1)));
        // locate past the end grows by 600 at a time.
        vector.set(7, Some(2));
        assert_eq!(vector.size(), 607);
        vector.set(2000, Some(3));
        assert_eq!(vector.size(), 2407);
        assert_eq!(vector.ptr(2000), Some(&Some(3)));
        assert_eq!(vector.at(2407), None);
        // resize default-fills the new tail.
        vector.resize(3000);
        assert_eq!(vector.at(2999), Some(&None));
        assert_eq!(vector.at(2000), Some(&Some(3)));
    }

    #[test]
    fn tile_count_wraps_after_clear_tile_removal() {
        let mut region = MapRegion::new();
        // clear_tile installs an uncounted tile; removing it underflows
        // the count, and the next counted tile wraps it back to zero.
        region.clear_tile(20, 20, 7);
        assert_eq!(region.tile_count(), 0);
        assert!(region.set_tile(20, 20, 7, None).is_some());
        assert_eq!(region.tile_count(), u64::MAX);
        region.set_tile(24, 20, 7, Some(Tile::default()));
        assert_eq!(region.tile_count(), 0);
        // Location size sums wrapped counters instead of overflowing.
        let mut location = TileLocation::new(Position::new(0, 0, 0));
        location.decrease_spawn_monster_count();
        location.decrease_spawn_npc_count();
        assert_eq!(location.size(), usize::MAX.wrapping_add(usize::MAX));
    }

    #[test]
    fn tree_traversal_order_and_coordinate_aliasing() {
        let mut region = MapRegion::new();
        // Within a leaf: floors by z, locations by (dx * 4 + dy), so
        // (0, 3) precedes (1, 0) on one floor and the whole (0, 0)
        // leaf precedes the (4, 0) leaf whatever the floors are.
        for (x, y, z) in [(4, 0, 0), (1, 0, 7), (0, 3, 7), (0, 0, 15), (0, 0, 7)] {
            region.set_tile(x, y, z, Some(Tile::default()));
        }
        // A location without a tile is not visited.
        region.create_tile_location(8, 0, 7);
        let mut visited = Vec::new();
        region.for_each_tile_location(&mut |location| visited.push(location.position()));
        assert_eq!(
            visited,
            vec![
                Position::new(0, 0, 7),
                Position::new(0, 3, 7),
                Position::new(1, 0, 7),
                Position::new(0, 0, 15),
                Position::new(4, 0, 0),
            ]
        );
        // getFloors exposes the leaf array by z.
        let leaf = region.get_leaf(0, 0).unwrap();
        assert!(leaf.floors()[7].is_some());
        assert!(leaf.floors()[8].is_none());
        assert!(leaf.floors()[15].is_some());

        // Coordinates alias modulo 65536: x = 65540 shares the leaf of
        // x = 4, and the location keeps its creation coordinates.
        let mut region = MapRegion::new();
        region.set_tile(65_540, 0, 7, Some(Tile::default()));
        let location = region.tile_location(4, 0, 7).unwrap();
        assert_eq!(location.position(), Position::new(65_540, 0, 7));
        assert!(location.get().is_some());
    }

    #[test]
    fn client_visibility_shifts_by_id_value() {
        // Live client ids are bits (1, 2, 4, 8, 16); setVisible shifts
        // by that value, colliding with the plain visible/requested
        // bits for the first clients.
        let mut node = QTreeNode::new();
        let leaf = node.get_leaf_force(100, 100);
        for (client, bit) in [(1, 2), (2, 4), (4, 16), (8, 256), (16, 65_536)] {
            leaf.set_visible_to_client(client, false, true);
            assert!(leaf.is_visible_to_client(client, false));
            assert_ne!(leaf.visible_bits() & bit, 0);
        }
        // Underground adds the 16 shift; client 16 would shift by 32
        // (undefined in the original) and sets/checks no bit here.
        leaf.set_visible_to_client(1, true, true);
        assert_eq!(leaf.visible_bits() & (1 << 17), 1 << 17);
        assert!(leaf.is_visible_to_client(1, true));
        leaf.set_visible_to_client(16, true, true);
        assert!(!leaf.is_visible_to_client(16, true));

        // clear_visible leaves an internal node's own bits alone.
        let mut root = QTreeNode::new();
        root.set_visible(false, true);
        root.get_leaf_force(100, 100).set_visible(false, true);
        root.clear_visible(0);
        assert_eq!(root.visible_bits(), 1);
        assert_eq!(root.get_leaf(100, 100).unwrap().visible_bits(), 0);
    }

    #[test]
    fn allocator_round_trip() {
        let allocator = MapAllocator;
        let location = TileLocation::new(Position::new(1, 2, 3));
        let tile = allocator.allocate_tile(&location);
        allocator.free_tile(tile);
        let floor = allocator.allocate_floor(101, 202, 7);
        assert_eq!(floor.locs[0].position(), Position::new(100, 200, 7));
        allocator.free_floor(floor);
        let node = allocator.allocate_node();
        assert!(!node.is_leaf());
        allocator.free_node(node);
    }
}
