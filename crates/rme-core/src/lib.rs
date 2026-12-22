//! Semantic map model for the Rust rewrite of Remere's Map Editor.
//!
//! This layer sits above [`rme_otbm`]'s lossless node tree. Known OTBM
//! structures become typed values; anything not understood yet is retained
//! verbatim (`unknown_children`, `unknown_tail`) so loading and re-saving a
//! map does not silently discard data while parity work is in progress.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use rme_otbm::{attribute, node_type, Cursor, Document, Node, NodeStream};

pub mod map_region;
pub mod object_pool;
pub mod otmm;
pub mod settings;

pub use map_region::{
    ContiguousVector, Floor, HouseExitList, MapAllocator, MapRegion, QTreeNode, TileLocation,
    MAP_LAYERS, REALLOC_INCREASE,
};
pub use object_pool::{
    allocate_pooled_object, bind_pooled_object_owner_thread, deallocate_pooled_object,
    dump_pooled_object_stats, pooled_object_stats, reset_pooled_object_stats, DeallocateOutcome,
    PoolStats, PooledAllocation, SmallObjectPool,
};
pub use settings::{
    ConfigBackend, ConfigKey, RegistryEntry, RegistryValue, Settings, MAX_RECENT_FILES,
    WINDOWS_REGISTRY_ROOT,
};

pub const MAP_MAX_WIDTH: i32 = 65_000;
pub const MAP_MAX_HEIGHT: i32 = 65_000;
pub const MAP_MIN_LAYER: i32 = 0;
pub const MAP_MAX_LAYER: i32 = 15;

/// Map position. Ordering matches the C++ `Position::operator<`: z, then y,
/// then x — which is also the order tiles are visited when saving.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Position {
    pub z: i32,
    pub y: i32,
    pub x: i32,
}

impl Position {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { z, y, x }
    }

    pub fn is_valid(self) -> bool {
        !(self.x == 0 && self.y == 0 && self.z == 0)
            && (MAP_MIN_LAYER..=MAP_MAX_LAYER).contains(&self.z)
            && (0..=MAP_MAX_WIDTH).contains(&self.x)
            && (0..=MAP_MAX_HEIGHT).contains(&self.y)
    }

    pub fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.z + dz)
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.x, self.y, self.z)
    }
}

impl std::ops::Add for Position {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl std::ops::Sub for Position {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

/// Persistent tile flags (`TILESTATE_*` map flags in the C++ editor).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TileFlags(pub u32);

impl TileFlags {
    pub const NONE: Self = Self(0);
    pub const PROTECTION_ZONE: Self = Self(0x0001);
    pub const DEPRECATED: Self = Self(0x0002);
    pub const NO_PVP: Self = Self(0x0004);
    pub const NO_LOGOUT: Self = Self(0x0008);
    pub const PVP_ZONE: Self = Self(0x0010);
    pub const REFRESH: Self = Self(0x0020);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Value stored in an OTBM attribute map (`OTBM_ATTR_ATTRIBUTE_MAP`).
///
/// `Float` is preserved as `f32`; the C++ editor converts it to `double`
/// while loading, which changes the serialized form. Keeping the original
/// type is a deliberate, lossless deviation.
#[derive(Debug, Clone, PartialEq)]
pub enum AttributeValue {
    None,
    String(Vec<u8>),
    Integer(i32),
    Float(f32),
    Boolean(bool),
    Double(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NamedAttribute {
    pub key: Vec<u8>,
    pub value: AttributeValue,
}

impl NamedAttribute {
    pub fn key_lossy(&self) -> String {
        String::from_utf8_lossy(&self.key).into_owned()
    }
}

/// One typed OTBM item attribute, in file order.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemAttribute {
    Count(u8),
    ActionId(u16),
    UniqueId(u16),
    Charges(u16),
    Text(Vec<u8>),
    Description(Vec<u8>),
    RuneCharges(u8),
    DepotId(u16),
    HouseDoorId(u8),
    TeleportDestination(Position),
    AttributeMap(Vec<NamedAttribute>),
    /// Attribute byte plus everything after it, when the attribute is not
    /// understood (its length is then unknowable, so parsing stops here).
    UnknownTail(Vec<u8>),
}

/// `ITEMPROPERTY` (`item.h`), in declaration order. The predicate
/// itself needs the item type, so it lives on `ItemType` in
/// `rme-data` (`has_property`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ItemProperty {
    BlockSolid = 0,
    HasHeight = 1,
    BlockProjectile = 2,
    BlockPathfind = 3,
    ProtectionZone = 4,
    HookSouth = 5,
    HookEast = 6,
    Moveable = 7,
    BlockingAndNotMoveable = 8,
}

/// `SplashType` liquid ids (`item.h`): `LIQUID_NONE`..=`LIQUID_CHOCOLATE`.
pub const LIQUID_NONE: u8 = 0;
pub const LIQUID_WATER: u8 = 1;
pub const LIQUID_FIRST: u8 = LIQUID_WATER;
pub const LIQUID_LAST: u8 = 20;

/// `Item::LiquidID2Name`; anything past `LIQUID_LAST` is "Unknown"
/// (note `LIQUID_CANDY` reads "Candyfluid", not "Candy").
pub fn liquid_name(id: u8) -> &'static str {
    match id {
        0 => "None",
        1 => "Water",
        2 => "Wine",
        3 => "Beer",
        4 => "Mud",
        5 => "Blood",
        6 => "Slime",
        7 => "Oil",
        8 => "Urine",
        9 => "Milk",
        10 => "Manafluid",
        11 => "Lifefluid",
        12 => "Lemonade",
        13 => "Rum",
        14 => "Fruit Juice",
        15 => "Coconut Milk",
        16 => "Mead",
        17 => "Tea",
        18 => "Ink",
        19 => "Candyfluid",
        20 => "Chocolate",
        _ => "Unknown",
    }
}

/// `Item::LiquidName2ID`: case-insensitive name lookup, unknown
/// names (including "unknown") fall back to `LIQUID_NONE`.
pub fn liquid_id_from_name(name: &str) -> u8 {
    match name.to_ascii_lowercase().as_str() {
        "none" => 0,
        "water" => 1,
        "wine" => 2,
        "beer" => 3,
        "mud" => 4,
        "blood" => 5,
        "slime" => 6,
        "oil" => 7,
        "urine" => 8,
        "milk" => 9,
        "manafluid" => 10,
        "lifefluid" => 11,
        "lemonade" => 12,
        "rum" => 13,
        "fruit juice" => 14,
        "coconut milk" => 15,
        "mead" => 16,
        "tea" => 17,
        "ink" => 18,
        "candyfluid" => 19,
        "chocolate" => 20,
        _ => LIQUID_NONE,
    }
}

/// One map item: the original's `Item` plus its `Container` /
/// `Teleport` / `Door` / `Depot` subclasses (`complexitem.h`),
/// whose extra state rides in the typed attributes here
/// (`children`, `TeleportDestination`, `HouseDoorId`, `DepotId`).
///
/// Equality deliberately ignores the editor-only `selected` and
/// `frame` fields: they are never serialized, and the action
/// history compares tile snapshots to decide whether a change
/// happened, so mirroring the selection into items (or animating
/// them) must not manufacture undo entries.
#[derive(Debug, Clone, Default)]
pub struct Item {
    pub id: u16,
    /// OTBM 1 stored the subtype byte directly after the item id for
    /// stackable/splash/fluid items. Which ids those are depends on the
    /// item database, so it is only read when the caller supplies hints.
    pub legacy_subtype: Option<u8>,
    pub attributes: Vec<ItemAttribute>,
    /// Container contents (child `OTBM_ITEM` nodes).
    pub children: Vec<Item>,
    pub unknown_children: Vec<Node>,
    /// `Item::selected`: editor-only, never serialized. The editor's
    /// entity `Selection` is the source of truth and mirrors into
    /// this flag (see `Selection::sync_selection_flags`);
    /// `deep_copy` preserves it, as in the original.
    pub selected: bool,
    /// `Item::frame`: the animation frame `Item::animate` last
    /// sampled from the sprite animator. Editor-only, never
    /// serialized; `deep_copy` resets it to 0 (the copy is a fresh
    /// `Item::Create`), unlike `Clone`, which keeps it for undo
    /// snapshots. The GUI samples the animator directly at draw
    /// time instead of mutating map items per frame.
    pub frame: i32,
    /// Provenance of the original's `subtype` field when no typed
    /// count/charges attribute (or OTBM 1 byte) carries it:
    /// `Item::Create_OTBM` passes count 0, so a loaded subtype-type
    /// item's field is 0, while an editor-created item
    /// (`Item::Create(id)`) carries the type default (1, liquid
    /// water/none, or the charge count). Set by the OTBM loaders
    /// (map load and live tile packets, both `Create_OTBM`);
    /// OTMM/XML creation goes through `Create` and stays fresh.
    /// Like `selected`/`frame` it is excluded from equality: a
    /// fresh plain item and its loaded twin are the same item,
    /// and the flag only decides the synthesized subtype when
    /// the type has one and no attribute overrides it.
    /// `deep_copy` preserves it (`Create(id, subtype)`).
    pub loaded_without_subtype: bool,
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.legacy_subtype == other.legacy_subtype
            && self.attributes == other.attributes
            && self.children == other.children
            && self.unknown_children == other.unknown_children
    }
}

impl Item {
    pub fn new(id: u16) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }

    /// `Item::isComplex`: the item carries attributes and so needs a
    /// full (non-compact) save. The original only checks its attribute
    /// map; container contents and unknown child nodes count here too,
    /// as they likewise cannot be saved compactly.
    pub fn is_complex(&self) -> bool {
        !self.attributes.is_empty()
            || !self.children.is_empty()
            || !self.unknown_children.is_empty()
    }

    pub fn count(&self) -> Option<u8> {
        // Duplicate attributes: the original's setters overwrite
        // one field, so the last occurrence wins.
        self.attributes.iter().rev().find_map(|attr| match attr {
            ItemAttribute::Count(value) | ItemAttribute::RuneCharges(value) => Some(*value),
            _ => None,
        })
    }

    /// `Item::getSubtype`: count, rune charges and charges all
    /// feed the one `subtype` field on load, last one wins.
    pub fn subtype(&self) -> Option<u16> {
        self.attributes.iter().rev().find_map(|attr| match attr {
            ItemAttribute::Count(value) | ItemAttribute::RuneCharges(value) => {
                Some(u16::from(*value))
            }
            ItemAttribute::Charges(value) => Some(*value),
            _ => None,
        })
    }

    pub fn action_id(&self) -> Option<u16> {
        self.attributes.iter().rev().find_map(|attr| match attr {
            ItemAttribute::ActionId(value) => Some(*value),
            _ => None,
        })
    }

    pub fn unique_id(&self) -> Option<u16> {
        self.attributes.iter().rev().find_map(|attr| match attr {
            ItemAttribute::UniqueId(value) => Some(*value),
            _ => None,
        })
    }

    pub fn is_simple(&self) -> bool {
        self.attributes.is_empty() && self.children.is_empty() && self.unknown_children.is_empty()
    }

    /// `Item::deepCopy` (and the `Container`/`Teleport`/`Door`/
    /// `Depot` overrides): a copy carrying the selection flag and
    /// attributes, container contents deep-copied recursively,
    /// but a fresh animation frame — the original builds the copy
    /// through `Item::Create`, whose constructor zeroes `frame`
    /// and then restores only `selected`. Plain `Clone` (undo
    /// snapshots) keeps the frame as well.
    pub fn deep_copy(&self) -> Self {
        let mut copy = self.clone();
        copy.frame = 0;
        for child in &mut copy.children {
            *child = child.deep_copy();
        }
        copy
    }

    /// `Item::isSelected`.
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// `Item::select`.
    pub fn select(&mut self) {
        self.selected = true;
    }

    /// `Item::deselect`.
    pub fn deselect(&mut self) {
        self.selected = false;
    }

    /// `Item::toggleSelection`.
    pub fn toggle_selection(&mut self) {
        self.selected = !self.selected;
    }

    /// `Item::getFrame`.
    pub fn frame(&self) -> i32 {
        self.frame
    }

    /// `Item::animate`: adopt the sprite animator's current frame.
    /// `None` models a sprite without an animator (or no sprite),
    /// which leaves the frame untouched in the original.
    pub fn animate(&mut self, animator_frame: Option<i32>) {
        if let Some(frame) = animator_frame {
            self.frame = frame;
        }
    }

    /// `Door::getDoorID`: 0 when no door-id attribute is present
    /// (the constructor default).
    pub fn door_id(&self) -> u8 {
        self.attributes
            .iter()
            .rev()
            .find_map(|attr| match attr {
                ItemAttribute::HouseDoorId(value) => Some(*value),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// `Door::setDoorID`: writes the attribute (the original also
    /// stamps it into the attribute map, which is what makes the
    /// item complex and forces a full save).
    pub fn set_door_id(&mut self, id: u8) {
        self.set_attribute(ItemAttribute::HouseDoorId(id), |attr| {
            matches!(attr, ItemAttribute::HouseDoorId(_))
        });
    }

    /// `Depot::getDepotID`: the original stores the id in a
    /// `uint8_t`, so a wider file value reads back truncated.
    pub fn depot_id(&self) -> u8 {
        self.attributes
            .iter()
            .rev()
            .find_map(|attr| match attr {
                ItemAttribute::DepotId(value) => Some(*value as u8),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// `Depot::setDepotID`.
    pub fn set_depot_id(&mut self, id: u8) {
        self.set_attribute(ItemAttribute::DepotId(u16::from(id)), |attr| {
            matches!(attr, ItemAttribute::DepotId(_))
        });
    }

    /// `Teleport::getDestination`: (0, 0, 0) when unset.
    pub fn teleport_destination(&self) -> Position {
        self.attributes
            .iter()
            .rev()
            .find_map(|attr| match attr {
                ItemAttribute::TeleportDestination(position) => Some(*position),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// `Teleport::setDestination`.
    pub fn set_teleport_destination(&mut self, destination: Position) {
        self.set_attribute(ItemAttribute::TeleportDestination(destination), |attr| {
            matches!(attr, ItemAttribute::TeleportDestination(_))
        });
    }

    /// `Teleport::hasDestination` (`Position::isValid`).
    pub fn has_destination(&self) -> bool {
        self.teleport_destination().is_valid()
    }

    /// `Container::getItemCount`.
    pub fn item_count(&self) -> usize {
        self.children.len()
    }

    /// `Container::getItem`: `None` past the end.
    pub fn get_item(&self, index: usize) -> Option<&Item> {
        self.children.get(index)
    }

    /// `Item::getText`: empty when unset.
    pub fn text(&self) -> &[u8] {
        self.attributes
            .iter()
            .rev()
            .find_map(|attr| match attr {
                ItemAttribute::Text(value) => Some(value.as_slice()),
                _ => None,
            })
            .unwrap_or(&[])
    }

    /// `Item::setText`.
    pub fn set_text(&mut self, text: Vec<u8>) {
        self.set_attribute(ItemAttribute::Text(text), |attr| {
            matches!(attr, ItemAttribute::Text(_))
        });
    }

    /// `Item::getDescription`: empty when unset.
    pub fn description(&self) -> &[u8] {
        self.attributes
            .iter()
            .rev()
            .find_map(|attr| match attr {
                ItemAttribute::Description(value) => Some(value.as_slice()),
                _ => None,
            })
            .unwrap_or(&[])
    }

    /// `Item::setDescription`.
    pub fn set_description(&mut self, description: Vec<u8>) {
        self.set_attribute(ItemAttribute::Description(description), |attr| {
            matches!(attr, ItemAttribute::Description(_))
        });
    }

    /// `Item::setActionID`.
    pub fn set_action_id(&mut self, id: u16) {
        self.set_attribute(ItemAttribute::ActionId(id), |attr| {
            matches!(attr, ItemAttribute::ActionId(_))
        });
    }

    /// `Item::setUniqueID`.
    pub fn set_unique_id(&mut self, id: u16) {
        self.set_attribute(ItemAttribute::UniqueId(id), |attr| {
            matches!(attr, ItemAttribute::UniqueId(_))
        });
    }

    /// Replace the first attribute of a kind and drop any later
    /// duplicates, like `setAttribute` overwriting the original's
    /// attribute-map entry. Position is kept, so serialization
    /// order only changes for items that carried duplicates.
    fn set_attribute(
        &mut self,
        attribute: ItemAttribute,
        is_kind: impl Fn(&ItemAttribute) -> bool,
    ) {
        let mut replaced = false;
        self.attributes.retain_mut(|attr| {
            if is_kind(attr) {
                if replaced {
                    return false;
                }
                *attr = attribute.clone();
                replaced = true;
            }
            true
        });
        if !replaced {
            self.attributes.push(attribute);
        }
    }
}

/// Internal tile state (`TILESTATE_*` statflags in `tile.h`): the
/// second half of the original's flags union, recomputed by
/// `Tile::update` and never serialized. The values deliberately
/// reuse the map-flag bit positions; the two halves are separate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TileStatFlags(pub u16);

impl TileStatFlags {
    pub const NONE: Self = Self(0);
    pub const SELECTED: Self = Self(0x0001);
    pub const UNIQUE: Self = Self(0x0002);
    pub const BLOCKING: Self = Self(0x0004);
    pub const OP_BORDER: Self = Self(0x0008);
    pub const HAS_TABLE: Self = Self(0x0010);
    pub const HAS_CARPET: Self = Self(0x0020);
    pub const MODIFIED: Self = Self(0x0040);

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// `INVALID_MINIMAP_COLOR`: the cached colour has not been computed.
pub const INVALID_MINIMAP_COLOR: u8 = 0xFF;

/// The item-type facts `Tile::update` and friends read through
/// `g_items` in the original (`ItemType` + sprite minimap colour).
/// `rme-core` has no item database, so callers classify by id —
/// `ItemDatabase::tile_item_class` in `rme-data` is the real one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TileItemClass {
    pub unpassable: bool,
    pub optional_border: bool,
    pub table: bool,
    pub carpet: bool,
    pub wall: bool,
    pub border: bool,
    pub metaitem: bool,
    /// Sprite minimap colour; 0 = none. The original reads a `u8`
    /// from the sprite, so wider database values truncate.
    pub minimap_color: u8,
    pub ground_speed: u16,
}

#[derive(Debug, Clone)]
pub struct Tile {
    pub flags: TileFlags,
    pub house_id: Option<u32>,
    /// Ground item stored compactly in the tile payload (`OTBM_ATTR_ITEM`).
    /// A ground item with attributes is written as a child item node by the
    /// original editor and lands in `items` on load until the item database
    /// can classify it — same ambiguity the C++ loader resolves via item
    /// types.
    pub ground: Option<Item>,
    pub items: Vec<Item>,
    pub zones: BTreeSet<u16>,
    /// Editor-only state (`TILESTATE_OP_BORDER`): the user asked for the
    /// optional (gravel) border on this tile. Not stored in OTBM; the
    /// original derives it from optional-border items on load. Kept
    /// in sync with the `OP_BORDER` statflag by `set_optional_border`
    /// and `update`; the ground engine also writes it directly.
    pub optional_border: bool,
    /// `statflags`: selected/unique/blocking/table/carpet/modified,
    /// recomputed by `update`. Editor-only, never serialized, and
    /// ignored by equality (like `Item::selected`) so mirroring the
    /// selection or marking a tile modified cannot manufacture
    /// undo entries from snapshot diffs.
    pub stat_flags: TileStatFlags,
    /// Cached minimap colour (`Tile::minimapColor`), invalid until
    /// `update` computes it. Editor-only; ignored by equality.
    pub cached_minimap_color: u8,
    pub unknown_children: Vec<Node>,
    pub unknown_tail: Vec<u8>,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            flags: TileFlags::NONE,
            house_id: None,
            ground: None,
            items: Vec::new(),
            zones: BTreeSet::new(),
            optional_border: false,
            stat_flags: TileStatFlags::NONE,
            cached_minimap_color: INVALID_MINIMAP_COLOR,
            unknown_children: Vec::new(),
            unknown_tail: Vec::new(),
        }
    }
}

impl PartialEq for Tile {
    fn eq(&self, other: &Self) -> bool {
        self.flags == other.flags
            && self.house_id == other.house_id
            && self.ground == other.ground
            && self.items == other.items
            && self.zones == other.zones
            && self.optional_border == other.optional_border
            && self.unknown_children == other.unknown_children
            && self.unknown_tail == other.unknown_tail
    }
}

impl Tile {
    pub fn is_empty(&self) -> bool {
        self.ground.is_none()
            && self.items.is_empty()
            && self.house_id.is_none()
            && self.zones.is_empty()
            && self.unknown_children.is_empty()
            && self.unknown_tail.is_empty()
            && self.flags.is_empty()
    }

    /// The tile half of `Tile::empty()` as the OTBM writer sees
    /// it: flags, house and zones do not keep a tile alive, so a
    /// flags-/house-/zones-only tile is not written. (Spawn
    /// centres, house exits and waypoints also keep a tile; those
    /// live in the map registries and are checked by the writer.)
    /// Preserved unknown data still counts, as everywhere here.
    pub fn is_otbm_empty(&self) -> bool {
        self.ground.is_none()
            && self.items.is_empty()
            && self.unknown_children.is_empty()
            && self.unknown_tail.is_empty()
    }

    pub fn top_item(&self) -> Option<&Item> {
        self.items.last().or(self.ground.as_ref())
    }

    /// `Tile::deepCopy`: flags (both halves), house, zones and the
    /// optional-border state carry over, ground/items are deep
    /// copies (selection kept, animation frame reset). Creatures,
    /// spawns and house exits live in the map registries here, not
    /// on the tile, so — like the original's spawn-count/exit
    /// comment — they do not transfer. The cached minimap colour
    /// does not transfer either: the copy starts invalid, as the
    /// original constructor leaves it.
    pub fn deep_copy(&self) -> Self {
        Self {
            flags: self.flags,
            house_id: self.house_id,
            ground: self.ground.as_ref().map(Item::deep_copy),
            items: self.items.iter().map(Item::deep_copy).collect(),
            zones: self.zones.clone(),
            optional_border: self.optional_border,
            stat_flags: self.stat_flags,
            cached_minimap_color: INVALID_MINIMAP_COLOR,
            unknown_children: self.unknown_children.clone(),
            unknown_tail: self.unknown_tail.clone(),
        }
    }

    /// `Tile::merge` for the parts a tile owns here: PZ is OR-ed in
    /// (other map flags are not), a nonzero house id overwrites,
    /// the other's ground replaces ours, and its items are added
    /// through `add_item` (the original's `Tile::addItem` ordering
    /// needs item types, so the caller supplies it). Monsters,
    /// spawns and NPCs merge through the map registries instead;
    /// zones and statflags do not merge in the original.
    pub fn merge(&mut self, mut other: Tile, mut add_item: impl FnMut(&mut Tile, Item)) {
        if other.is_pz() {
            self.set_pz(true);
        }
        if other.house_id.is_some_and(|id| id != 0) {
            self.house_id = other.house_id;
        }
        if other.ground.is_some() {
            self.ground = other.ground.take();
        }
        for item in other.items.drain(..) {
            add_item(self, item);
        }
    }

    // --- map flags (`mapflags`) ---

    pub fn is_pz(&self) -> bool {
        self.flags.contains(TileFlags::PROTECTION_ZONE)
    }

    pub fn set_pz(&mut self, pz: bool) {
        if pz {
            self.flags.insert(TileFlags::PROTECTION_ZONE);
        } else {
            self.flags.remove(TileFlags::PROTECTION_ZONE);
        }
    }

    pub fn is_pvp(&self) -> bool {
        self.flags.contains(TileFlags::PVP_ZONE)
    }

    pub fn is_no_pvp(&self) -> bool {
        self.flags.contains(TileFlags::NO_PVP)
    }

    pub fn is_no_logout(&self) -> bool {
        self.flags.contains(TileFlags::NO_LOGOUT)
    }

    /// `getMapFlags`: the low 16 bits, as in the original union.
    pub fn map_flags(&self) -> u16 {
        self.flags.0 as u16
    }

    /// `setMapFlags`: ORs the given bits in, never clears.
    pub fn set_map_flags(&mut self, flags: u16) {
        self.flags.0 |= u32::from(flags);
    }

    pub fn unset_map_flags(&mut self, flags: u16) {
        self.flags.0 &= !u32::from(flags);
    }

    // --- stat flags (`statflags`) ---

    pub fn stat_flags(&self) -> u16 {
        self.stat_flags.0
    }

    /// `setStatFlags`: ORs the given bits in, never clears.
    pub fn set_stat_flags(&mut self, flags: u16) {
        self.stat_flags.0 |= flags;
        self.optional_border = self.stat_flags.contains(TileStatFlags::OP_BORDER);
    }

    pub fn unset_stat_flags(&mut self, flags: u16) {
        self.stat_flags.0 &= !flags;
        self.optional_border = self.stat_flags.contains(TileStatFlags::OP_BORDER);
    }

    pub fn is_modified(&self) -> bool {
        self.stat_flags.contains(TileStatFlags::MODIFIED)
    }

    pub fn modify(&mut self) {
        self.stat_flags.insert(TileStatFlags::MODIFIED);
    }

    pub fn unmodify(&mut self) {
        self.stat_flags.remove(TileStatFlags::MODIFIED);
    }

    pub fn is_blocking(&self) -> bool {
        self.stat_flags.contains(TileStatFlags::BLOCKING)
    }

    pub fn is_selected(&self) -> bool {
        self.stat_flags.contains(TileStatFlags::SELECTED)
    }

    pub fn has_unique_item(&self) -> bool {
        self.stat_flags.contains(TileStatFlags::UNIQUE)
    }

    pub fn has_table(&self) -> bool {
        self.stat_flags.contains(TileStatFlags::HAS_TABLE)
    }

    pub fn has_carpet(&self) -> bool {
        self.stat_flags.contains(TileStatFlags::HAS_CARPET)
    }

    pub fn has_optional_border(&self) -> bool {
        self.optional_border
    }

    pub fn set_optional_border(&mut self, enabled: bool) {
        self.optional_border = enabled;
        if enabled {
            self.stat_flags.insert(TileStatFlags::OP_BORDER);
        } else {
            self.stat_flags.remove(TileStatFlags::OP_BORDER);
        }
    }

    // --- house / zones ---

    pub fn is_house_tile(&self) -> bool {
        self.house_id.is_some_and(|id| id != 0)
    }

    pub fn house_id(&self) -> u32 {
        self.house_id.unwrap_or(0)
    }

    /// `setHouse`: `None` (the original's null house) clears to 0.
    pub fn set_house(&mut self, house_id: Option<u32>) {
        self.house_id = house_id.filter(|id| *id != 0);
    }

    pub fn has_zone(&self) -> bool {
        !self.zones.is_empty()
    }

    pub fn has_zone_id(&self, zone: u16) -> bool {
        self.zones.contains(&zone)
    }

    /// `addZone`: zone 0 is ignored, as in the original.
    pub fn add_zone(&mut self, zone: u16) {
        if zone != 0 {
            self.zones.insert(zone);
        }
    }

    pub fn remove_zone(&mut self, zone: u16) {
        self.zones.remove(&zone);
    }

    pub fn remove_zones(&mut self) {
        self.zones.clear();
    }

    // --- items ---

    pub fn has_items(&self) -> bool {
        self.ground.is_some() || !self.items.is_empty()
    }

    pub fn has_ground(&self) -> bool {
        self.ground.is_some()
    }

    /// `hasBorders`: only the bottom item counts.
    pub fn has_borders(&self, classify: impl Fn(u16) -> TileItemClass) -> bool {
        self.items
            .first()
            .is_some_and(|item| classify(item.id).border)
    }

    /// `getItemAt`: index 0 is the ground when present, then items
    /// in stored order; out of range (or negative in the original)
    /// is `None`.
    pub fn item_at(&self, index: usize) -> Option<&Item> {
        match (&self.ground, index) {
            (Some(ground), 0) => Some(ground),
            (Some(_), _) => self.items.get(index - 1),
            (None, _) => self.items.get(index),
        }
    }

    /// `getTopItem`: topmost non-metaitem, ground last. (`top_item`
    /// is the unclassified variant used where no database is at
    /// hand; it does not skip metaitems.)
    pub fn top_visible_item(&self, classify: impl Fn(u16) -> TileItemClass) -> Option<&Item> {
        self.items
            .iter()
            .rev()
            .find(|item| !classify(item.id).metaitem)
            .or_else(|| self.ground.as_ref().filter(|g| !classify(g.id).metaitem))
    }

    /// `getTopSelectedItem`: like `top_visible_item`, selected only.
    pub fn top_selected_item(&self, classify: impl Fn(u16) -> TileItemClass) -> Option<&Item> {
        self.items
            .iter()
            .rev()
            .find(|item| item.selected && !classify(item.id).metaitem)
            .or_else(|| {
                self.ground
                    .as_ref()
                    .filter(|g| g.selected && !classify(g.id).metaitem)
            })
    }

    /// `getGroundSpeed`: 0 without a (non-meta) ground.
    pub fn ground_speed(&self, classify: impl Fn(u16) -> TileItemClass) -> u16 {
        match &self.ground {
            Some(ground) if !classify(ground.id).metaitem => classify(ground.id).ground_speed,
            _ => 0,
        }
    }

    /// `Tile::hasProperty`: protection-zone tiles answer true for
    /// `ProtectionZone` before any item is consulted (the item
    /// predicate itself always answers false for it); otherwise
    /// any ground/item whose type has the property. The per-item
    /// predicate needs the item type, so the caller supplies it.
    pub fn has_property(
        &self,
        property: ItemProperty,
        item_has_property: impl Fn(&Item, ItemProperty) -> bool,
    ) -> bool {
        if property == ItemProperty::ProtectionZone && self.is_pz() {
            return true;
        }
        self.ground
            .iter()
            .chain(self.items.iter())
            .any(|item| item_has_property(item, property))
    }

    pub fn clear_ground(&mut self) {
        self.ground = None;
    }

    pub fn replace_ground(&mut self, ground: Option<Item>) {
        self.ground = ground;
    }

    /// `addBorderItem`: borders go to the very bottom. The
    /// original only `ASSERT`s the item is a border.
    pub fn add_border_item(&mut self, item: Item) {
        self.items.insert(0, item);
    }

    /// `cleanBorders`: removes the leading run of border items
    /// only — borders are expected at the bottom, so the scan
    /// stops at the first non-border and leaves any later ones.
    pub fn clean_borders(&mut self, classify: impl Fn(u16) -> TileItemClass) {
        let leading = self
            .items
            .iter()
            .take_while(|item| classify(item.id).border)
            .count();
        self.items.drain(..leading);
    }

    /// `getWall` / `getCarpet` / `getTable`: first matching item
    /// in stored order.
    pub fn wall_item(&self, classify: impl Fn(u16) -> TileItemClass) -> Option<&Item> {
        self.items.iter().find(|item| classify(item.id).wall)
    }

    pub fn carpet_item(&self, classify: impl Fn(u16) -> TileItemClass) -> Option<&Item> {
        self.items.iter().find(|item| classify(item.id).carpet)
    }

    pub fn table_item(&self, classify: impl Fn(u16) -> TileItemClass) -> Option<&Item> {
        self.items.iter().find(|item| classify(item.id).table)
    }

    /// `cleanWalls` / `cleanTables`: every matching item goes,
    /// wherever it sits (unlike `clean_borders`).
    pub fn clean_walls(&mut self, classify: impl Fn(u16) -> TileItemClass) {
        self.items.retain(|item| !classify(item.id).wall);
    }

    pub fn clean_tables(&mut self, classify: impl Fn(u16) -> TileItemClass) {
        self.items.retain(|item| !classify(item.id).table);
    }

    // --- selection ---

    /// `Tile::select` for the parts a tile owns: ground and every
    /// item (never container contents), plus the statflag. An
    /// entirely empty tile is left alone, as in the original
    /// (`size() == 0` there also counts creatures/spawns, which
    /// the editor's selection sync handles at map level).
    pub fn select(&mut self) {
        if self.ground.is_none() && self.items.is_empty() {
            return;
        }
        if let Some(ground) = &mut self.ground {
            ground.select();
        }
        for item in &mut self.items {
            item.select();
        }
        self.stat_flags.insert(TileStatFlags::SELECTED);
    }

    pub fn deselect(&mut self) {
        if let Some(ground) = &mut self.ground {
            ground.deselect();
        }
        for item in &mut self.items {
            item.deselect();
        }
        self.stat_flags.remove(TileStatFlags::SELECTED);
    }

    /// `selectGround`: ground plus the leading border run.
    pub fn select_ground(&mut self, classify: impl Fn(u16) -> TileItemClass) {
        let mut selected = false;
        if let Some(ground) = &mut self.ground {
            ground.select();
            selected = true;
        }
        for item in &mut self.items {
            if !classify(item.id).border {
                break;
            }
            item.select();
            selected = true;
        }
        if selected {
            self.stat_flags.insert(TileStatFlags::SELECTED);
        }
    }

    /// `deselectGround`: ground plus the leading border run. The
    /// original does not clear the statflag here (only `deselect`
    /// and `update` do), so a tile can stay flagged selected with
    /// nothing selected until the next update.
    pub fn deselect_ground(&mut self, classify: impl Fn(u16) -> TileItemClass) {
        if let Some(ground) = &mut self.ground {
            ground.deselect();
        }
        for item in &mut self.items {
            if !classify(item.id).border {
                break;
            }
            item.deselect();
        }
    }

    /// `getSelectedItems`: empty unless the tile itself is flagged
    /// selected, then the selected ground (first) and items.
    pub fn selected_items(&self) -> Vec<&Item> {
        if !self.is_selected() {
            return Vec::new();
        }
        self.ground
            .iter()
            .chain(self.items.iter())
            .filter(|item| item.selected)
            .collect()
    }

    /// `popSelectedItems`: removes and returns the selected ground
    /// and items, clearing the statflag. Without
    /// `ignore_tile_selected`, an unflagged tile pops nothing.
    pub fn pop_selected_items(&mut self, ignore_tile_selected: bool) -> Vec<Item> {
        if !ignore_tile_selected && !self.is_selected() {
            return Vec::new();
        }
        let mut popped = Vec::new();
        if self.ground.as_ref().is_some_and(|g| g.selected) {
            popped.push(self.ground.take().expect("checked above"));
        }
        let mut kept = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            if item.selected {
                popped.push(item);
            } else {
                kept.push(item);
            }
        }
        self.items = kept;
        self.stat_flags.remove(TileStatFlags::SELECTED);
        popped
    }

    // --- derived state (`Tile::update`) ---

    /// `updateStateForItem`: fold one item into the statflags and
    /// cached minimap colour. Used by the loader (`addLoadedItem`)
    /// as items arrive; `update` recomputes from scratch instead.
    pub fn update_state_for_item(&mut self, item: &Item, class: TileItemClass) {
        self.fold_item_state(item.selected, item.unique_id(), class);
    }

    fn fold_item_state(&mut self, selected: bool, unique_id: Option<u16>, class: TileItemClass) {
        if selected {
            self.stat_flags.insert(TileStatFlags::SELECTED);
        }
        if unique_id.is_some_and(|uid| uid != 0) {
            self.stat_flags.insert(TileStatFlags::UNIQUE);
        }
        if class.minimap_color != 0 {
            self.cached_minimap_color = class.minimap_color;
        }
        if class.unpassable {
            self.stat_flags.insert(TileStatFlags::BLOCKING);
        }
        if class.optional_border {
            self.set_optional_border(true);
        }
        if class.table {
            self.stat_flags.insert(TileStatFlags::HAS_TABLE);
        }
        if class.carpet {
            self.stat_flags.insert(TileStatFlags::HAS_CARPET);
        }
    }

    /// `finalizeLoadedState`: a tile with neither ground nor items
    /// is blocking (void), unless something already flagged it.
    pub fn finalize_loaded_state(&mut self) {
        if !self.is_blocking() && self.ground.is_none() && self.items.is_empty() {
            self.stat_flags.insert(TileStatFlags::BLOCKING);
        }
    }

    /// `Tile::update`: recompute the statflags and cached minimap
    /// colour from the tile's contents. Only `MODIFIED` survives
    /// the reset. `creature_selected` covers the original's
    /// spawn/monster/NPC selection checks, which live in the map
    /// registries here. Ground quirks preserved: a ground item
    /// never contributes table/carpet/optional-border state (only
    /// selected/unique/blocking/minimap), and the last nonzero
    /// minimap colour in ground-then-items order wins the cache.
    /// A tile with no ground and no items ends up blocking.
    pub fn update(&mut self, classify: impl Fn(u16) -> TileItemClass, creature_selected: bool) {
        let modified = self.is_modified();
        self.stat_flags = TileStatFlags::NONE;
        if modified {
            self.stat_flags.insert(TileStatFlags::MODIFIED);
        }
        self.cached_minimap_color = INVALID_MINIMAP_COLOR;
        self.optional_border = false;
        if creature_selected {
            self.stat_flags.insert(TileStatFlags::SELECTED);
        }
        if let Some(ground) = &self.ground {
            let class = classify(ground.id);
            if ground.selected {
                self.stat_flags.insert(TileStatFlags::SELECTED);
            }
            if class.unpassable {
                self.stat_flags.insert(TileStatFlags::BLOCKING);
            }
            if ground.unique_id().is_some_and(|uid| uid != 0) {
                self.stat_flags.insert(TileStatFlags::UNIQUE);
            }
            if class.minimap_color != 0 {
                self.cached_minimap_color = class.minimap_color;
            }
        }
        let states: Vec<(bool, Option<u16>, TileItemClass)> = self
            .items
            .iter()
            .map(|item| (item.selected, item.unique_id(), classify(item.id)))
            .collect();
        for (selected, unique_id, class) in states {
            self.fold_item_state(selected, unique_id, class);
        }
        self.finalize_loaded_state();
    }

    /// `getMiniMapColor`: the cached colour when computed (a
    /// cached 0xFF reads as "not computed", as in the original),
    /// else the topmost item colour, else the ground's (even 0),
    /// else 0.
    pub fn minimap_color(&self, classify: impl Fn(u16) -> TileItemClass) -> u8 {
        if self.cached_minimap_color != INVALID_MINIMAP_COLOR {
            return self.cached_minimap_color;
        }
        for item in self.items.iter().rev() {
            let color = classify(item.id).minimap_color;
            if color != 0 {
                return color;
            }
        }
        match &self.ground {
            Some(ground) => classify(ground.id).minimap_color,
            None => 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Town {
    pub id: u32,
    pub name: Vec<u8>,
    pub temple: Position,
    pub unknown_tail: Vec<u8>,
}

impl Town {
    pub fn name_lossy(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Waypoint {
    pub name: Vec<u8>,
    pub position: Position,
    pub unknown_tail: Vec<u8>,
}

impl Waypoint {
    pub fn name_lossy(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }
}

/// A house record (`house.h` `House`). There is deliberately no
/// stored size: the original never reads the houses-XML `size`
/// attribute, and every writer recomputes `House::size()` from the
/// house tiles (see [`Map::house_size`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct House {
    pub id: u32,
    pub name: String,
    pub exit: Position,
    pub rent: i32,
    pub guildhall: bool,
    pub town_id: u32,
    pub client_id: u32,
    pub beds: u32,
}

impl House {
    /// `House::getDescription`: the house-list label.
    pub fn description(&self) -> String {
        format!(
            "{} (ID:{}; Rent: {}; Max Beds: {})",
            self.name, self.id, self.rent, self.beds
        )
    }
}

/// Item-type classification `House::size()` consults through
/// `Item::isWall`/`isTable`/`isDoor`/`isMetaItem` (`g_items` plus
/// the wall/table brush loaders in the original). `None` at the
/// call sites means no item database is loaded, so every type
/// classifies as the original's default `ItemType`: not wall, not
/// table, not door, not metaitem.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HouseItemClassification {
    pub wall_ids: HashSet<u16>,
    pub table_ids: HashSet<u16>,
    pub door_ids: HashSet<u16>,
    pub metaitem_ids: HashSet<u16>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Zone {
    pub id: u16,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnedCreature {
    pub name: String,
    /// Offset from the spawn centre.
    pub x: i32,
    pub y: i32,
    /// Absolute floor (the spawn XML `z`, which the original
    /// writes as the spawn centre's z), not an offset.
    pub z: i32,
    pub spawn_time: i32,
    pub direction: Option<i32>,
    pub weight: Option<u8>,
    /// `Monster::saved` / `Npc::saved`: transient claim flag the
    /// spawn writers set while scanning overlapping spawn squares
    /// so a creature is written under the first spawn covering it
    /// only, then reset. Never serialized; `deepCopy` (our
    /// `Clone`) preserves it, as in the original.
    pub saved: bool,
    /// `Monster::selected` / `Npc::selected`: editor-only, never
    /// serialized, preserved by `deepCopy`/`Clone`. The editor's
    /// entity `Selection` is the source of truth and mirrors into
    /// this flag (see `Selection::sync_creature_selection_flags`).
    pub selected: bool,
}

impl SpawnedCreature {
    /// Absolute tile position within a spawn area centred at
    /// `centre` (x/y are offsets, z is absolute).
    pub fn position(&self, centre: Position) -> Position {
        Position::new(centre.x + self.x, centre.y + self.y, self.z)
    }

    /// `Monster::isSaved` / `Npc::isSaved`.
    pub fn is_saved(&self) -> bool {
        self.saved
    }

    /// `Monster::save` / `Npc::save` (claim for the spawn writer).
    pub fn save(&mut self) {
        self.saved = true;
    }

    /// `Monster::reset` / `Npc::reset` (release the claim).
    pub fn reset(&mut self) {
        self.saved = false;
    }

    /// `Monster::isSelected` / `Npc::isSelected`.
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// `Monster::select` / `Npc::select`.
    pub fn select(&mut self) {
        self.selected = true;
    }

    /// `Monster::deselect` / `Npc::deselect`.
    pub fn deselect(&mut self) {
        self.selected = false;
    }

    /// `Monster::DirID2Name` / `Npc::DirID2Name` (identical
    /// tables; anything outside NORTH..WEST reads "Unknown").
    pub fn direction_name(direction: i32) -> &'static str {
        match direction {
            0 => "North",
            1 => "East",
            2 => "South",
            3 => "West",
            _ => "Unknown",
        }
    }

    /// `Monster::DirName2ID` / `Npc::DirName2ID`: case-insensitive
    /// name lookup, unknown names fall back to SOUTH (not NORTH,
    /// the constructor default).
    pub fn direction_from_name(name: &str) -> i32 {
        match name.to_ascii_lowercase().as_str() {
            "north" => 0,
            "east" => 1,
            "south" => 2,
            "west" => 3,
            _ => 2,
        }
    }
}

/// A monster/NPC spawn centre: the original's `SpawnMonster` /
/// `SpawnNpc` (size + selected flag) fused with the centre
/// position its registry (`SpawnsMonster` / `SpawnsNpc`, a
/// `std::set<Position>`) keys on and the creatures the spawn
/// XML lists under it (on tiles in the original). The two
/// original classes are identical apart from the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnArea {
    pub center: Position,
    /// `SpawnMonster::size` / `SpawnNpc::size` (the spawn radius).
    pub radius: i32,
    pub creatures: Vec<SpawnedCreature>,
    /// `SpawnMonster::selected` / `SpawnNpc::selected`:
    /// editor-only, never serialized, preserved by `deepCopy`
    /// (our `Clone`). The editor's entity `Selection` is the
    /// source of truth and mirrors into this flag (see
    /// `Selection::sync_creature_selection_flags`).
    pub selected: bool,
}

impl Default for SpawnArea {
    /// `SpawnMonster()` / `SpawnNpc()`: default size 3, unselected.
    fn default() -> Self {
        Self {
            center: Position::default(),
            radius: 3,
            creatures: Vec::new(),
            selected: false,
        }
    }
}

impl SpawnArea {
    /// `SpawnMonster(size)` / `SpawnNpc(size)` at `center`.
    pub fn new(center: Position, radius: i32) -> Self {
        let mut area = Self {
            center,
            ..Self::default()
        };
        area.set_size(radius);
        area
    }

    /// `getSize`.
    pub fn get_size(&self) -> i32 {
        self.radius
    }

    /// `setSize`: the original only `ASSERT`s `0 <= size < 100`
    /// (compiled out in release), so out-of-range sizes from
    /// files are kept verbatim.
    pub fn set_size(&mut self, size: i32) {
        debug_assert!((0..100).contains(&size));
        self.radius = size;
    }

    /// `isSelected`.
    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// `select`.
    pub fn select(&mut self) {
        self.selected = true;
    }

    /// `deselect`.
    pub fn deselect(&mut self) {
        self.selected = false;
    }

    /// The original `operator==`/`operator!=`: compares the size
    /// only — "Does not compare selection!" (centre and creatures
    /// live outside the spawn object in the original).
    pub fn has_same_size(&self, other: &Self) -> bool {
        self.radius == other.radius
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Otbm(rme_otbm::Error),
    InvalidHeader(&'static str),
    /// Legacy OTMM load failure, with the original `IOMap` error text.
    InvalidOtmm(&'static str),
    /// OTBM load failure with the original `IOMap` error text
    /// verbatim (no prefix), e.g. answering No to the unsupported
    /// version prompt.
    InvalidOtbm(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Otbm(error) => write!(f, "{error}"),
            Self::InvalidHeader(message) => write!(f, "invalid OTBM header: {message}"),
            Self::InvalidOtmm(message) | Self::InvalidOtbm(message) => {
                write!(f, "{message}")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<rme_otbm::Error> for Error {
    fn from(error: rme_otbm::Error) -> Self {
        Self::Otbm(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Which subclass `Item::Create` would make for a type, deciding
/// which OTBM attributes/children the item reads and writes
/// (precedence depot > container > teleport > door).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OtbmItemKind {
    #[default]
    Plain,
    Container,
    Teleport,
    Door,
    Depot,
}

/// The item-database facts OTBM load/save consult through
/// `g_items`, extracted by the caller so `rme-core` stays
/// database-free (the OTMM classification pattern). An id absent
/// from every set is an unknown/plain type, as
/// `g_items.getItemType` returning the dummy type in the original:
/// unknown ids always create, known spriteless non-metaitems do
/// not (`rejected_ids`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OtbmItemClassification {
    /// `ItemType::isMetaItem`: never saved (ground or tile item).
    pub metaitem_ids: BTreeSet<u16>,
    /// Known types `Item::Create` refuses: no sprite and not a
    /// metaitem. Id 0 is always refused, classification or not
    /// (in classified mode).
    pub rejected_ids: BTreeSet<u16>,
    /// `ITEM_GROUP_GROUND` types: a loaded item becomes the ground.
    pub ground_ids: BTreeSet<u16>,
    /// Border piece id -> ground id it stands in for
    /// (`ground_equivalent`, nonzero values only).
    pub ground_equivalents: BTreeMap<u16, u16>,
    /// Ground ids some border piece stands in for
    /// (`has_equivalent`): suppressed on save when a matching
    /// border is on the tile, written as a node otherwise.
    pub has_equivalent_ids: BTreeSet<u16>,
    /// Stackable/splash/fluid-container types: the exact OTBM 1
    /// subtype-byte predicate and the OTBM >= 2 `COUNT` synthesis
    /// predicate (narrower than `has_subtype_ids`).
    pub subtype_byte_ids: BTreeSet<u16>,
    /// `itemTypeHasSubtype`: subtype is meaningful (`getSubtype`
    /// masks to 0 for the rest).
    pub has_subtype_ids: BTreeSet<u16>,
    /// Client/extra-charged types: legacy `CHARGES` synthesis.
    pub charged_ids: BTreeSet<u16>,
    /// `Item::Create(id)` default subtype by id for subtype
    /// types (liquid none/water, charge count, else 1): what an
    /// editor-created item without a count/charges attribute
    /// synthesizes on save, where a loaded one synthesizes 0.
    /// Subclass kinds ignore it (their constructors pass 0).
    pub default_subtypes: BTreeMap<u16, u16>,
    /// Non-plain kinds by id; absent means [`OtbmItemKind::Plain`].
    pub kinds: BTreeMap<u16, OtbmItemKind>,
}

impl OtbmItemClassification {
    pub fn kind(&self, id: u16) -> OtbmItemKind {
        self.kinds.get(&id).copied().unwrap_or_default()
    }

    /// `Item::Create(id, type)` refusing: id 0, or a known
    /// spriteless non-metaitem.
    pub fn rejects(&self, id: u16) -> bool {
        id == 0 || self.rejected_ids.contains(&id)
    }
}

/// Options that depend on data outside the map file itself.
#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// Item ids whose OTBM 1 encoding carries a subtype byte after the id
    /// (stackable, splash and fluid-container types).
    pub subtype_item_ids: HashSet<u16>,
    /// Item-database classification. `None` (the default) is the
    /// preservational load: every item is kept verbatim, ground is
    /// decided by encoding, unknown attribute tails survive.
    /// `Some` mirrors the original's classified load
    /// (`Item::Create` rejection, `Tile::addLoadedItem` ground
    /// routing/border synthesis, subclass attribute/children
    /// gating, attribute-map quirks) over the streaming
    /// `BinaryNode` traversal, so damaged files load partially
    /// instead of failing.
    pub classification: Option<OtbmItemClassification>,
    /// The answer to the original's Yes/No prompt for a version
    /// past `MAP_OTBM_LAST_VERSION` (signed compare, so
    /// `0xFFFF_FFFF` passes silently): `Some(true)` loads with
    /// the "Unsupported or damaged map version" warning,
    /// `Some(false)` fails with "Unsupported OTBM version, could
    /// not load map", and `None` (headless default) loads with
    /// the warning as if Yes.
    pub allow_unsupported_version: Option<bool>,
}

impl LoadOptions {
    fn subtype_byte(&self, id: u16) -> bool {
        self.subtype_item_ids.contains(&id)
            || self
                .classification
                .as_ref()
                .is_some_and(|class| class.subtype_byte_ids.contains(&id))
    }
}

/// Canonical-save inputs (`IOMapOTBM::saveMap`): the original
/// writer re-derives the header and item attributes from the map
/// version, settings and item database instead of re-emitting the
/// loaded bytes. [`Map::save_bytes`] stays preservational;
/// [`Map::save_bytes_with`] is the C++-shaped writer.
#[derive(Debug, Clone, Default)]
pub struct SaveOptions {
    /// Item classification for count/charges synthesis, subclass
    /// gating and meta/equivalent suppression. `None` canonicalizes
    /// from attribute presence alone.
    pub classification: Option<OtbmItemClassification>,
    /// `Config::SAVE_WITH_OTB_MAGIC_NUMBER` (default off: the
    /// identifier is four zero bytes; OTGZ always writes `OTBM`
    /// and does not go through here).
    pub save_with_otb_magic_number: bool,
}

#[derive(Debug, Clone)]
pub struct Map {
    pub identifier: [u8; 4],
    pub root_type: u8,
    /// Raw OTBM version value: 0 = OTBM 1, 1 = OTBM 2, ..., 5 = OTBM 6.
    pub otbm_version: u32,
    pub width: u16,
    pub height: u16,
    pub major_item_version: Option<u32>,
    pub minor_item_version: Option<u32>,
    pub root_unknown_tail: Vec<u8>,
    pub descriptions: Vec<Vec<u8>>,
    pub spawn_monster_file: Option<Vec<u8>>,
    pub spawn_npc_file: Option<Vec<u8>>,
    pub house_file: Option<Vec<u8>>,
    pub zone_file: Option<Vec<u8>>,
    pub header_unknown_tail: Vec<u8>,
    pub tiles: BTreeMap<Position, Tile>,
    pub towns: Vec<Town>,
    pub waypoints: Vec<Waypoint>,
    pub houses: Vec<House>,
    /// `Houses::max_house_id`: the highest house id ever added to
    /// this map. Editor-only state (not serialized); removing a
    /// house never lowers it, so `getEmptyID` never reuses an id.
    pub max_house_id: u32,
    pub zones: Vec<Zone>,
    pub monster_spawns: Vec<SpawnArea>,
    pub npc_spawns: Vec<SpawnArea>,
    /// `OTBM_MAP_DATA` children that are not tile areas/towns/waypoints.
    pub unknown_children: Vec<Node>,
    /// Non-fatal problems found while loading, mirroring the C++ warnings.
    pub warnings: Vec<String>,
    // --- Editor-only state (`map.h`), never serialized and
    // ignored by equality, like `max_house_id`. ---
    /// `Map::name`: the map name (file name with extension after
    /// `open`), not the same as `filename`.
    pub name: String,
    /// `Map::filename`: full path the map was opened from / will
    /// be saved to; empty means it has no file yet.
    pub filename: String,
    /// `Map::error`: last load error, empty when none.
    pub error: String,
    /// `Map::has_changed`: any change since the last save.
    pub has_changed: bool,
    /// `Map::unnamed`: the map has yet to receive a name (set by
    /// the editor for a fresh Untitled map, cleared by
    /// `flag_as_named` and by the external-filename setters).
    pub unnamed: bool,
    /// `Map::uniqueIds`: unique ids present on the map, maintained
    /// by `set_tile`/`swap_tile` through `update_unique_ids`.
    pub unique_ids: Vec<u16>,
}

/// Equality of the map content plus load warnings. Editor-only
/// state (`name`, `filename`, `error`, `has_changed`, `unnamed`,
/// `unique_ids`, `max_house_id`) is ignored, as with `Tile`'s
/// statflags, so opening or editing a map cannot by itself make
/// two otherwise identical maps unequal. `semantic_eq` is the
/// looser comparison (it also ignores warnings and empty tiles).
impl PartialEq for Map {
    fn eq(&self, other: &Self) -> bool {
        self.identifier == other.identifier
            && self.root_type == other.root_type
            && self.otbm_version == other.otbm_version
            && self.width == other.width
            && self.height == other.height
            && self.major_item_version == other.major_item_version
            && self.minor_item_version == other.minor_item_version
            && self.root_unknown_tail == other.root_unknown_tail
            && self.descriptions == other.descriptions
            && self.spawn_monster_file == other.spawn_monster_file
            && self.spawn_npc_file == other.spawn_npc_file
            && self.house_file == other.house_file
            && self.zone_file == other.zone_file
            && self.header_unknown_tail == other.header_unknown_tail
            && self.tiles == other.tiles
            && self.towns == other.towns
            && self.waypoints == other.waypoints
            && self.houses == other.houses
            && self.zones == other.zones
            && self.monster_spawns == other.monster_spawns
            && self.npc_spawns == other.npc_spawns
            && self.unknown_children == other.unknown_children
            && self.warnings == other.warnings
    }
}

impl Default for Map {
    fn default() -> Self {
        Self {
            identifier: rme_otbm::OTBM_IDENTIFIER,
            root_type: node_type::ROOT,
            otbm_version: 2,
            width: 1024,
            height: 1024,
            major_item_version: Some(4),
            minor_item_version: Some(4),
            root_unknown_tail: Vec::new(),
            descriptions: Vec::new(),
            spawn_monster_file: None,
            spawn_npc_file: None,
            house_file: None,
            zone_file: None,
            header_unknown_tail: Vec::new(),
            tiles: BTreeMap::new(),
            towns: Vec::new(),
            waypoints: Vec::new(),
            houses: Vec::new(),
            max_house_id: 0,
            zones: Vec::new(),
            monster_spawns: Vec::new(),
            npc_spawns: Vec::new(),
            unknown_children: Vec::new(),
            warnings: Vec::new(),
            name: String::new(),
            filename: String::new(),
            error: String::new(),
            has_changed: false,
            unnamed: false,
            unique_ids: Vec::new(),
        }
    }
}

impl Map {
    /// `Editor(CopyBuffer&)`'s fresh map: `convert(MapVersion())`
    /// adopts OTBM 5 (raw 4), 2048x2048, `Untitled-N.otbm` with
    /// `Untitled-N-{monster,npc,house,zones}.xml` auxiliaries, the
    /// stock description, `unnamed` set and `doChange()` called
    /// (`GUI::NewMap` clears the changed flag right after).
    pub fn new_untitled(counter: u32) -> Self {
        let stem = format!("Untitled-{counter}");
        Self {
            otbm_version: 4,
            width: 2048,
            height: 2048,
            descriptions: vec![b"No map description available.".to_vec()],
            spawn_monster_file: Some(format!("{stem}-monster.xml").into_bytes()),
            spawn_npc_file: Some(format!("{stem}-npc.xml").into_bytes()),
            house_file: Some(format!("{stem}-house.xml").into_bytes()),
            zone_file: Some(format!("{stem}-zones.xml").into_bytes()),
            name: format!("{stem}.otbm"),
            unnamed: true,
            has_changed: true,
            ..Self::default()
        }
    }

    pub fn load_bytes(bytes: &[u8]) -> Result<Self> {
        Self::load_bytes_with(bytes, &LoadOptions::default())
    }

    pub fn load_bytes_with(bytes: &[u8], options: &LoadOptions) -> Result<Self> {
        if options.classification.is_some() {
            // The original's load: streaming `BinaryNode`
            // traversal, so a damaged file still yields the
            // partial map read so far instead of an error.
            return Self::load_bytes_streaming(bytes, options);
        }
        let document = Document::parse(bytes)?;
        Self::from_document(&document, options)
    }

    /// `IOMapOTBM::loadMap` over a `MemoryNodeFileReadHandle`:
    /// root payload, then the first child must be `OTBM_MAP_DATA`
    /// (anything else is the fatal "Could not get root child
    /// node"), then its children until they run out or a syntax
    /// error / premature end stops the traversal. Whatever was
    /// read is the map; bytes past the map-data node (root
    /// siblings, trailing garbage) are never looked at.
    fn load_bytes_streaming(bytes: &[u8], options: &LoadOptions) -> Result<Self> {
        let (identifier, mut stream) = NodeStream::open(bytes)?;
        let mut map = Map {
            identifier,
            ..Map::default()
        };
        map.read_root_payload(&stream.root_payload(), options.allow_unsupported_version)?;
        let map_data_payload = stream
            .child_payload()
            .filter(|payload| payload.first() == Some(&node_type::MAP_DATA));
        let Some(map_data_payload) = map_data_payload else {
            return Err(Error::InvalidHeader(
                "Could not get root child node. Cannot recover from fatal error!",
            ));
        };
        map.parse_header_classified(&map_data_payload);
        // A premature end inside the map-data payload (or any
        // nested payload) materialises as one empty child node
        // in `child_subtrees`, as the original's stale
        // `last_was_start` hands it to the loop, so each level's
        // type check warns for it in `parse_map_data_children`.
        let children = stream.child_subtrees();
        map.parse_map_data_children(&children, options);
        map.houses.sort_by_key(|house| house.id);
        Ok(map)
    }

    pub fn from_document(document: &Document, options: &LoadOptions) -> Result<Self> {
        let mut map = Map {
            identifier: document.identifier,
            ..Map::default()
        };
        map.read_root_payload(&document.root.payload, options.allow_unsupported_version)?;

        if options.classification.is_some() {
            // Same first-child rule and header semantics as the
            // streaming load, over an already-parsed tree.
            let map_data = document
                .root
                .children
                .first()
                .filter(|node| node.node_type() == Some(node_type::MAP_DATA))
                .ok_or(Error::InvalidHeader(
                    "Could not get root child node. Cannot recover from fatal error!",
                ))?;
            map.parse_header_classified(&map_data.payload);
            map.parse_map_data_children(&map_data.children, options);
            map.houses.sort_by_key(|house| house.id);
            return Ok(map);
        }

        let map_data = document
            .root
            .children
            .iter()
            .find(|node| node.node_type() == Some(node_type::MAP_DATA))
            .ok_or(Error::InvalidHeader("missing OTBM_MAP_DATA child"))?;
        for child in &document.root.children {
            if child.node_type() != Some(node_type::MAP_DATA) {
                map.unknown_children.push(child.clone());
            }
        }
        map.parse_header(map_data);
        map.parse_map_data_children(&map_data.children, options);

        map.houses.sort_by_key(|house| house.id);
        Ok(map)
    }

    fn read_root_payload(
        &mut self,
        payload: &[u8],
        allow_unsupported_version: Option<bool>,
    ) -> Result<()> {
        let mut root = Cursor::new(payload);
        self.root_type = root
            .u8()
            .ok_or(Error::InvalidHeader("root node has no type byte"))?;
        self.otbm_version = root
            .u32()
            .ok_or(Error::InvalidHeader("missing OTBM version"))?;
        // The original prompts here, before width/height are read.
        self.check_unsupported_version(allow_unsupported_version)?;
        self.width = root.u16().ok_or(Error::InvalidHeader("missing width"))?;
        self.height = root.u16().ok_or(Error::InvalidHeader("missing height"))?;
        if root.remaining() >= 8 {
            self.major_item_version = root.u32();
            self.minor_item_version = root.u32();
        } else {
            self.major_item_version = None;
            self.minor_item_version = None;
        }
        self.root_unknown_tail = root.take_rest().to_vec();
        Ok(())
    }

    fn check_unsupported_version(&mut self, allow_unsupported_version: Option<bool>) -> Result<()> {
        // `version.otbm > MAP_OTBM_LAST_VERSION` on the signed
        // enum the file's u32 is cast to, so 0xFFFF_FFFF is -1
        // and passes silently. Yes (or headless `None`) loads
        // with the warning; No fails before anything else is
        // read, with the original error text.
        if self.otbm_version as i32 > 5 {
            if allow_unsupported_version == Some(false) {
                return Err(Error::InvalidOtbm(
                    "Unsupported OTBM version, could not load map",
                ));
            }
            self.warnings
                .push("Unsupported or damaged map version".into());
        }
        Ok(())
    }

    fn parse_map_data_children(&mut self, children: &[Node], options: &LoadOptions) {
        let classified = options.classification.is_some();
        for child in children {
            match child.node_type() {
                Some(node_type::TILE_AREA) => self.parse_tile_area(child, options),
                Some(node_type::TOWNS) => {
                    for town_node in &child.children {
                        self.parse_town(town_node, classified);
                    }
                }
                Some(node_type::WAYPOINTS) => {
                    for waypoint_node in &child.children {
                        self.parse_waypoint(waypoint_node, classified);
                    }
                }
                // The original warns on a node with no type byte
                // and silently skips unknown node types (their
                // subtrees are stepped over by `advance()`).
                None if classified => self.warnings.push("Invalid map node".into()),
                _ if classified => {}
                _ => self.unknown_children.push(child.clone()),
            }
        }
    }

    /// The original's header loop: a single description (last
    /// tag wins), external-file tags last-wins, an invalid
    /// string warns and ends the loop (the failed read leaves
    /// the cursor at the payload end), and an unknown attribute
    /// warns and resyncs on the next byte.
    fn parse_header_classified(&mut self, payload: &[u8]) {
        let mut cursor = Cursor::new(payload);
        let _ = cursor.u8();
        while let Some(attr) = cursor.u8() {
            let warning = match attr {
                attribute::DESCRIPTION => match cursor.string_bytes() {
                    Some(value) => {
                        self.descriptions = vec![value.to_vec()];
                        continue;
                    }
                    None => "Invalid map description tag",
                },
                attribute::EXT_SPAWN_MONSTER_FILE => match cursor.string_bytes() {
                    Some(value) => {
                        self.spawn_monster_file = Some(value.to_vec());
                        continue;
                    }
                    None => "Invalid map spawnmonsterfile tag",
                },
                attribute::EXT_HOUSE_FILE => match cursor.string_bytes() {
                    Some(value) => {
                        self.house_file = Some(value.to_vec());
                        continue;
                    }
                    None => "Invalid map housefile tag",
                },
                attribute::EXT_ZONE_FILE => match cursor.string_bytes() {
                    Some(value) => {
                        self.zone_file = Some(value.to_vec());
                        continue;
                    }
                    None => "Invalid map zonefile tag",
                },
                attribute::EXT_SPAWN_NPC_FILE => match cursor.string_bytes() {
                    Some(value) => {
                        self.spawn_npc_file = Some(value.to_vec());
                        continue;
                    }
                    None => "Invalid map spawnnpcfile tag",
                },
                _ => {
                    self.warnings.push("Unknown header node.".into());
                    continue;
                }
            };
            self.warnings.push(warning.into());
            break;
        }
    }

    fn parse_header(&mut self, map_data: &Node) {
        let mut cursor = map_data.cursor();
        let _ = cursor.u8();
        while !cursor.is_empty() {
            let start = cursor.position();
            let Some(attr) = cursor.u8() else { break };
            let value = match attr {
                attribute::DESCRIPTION
                | attribute::EXT_SPAWN_MONSTER_FILE
                | attribute::EXT_SPAWN_NPC_FILE
                | attribute::EXT_HOUSE_FILE
                | attribute::EXT_ZONE_FILE => cursor.string_bytes().map(<[u8]>::to_vec),
                _ => None,
            };
            match (attr, value) {
                (attribute::DESCRIPTION, Some(value)) => self.descriptions.push(value),
                (attribute::EXT_SPAWN_MONSTER_FILE, Some(value)) => {
                    self.spawn_monster_file = Some(value)
                }
                (attribute::EXT_SPAWN_NPC_FILE, Some(value)) => self.spawn_npc_file = Some(value),
                (attribute::EXT_HOUSE_FILE, Some(value)) => self.house_file = Some(value),
                (attribute::EXT_ZONE_FILE, Some(value)) => self.zone_file = Some(value),
                _ => {
                    self.header_unknown_tail = map_data.payload[start..].to_vec();
                    self.warnings.push(format!(
                        "unknown map header attribute {attr}; kept verbatim"
                    ));
                    break;
                }
            }
        }
    }

    fn parse_tile_area(&mut self, area: &Node, options: &LoadOptions) {
        let mut cursor = area.cursor();
        let _ = cursor.u8();
        let (Some(base_x), Some(base_y), Some(base_z)) = (cursor.u16(), cursor.u16(), cursor.u8())
        else {
            self.warnings.push(format!(
                "Invalid map node (type {}), no base coordinate",
                area.node_type().unwrap_or(0)
            ));
            return;
        };

        for tile_node in &area.children {
            let tile_type = tile_node.node_type();
            if !matches!(
                tile_type,
                Some(node_type::TILE) | Some(node_type::HOUSE_TILE)
            ) {
                if tile_type.is_none() {
                    self.warnings.push(format!(
                        "Invalid tile type in area {base_x}:{base_y}:{base_z}"
                    ));
                } else {
                    self.warnings.push("Unknown type of tile node".into());
                }
                continue;
            }
            let mut cursor = tile_node.cursor();
            let _ = cursor.u8();
            let (Some(dx), Some(dy)) = (cursor.u8(), cursor.u8()) else {
                self.warnings.push(format!(
                    "Could not read position of tile in area {base_x}:{base_y}:{base_z}"
                ));
                continue;
            };
            let position = Position::new(
                i32::from(base_x) + i32::from(dx),
                i32::from(base_y) + i32::from(dy),
                i32::from(base_z),
            );
            if self.tiles.contains_key(&position) {
                self.warnings.push(format!(
                    "Duplicate tile at {position}, discarding duplicate"
                ));
                continue;
            }

            let mut tile = Tile::default();
            if tile_type == Some(node_type::HOUSE_TILE) {
                match cursor.u32() {
                    // Truncated house data discards the whole tile.
                    None => {
                        self.warnings
                            .push("House tile without house data, discarding tile".into());
                        continue;
                    }
                    Some(0) => {
                        self.warnings
                            .push(format!("Invalid house id from tile {position}"));
                    }
                    Some(house_id) => tile.house_id = Some(house_id),
                }
            }
            parse_tile_payload(
                &mut tile,
                &mut cursor,
                self.otbm_version,
                options,
                position,
                &mut self.warnings,
            );

            for child in &tile_node.children {
                match child.node_type() {
                    Some(node_type::ITEM) => {
                        let (item, failed) =
                            parse_item_node_status(child, self.otbm_version, options);
                        match item {
                            Some(item) => {
                                if failed {
                                    self.warnings.push(format!(
                                        "Couldn't unserialize item attributes at {position}"
                                    ));
                                }
                                add_loaded_item(&mut tile, item, options);
                            }
                            // Classified load drops rejected items
                            // silently; preservational keeps the node.
                            None if options.classification.is_some() => {}
                            None => tile.unknown_children.push(child.clone()),
                        }
                    }
                    Some(node_type::TILE_ZONE) => {
                        let mut zone_cursor = child.cursor();
                        let _ = zone_cursor.u8();
                        match zone_cursor.u16() {
                            None => self
                                .warnings
                                .push(format!("Invalid zone count at {position}")),
                            Some(count) => {
                                for _ in 0..count {
                                    match zone_cursor.u16() {
                                        // `Tile::addZone` ignores id 0.
                                        Some(0) => {}
                                        Some(zone_id) => {
                                            tile.zones.insert(zone_id);
                                        }
                                        None => self
                                            .warnings
                                            .push(format!("Invalid zone id at {position}")),
                                    }
                                }
                            }
                        }
                    }
                    // The original warns and drops unknown tile
                    // children; the preservational load keeps
                    // them verbatim.
                    None if options.classification.is_some() => {
                        self.warnings.push(format!("Unknown item type {position}"));
                    }
                    _ if options.classification.is_some() => {
                        self.warnings.push("Unknown type of tile child node".into());
                    }
                    _ => tile.unknown_children.push(child.clone()),
                }
            }

            if let Some(house_id) = tile.house_id {
                if house_id != 0 && !self.houses.iter().any(|house| house.id == house_id) {
                    // A tile-created house starts unnamed; the
                    // name comes from houses.xml (`House #id` is
                    // only the XML loader's missing-name default).
                    self.add_house(House {
                        id: house_id,
                        ..House::default()
                    });
                }
            }
            self.tiles.insert(position, tile);
        }
    }

    fn parse_town(&mut self, node: &Node, classified: bool) {
        // The town enters the registry before name/position are
        // parsed, so a truncated node leaves a partial town.
        match node.node_type() {
            None => {
                self.warnings.push("Invalid town type (1)".into());
                if !classified {
                    self.unknown_children.push(node.clone());
                }
                return;
            }
            Some(node_type::TOWN) => {}
            Some(_) => {
                self.warnings.push("Invalid town type (2)".into());
                if !classified {
                    self.unknown_children.push(node.clone());
                }
                return;
            }
        }
        let mut cursor = node.cursor();
        let _ = cursor.u8();
        let Some(id) = cursor.u32() else {
            self.warnings.push("Invalid town id".into());
            if !classified {
                self.unknown_children.push(node.clone());
            }
            return;
        };
        if self.towns.iter().any(|town| town.id == id) {
            self.warnings
                .push(format!("Duplicate town id {id}, discarding duplicate"));
            return;
        }
        let mut town = Town {
            id,
            name: Vec::new(),
            temple: Position::default(),
            unknown_tail: Vec::new(),
        };
        match cursor.string_bytes() {
            Some(name) => town.name = name.to_vec(),
            None => {
                self.warnings.push("Invalid town name".into());
                self.towns.push(town);
                return;
            }
        }
        match (cursor.u16(), cursor.u16(), cursor.u8()) {
            (Some(x), Some(y), Some(z)) => {
                town.temple = Position::new(i32::from(x), i32::from(y), i32::from(z));
            }
            _ => {
                self.warnings.push("Invalid town temple position".into());
                self.towns.push(town);
                return;
            }
        }
        town.unknown_tail = cursor.take_rest().to_vec();
        self.towns.push(town);
    }

    fn parse_waypoint(&mut self, node: &Node, classified: bool) {
        match node.node_type() {
            None => {
                self.warnings.push("Invalid waypoint type (1)".into());
                if !classified {
                    self.unknown_children.push(node.clone());
                }
                return;
            }
            Some(node_type::WAYPOINT) => {}
            Some(_) => {
                self.warnings.push("Invalid waypoint type (2)".into());
                if !classified {
                    self.unknown_children.push(node.clone());
                }
                return;
            }
        }
        let mut cursor = node.cursor();
        let _ = cursor.u8();
        let Some(name) = cursor.string_bytes().map(<[u8]>::to_vec) else {
            self.warnings.push("Invalid waypoint name".into());
            if !classified {
                self.unknown_children.push(node.clone());
            }
            return;
        };
        let (Some(x), Some(y), Some(z)) = (cursor.u16(), cursor.u16(), cursor.u8()) else {
            self.warnings.push("Invalid waypoint position".into());
            if !classified {
                self.unknown_children.push(node.clone());
            }
            return;
        };
        self.add_waypoint(Waypoint {
            name,
            position: Position::new(i32::from(x), i32::from(y), i32::from(z)),
            unknown_tail: cursor.take_rest().to_vec(),
        });
    }

    pub fn to_document(&self) -> Document {
        let mut root_payload = vec![self.root_type];
        root_payload.extend_from_slice(&self.otbm_version.to_le_bytes());
        root_payload.extend_from_slice(&self.width.to_le_bytes());
        root_payload.extend_from_slice(&self.height.to_le_bytes());
        if let (Some(major), Some(minor)) = (self.major_item_version, self.minor_item_version) {
            root_payload.extend_from_slice(&major.to_le_bytes());
            root_payload.extend_from_slice(&minor.to_le_bytes());
        }
        root_payload.extend_from_slice(&self.root_unknown_tail);

        let mut map_data_payload = vec![node_type::MAP_DATA];
        for description in &self.descriptions {
            push_string_attribute(&mut map_data_payload, attribute::DESCRIPTION, description);
        }
        if let Some(value) = &self.spawn_monster_file {
            push_string_attribute(
                &mut map_data_payload,
                attribute::EXT_SPAWN_MONSTER_FILE,
                value,
            );
        }
        if let Some(value) = &self.spawn_npc_file {
            push_string_attribute(&mut map_data_payload, attribute::EXT_SPAWN_NPC_FILE, value);
        }
        if let Some(value) = &self.house_file {
            push_string_attribute(&mut map_data_payload, attribute::EXT_HOUSE_FILE, value);
        }
        if let Some(value) = &self.zone_file {
            push_string_attribute(&mut map_data_payload, attribute::EXT_ZONE_FILE, value);
        }
        map_data_payload.extend_from_slice(&self.header_unknown_tail);

        let mut map_data_children = self.tile_area_nodes();

        // Towns iterate a `std::map` (id order), waypoints a
        // lower-cased-name map.
        let mut towns_sorted: Vec<_> = self.towns.iter().collect();
        towns_sorted.sort_by_key(|town| town.id);
        let towns = Node {
            payload: vec![node_type::TOWNS],
            children: towns_sorted
                .iter()
                .map(|town| {
                    let mut payload = vec![node_type::TOWN];
                    payload.extend_from_slice(&town.id.to_le_bytes());
                    push_string(&mut payload, &town.name);
                    payload.extend_from_slice(&(town.temple.x as u16).to_le_bytes());
                    payload.extend_from_slice(&(town.temple.y as u16).to_le_bytes());
                    payload.push(town.temple.z as u8);
                    payload.extend_from_slice(&town.unknown_tail);
                    Node::new(payload)
                })
                .collect(),
        };
        map_data_children.push(towns);

        if !self.waypoints.is_empty() || self.otbm_version >= 2 {
            let mut waypoints_sorted: Vec<_> = self.waypoints.iter().collect();
            waypoints_sorted.sort_by_key(|waypoint| waypoint.name.to_ascii_lowercase());
            let waypoints = Node {
                payload: vec![node_type::WAYPOINTS],
                children: waypoints_sorted
                    .iter()
                    .map(|waypoint| {
                        let mut payload = vec![node_type::WAYPOINT];
                        push_string(&mut payload, &waypoint.name);
                        payload.extend_from_slice(&(waypoint.position.x as u16).to_le_bytes());
                        payload.extend_from_slice(&(waypoint.position.y as u16).to_le_bytes());
                        payload.push(waypoint.position.z as u8);
                        payload.extend_from_slice(&waypoint.unknown_tail);
                        Node::new(payload)
                    })
                    .collect(),
            };
            map_data_children.push(waypoints);
        }

        map_data_children.extend(self.unknown_children.iter().cloned());

        Document {
            identifier: self.identifier,
            root: Node {
                payload: root_payload,
                children: vec![Node {
                    payload: map_data_payload,
                    children: map_data_children,
                }],
            },
        }
    }

    fn tile_area_nodes(&self) -> Vec<Node> {
        self.tile_area_nodes_with(None)
    }

    fn tile_area_nodes_with(&self, canonical: Option<&SaveOptions>) -> Vec<Node> {
        let mut areas: BTreeMap<(i32, i32, i32), Vec<Node>> = BTreeMap::new();
        for (position, tile) in &self.tiles {
            // `Tile::empty()`: flags/house/zones alone do not
            // save, but a spawn centre, house exit or waypoint
            // keeps the tile node.
            if tile.is_otbm_empty()
                && !self
                    .monster_spawns
                    .iter()
                    .chain(self.npc_spawns.iter())
                    .any(|area| area.center == *position)
                && !self.houses.iter().any(|house| house.exit == *position)
                && !self
                    .waypoints
                    .iter()
                    .any(|waypoint| waypoint.position == *position)
            {
                continue;
            }
            let key = (position.z, position.y & !0xFF, position.x & !0xFF);
            areas.entry(key).or_default().push(match canonical {
                Some(options) => canonical_tile_node(*position, tile, self.otbm_version, options),
                None => tile_node(*position, tile),
            });
        }

        areas
            .into_iter()
            .map(|((z, base_y, base_x), children)| {
                let mut payload = vec![node_type::TILE_AREA];
                payload.extend_from_slice(&(base_x as u16).to_le_bytes());
                payload.extend_from_slice(&(base_y as u16).to_le_bytes());
                payload.push(z as u8);
                Node { payload, children }
            })
            .collect()
    }

    pub fn save_bytes(&self) -> Vec<u8> {
        self.to_document().serialize()
    }

    /// `IOMapOTBM::getVersionInfo`: the lenient probe. Only the
    /// prefix (`OTBM` or wildcard identifier, then the root node
    /// start) and the root payload's type byte + version u32 are
    /// read; width/height/OTB versions are unchecked in the
    /// original, so a truncated file with just those bytes
    /// succeeds and trailing garbage is irrelevant. The raw
    /// version is returned unchecked.
    pub fn otbm_version_info(bytes: &[u8]) -> Option<u32> {
        if bytes.len() < 5
            || !(bytes[..4] == *b"OTBM" || bytes[..4] == [0, 0, 0, 0])
            || bytes[4] != rme_otbm::NODE_START
        {
            return None;
        }
        // Unescape the root payload until the first child/end.
        let mut payload = Vec::new();
        let mut index = 5;
        while index < bytes.len() && payload.len() < 5 {
            match bytes[index] {
                rme_otbm::ESCAPE => {
                    payload.push(*bytes.get(index + 1)?);
                    index += 2;
                }
                rme_otbm::NODE_START | rme_otbm::NODE_END => break,
                byte => {
                    payload.push(byte);
                    index += 1;
                }
            }
        }
        if payload.len() < 5 {
            return None;
        }
        Some(u32::from_le_bytes([
            payload[1], payload[2], payload[3], payload[4],
        ]))
    }

    /// The canonical `IOMapOTBM::saveMap` document: header version
    /// floored to OTBM 5 (raw 4) while item encoding keys off the
    /// map's own version, root type 0, OTB versions 4/4, editor
    /// description stamp + single (last) description, all four
    /// external-file attributes as basenames, waypoints only from
    /// OTBM 3, unknown tails/children dropped, item attributes
    /// synthesized per version/kind (see `canonical_item_node`).
    pub fn to_document_with(&self, options: &SaveOptions) -> Document {
        let version = self.otbm_version;
        let mut root_payload = vec![0u8];
        root_payload.extend_from_slice(&version.max(4).to_le_bytes());
        root_payload.extend_from_slice(&self.width.to_le_bytes());
        root_payload.extend_from_slice(&self.height.to_le_bytes());
        root_payload.extend_from_slice(&4u32.to_le_bytes());
        root_payload.extend_from_slice(&4u32.to_le_bytes());

        let mut map_data_payload = vec![node_type::MAP_DATA];
        push_string_attribute(
            &mut map_data_payload,
            attribute::DESCRIPTION,
            b"Saved with Canary's Map Editor 4.0.0",
        );
        // `map.description` is single, last tag wins on load.
        let description = self.descriptions.last().map_or(&[][..], Vec::as_slice);
        push_string_attribute(&mut map_data_payload, attribute::DESCRIPTION, description);
        for (attr, value) in [
            (attribute::EXT_SPAWN_MONSTER_FILE, &self.spawn_monster_file),
            (attribute::EXT_SPAWN_NPC_FILE, &self.spawn_npc_file),
            (attribute::EXT_HOUSE_FILE, &self.house_file),
            (attribute::EXT_ZONE_FILE, &self.zone_file),
        ] {
            // Always written, stripped to the basename
            // (`wxFileName::GetFullName`), empty when unset.
            let basename: &[u8] = value.as_deref().map_or(&[], |path| {
                let cut = path
                    .iter()
                    .rposition(|byte| *byte == b'/' || *byte == b'\\')
                    .map_or(0, |index| index + 1);
                &path[cut..]
            });
            push_string_attribute(&mut map_data_payload, attr, basename);
        }

        let mut map_data_children = self.tile_area_nodes_with(Some(options));
        let mut towns_sorted: Vec<_> = self.towns.iter().collect();
        towns_sorted.sort_by_key(|town| town.id);
        map_data_children.push(Node {
            payload: vec![node_type::TOWNS],
            children: towns_sorted
                .iter()
                .map(|town| {
                    let mut payload = vec![node_type::TOWN];
                    payload.extend_from_slice(&town.id.to_le_bytes());
                    push_string(&mut payload, &town.name);
                    payload.extend_from_slice(&(town.temple.x as u16).to_le_bytes());
                    payload.extend_from_slice(&(town.temple.y as u16).to_le_bytes());
                    payload.push(town.temple.z as u8);
                    Node::new(payload)
                })
                .collect(),
        });
        if version >= 2 {
            let mut waypoints_sorted: Vec<_> = self.waypoints.iter().collect();
            waypoints_sorted.sort_by_key(|waypoint| waypoint.name.to_ascii_lowercase());
            map_data_children.push(Node {
                payload: vec![node_type::WAYPOINTS],
                children: waypoints_sorted
                    .iter()
                    .map(|waypoint| {
                        let mut payload = vec![node_type::WAYPOINT];
                        push_string(&mut payload, &waypoint.name);
                        payload.extend_from_slice(&(waypoint.position.x as u16).to_le_bytes());
                        payload.extend_from_slice(&(waypoint.position.y as u16).to_le_bytes());
                        payload.push(waypoint.position.z as u8);
                        Node::new(payload)
                    })
                    .collect(),
            });
        }

        Document {
            identifier: if options.save_with_otb_magic_number {
                *b"OTBM"
            } else {
                [0, 0, 0, 0]
            },
            root: Node {
                payload: root_payload,
                children: vec![Node {
                    payload: map_data_payload,
                    children: map_data_children,
                }],
            },
        }
    }

    pub fn save_bytes_with(&self, options: &SaveOptions) -> Vec<u8> {
        self.to_document_with(options).serialize()
    }

    /// Equality of the map content, ignoring load warnings and
    /// editor-only state (`max_house_id`).
    pub fn semantic_eq(&self, other: &Self) -> bool {
        self.identifier == other.identifier
            && self.root_type == other.root_type
            && self.otbm_version == other.otbm_version
            && self.width == other.width
            && self.height == other.height
            && self.major_item_version == other.major_item_version
            && self.minor_item_version == other.minor_item_version
            && self.root_unknown_tail == other.root_unknown_tail
            && self.descriptions == other.descriptions
            && self.spawn_monster_file == other.spawn_monster_file
            && self.spawn_npc_file == other.spawn_npc_file
            && self.house_file == other.house_file
            && self.zone_file == other.zone_file
            && self.header_unknown_tail == other.header_unknown_tail
            && tiles_semantic_eq(&self.tiles, &other.tiles)
            && self.towns == other.towns
            && self.waypoints == other.waypoints
            && self.houses == other.houses
            && self.zones == other.zones
            && self.monster_spawns == other.monster_spawns
            && self.npc_spawns == other.npc_spawns
            && self.unknown_children == other.unknown_children
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn item_count(&self) -> usize {
        fn count(item: &Item) -> usize {
            1 + item.children.iter().map(count).sum::<usize>()
        }
        self.tiles
            .values()
            .map(|tile| {
                tile.ground.as_ref().map_or(0, count) + tile.items.iter().map(count).sum::<usize>()
            })
            .sum()
    }

    pub fn get_tile(&self, position: Position) -> Option<&Tile> {
        self.tiles.get(&position)
    }

    /// `SpawnsMonster` registry contents: the spawn centre
    /// positions as a `std::set<Position>` (z/y/x order). Our
    /// registry is the `monster_spawns` list itself, so this is
    /// derived; duplicate centres (which the original's
    /// `addSpawnMonster` asserts against) collapse here as they
    /// would in the set.
    pub fn spawn_monster_positions(&self) -> BTreeSet<Position> {
        self.monster_spawns.iter().map(|area| area.center).collect()
    }

    /// `SpawnsNpc` registry contents; see
    /// [`Self::spawn_monster_positions`].
    pub fn spawn_npc_positions(&self) -> BTreeSet<Position> {
        self.npc_spawns.iter().map(|area| area.center).collect()
    }

    pub fn tile_mut(&mut self, position: Position) -> &mut Tile {
        self.tiles.entry(position).or_default()
    }

    /// `Houses::getEmptyID`: pre-increment the counter, so the
    /// first id handed out on a fresh map is 1 and an id freed by
    /// removing the highest house is not reused.
    pub fn get_empty_house_id(&mut self) -> u32 {
        // Houses pushed directly into the list bypassed add_house;
        // in the original every present house raised the counter.
        self.note_house_ids();
        self.max_house_id = self.max_house_id.wrapping_add(1);
        self.max_house_id
    }

    /// `Houses::addHouse`: register a house and raise
    /// `max_house_id` to its id when higher. The original asserts
    /// the id is new and (in release builds) overwrites the map
    /// entry on a duplicate; here a duplicate replaces the
    /// existing record in place.
    pub fn add_house(&mut self, house: House) {
        debug_assert!(
            !self.houses.iter().any(|existing| existing.id == house.id),
            "add_house with duplicate id {}",
            house.id
        );
        if house.id > self.max_house_id {
            self.max_house_id = house.id;
        }
        match self
            .houses
            .iter_mut()
            .find(|existing| existing.id == house.id)
        {
            Some(existing) => *existing = house,
            None => self.houses.push(house),
        }
    }

    /// Raise `max_house_id` to cover every house currently in the
    /// list, as if each had gone through `add_house`. For code
    /// that restores a house list wholesale (undo snapshots).
    pub fn note_house_ids(&mut self) {
        if let Some(highest) = self.houses.iter().map(|house| house.id).max() {
            if highest > self.max_house_id {
                self.max_house_id = highest;
            }
        }
    }

    /// `House::getTiles`: the positions of the tiles carrying this
    /// house id (position order here; the original's list is
    /// insertion order).
    pub fn house_tiles(&self, house_id: u32) -> Vec<Position> {
        self.tiles
            .iter()
            .filter(|(_, tile)| tile.house_id == Some(house_id))
            .map(|(position, _)| *position)
            .collect()
    }

    /// `House::size()`: the house's sqm count. A house tile counts
    /// when it has no wall item, or has a table item, or its top
    /// item is a door — so plain wall tiles are excluded, but a
    /// wall tile whose topmost non-metaitem item is a door counts,
    /// as does any tile carrying a table. `getWall`/`getTable`
    /// scan the item list only (never the ground), and the top
    /// item is `Tile::getTopItem` (metaitems skipped, ground as
    /// the fallback). The original dereferences the top item
    /// unchecked, which is safe there because reaching that branch
    /// requires a wall item; here a missing top item simply does
    /// not count.
    pub fn house_size(
        &self,
        house_id: u32,
        classification: Option<&HouseItemClassification>,
    ) -> usize {
        let empty = HouseItemClassification::default();
        let classification = classification.unwrap_or(&empty);
        self.tiles
            .values()
            .filter(|tile| tile.house_id == Some(house_id))
            .filter(|tile| {
                let has_wall = tile
                    .items
                    .iter()
                    .any(|item| classification.wall_ids.contains(&item.id));
                if !has_wall {
                    return true;
                }
                if tile
                    .items
                    .iter()
                    .any(|item| classification.table_ids.contains(&item.id))
                {
                    return true;
                }
                let top = tile
                    .items
                    .iter()
                    .rev()
                    .find(|item| !classification.metaitem_ids.contains(&item.id))
                    .or_else(|| {
                        tile.ground
                            .as_ref()
                            .filter(|ground| !classification.metaitem_ids.contains(&ground.id))
                    });
                top.is_some_and(|item| classification.door_ids.contains(&item.id))
            })
            .count()
    }

    // --- Towns registry (`town.cpp`) ---

    /// `Towns::count`.
    pub fn town_count(&self) -> usize {
        self.towns.len()
    }

    /// `Towns::addTown`: false (and nothing stored) when a town
    /// with the same id already exists.
    pub fn add_town(&mut self, town: Town) -> bool {
        if self.towns.iter().any(|existing| existing.id == town.id) {
            return false;
        }
        self.towns.push(town);
        true
    }

    /// `Towns::getEmptyID`: highest town id plus one — unlike
    /// houses there is no counter, so removing the highest town
    /// frees its id again.
    pub fn get_empty_town_id(&self) -> u32 {
        self.towns
            .iter()
            .map(|town| town.id)
            .max()
            .unwrap_or(0)
            .wrapping_add(1)
    }

    /// `Towns::getTown(uint32_t)`.
    pub fn town_by_id(&self, id: u32) -> Option<&Town> {
        self.towns.iter().find(|town| town.id == id)
    }

    /// `Towns::getTown(std::string&)`: exact name match, first in
    /// id order (the original iterates its `std::map` by id).
    pub fn town_by_name(&self, name: &[u8]) -> Option<&Town> {
        self.towns
            .iter()
            .filter(|town| town.name == name)
            .min_by_key(|town| town.id)
    }

    /// `Towns::clear`.
    pub fn clear_towns(&mut self) {
        self.towns.clear();
    }

    // --- Waypoints registry (`waypoints.cpp`) ---
    // Keys are the lower-cased name; the stored name keeps its case.

    /// `Waypoints::addWaypoint`: replaces any waypoint with the
    /// same lower-cased name, and creates the (empty) tile at a
    /// valid position so the location's waypoint count exists.
    pub fn add_waypoint(&mut self, waypoint: Waypoint) {
        self.remove_waypoint(&waypoint.name);
        if waypoint.position.is_valid() {
            self.tiles.entry(waypoint.position).or_default();
        }
        self.waypoints.push(waypoint);
    }

    /// `Waypoints::getWaypoint(std::string)`: case-insensitive.
    pub fn waypoint_by_name(&self, name: &[u8]) -> Option<&Waypoint> {
        let lower = name.to_ascii_lowercase();
        self.waypoints
            .iter()
            .find(|waypoint| waypoint.name.to_ascii_lowercase() == lower)
    }

    pub fn waypoint_by_name_mut(&mut self, name: &[u8]) -> Option<&mut Waypoint> {
        let lower = name.to_ascii_lowercase();
        self.waypoints
            .iter_mut()
            .find(|waypoint| waypoint.name.to_ascii_lowercase() == lower)
    }

    /// `Waypoints::getWaypoint(Position)`: invalid positions never
    /// match; ties resolve in lower-cased-name order, as the
    /// original iterates its `std::map`.
    pub fn waypoint_at(&self, position: Position) -> Option<&Waypoint> {
        if !position.is_valid() {
            return None;
        }
        self.waypoints
            .iter()
            .filter(|waypoint| waypoint.position == position)
            .min_by_key(|waypoint| waypoint.name.to_ascii_lowercase())
    }

    /// `Waypoints::removeWaypoint`: case-insensitive; reports
    /// whether one was removed.
    pub fn remove_waypoint(&mut self, name: &[u8]) -> bool {
        let lower = name.to_ascii_lowercase();
        match self
            .waypoints
            .iter()
            .position(|waypoint| waypoint.name.to_ascii_lowercase() == lower)
        {
            Some(index) => {
                self.waypoints.remove(index);
                true
            }
            None => false,
        }
    }

    /// The location waypoint count (`increaseWaypointCount` per
    /// added waypoint), derived from the registry.
    pub fn waypoint_count_at(&self, position: Position) -> usize {
        self.waypoints
            .iter()
            .filter(|waypoint| waypoint.position == position)
            .count()
    }

    // --- Zones registry (`zones.cpp`) ---
    // Names are exact (case-sensitive); name and id are both unique.

    /// `Zones::getZoneID`: 0 when the name is unknown.
    pub fn zone_id(&self, name: &str) -> u16 {
        self.zones
            .iter()
            .find(|zone| zone.name == name)
            .map_or(0, |zone| zone.id)
    }

    /// `Zones::hasZone(name)`.
    pub fn has_zone_name(&self, name: &str) -> bool {
        self.zones.iter().any(|zone| zone.name == name)
    }

    /// `Zones::hasZone(id)`.
    pub fn has_zone_id(&self, id: u16) -> bool {
        self.zones.iter().any(|zone| zone.id == id)
    }

    /// `Zones::addZone(name, id)`: false when the name or the id
    /// is already taken (id 0 is registrable, as upstream).
    pub fn add_zone_with_id(&mut self, name: &str, id: u16) -> bool {
        if self.has_zone_name(name) || self.has_zone_id(id) {
            return false;
        }
        self.zones.push(Zone {
            id,
            name: name.to_owned(),
        });
        true
    }

    /// `Zones::generateID`: smallest unused positive id. `None`
    /// only when every u16 id is taken (the original's u32 ids
    /// would keep counting past the tile zone-id width).
    pub fn generate_zone_id(&self) -> Option<u16> {
        (1..=u16::MAX).find(|id| !self.has_zone_id(*id))
    }

    /// `Zones::addZone(name)`: generated id, `None` when the name
    /// exists (or no id is free).
    pub fn add_zone(&mut self, name: &str) -> Option<u16> {
        if self.has_zone_name(name) {
            return None;
        }
        let id = self.generate_zone_id()?;
        self.zones.push(Zone {
            id,
            name: name.to_owned(),
        });
        Some(id)
    }

    /// `Zones::removeZone`: frees the id for reuse.
    pub fn remove_zone(&mut self, name: &str) -> bool {
        match self.zones.iter().position(|zone| zone.name == name) {
            Some(index) => {
                self.zones.remove(index);
                true
            }
            None => false,
        }
    }

    // --- Map state (`map.cpp`) ---

    /// `Map::hasChanged`.
    pub fn has_changed(&self) -> bool {
        self.has_changed
    }

    /// `Map::doChange`: mark changed; returns whether this is the
    /// first change (the caller then refreshes the title `*`).
    pub fn do_change(&mut self) -> bool {
        let do_update = !self.has_changed;
        self.has_changed = true;
        do_update
    }

    /// `Map::clearChanges`: returns whether there were changes.
    pub fn clear_changes(&mut self) -> bool {
        let do_update = self.has_changed;
        self.has_changed = false;
        do_update
    }

    /// `Map::hasWarnings`.
    pub fn has_warnings(&self) -> bool {
        !self.warnings.is_empty()
    }

    /// `Map::hasError`.
    pub fn has_error(&self) -> bool {
        !self.error.is_empty()
    }

    /// `Map::hasFile`: the map knows which file to save to.
    pub fn has_file(&self) -> bool {
        !self.filename.is_empty()
    }

    /// `Map::setName`.
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// `Map::flagAsNamed`.
    pub fn flag_as_named(&mut self) {
        self.unnamed = false;
    }

    /// `Map::setWidth`: clamped to 64..=65000 (the Map Properties
    /// dialog's spin range is narrower; that clamp is the
    /// dialog's, in `rme-editor::map_menu`).
    pub fn set_width(&mut self, new_width: i32) {
        self.width = new_width.clamp(64, 65_000) as u16;
    }

    /// `Map::setHeight`: clamped to 64..=65000.
    pub fn set_height(&mut self, new_height: i32) {
        self.height = new_height.clamp(64, 65_000) as u16;
    }

    /// `Map::getMapDescription`: the description tags joined by
    /// newlines (the original keeps a single string; multiple
    /// tags only survive here verbatim until edited).
    pub fn map_description(&self) -> String {
        self.descriptions
            .iter()
            .map(|description| String::from_utf8_lossy(description).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `Map::setMapDescription`: replaces all description tags
    /// with the single edited one.
    pub fn set_map_description(&mut self, description: impl Into<Vec<u8>>) {
        self.descriptions = vec![description.into()];
    }

    /// `Map::getHouseFilename` (empty when unset).
    pub fn house_filename(&self) -> &[u8] {
        self.house_file.as_deref().unwrap_or(&[])
    }

    /// `Map::getSpawnFilename` (monster spawns).
    pub fn spawn_monster_filename(&self) -> &[u8] {
        self.spawn_monster_file.as_deref().unwrap_or(&[])
    }

    /// `Map::getSpawnNpcFilename`.
    pub fn spawn_npc_filename(&self) -> &[u8] {
        self.spawn_npc_file.as_deref().unwrap_or(&[])
    }

    /// `Map::getZoneFilename`.
    pub fn zone_filename(&self) -> &[u8] {
        self.zone_file.as_deref().unwrap_or(&[])
    }

    /// `Map::setHouseFilename`: also clears `unnamed`, as every
    /// external-filename setter does in the original.
    pub fn set_house_filename(&mut self, filename: impl Into<Vec<u8>>) {
        self.house_file = Some(filename.into());
        self.unnamed = false;
    }

    /// `Map::setSpawnMonsterFilename` (clears `unnamed`).
    pub fn set_spawn_monster_filename(&mut self, filename: impl Into<Vec<u8>>) {
        self.spawn_monster_file = Some(filename.into());
        self.unnamed = false;
    }

    /// `Map::setSpawnNpcFilename` (clears `unnamed`).
    pub fn set_spawn_npc_filename(&mut self, filename: impl Into<Vec<u8>>) {
        self.spawn_npc_file = Some(filename.into());
        self.unnamed = false;
    }

    /// `Map::setZoneFilename` (clears `unnamed`).
    pub fn set_zone_filename(&mut self, filename: impl Into<Vec<u8>>) {
        self.zone_file = Some(filename.into());
        self.unnamed = false;
    }

    /// `Map::convert(MapVersion)`: just adopts the version; the
    /// item-replacement overload is `rme-editor::convert`.
    pub fn convert_to_version(&mut self, otbm_version: u32) -> bool {
        self.otbm_version = otbm_version;
        true
    }

    /// `Map::cleanInvalidTiles`: remove top-level items whose id
    /// is not a valid item type (`g_items.isValidID` in the
    /// original, a predicate here). Ground and container contents
    /// are never touched; tiles with no ground and no items are
    /// skipped. Returns how many items were removed. The
    /// undo-recording variant is `rme-editor::clean_invalid_items`.
    pub fn clean_invalid_tiles(&mut self, is_valid_id: impl Fn(u16) -> bool) -> usize {
        let mut removed = 0;
        for tile in self.tiles.values_mut() {
            if tile.ground.is_none() && tile.items.is_empty() {
                continue;
            }
            let before = tile.items.len();
            tile.items.retain(|item| is_valid_id(item.id));
            removed += before - tile.items.len();
        }
        removed
    }

    /// `Map::cleanDeletedZones`: strip tile zone ids that are no
    /// longer registered. Returns how many ids were removed.
    pub fn clean_deleted_zones(&mut self) -> usize {
        let known: HashSet<u16> = self.zones.iter().map(|zone| zone.id).collect();
        let mut removed = 0;
        for tile in self.tiles.values_mut() {
            if tile.ground.is_none() && tile.items.is_empty() {
                continue;
            }
            let before = tile.zones.len();
            tile.zones.retain(|id| known.contains(id));
            removed += before - tile.zones.len();
        }
        removed
    }

    /// `Map::getZonePosition`: position of the first tile (in
    /// z/y/x order here; quadtree order in the original) with
    /// ground or items carrying the zone, or the invalid
    /// `Position(0, 0, 0)` when none does.
    pub fn zone_position(&self, zone_id: u16) -> Position {
        self.tiles
            .iter()
            .find(|(_, tile)| {
                (tile.ground.is_some() || !tile.items.is_empty()) && tile.zones.contains(&zone_id)
            })
            .map_or(Position::default(), |(position, _)| *position)
    }

    // --- Spawn registries (`Map::addSpawnMonster` & friends) ---
    // The original keeps a per-location cover count; here it is
    // derived from the area list, so adding/removing an area is
    // the whole operation. The tile-presence gate of the
    // position overloads is dropped: empty locations are not
    // stored in this model.

    /// `Map::addSpawnMonster`: register a monster spawn area.
    /// A duplicate centre is kept (the original increments the
    /// cover counts again while its `std::set` registry keeps
    /// one entry; `spawn_monster_positions` collapses it here).
    pub fn add_spawn_monster(&mut self, area: SpawnArea) -> bool {
        self.monster_spawns.push(area);
        true
    }

    /// `Map::removeSpawnMonster`: remove the spawn area centred
    /// at `position`; false when there is none.
    pub fn remove_spawn_monster(&mut self, position: Position) -> bool {
        match self
            .monster_spawns
            .iter()
            .position(|area| area.center == position)
        {
            Some(index) => {
                self.monster_spawns.remove(index);
                true
            }
            None => false,
        }
    }

    /// `Map::addSpawnNpc`; see `add_spawn_monster`.
    pub fn add_spawn_npc(&mut self, area: SpawnArea) -> bool {
        self.npc_spawns.push(area);
        true
    }

    /// `Map::removeSpawnNpc`; see `remove_spawn_monster`.
    pub fn remove_spawn_npc(&mut self, position: Position) -> bool {
        match self
            .npc_spawns
            .iter()
            .position(|area| area.center == position)
        {
            Some(index) => {
                self.npc_spawns.remove(index);
                true
            }
            None => false,
        }
    }

    /// The location monster-spawn cover count
    /// (`TileLocation::getSpawnMonsterCount`), derived.
    pub fn spawn_monster_count_at(&self, position: Position) -> usize {
        spawn_cover_count(&self.monster_spawns, position)
    }

    /// The location NPC-spawn cover count, derived.
    pub fn spawn_npc_count_at(&self, position: Position) -> usize {
        spawn_cover_count(&self.npc_spawns, position)
    }

    /// `Map::getSpawnMonsterList`: the spawn areas covering
    /// `position`, found by the original's expanding-square scan
    /// (centre first, then ring by ring: top/bottom rows, then
    /// the sides — scanned twice per ring for monsters, a
    /// copy-paste quirk that can list a side spawn twice and
    /// stop before every covering spawn is found). Centres are
    /// returned. The scan stops when the found counter reaches
    /// the cover count; where the duplicated side scan would
    /// overshoot it and loop forever in the original, the scan
    /// is bounded by the farthest centre instead.
    pub fn spawn_monster_list(&self, position: Position) -> Vec<Position> {
        spawn_list(&self.monster_spawns, position, true)
    }

    /// `Map::getSpawnNpcList`: as `spawn_monster_list` without
    /// the duplicated side scan.
    pub fn spawn_npc_list(&self, position: Position) -> Vec<Position> {
        spawn_list(&self.npc_spawns, position, false)
    }

    // --- Unique ids (`Map::updateUniqueIds` & friends) ---

    /// `Map::addUniqueId`: deduplicated.
    pub fn add_unique_id(&mut self, uid: u16) {
        if !self.unique_ids.contains(&uid) {
            self.unique_ids.push(uid);
        }
    }

    /// `Map::removeUniqueId`: removes the one registered entry.
    pub fn remove_unique_id(&mut self, uid: u16) {
        if let Some(index) = self.unique_ids.iter().position(|id| *id == uid) {
            self.unique_ids.remove(index);
        }
    }

    /// `Map::hasUniqueId`: ids below `rme::MinUniqueId` (1000)
    /// never count as present.
    pub fn has_unique_id(&self, uid: u16) -> bool {
        uid >= 1000 && self.unique_ids.contains(&uid)
    }

    /// `Map::updateUniqueIds`: unregister the old tile's unique
    /// ids and register the new tile's, each only when the tile
    /// is flagged as having a unique item (`Tile::hasUniqueItem`,
    /// i.e. `update` has run). Ground and top-level items only;
    /// container contents are not scanned, as in the original.
    pub fn update_unique_ids(&mut self, old_tile: Option<&Tile>, new_tile: Option<&Tile>) {
        if let Some(old_tile) = old_tile.filter(|tile| tile.has_unique_item()) {
            for uid in tile_unique_ids(old_tile) {
                self.remove_unique_id(uid);
            }
        }
        if let Some(new_tile) = new_tile.filter(|tile| tile.has_unique_item()) {
            for uid in tile_unique_ids(new_tile) {
                self.add_unique_id(uid);
            }
        }
    }

    // --- BaseMap tile storage (`basemap.cpp`) ---

    /// `BaseMap::size` / `getTileCount`.
    pub fn size(&self) -> usize {
        self.tiles.len()
    }

    /// `BaseMap::createTile`: the tile at `position`, created
    /// empty when absent (an existing tile is returned as-is).
    pub fn create_tile(&mut self, position: Position) -> &mut Tile {
        self.tile_mut(position)
    }

    /// `BaseMap::setTile`: assign `new_tile` at `position`.
    /// Unique ids follow the original exactly: the old tile is
    /// unregistered only when `remove` is set, the new tile is
    /// registered whenever present — so replacing a tile without
    /// `remove` leaves the old tile's ids registered.
    pub fn set_tile(&mut self, position: Position, new_tile: Option<Tile>, remove: bool) {
        let old_tile = match new_tile {
            Some(tile) => self.tiles.insert(position, tile),
            None => self.tiles.remove(&position),
        };
        if (remove && old_tile.is_some()) || self.tiles.contains_key(&position) {
            let new_tile = self.tiles.get(&position).cloned();
            self.update_unique_ids(
                if remove { old_tile.as_ref() } else { None },
                new_tile.as_ref(),
            );
        }
    }

    /// `BaseMap::swapTile`: replace the tile at `position`,
    /// returning the old one; both sides' unique ids update.
    pub fn swap_tile(&mut self, position: Position, new_tile: Option<Tile>) -> Option<Tile> {
        let old_tile = match new_tile {
            Some(tile) => self.tiles.insert(position, tile),
            None => self.tiles.remove(&position),
        };
        if old_tile.is_some() || self.tiles.contains_key(&position) {
            let new_tile = self.tiles.get(&position).cloned();
            self.update_unique_ids(old_tile.as_ref(), new_tile.as_ref());
        }
        old_tile
    }

    /// `BaseMap::clear`: remove every tile. With `delete` false
    /// the tiles' unique ids stay registered, as in the original
    /// (which also keeps the tile objects alive for the caller;
    /// here they are dropped either way).
    pub fn clear_tiles(&mut self, delete: bool) {
        let positions: Vec<Position> = self.tiles.keys().copied().collect();
        for position in positions {
            self.set_tile(position, None, delete);
        }
    }

    // --- Whole-map traversals (`map.h` templates) ---
    // Tile order is z/y/x here, quadtree order in the original;
    // `done` counts tiles from 1, including skipped ones.

    /// `foreach_TileOnMap`.
    pub fn for_each_tile(&self, mut visit: impl FnMut(Position, &Tile, i64)) {
        for (index, (position, tile)) in self.tiles.iter().enumerate() {
            visit(*position, tile, index as i64 + 1);
        }
    }

    /// `foreach_ItemOnMap`: ground first, then each top-level
    /// item followed by its container subtree in breadth-first
    /// order (the original drains its container queue inside the
    /// item loop, before the next top-level item).
    pub fn for_each_item(
        &self,
        selected_tiles_only: bool,
        mut visit: impl FnMut(Position, &Tile, &Item, i64),
    ) {
        for (index, (position, tile)) in self.tiles.iter().enumerate() {
            let done = index as i64 + 1;
            if selected_tiles_only && !tile.is_selected() {
                continue;
            }
            if let Some(ground) = &tile.ground {
                visit(*position, tile, ground, done);
            }
            for item in &tile.items {
                visit(*position, tile, item, done);
                let mut queue: std::collections::VecDeque<&Item> =
                    std::collections::VecDeque::new();
                if !item.children.is_empty() {
                    queue.push_back(item);
                }
                while let Some(container) = queue.pop_front() {
                    for child in &container.children {
                        visit(*position, tile, child, done);
                        if !child.children.is_empty() {
                            queue.push_back(child);
                        }
                    }
                }
            }
        }
    }

    /// `remove_if_TileOnMap`: remove every tile the predicate
    /// accepts (through `set_tile` with `remove`, so unique ids
    /// unregister). The predicate receives the tile, the count
    /// removed so far, the count visited so far (from 0) and the
    /// total tile count.
    pub fn remove_tiles_if(
        &mut self,
        mut remove_if: impl FnMut(Position, &Tile, i64, i64, usize) -> bool,
    ) -> i64 {
        let total = self.tiles.len();
        let mut removed = 0i64;
        let mut doomed = Vec::new();
        for (index, (position, tile)) in self.tiles.iter().enumerate() {
            if remove_if(*position, tile, removed, index as i64, total) {
                doomed.push(*position);
                removed += 1;
            }
        }
        for position in doomed {
            self.set_tile(position, None, true);
        }
        removed
    }

    /// `RemoveItemOnMap`: remove ground/top-level items the
    /// predicate accepts (container contents are not visited).
    /// The predicate receives the item, the count removed so
    /// far and the tile count visited so far (from 1).
    pub fn remove_items_if(
        &mut self,
        selected_only: bool,
        mut condition: impl FnMut(Position, &Item, i64, i64) -> bool,
    ) -> i64 {
        let mut removed = 0i64;
        for (index, (position, tile)) in self.tiles.iter_mut().enumerate() {
            let done = index as i64 + 1;
            if selected_only && !tile.is_selected() {
                continue;
            }
            if tile
                .ground
                .as_ref()
                .is_some_and(|ground| condition(*position, ground, removed, done))
            {
                tile.ground = None;
                removed += 1;
            }
            let mut index = 0;
            while index < tile.items.len() {
                if condition(*position, &tile.items[index], removed, done) {
                    tile.items.remove(index);
                    removed += 1;
                } else {
                    index += 1;
                }
            }
        }
        removed
    }

    /// `RemoveItemDuplicateOnMap`: as `remove_items_if`, but the
    /// predicate also receives the tile (for duplicate checks
    /// against its other items).
    pub fn remove_item_duplicates_if(
        &mut self,
        selected_only: bool,
        mut condition: impl FnMut(Position, &Tile, &Item, i64, i64) -> bool,
    ) -> i64 {
        let mut removed = 0i64;
        let positions: Vec<Position> = self.tiles.keys().copied().collect();
        for (index, position) in positions.into_iter().enumerate() {
            let done = index as i64 + 1;
            let Some(tile) = self.tiles.get(&position) else {
                continue;
            };
            if selected_only && !tile.is_selected() {
                continue;
            }
            // Decide against a snapshot, as the predicate reads
            // the tile while items are being removed from it.
            let snapshot = tile.clone();
            let remove_ground = snapshot
                .ground
                .as_ref()
                .is_some_and(|ground| condition(position, &snapshot, ground, removed, done));
            if remove_ground {
                removed += 1;
            }
            let mut remove_items = Vec::new();
            for item in &snapshot.items {
                let remove = condition(position, &snapshot, item, removed, done);
                if remove {
                    removed += 1;
                }
                remove_items.push(remove);
            }
            if let Some(tile) = self.tiles.get_mut(&position) {
                if remove_ground {
                    tile.ground = None;
                }
                let mut decisions = remove_items.into_iter();
                tile.items.retain(|_| !decisions.next().unwrap_or(false));
            }
        }
        removed
    }

    /// `RemoveMonstersOnMap`: remove every monster (on selected
    /// tiles only, when `selected_only`). Creatures live in the
    /// spawn areas here; selection reads the tile statflag at
    /// the creature's position. The undo-recording,
    /// selection-set variant is
    /// `rme-editor::remove_monsters_on_selection`.
    pub fn remove_monsters_on_map(&mut self, selected_only: bool) -> i64 {
        let selected: HashSet<Position> = self
            .tiles
            .iter()
            .filter(|(_, tile)| tile.is_selected())
            .map(|(position, _)| *position)
            .collect();
        let mut removed = 0i64;
        for area in &mut self.monster_spawns {
            let center = area.center;
            let before = area.creatures.len();
            area.creatures
                .retain(|creature| selected_only && !selected.contains(&creature.position(center)));
            removed += (before - area.creatures.len()) as i64;
        }
        removed
    }

    /// `CountMonstersOnMap`: total plus per-name counts (sorted
    /// by name here; the original's `unordered_map` order is
    /// unspecified).
    pub fn count_monsters_on_map(&self, selected_only: bool) -> (i64, BTreeMap<String, i64>) {
        let mut total = 0i64;
        let mut counts: BTreeMap<String, i64> = BTreeMap::new();
        for area in &self.monster_spawns {
            for creature in &area.creatures {
                if selected_only
                    && !self
                        .tiles
                        .get(&creature.position(area.center))
                        .is_some_and(|tile| tile.is_selected())
                {
                    continue;
                }
                total += 1;
                *counts.entry(creature.name.clone()).or_default() += 1;
            }
        }
        (total, counts)
    }

    /// `EditMonsterSpawnTime`: set the spawn time of every
    /// monster (on selected tiles only, when `selected_only`).
    pub fn edit_monster_spawn_time(&mut self, selected_only: bool, spawn_time: i32) -> i64 {
        let selected: HashSet<Position> = self
            .tiles
            .iter()
            .filter(|(_, tile)| tile.is_selected())
            .map(|(position, _)| *position)
            .collect();
        let mut updated = 0i64;
        for area in &mut self.monster_spawns {
            let center = area.center;
            for creature in &mut area.creatures {
                if selected_only && !selected.contains(&creature.position(center)) {
                    continue;
                }
                creature.spawn_time = spawn_time;
                updated += 1;
            }
        }
        updated
    }

    /// `Map::exportMinimap`: the dead 8-bit BMP writer (no
    /// caller in the original; the live export is
    /// `IOMinimap`, in `rme-data::minimap`). Bounds span every
    /// tile with ground or items on any floor; pixels come from
    /// the given floor (ground layer 7 by default in the
    /// original): topmost item with a minimap colour, else the
    /// ground's colour. `minimap_color` classifies item ids
    /// (sprite colour in the original). `None` when the original
    /// writes no file (empty map; here also when no tile has
    /// ground or items, where the original's bounds stay
    /// inverted and it would allocate a negative size).
    /// Quirks kept: the palette is `colorFromEightBit` through
    /// wxColour's `GetRGB` (`0x00BBGGRR`), so palette bytes are
    /// R,G,B,0 rather than BMP's B,G,R,0; and the file-size
    /// field is computed from the map's `height`, not the
    /// image height.
    pub fn export_minimap_bmp(
        &self,
        floor: i32,
        minimap_color: impl Fn(u16) -> u8,
    ) -> Option<Vec<u8>> {
        let mut bounds: Option<(i32, i32, i32, i32)> = None;
        for (position, tile) in &self.tiles {
            if tile.ground.is_none() && tile.items.is_empty() {
                continue;
            }
            let (min_x, min_y, max_x, max_y) =
                bounds.get_or_insert((position.x, position.y, position.x, position.y));
            *min_x = (*min_x).min(position.x);
            *min_y = (*min_y).min(position.y);
            *max_x = (*max_x).max(position.x);
            *max_y = (*max_y).max(position.y);
        }
        let (min_x, min_y, max_x, max_y) = bounds?;
        let width = (max_x - min_x + 1) as usize;
        let height = (max_y - min_y + 1) as usize;
        let mut pixels = vec![0u8; width * height];
        for (position, tile) in &self.tiles {
            if position.z != floor || (tile.ground.is_none() && tile.items.is_empty()) {
                continue;
            }
            let index = (position.y - min_y) as usize * width + (position.x - min_x) as usize;
            for item in tile.items.iter().rev() {
                let color = minimap_color(item.id);
                if color != 0 {
                    pixels[index] = color;
                    break;
                }
            }
            if pixels[index] == 0 {
                if let Some(ground) = &tile.ground {
                    pixels[index] = minimap_color(ground.id);
                }
            }
        }
        let row = width.div_ceil(4) * 4;
        let mut out = Vec::with_capacity(14 + 40 + 256 * 4 + row * height);
        out.extend_from_slice(b"BM");
        // File size: the original multiplies the padded row by
        // the map height member, not the image height.
        let file_size = 14 + 40 + 256 * 4 + row * usize::from(self.height);
        out.extend_from_slice(&(file_size as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(14u32 + 40 + 256 * 4).to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(width as u32).to_le_bytes());
        out.extend_from_slice(&(height as u32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&4000u32.to_le_bytes());
        out.extend_from_slice(&4000u32.to_le_bytes());
        out.extend_from_slice(&256u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for color in 0..256 {
            let (red, green, blue) = color_from_eight_bit(color);
            // wxColour::GetRGB is 0x00BBGGRR; written little-endian
            // the palette entry bytes are R, G, B, 0.
            out.extend_from_slice(&[red, green, blue, 0]);
        }
        for y in (0..height).rev() {
            out.extend_from_slice(&pixels[y * width..(y + 1) * width]);
            out.resize(out.len() + (row - width), 0);
        }
        Some(out)
    }
}

/// `colorFromEightBit` (`common.cpp`): the 6x6x6 colour cube; 0
/// and >= 216 are black (so cube entry 0 is unreachable, as in
/// the original).
pub fn color_from_eight_bit(color: i32) -> (u8, u8, u8) {
    if !(1..216).contains(&color) {
        return (0, 0, 0);
    }
    (
        ((color / 36) % 6 * 51) as u8,
        ((color / 6) % 6 * 51) as u8,
        (color % 6 * 51) as u8,
    )
}

/// Unique ids on a tile's ground and top-level items, nonzero
/// only (`Map::updateUniqueIds` scans exactly those).
fn tile_unique_ids(tile: &Tile) -> Vec<u16> {
    tile.ground
        .iter()
        .chain(tile.items.iter())
        .filter_map(|item| item.unique_id())
        .filter(|uid| *uid != 0)
        .collect()
}

/// How many spawn areas cover `position` (same floor, within
/// the square radius).
fn spawn_cover_count(areas: &[SpawnArea], position: Position) -> usize {
    areas
        .iter()
        .filter(|area| {
            area.center.z == position.z
                && (position.x - area.center.x).abs() <= area.radius
                && (position.y - area.center.y).abs() <= area.radius
        })
        .count()
}

/// The expanding-square scan of `Map::getSpawnMonsterList` /
/// `getSpawnNpcList`; `duplicate_side_scan` is the monster
/// version's copy-pasted side loop.
fn spawn_list(areas: &[SpawnArea], position: Position, duplicate_side_scan: bool) -> Vec<Position> {
    let count = spawn_cover_count(areas, position);
    if count == 0 {
        return Vec::new();
    }
    let centre_at = |x: i32, y: i32| {
        areas
            .iter()
            .filter(|area| area.center == Position::new(x, y, position.z))
            .count()
    };
    let mut list = Vec::new();
    let mut found = 0usize;
    for _ in 0..centre_at(position.x, position.y) {
        list.push(position);
        found += 1;
    }
    // Bound the scan by the farthest centre on this floor; the
    // original loops while `found != count`, which never ends
    // when the duplicated side scan overshoots the count.
    let max_ring = areas
        .iter()
        .filter(|area| area.center.z == position.z)
        .map(|area| {
            (area.center.x - position.x)
                .abs()
                .max((area.center.y - position.y).abs())
        })
        .max()
        .unwrap_or(0);
    let mut ring = 1;
    while found < count && ring <= max_ring {
        let (start_x, end_x) = (position.x - ring, position.x + ring);
        let (start_y, end_y) = (position.y - ring, position.y + ring);
        for x in start_x..=end_x {
            for y in [start_y, end_y] {
                for _ in 0..centre_at(x, y) {
                    list.push(Position::new(x, y, position.z));
                    found += 1;
                }
            }
        }
        let side_scans = if duplicate_side_scan { 2 } else { 1 };
        for _ in 0..side_scans {
            for y in start_y + 1..end_y {
                for x in [start_x, end_x] {
                    for _ in 0..centre_at(x, y) {
                        list.push(Position::new(x, y, position.z));
                        found += 1;
                    }
                }
            }
        }
        ring += 1;
    }
    list
}

/// Tile equality ignoring editor-only state (`optional_border`), which
/// OTBM does not store.
fn tiles_semantic_eq(a: &BTreeMap<Position, Tile>, b: &BTreeMap<Position, Tile>) -> bool {
    // Empty tiles are not written (and `addWaypoint` recreates one
    // at each waypoint on load), so they carry no semantics.
    let a: Vec<_> = a.iter().filter(|(_, tile)| !tile.is_otbm_empty()).collect();
    let b: Vec<_> = b.iter().filter(|(_, tile)| !tile.is_otbm_empty()).collect();
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|((pos_a, tile_a), (pos_b, tile_b))| {
                pos_a == pos_b
                    && tile_a.flags == tile_b.flags
                    && tile_a.house_id == tile_b.house_id
                    && tile_a.ground == tile_b.ground
                    && tile_a.items == tile_b.items
                    && tile_a.zones == tile_b.zones
                    && tile_a.unknown_children == tile_b.unknown_children
                    && tile_a.unknown_tail == tile_b.unknown_tail
            })
}

/// `Tile::addLoadedItem`: ground-group types replace the ground,
/// border pieces synthesize their ground equivalent (fresh
/// `Item::Create`, so a rejected equivalent leaves no ground) and
/// append to items, everything else appends in file order.
/// Without classification the encoding decides: compact items are
/// ground, child items append (the preservational load).
fn add_loaded_item(tile: &mut Tile, item: Item, options: &LoadOptions) {
    add_loaded_item_encoded(tile, item, options, false);
}

fn add_loaded_item_encoded(tile: &mut Tile, item: Item, options: &LoadOptions, compact: bool) {
    let Some(class) = &options.classification else {
        if compact {
            tile.ground = Some(item);
        } else {
            tile.items.push(item);
        }
        return;
    };
    if class.ground_ids.contains(&item.id) {
        tile.ground = Some(item);
        return;
    }
    if let Some(equivalent) = class.ground_equivalents.get(&item.id) {
        tile.ground = if class.rejects(*equivalent) {
            None
        } else {
            Some(Item::new(*equivalent))
        };
    }
    tile.items.push(item);
}

fn parse_tile_payload(
    tile: &mut Tile,
    cursor: &mut Cursor<'_>,
    otbm_version: u32,
    options: &LoadOptions,
    position: Position,
    warnings: &mut Vec<String>,
) {
    while !cursor.is_empty() {
        let start = cursor.position();
        let Some(attr) = cursor.u8() else { break };
        match attr {
            attribute::TILE_FLAGS => match cursor.u32() {
                // `setMapFlags(uint16_t)` OR-accumulates and the
                // file's u32 truncates to 16 bits.
                Some(flags) => tile.flags.0 |= flags & 0xFFFF,
                None => {
                    if options.classification.is_some() {
                        warnings.push(format!("Invalid tile flags of tile on {position}"));
                    } else {
                        tile.unknown_tail = cursor.slice_from(start).to_vec();
                    }
                    return;
                }
            },
            attribute::ITEM => match cursor.u16() {
                Some(id) => {
                    let mut item = Item::new(id);
                    item.loaded_without_subtype = true;
                    if otbm_version == 0 && options.subtype_byte(id) {
                        // The byte is consumed before `Item::Create`
                        // can reject, keeping alignment; subclass
                        // constructors discard its value.
                        let subtype = cursor.u8();
                        let subclass = options
                            .classification
                            .as_ref()
                            .is_some_and(|class| class.kind(id) != OtbmItemKind::Plain);
                        if !subclass {
                            item.legacy_subtype = subtype;
                        }
                    }
                    if options
                        .classification
                        .as_ref()
                        .is_some_and(|class| class.rejects(id))
                    {
                        warnings.push(format!("Invalid item at tile {position}"));
                    } else {
                        add_loaded_item_encoded(tile, item, options, true);
                    }
                }
                None => {
                    if options.classification.is_some() {
                        warnings.push(format!("Invalid item at tile {position}"));
                    } else {
                        tile.unknown_tail = cursor.slice_from(start).to_vec();
                    }
                    return;
                }
            },
            _ => {
                if options.classification.is_some() {
                    // The original warns and resyncs byte-by-byte:
                    // the next byte is read as a new attribute.
                    warnings.push(format!("Unknown tile attribute at {position}"));
                    continue;
                }
                tile.unknown_tail = cursor.slice_from(start).to_vec();
                return;
            }
        }
    }
}

fn parse_item_node(node: &Node, otbm_version: u32, options: &LoadOptions) -> Option<Item> {
    parse_item_node_status(node, otbm_version, options).0
}

/// Returns the item (when created) and whether attribute
/// unserialization failed (unknown/truncated attribute, rejected
/// container child): the original keeps a tile item with the
/// attributes read so far, but a container deletes a failing
/// child and stops reading further contents.
fn parse_item_node_status(
    node: &Node,
    otbm_version: u32,
    options: &LoadOptions,
) -> (Option<Item>, bool) {
    let mut cursor = node.cursor();
    if cursor.u8() != Some(node_type::ITEM) {
        return (None, true);
    }
    let Some(id) = cursor.u16() else {
        return (None, true);
    };
    let class = options.classification.as_ref();
    let kind = class.map_or(OtbmItemKind::Plain, |class| class.kind(id));
    let mut item = Item::new(id);
    item.loaded_without_subtype = true;
    if otbm_version == 0 && options.subtype_byte(id) {
        let subtype = cursor.u8();
        if kind == OtbmItemKind::Plain {
            item.legacy_subtype = subtype;
        }
    }
    if class.is_some_and(|class| class.rejects(id)) {
        return (None, true);
    }
    let (attributes, failed) = parse_item_attributes(&mut cursor, options, kind);
    item.attributes = attributes;
    if failed && class.is_some() {
        // A container whose attributes fail never reads children.
        return (Some(item), true);
    }
    // Only containers read child item nodes; other kinds ignore
    // children entirely in the original.
    if class.is_some() && kind != OtbmItemKind::Container {
        return (Some(item), failed);
    }
    for child in &node.children {
        if child.node_type() == Some(node_type::ITEM) {
            let (child_item, child_failed) = parse_item_node_status(child, otbm_version, options);
            match child_item {
                Some(child_item) if !(class.is_some() && child_failed) => {
                    item.children.push(child_item)
                }
                _ if class.is_some() => return (Some(item), true),
                _ => item.unknown_children.push(child.clone()),
            }
        } else if class.is_none() {
            item.unknown_children.push(child.clone());
        } else {
            // Non-item child of a container: `getByte` type check
            // fails the whole contents read.
            return (Some(item), true);
        }
    }
    (Some(item), failed)
}

/// Parses item attributes; the bool reports unserialization
/// failure. Classified mode mirrors the subclass readers:
/// depot/door/teleport attributes are skipped-and-discarded by
/// kinds that do not own them, unknown attributes stop parsing
/// (tail dropped). Preservational mode keeps the unknown tail.
fn parse_item_attributes(
    cursor: &mut Cursor<'_>,
    options: &LoadOptions,
    kind: OtbmItemKind,
) -> (Vec<ItemAttribute>, bool) {
    let classified = options.classification.is_some();
    let mut attributes = Vec::new();
    while !cursor.is_empty() {
        let start = cursor.position();
        let Some(attr) = cursor.u8() else { break };
        // Subclass-owned attributes on the wrong kind are skipped
        // by fixed width in the base reader.
        if classified {
            let owned = match attr {
                attribute::DEPOT_ID => kind == OtbmItemKind::Depot,
                attribute::HOUSE_DOOR_ID => kind == OtbmItemKind::Door,
                attribute::TELE_DEST => kind == OtbmItemKind::Teleport,
                _ => true,
            };
            if !owned {
                let width = match attr {
                    attribute::DEPOT_ID => 2,
                    attribute::HOUSE_DOOR_ID => 1,
                    _ => 5,
                };
                if cursor.skip(width).is_none() {
                    return (attributes, true);
                }
                continue;
            }
        }
        let parsed = match attr {
            attribute::COUNT => cursor.u8().map(ItemAttribute::Count),
            attribute::RUNE_CHARGES => cursor.u8().map(ItemAttribute::RuneCharges),
            attribute::HOUSE_DOOR_ID => cursor.u8().map(ItemAttribute::HouseDoorId),
            attribute::ACTION_ID => cursor.u16().map(ItemAttribute::ActionId),
            attribute::UNIQUE_ID => cursor.u16().map(ItemAttribute::UniqueId),
            attribute::CHARGES => cursor.u16().map(ItemAttribute::Charges),
            attribute::DEPOT_ID => cursor
                .u16()
                .map(|value| ItemAttribute::DepotId(u16::from(value as u8))),
            attribute::TEXT => cursor
                .string_bytes()
                .map(|bytes| ItemAttribute::Text(bytes.to_vec())),
            attribute::DESC => cursor
                .string_bytes()
                .map(|bytes| ItemAttribute::Description(bytes.to_vec())),
            attribute::TELE_DEST => match (cursor.u16(), cursor.u16(), cursor.u8()) {
                (Some(x), Some(y), Some(z)) => Some(ItemAttribute::TeleportDestination(
                    Position::new(i32::from(x), i32::from(y), i32::from(z)),
                )),
                _ => None,
            },
            attribute::ATTRIBUTE_MAP => {
                if classified {
                    let (map, ok) = parse_attribute_map_classified(cursor);
                    attributes.push(ItemAttribute::AttributeMap(map));
                    if !ok {
                        return (attributes, true);
                    }
                    continue;
                } else {
                    parse_attribute_map(cursor).map(ItemAttribute::AttributeMap)
                }
            }
            _ => None,
        };
        match parsed {
            Some(attribute) => attributes.push(attribute),
            None if classified => return (attributes, true),
            None => {
                attributes.push(ItemAttribute::UnknownTail(
                    cursor.slice_from(start).to_vec(),
                ));
                break;
            }
        }
    }
    (attributes, false)
}

fn parse_attribute_map(cursor: &mut Cursor<'_>) -> Option<Vec<NamedAttribute>> {
    let count = cursor.u16()?;
    let mut attributes = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let key = cursor.string_bytes()?.to_vec();
        let value = match cursor.u8()? {
            0 => AttributeValue::None,
            1 => AttributeValue::String(cursor.long_string_bytes()?.to_vec()),
            2 => AttributeValue::Integer(cursor.u32()? as i32),
            3 => AttributeValue::Float(f32::from_bits(cursor.u32()?)),
            4 => AttributeValue::Boolean(cursor.u8()? != 0),
            5 => AttributeValue::Double(f64::from_bits(cursor.u64()?)),
            _ => return None,
        };
        attributes.push(NamedAttribute { key, value });
    }
    Some(attributes)
}

/// `ItemAttributes::unserializeAttributeMap` quirks: a missing
/// count is success (empty map), entries before a failure are
/// kept by the caller through the returned map only on success of
/// each entry (a failed entry fails the item, earlier entries
/// stay), unknown value types consume no payload and copy the
/// previous entry's value, and `FLOAT` widens to double.
fn parse_attribute_map_classified(cursor: &mut Cursor<'_>) -> (Vec<NamedAttribute>, bool) {
    let Some(count) = cursor.u16() else {
        return (Vec::new(), true);
    };
    let mut attributes: Vec<NamedAttribute> = Vec::new();
    let mut previous = AttributeValue::None;
    for _ in 0..count {
        let Some(key) = cursor.string_bytes().map(<[u8]>::to_vec) else {
            return (attributes, false);
        };
        let Some(value_type) = cursor.u8() else {
            return (attributes, false);
        };
        let value = match value_type {
            1 => match cursor.long_string_bytes() {
                Some(bytes) => AttributeValue::String(bytes.to_vec()),
                None => return (attributes, false),
            },
            2 => match cursor.u32() {
                Some(value) => AttributeValue::Integer(value as i32),
                None => return (attributes, false),
            },
            3 => match cursor.u32() {
                Some(value) => AttributeValue::Double(f64::from(f32::from_bits(value))),
                None => return (attributes, false),
            },
            4 => match cursor.u8() {
                Some(value) => AttributeValue::Boolean(value != 0),
                None => return (attributes, false),
            },
            5 => match cursor.u64() {
                Some(value) => AttributeValue::Double(f64::from_bits(value)),
                None => return (attributes, false),
            },
            // 0 (NONE) and unknown types: no payload, previous
            // value reused under the new key.
            _ => previous.clone(),
        };
        previous = value.clone();
        // `std::map` insertion: duplicate keys, last wins.
        if let Some(existing) = attributes.iter_mut().find(|attr| attr.key == key) {
            existing.value = value;
        } else {
            attributes.push(NamedAttribute { key, value });
        }
    }
    (attributes, true)
}

/// Live-protocol tile node (`LiveSocket::sendTile`): like the OTBM tile
/// node, but the position, when present, is absolute `x:u16 y:u16 z:u8`
/// instead of tile-area offsets, and zones/unknown children are not sent
/// (the original writes only flags, ground and items).
pub fn live_tile_node(position: Option<Position>, tile: &Tile) -> Node {
    // `isHouseTile()` is `house_id != 0`: a stored `Some(0)` sends as
    // a plain tile, exactly as the original's zero house id does.
    let mut payload = vec![if tile.is_house_tile() {
        node_type::HOUSE_TILE
    } else {
        node_type::TILE
    }];
    if let Some(position) = position {
        payload.extend_from_slice(&(position.x as u16).to_le_bytes());
        payload.extend_from_slice(&(position.y as u16).to_le_bytes());
        payload.push(position.z as u8);
    }
    if tile.is_house_tile() {
        payload.extend_from_slice(&tile.house_id().to_le_bytes());
    }
    if !tile.flags.is_empty() {
        payload.push(attribute::TILE_FLAGS);
        payload.extend_from_slice(&tile.flags.0.to_le_bytes());
    }
    let mut children = Vec::new();
    if let Some(ground) = &tile.ground {
        if ground.is_simple() {
            payload.push(attribute::ITEM);
            payload.extend_from_slice(&ground.id.to_le_bytes());
            if let Some(subtype) = ground.legacy_subtype {
                payload.push(subtype);
            }
        } else {
            children.push(item_node(ground));
        }
    }
    payload.extend_from_slice(&tile.unknown_tail);
    children.extend(tile.items.iter().map(item_node));
    Node { payload, children }
}

/// Inverse of [`live_tile_node`] (`LiveSocket::readTile`). With
/// `position: None` the absolute position is read from the node (change
/// lists); with `Some`, the node carries none (node/floor updates).
/// Returns `None` for a non-tile node, a house tile without its id,
/// or a tile with an empty child node (the original's `getByte` on
/// the child fails and the whole tile is discarded), like the
/// original. A house id of 0 leaves a plain tile (`setHouse` is only
/// called for a nonzero id that resolves).
pub fn parse_live_tile_node(
    node: &Node,
    position: Option<Position>,
    otbm_version: u32,
    options: &LoadOptions,
) -> Option<(Position, Tile)> {
    let tile_type = node.node_type()?;
    if tile_type != node_type::TILE && tile_type != node_type::HOUSE_TILE {
        return None;
    }
    let mut cursor = node.cursor();
    let _ = cursor.u8();
    let position = match position {
        Some(position) => position,
        None => Position::new(
            i32::from(cursor.u16()?),
            i32::from(cursor.u16()?),
            i32::from(cursor.u8()?),
        ),
    };
    let mut tile = Tile::default();
    if tile_type == node_type::HOUSE_TILE {
        tile.set_house(Some(cursor.u32()?));
    }
    parse_tile_payload(
        &mut tile,
        &mut cursor,
        otbm_version,
        options,
        position,
        &mut Vec::new(),
    );
    for child in &node.children {
        child.node_type()?;
        if child.node_type() == Some(node_type::ITEM) {
            if let Some(item) = parse_item_node(child, otbm_version, options) {
                tile.items.push(item);
            } else {
                tile.unknown_children.push(child.clone());
            }
        } else {
            tile.unknown_children.push(child.clone());
        }
    }
    Some((position, tile))
}

fn tile_node(position: Position, tile: &Tile) -> Node {
    // `isHouseTile()` is `house_id != 0`, as in the live path.
    let mut payload = vec![if tile.is_house_tile() {
        node_type::HOUSE_TILE
    } else {
        node_type::TILE
    }];
    payload.push((position.x & 0xFF) as u8);
    payload.push((position.y & 0xFF) as u8);
    if tile.is_house_tile() {
        payload.extend_from_slice(&tile.house_id().to_le_bytes());
    }
    if !tile.flags.is_empty() {
        payload.push(attribute::TILE_FLAGS);
        payload.extend_from_slice(&tile.flags.0.to_le_bytes());
    }

    let mut children = Vec::new();
    if let Some(ground) = &tile.ground {
        if ground.is_simple() {
            payload.push(attribute::ITEM);
            payload.extend_from_slice(&ground.id.to_le_bytes());
            if let Some(subtype) = ground.legacy_subtype {
                payload.push(subtype);
            }
        } else {
            children.push(item_node(ground));
        }
    }
    payload.extend_from_slice(&tile.unknown_tail);

    children.extend(tile.items.iter().map(item_node));
    if !tile.zones.is_empty() {
        let mut zone_payload = vec![node_type::TILE_ZONE];
        zone_payload.extend_from_slice(&(tile.zones.len() as u16).to_le_bytes());
        for zone_id in &tile.zones {
            zone_payload.extend_from_slice(&zone_id.to_le_bytes());
        }
        children.push(Node::new(zone_payload));
    }
    children.extend(tile.unknown_children.iter().cloned());

    Node { payload, children }
}

fn item_node(item: &Item) -> Node {
    let mut payload = vec![node_type::ITEM];
    payload.extend_from_slice(&item.id.to_le_bytes());
    if let Some(subtype) = item.legacy_subtype {
        payload.push(subtype);
    }
    for attr in &item.attributes {
        write_item_attribute(&mut payload, attr);
    }
    let mut children: Vec<Node> = item.children.iter().map(item_node).collect();
    children.extend(item.unknown_children.iter().cloned());
    Node { payload, children }
}

/// The item's effective named-attribute map (`ItemAttributes`):
/// attribute-map entries merged in file order (last wins) with the
/// typed setters stamping `aid`/`uid`/`text`/`desc`/`subtype` as
/// they are read, exactly as the original's single map evolves.
fn effective_attribute_map(item: &Item) -> BTreeMap<Vec<u8>, AttributeValue> {
    let mut map = BTreeMap::new();
    for attr in &item.attributes {
        match attr {
            ItemAttribute::AttributeMap(entries) => {
                for entry in entries {
                    map.insert(entry.key.clone(), entry.value.clone());
                }
            }
            ItemAttribute::ActionId(value) => {
                map.insert(b"aid".to_vec(), AttributeValue::Integer(i32::from(*value)));
            }
            ItemAttribute::UniqueId(value) => {
                map.insert(b"uid".to_vec(), AttributeValue::Integer(i32::from(*value)));
            }
            ItemAttribute::Text(value) => {
                map.insert(b"text".to_vec(), AttributeValue::String(value.clone()));
            }
            ItemAttribute::Description(value) => {
                map.insert(b"desc".to_vec(), AttributeValue::String(value.clone()));
            }
            ItemAttribute::Count(value) | ItemAttribute::RuneCharges(value) => {
                map.insert(
                    b"subtype".to_vec(),
                    AttributeValue::Integer(i32::from(*value)),
                );
            }
            ItemAttribute::Charges(value) => {
                map.insert(
                    b"subtype".to_vec(),
                    AttributeValue::Integer(i32::from(*value)),
                );
            }
            _ => {}
        }
    }
    map
}

/// `Item::getSubtype(type)`: 0 for types without a subtype.
/// With no count/charges attribute and no OTBM 1 byte, the field
/// holds whatever creation stamped: 0 for a loaded item
/// (`Create_OTBM` passes count 0) and for subclass kinds (their
/// constructors pass 0 even when fresh), the `Item::Create(id)`
/// type default for a fresh plain item.
fn canonical_subtype(item: &Item, options: &SaveOptions) -> u16 {
    if let Some(class) = &options.classification {
        if !class.has_subtype_ids.contains(&item.id) {
            return 0;
        }
    }
    item.subtype()
        .or_else(|| item.legacy_subtype.map(u16::from))
        .unwrap_or_else(|| {
            if item.loaded_without_subtype {
                0
            } else {
                options
                    .classification
                    .as_ref()
                    .filter(|class| class.kind(item.id) == OtbmItemKind::Plain)
                    .and_then(|class| class.default_subtypes.get(&item.id).copied())
                    .unwrap_or(0)
            }
        })
}

fn canonical_kind(item: &Item, options: &SaveOptions) -> OtbmItemKind {
    if let Some(class) = &options.classification {
        return class.kind(item.id);
    }
    // No database: infer from attribute/children presence.
    if item
        .attributes
        .iter()
        .any(|attr| matches!(attr, ItemAttribute::DepotId(_)))
    {
        OtbmItemKind::Depot
    } else if !item.children.is_empty() {
        OtbmItemKind::Container
    } else if item
        .attributes
        .iter()
        .any(|attr| matches!(attr, ItemAttribute::TeleportDestination(_)))
    {
        OtbmItemKind::Teleport
    } else if item
        .attributes
        .iter()
        .any(|attr| matches!(attr, ItemAttribute::HouseDoorId(_)))
    {
        OtbmItemKind::Door
    } else {
        OtbmItemKind::Plain
    }
}

/// `serializeItemAttributes_OTBM` + subclass tails, keyed off the
/// saver's (unfloored) version: `COUNT` synthesized for
/// stackable/splash/fluid from OTBM 2; the attribute map only for
/// OTBM 4 / OTBM 6+ (legacy aid/uid/text/desc/charges live inside
/// it), legacy extraction otherwise; teleport always writes its
/// destination, door/depot only when nonzero.
fn canonical_item_node(item: &Item, version: u32, options: &SaveOptions) -> Node {
    let class = options.classification.as_ref();
    let kind = canonical_kind(item, options);
    let subtype = canonical_subtype(item, options);
    let mut payload = vec![node_type::ITEM];
    payload.extend_from_slice(&item.id.to_le_bytes());
    if version == 0 && class.is_some_and(|class| class.subtype_byte_ids.contains(&item.id)) {
        payload.push(subtype as u8);
    }
    if version >= 1 {
        let count = match class {
            Some(class) => class.subtype_byte_ids.contains(&item.id),
            None => item.count().is_some(),
        };
        if count {
            payload.extend_from_slice(&[attribute::COUNT, subtype as u8]);
        }
    }
    let map = effective_attribute_map(item);
    if version == 3 || version > 4 {
        if !map.is_empty() {
            payload.push(attribute::ATTRIBUTE_MAP);
            // Count capped at 0xFFFF and that many entries written
            // (the original's loop spills one past the cap).
            let entries: Vec<_> = map.iter().take(0xFFFF).collect();
            payload.extend_from_slice(&(entries.len() as u16).to_le_bytes());
            for (key, value) in entries {
                push_string(&mut payload, &key[..key.len().min(0xFFFF)]);
                match value {
                    AttributeValue::None => payload.push(0),
                    AttributeValue::String(value) => {
                        payload.push(1);
                        payload.extend_from_slice(&(value.len() as u32).to_le_bytes());
                        payload.extend_from_slice(value);
                    }
                    AttributeValue::Integer(value) => {
                        payload.push(2);
                        payload.extend_from_slice(&value.to_le_bytes());
                    }
                    // FLOAT widened to DOUBLE on load in the
                    // original; serialize has no FLOAT case.
                    AttributeValue::Float(value) => {
                        payload.push(5);
                        payload.extend_from_slice(&f64::from(*value).to_bits().to_le_bytes());
                    }
                    AttributeValue::Boolean(value) => {
                        payload.push(4);
                        payload.push(u8::from(*value));
                    }
                    AttributeValue::Double(value) => {
                        payload.push(5);
                        payload.extend_from_slice(&value.to_bits().to_le_bytes());
                    }
                }
            }
        }
    } else {
        let charged = match class {
            Some(class) => class.charged_ids.contains(&item.id),
            None => item
                .attributes
                .iter()
                .any(|attr| matches!(attr, ItemAttribute::Charges(_))),
        };
        if charged {
            payload.push(attribute::CHARGES);
            payload.extend_from_slice(&subtype.to_le_bytes());
        }
        let integer = |key: &[u8]| match map.get(key) {
            Some(AttributeValue::Integer(value)) if *value > 0 => Some(*value as u16),
            _ => None,
        };
        if let Some(aid) = integer(b"aid") {
            payload.push(attribute::ACTION_ID);
            payload.extend_from_slice(&aid.to_le_bytes());
        }
        if let Some(uid) = integer(b"uid") {
            payload.push(attribute::UNIQUE_ID);
            payload.extend_from_slice(&uid.to_le_bytes());
        }
        for (key, attr) in [
            (b"text".as_slice(), attribute::TEXT),
            (b"desc", attribute::DESC),
        ] {
            if let Some(AttributeValue::String(value)) = map.get(key) {
                if !value.is_empty() && value.len() <= 0xFFFF {
                    push_string_attribute(&mut payload, attr, value);
                }
            }
        }
    }
    match kind {
        OtbmItemKind::Teleport => {
            let destination = item.teleport_destination();
            payload.push(attribute::TELE_DEST);
            payload.extend_from_slice(&(destination.x as u16).to_le_bytes());
            payload.extend_from_slice(&(destination.y as u16).to_le_bytes());
            payload.push(destination.z as u8);
        }
        OtbmItemKind::Door if item.door_id() != 0 => {
            payload.extend_from_slice(&[attribute::HOUSE_DOOR_ID, item.door_id()]);
        }
        OtbmItemKind::Depot if item.depot_id() != 0 => {
            payload.push(attribute::DEPOT_ID);
            payload.extend_from_slice(&u16::from(item.depot_id()).to_le_bytes());
        }
        _ => {}
    }
    // Only containers write contents (all of them, meta/id-0
    // included, as `Container::serializeItemNode_OTBM` does).
    let children = if kind == OtbmItemKind::Container {
        item.children
            .iter()
            .map(|child| canonical_item_node(child, version, options))
            .collect()
    } else {
        Vec::new()
    };
    Node { payload, children }
}

/// Canonical tile node (`saveTileLocation`): meta/id-0 ground and
/// items dropped, `has_equivalent` ground suppressed when a
/// matching border is present (node form otherwise), complex
/// ground as a node, plain ground compact id-only (never a
/// subtype byte), zones last, unknown data dropped.
fn canonical_tile_node(
    position: Position,
    tile: &Tile,
    version: u32,
    options: &SaveOptions,
) -> Node {
    let class = options.classification.as_ref();
    let mut payload = vec![if tile.is_house_tile() {
        node_type::HOUSE_TILE
    } else {
        node_type::TILE
    }];
    payload.push((position.x & 0xFF) as u8);
    payload.push((position.y & 0xFF) as u8);
    if tile.is_house_tile() {
        payload.extend_from_slice(&tile.house_id().to_le_bytes());
    }
    if !tile.flags.is_empty() {
        payload.push(attribute::TILE_FLAGS);
        payload.extend_from_slice(&tile.flags.0.to_le_bytes());
    }
    let mut children = Vec::new();
    if let Some(ground) = &tile.ground {
        let meta = class.is_some_and(|class| class.metaitem_ids.contains(&ground.id));
        if ground.id != 0 && !meta {
            let has_equivalent =
                class.is_some_and(|class| class.has_equivalent_ids.contains(&ground.id));
            if has_equivalent {
                let border_present = tile.items.iter().any(|item| {
                    class.and_then(|class| class.ground_equivalents.get(&item.id))
                        == Some(&ground.id)
                });
                if !border_present {
                    children.push(canonical_item_node(ground, version, options));
                }
            } else if !effective_attribute_map(ground).is_empty() || !ground.children.is_empty() {
                children.push(canonical_item_node(ground, version, options));
            } else {
                payload.push(attribute::ITEM);
                payload.extend_from_slice(&ground.id.to_le_bytes());
            }
        }
    }
    for item in &tile.items {
        let meta = class.is_some_and(|class| class.metaitem_ids.contains(&item.id));
        if item.id == 0 || meta {
            continue;
        }
        children.push(canonical_item_node(item, version, options));
    }
    if !tile.zones.is_empty() {
        let mut zone_payload = vec![node_type::TILE_ZONE];
        zone_payload.extend_from_slice(&(tile.zones.len() as u16).to_le_bytes());
        for zone_id in &tile.zones {
            zone_payload.extend_from_slice(&zone_id.to_le_bytes());
        }
        children.push(Node::new(zone_payload));
    }
    Node { payload, children }
}

fn write_item_attribute(payload: &mut Vec<u8>, attr: &ItemAttribute) {
    match attr {
        ItemAttribute::Count(value) => payload.extend_from_slice(&[attribute::COUNT, *value]),
        ItemAttribute::RuneCharges(value) => {
            payload.extend_from_slice(&[attribute::RUNE_CHARGES, *value])
        }
        ItemAttribute::HouseDoorId(value) => {
            payload.extend_from_slice(&[attribute::HOUSE_DOOR_ID, *value])
        }
        ItemAttribute::ActionId(value) => {
            payload.push(attribute::ACTION_ID);
            payload.extend_from_slice(&value.to_le_bytes());
        }
        ItemAttribute::UniqueId(value) => {
            payload.push(attribute::UNIQUE_ID);
            payload.extend_from_slice(&value.to_le_bytes());
        }
        ItemAttribute::Charges(value) => {
            payload.push(attribute::CHARGES);
            payload.extend_from_slice(&value.to_le_bytes());
        }
        ItemAttribute::DepotId(value) => {
            payload.push(attribute::DEPOT_ID);
            payload.extend_from_slice(&value.to_le_bytes());
        }
        ItemAttribute::Text(value) => push_string_attribute(payload, attribute::TEXT, value),
        ItemAttribute::Description(value) => push_string_attribute(payload, attribute::DESC, value),
        ItemAttribute::TeleportDestination(position) => {
            payload.push(attribute::TELE_DEST);
            payload.extend_from_slice(&(position.x as u16).to_le_bytes());
            payload.extend_from_slice(&(position.y as u16).to_le_bytes());
            payload.push(position.z as u8);
        }
        ItemAttribute::AttributeMap(attributes) => {
            payload.push(attribute::ATTRIBUTE_MAP);
            payload.extend_from_slice(&(attributes.len() as u16).to_le_bytes());
            for named in attributes {
                push_string(payload, &named.key);
                match &named.value {
                    AttributeValue::None => payload.push(0),
                    AttributeValue::String(value) => {
                        payload.push(1);
                        payload.extend_from_slice(&(value.len() as u32).to_le_bytes());
                        payload.extend_from_slice(value);
                    }
                    AttributeValue::Integer(value) => {
                        payload.push(2);
                        payload.extend_from_slice(&value.to_le_bytes());
                    }
                    AttributeValue::Float(value) => {
                        payload.push(3);
                        payload.extend_from_slice(&value.to_bits().to_le_bytes());
                    }
                    AttributeValue::Boolean(value) => {
                        payload.push(4);
                        payload.push(u8::from(*value));
                    }
                    AttributeValue::Double(value) => {
                        payload.push(5);
                        payload.extend_from_slice(&value.to_bits().to_le_bytes());
                    }
                }
            }
        }
        ItemAttribute::UnknownTail(bytes) => payload.extend_from_slice(bytes),
    }
}

fn push_string(payload: &mut Vec<u8>, value: &[u8]) {
    payload.extend_from_slice(&(value.len() as u16).to_le_bytes());
    payload.extend_from_slice(value);
}

fn push_string_attribute(payload: &mut Vec<u8>, attr: u8, value: &[u8]) {
    payload.push(attr);
    push_string(payload, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawned_creature_flags_and_direction_names() {
        // Monster/Npc constructors: saved and selected start false,
        // deepCopy (Clone) preserves both.
        let mut creature = SpawnedCreature::default();
        assert!(!creature.is_saved() && !creature.is_selected());
        creature.save();
        creature.select();
        let copy = creature.clone();
        assert!(copy.is_saved() && copy.is_selected());
        creature.reset();
        creature.deselect();
        assert!(!creature.is_saved() && !creature.is_selected());

        // DirID2Name / DirName2ID, incl. the SOUTH fallback for
        // unknown names and "Unknown" outside NORTH..WEST.
        assert_eq!(SpawnedCreature::direction_name(0), "North");
        assert_eq!(SpawnedCreature::direction_name(3), "West");
        assert_eq!(SpawnedCreature::direction_name(4), "Unknown");
        assert_eq!(SpawnedCreature::direction_name(-1), "Unknown");
        assert_eq!(SpawnedCreature::direction_from_name("East"), 1);
        assert_eq!(SpawnedCreature::direction_from_name("WEST"), 3);
        assert_eq!(SpawnedCreature::direction_from_name("northwest"), 2);
        assert_eq!(SpawnedCreature::direction_from_name(""), 2);
    }

    #[test]
    fn load_quirks_flags_house_zone_town() {
        // Hand-built OTBM: repeated tile flags OR-accumulate
        // truncated to u16, house id 0 warns and stays plain, a
        // truncated house tile is discarded, zone 0 is ignored,
        // a truncated town stays partial, duplicate attributes
        // read last-wins, depot id truncates to u8 on load.
        let tile_payload = |house: Option<Option<u32>>, extra: &[u8]| {
            let mut payload = vec![if house.is_some() {
                node_type::HOUSE_TILE
            } else {
                node_type::TILE
            }];
            payload.extend_from_slice(&[0, 0]);
            if let Some(Some(id)) = house {
                payload.extend_from_slice(&id.to_le_bytes());
            }
            payload.extend_from_slice(extra);
            payload
        };
        let mut flags_and_ground = Vec::new();
        for flags in [0x1_0001u32, 0x2] {
            flags_and_ground.push(attribute::TILE_FLAGS);
            flags_and_ground.extend_from_slice(&flags.to_le_bytes());
        }
        flags_and_ground.push(attribute::ITEM);
        flags_and_ground.extend_from_slice(&100u16.to_le_bytes());
        let mut area_payload = vec![node_type::TILE_AREA];
        area_payload.extend_from_slice(&100u16.to_le_bytes());
        area_payload.extend_from_slice(&100u16.to_le_bytes());
        area_payload.push(7);
        let mut zone_payload = vec![node_type::TILE_ZONE];
        zone_payload.extend_from_slice(&2u16.to_le_bytes());
        zone_payload.extend_from_slice(&0u16.to_le_bytes());
        zone_payload.extend_from_slice(&5u16.to_le_bytes());
        let area = Node {
            payload: area_payload,
            children: vec![
                Node {
                    payload: tile_payload(Some(Some(0)), &flags_and_ground),
                    children: vec![Node::new(zone_payload)],
                },
                // Truncated house id: discarded entirely.
                Node {
                    payload: {
                        let mut payload = tile_payload(Some(None), &[]);
                        payload[1] = 1;
                        payload.push(1);
                        payload
                    },
                    children: vec![],
                },
            ],
        };
        let mut town_payload = vec![node_type::TOWN];
        town_payload.extend_from_slice(&3u32.to_le_bytes());
        town_payload.extend_from_slice(&4u16.to_le_bytes());
        town_payload.extend_from_slice(b"Test");
        // No temple position: partial town remains.
        let towns = Node {
            payload: vec![node_type::TOWNS],
            children: vec![Node::new(town_payload)],
        };
        let mut root_payload = vec![0u8];
        root_payload.extend_from_slice(&4u32.to_le_bytes());
        root_payload.extend_from_slice(&1000u16.to_le_bytes());
        root_payload.extend_from_slice(&1000u16.to_le_bytes());
        root_payload.extend_from_slice(&4u32.to_le_bytes());
        root_payload.extend_from_slice(&4u32.to_le_bytes());
        let document = Document {
            identifier: [0; 4],
            root: Node {
                payload: root_payload,
                children: vec![Node {
                    payload: vec![node_type::MAP_DATA],
                    children: vec![area, towns],
                }],
            },
        };
        let map = Map::from_document(&document, &LoadOptions::default()).unwrap();
        let tile = &map.tiles[&Position::new(100, 100, 7)];
        assert_eq!(tile.flags, TileFlags(0x3));
        assert_eq!(tile.house_id, None);
        assert_eq!(tile.zones.iter().copied().collect::<Vec<_>>(), [5]);
        assert_eq!(map.tiles.len(), 1, "truncated house tile discarded");
        assert_eq!(map.towns.len(), 1);
        assert_eq!(map.towns[0].name, b"Test");
        assert_eq!(map.towns[0].temple, Position::default());
        assert!(map
            .warnings
            .contains(&"Invalid house id from tile 100:100:7".to_owned()));
        assert!(map
            .warnings
            .contains(&"House tile without house data, discarding tile".to_owned()));
        assert!(map
            .warnings
            .contains(&"Invalid town temple position".to_owned()));

        // Duplicate attributes: last wins; count/charges share
        // the subtype field; depot truncates.
        let item = Item {
            attributes: vec![
                ItemAttribute::Count(3),
                ItemAttribute::Charges(300),
                ItemAttribute::ActionId(1),
                ItemAttribute::ActionId(2),
                ItemAttribute::DepotId(300),
            ],
            ..Item::new(100)
        };
        assert_eq!(item.count(), Some(3));
        assert_eq!(item.subtype(), Some(300));
        assert_eq!(item.action_id(), Some(2));
        assert_eq!(item.depot_id(), 44);

        // A flags-only tile does not save; a spawn centre does.
        let mut map = Map::default();
        map.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                flags: TileFlags::PROTECTION_ZONE,
                ..Tile::default()
            },
        );
        map.tiles
            .insert(Position::new(101, 100, 7), Tile::default());
        map.monster_spawns.push(SpawnArea {
            center: Position::new(101, 100, 7),
            radius: 1,
            ..Default::default()
        });
        let reloaded = Map::load_bytes(&map.save_bytes()).unwrap();
        assert!(!reloaded.tiles.contains_key(&Position::new(100, 100, 7)));
        assert!(reloaded.tiles.contains_key(&Position::new(101, 100, 7)));
    }

    fn sample_map() -> Map {
        let mut map = Map {
            descriptions: vec![b"test map".to_vec()],
            house_file: Some(b"house.xml".to_vec()),
            spawn_monster_file: Some(b"monster.xml".to_vec()),
            ..Map::default()
        };
        let mut tile = Tile {
            flags: TileFlags::PROTECTION_ZONE,
            ground: Some(Item::new(4526)),
            ..Tile::default()
        };
        let mut container = Item::new(1988);
        container.attributes.push(ItemAttribute::ActionId(1234));
        container.attributes.push(ItemAttribute::AttributeMap(vec![
            NamedAttribute {
                key: b"text".to_vec(),
                value: AttributeValue::String(b"hello".to_vec()),
            },
            NamedAttribute {
                key: b"charges".to_vec(),
                value: AttributeValue::Integer(7),
            },
        ]));
        container.children.push(Item::new(2148));
        tile.items.push(container);
        tile.zones.insert(3);
        map.tiles.insert(Position::new(100, 200, 7), tile);

        let house_tile = Tile {
            house_id: Some(42),
            ground: Some(Item::new(4526)),
            ..Tile::default()
        };
        map.tiles.insert(Position::new(101, 200, 7), house_tile);
        map.houses.push(House {
            id: 42,
            // Tile-created houses are unnamed until houses.xml.
            name: String::new(),
            ..House::default()
        });
        map.towns.push(Town {
            id: 1,
            name: b"Thais".to_vec(),
            temple: Position::new(32369, 32241, 7),
            unknown_tail: Vec::new(),
        });
        map.waypoints.push(Waypoint {
            name: b"depot".to_vec(),
            position: Position::new(100, 201, 7),
            unknown_tail: Vec::new(),
        });
        map
    }

    #[test]
    fn semantic_roundtrip() {
        let map = sample_map();
        let bytes = map.save_bytes();
        let loaded = Map::load_bytes(&bytes).unwrap();
        assert!(map.semantic_eq(&loaded), "{map:#?}\nvs\n{loaded:#?}");
        // 2 content tiles + the empty tile addWaypoint creates at
        // the waypoint position, as in the original.
        assert_eq!(loaded.tile_count(), 3);
        assert_eq!(loaded.item_count(), 4);
    }

    #[test]
    fn item_selection_frame_and_complex_accessors() {
        // Item constructor: unselected, frame 0; animate adopts
        // the animator frame, a sprite without one leaves it.
        let mut item = Item::new(1988);
        assert!(!item.is_selected() && item.frame() == 0);
        item.animate(None);
        assert_eq!(item.frame(), 0);
        item.animate(Some(3));
        assert_eq!(item.frame(), 3);
        item.toggle_selection();
        assert!(item.is_selected());
        item.deselect();
        item.select();

        // deepCopy keeps selection (also in container contents)
        // but resets every frame; Clone keeps frames; equality
        // ignores both editor-only fields.
        let mut child = Item::new(2160);
        child.select();
        child.animate(Some(2));
        item.children.push(child);
        let copy = item.deep_copy();
        assert!(copy.is_selected() && copy.frame() == 0);
        assert!(copy.children[0].is_selected() && copy.children[0].frame() == 0);
        assert_eq!(item.clone().frame(), 3);
        assert_eq!(item, copy);
        assert_eq!(item.item_count(), 1);
        assert_eq!(item.get_item(0).map(|child| child.id), Some(2160));
        assert!(item.get_item(1).is_none());

        // Door/Depot/Teleport accessors ride the typed attributes;
        // setters replace instead of duplicating, depot reads back
        // truncated to the original's uint8_t.
        let mut door = Item::new(1209);
        assert_eq!(door.door_id(), 0);
        door.set_door_id(7);
        door.set_door_id(9);
        assert_eq!(door.door_id(), 9);
        assert_eq!(door.attributes, vec![ItemAttribute::HouseDoorId(9)]);
        let mut depot = Item::new(2594);
        depot.attributes.push(ItemAttribute::DepotId(0x102));
        assert_eq!(depot.depot_id(), 2);
        depot.set_depot_id(5);
        assert_eq!(depot.attributes, vec![ItemAttribute::DepotId(5)]);
        let mut teleport = Item::new(1387);
        assert_eq!(teleport.teleport_destination(), Position::new(0, 0, 0));
        assert!(!teleport.has_destination());
        teleport.set_teleport_destination(Position::new(100, 100, 7));
        assert!(teleport.has_destination());

        // Text/description/aid/uid setters overwrite like the
        // attribute map did.
        let mut book = Item::new(1955);
        assert!(book.text().is_empty() && book.description().is_empty());
        book.set_text(b"hello".to_vec());
        book.set_text(b"bye".to_vec());
        book.set_description(b"desc".to_vec());
        book.set_action_id(42);
        book.set_unique_id(43);
        book.set_action_id(44);
        assert_eq!(book.text(), b"bye");
        assert_eq!(book.description(), b"desc");
        assert_eq!(book.action_id(), Some(44));
        assert_eq!(book.unique_id(), Some(43));
        assert_eq!(book.attributes.len(), 4);

        // Liquid name tables, incl. the Candyfluid spelling and
        // unknown names falling back to LIQUID_NONE.
        assert_eq!(liquid_name(0), "None");
        assert_eq!(liquid_name(19), "Candyfluid");
        assert_eq!(liquid_name(21), "Unknown");
        assert_eq!(liquid_id_from_name("Water"), LIQUID_WATER);
        assert_eq!(liquid_id_from_name("fruit juice"), 14);
        assert_eq!(liquid_id_from_name("CANDYFLUID"), 19);
        assert_eq!(liquid_id_from_name("candy"), LIQUID_NONE);
        assert_eq!(liquid_id_from_name("unknown"), LIQUID_NONE);
        for id in LIQUID_NONE..=LIQUID_LAST {
            assert_eq!(liquid_id_from_name(liquid_name(id)), id);
        }
    }

    #[test]
    fn spawn_area_matches_spawn_monster_model() {
        // SpawnMonster()/SpawnNpc(): default size 3, unselected;
        // deepCopy (Clone) preserves selection; operator==
        // compares size only.
        let mut area = SpawnArea::default();
        assert_eq!(area.get_size(), 3);
        assert!(!area.is_selected());
        area.set_size(5);
        area.select();
        let copy = area.clone();
        assert!(copy.is_selected());
        assert_eq!(copy.get_size(), 5);
        let mut other = SpawnArea::new(Position::new(9, 9, 7), 5);
        assert!(area.has_same_size(&other));
        other.deselect();
        assert!(area.has_same_size(&other));
        other.set_size(4);
        assert!(!area.has_same_size(&other));

        // SpawnsMonster/SpawnsNpc registries: centre positions
        // as a set in z/y/x order, duplicates collapsed.
        let map = Map {
            monster_spawns: vec![
                SpawnArea::new(Position::new(100, 100, 7), 2),
                SpawnArea::new(Position::new(100, 100, 7), 3),
                SpawnArea::new(Position::new(50, 200, 6), 1),
            ],
            npc_spawns: vec![SpawnArea::new(Position::new(100, 100, 7), 1)],
            ..Map::default()
        };
        assert_eq!(
            map.spawn_monster_positions()
                .into_iter()
                .collect::<Vec<_>>(),
            vec![Position::new(50, 200, 6), Position::new(100, 100, 7)]
        );
        assert_eq!(map.spawn_npc_positions().len(), 1);
    }

    #[test]
    fn position_ordering_matches_cpp() {
        assert!(Position::new(500, 1, 7) < Position::new(1, 2, 7));
        assert!(Position::new(1, 500, 6) < Position::new(1, 1, 7));
    }

    #[test]
    fn house_id_counter_never_reuses() {
        // Houses::getEmptyID/addHouse/removeHouse: the counter
        // only rises, so a removed highest id stays reserved.
        let mut map = Map::default();
        assert_eq!(map.get_empty_house_id(), 1);
        map.add_house(House {
            id: 1,
            ..House::default()
        });
        map.add_house(House {
            id: 41,
            ..House::default()
        });
        assert_eq!(map.max_house_id, 41);
        map.houses.retain(|house| house.id != 41);
        assert_eq!(map.get_empty_house_id(), 42);
        // A house tile loaded from OTBM registers its house and
        // raises the counter the same way.
        let mut loaded = Map::default();
        let tile = Tile {
            house_id: Some(9),
            ground: Some(Item::new(4526)),
            ..Tile::default()
        };
        loaded.tiles.insert(Position::new(100, 100, 7), tile);
        let reloaded = Map::load_bytes(&loaded.save_bytes()).unwrap();
        assert_eq!(reloaded.houses.len(), 1);
        assert_eq!(reloaded.max_house_id, 9);
    }

    #[test]
    fn house_size_counts_like_the_original() {
        // House::size(): no wall counts, wall alone does not, wall
        // with a table counts, wall with a top door counts (a
        // metaitem above the door is skipped by getTopItem), wall
        // with the door buried under a plain item does not.
        let classification = HouseItemClassification {
            wall_ids: [500].into_iter().collect(),
            table_ids: [600].into_iter().collect(),
            door_ids: [700].into_iter().collect(),
            metaitem_ids: [800].into_iter().collect(),
        };
        let mut map = Map::default();
        let cases: [&[u16]; 6] = [
            &[],
            &[500],
            &[500, 600],
            &[500, 700],
            &[500, 700, 800],
            &[500, 700, 100],
        ];
        for (index, items) in cases.iter().enumerate() {
            map.tiles.insert(
                Position::new(100 + index as i32, 100, 7),
                Tile {
                    house_id: Some(1),
                    ground: Some(Item::new(100)),
                    items: items.iter().map(|id| Item::new(*id)).collect(),
                    ..Tile::default()
                },
            );
        }
        // Another house's tile never counts.
        map.tiles.insert(
            Position::new(200, 100, 7),
            Tile {
                house_id: Some(2),
                ground: Some(Item::new(100)),
                ..Tile::default()
            },
        );
        assert_eq!(map.house_size(1, Some(&classification)), 4);
        // No item database: default ItemTypes, every house tile
        // counts, as in the original without loaded assets.
        assert_eq!(map.house_size(1, None), 6);
        assert_eq!(map.house_tiles(1).len(), 6);
        let house = House {
            id: 1,
            name: "Beach".to_owned(),
            rent: 500,
            beds: 2,
            ..House::default()
        };
        assert_eq!(house.description(), "Beach (ID:1; Rent: 500; Max Beds: 2)");
    }

    #[test]
    fn town_waypoint_zone_registries() {
        let mut map = Map::default();
        // Towns: duplicate id refused, empty id is max+1 and a
        // removed highest id is handed out again.
        assert_eq!(map.get_empty_town_id(), 1);
        assert!(map.add_town(Town {
            id: 2,
            name: b"Thais".to_vec(),
            ..Town::default()
        }));
        assert!(!map.add_town(Town {
            id: 2,
            name: b"Other".to_vec(),
            ..Town::default()
        }));
        assert_eq!(map.town_count(), 1);
        assert_eq!(map.town_by_id(2).unwrap().name, b"Thais");
        assert!(map.town_by_name(b"thais").is_none());
        assert_eq!(map.get_empty_town_id(), 3);
        map.clear_towns();
        assert_eq!(map.get_empty_town_id(), 1);

        // Waypoints: case-insensitive replace/lookup/remove, tile
        // created at a valid position, position lookup in
        // lower-cased-name order, invalid position never matches.
        let pos = Position::new(100, 100, 7);
        map.add_waypoint(Waypoint {
            name: b"Temple".to_vec(),
            position: pos,
            ..Waypoint::default()
        });
        assert!(map.tiles.contains_key(&pos));
        map.add_waypoint(Waypoint {
            name: b"TEMPLE".to_vec(),
            position: Position::new(101, 100, 7),
            ..Waypoint::default()
        });
        assert_eq!(map.waypoints.len(), 1);
        assert_eq!(map.waypoint_by_name(b"temple").unwrap().name, b"TEMPLE");
        map.add_waypoint(Waypoint {
            name: b"depot".to_vec(),
            position: Position::new(101, 100, 7),
            ..Waypoint::default()
        });
        assert_eq!(map.waypoint_count_at(Position::new(101, 100, 7)), 2);
        assert_eq!(
            map.waypoint_at(Position::new(101, 100, 7)).unwrap().name,
            b"depot"
        );
        assert!(map.waypoint_at(Position::new(0, 0, 0)).is_none());
        assert!(map.remove_waypoint(b"DePoT"));
        assert!(!map.remove_waypoint(b"depot"));

        // Zones: name/id both unique, exact-name lookup, removed
        // id reused by generateID, id 0 registrable.
        assert_eq!(map.add_zone("arena"), Some(1));
        assert_eq!(map.add_zone("arena"), None);
        assert!(!map.add_zone_with_id("quest", 1));
        assert!(map.add_zone_with_id("quest", 3));
        assert_eq!(map.zone_id("quest"), 3);
        assert_eq!(map.zone_id("Quest"), 0);
        assert!(map.has_zone_id(3) && !map.has_zone_id(2));
        assert_eq!(map.generate_zone_id(), Some(2));
        assert!(map.remove_zone("arena"));
        assert_eq!(map.add_zone("arena"), Some(1));
        assert!(map.add_zone_with_id("zero", 0));
        assert!(map.has_zone_id(0));
    }

    #[test]
    fn tile_update_statflags_and_operations() {
        // Classification: 100 ground (speed/minimap), 200 wall
        // (unpassable), 300 table, 400 carpet, 500 optional border,
        // 600 border, 700 metaitem.
        let classify = |id: u16| match id {
            100 => TileItemClass {
                minimap_color: 30,
                ground_speed: 150,
                table: true,
                ..TileItemClass::default()
            },
            200 => TileItemClass {
                unpassable: true,
                wall: true,
                minimap_color: 40,
                ..TileItemClass::default()
            },
            300 => TileItemClass {
                table: true,
                ..TileItemClass::default()
            },
            400 => TileItemClass {
                carpet: true,
                minimap_color: 50,
                ..TileItemClass::default()
            },
            500 => TileItemClass {
                optional_border: true,
                border: true,
                ..TileItemClass::default()
            },
            600 => TileItemClass {
                border: true,
                ..TileItemClass::default()
            },
            700 => TileItemClass {
                metaitem: true,
                ..TileItemClass::default()
            },
            _ => TileItemClass::default(),
        };
        let mut tile = Tile {
            ground: Some(Item::new(100)),
            items: vec![
                Item::new(600),
                Item::new(500),
                Item::new(200),
                Item::new(300),
            ],
            ..Tile::default()
        };
        tile.items[3].set_unique_id(9);
        tile.modify();
        tile.update(classify, false);
        assert!(tile.is_blocking() && tile.has_table() && !tile.has_carpet());
        assert!(tile.has_unique_item() && tile.is_modified());
        assert!(tile.has_optional_border() && tile.has_borders(classify));
        // Ground table flag does not count; last nonzero colour wins.
        assert_eq!(tile.cached_minimap_color, 40);
        assert_eq!(tile.minimap_color(classify), 40);
        assert_eq!(tile.ground_speed(classify), 150);
        assert_eq!(tile.wall_item(classify).unwrap().id, 200);
        assert_eq!(tile.item_at(0).unwrap().id, 100);
        assert_eq!(tile.item_at(2).unwrap().id, 500);
        assert!(tile.item_at(9).is_none());

        // Void tile is blocking; modified survives update.
        let mut void = Tile::default();
        void.modify();
        void.update(classify, true);
        assert!(void.is_blocking() && void.is_selected() && void.is_modified());
        assert_eq!(void.minimap_color(classify), 0);

        // Selection: select/pop, deselect_ground keeps the flag.
        tile.select();
        assert!(tile.is_selected() && tile.selected_items().len() == 5);
        tile.deselect_ground(classify);
        assert!(!tile.ground.as_ref().unwrap().selected);
        assert!(!tile.items[0].selected && tile.items[2].selected);
        assert!(tile.is_selected());
        let popped = tile.pop_selected_items(false);
        assert_eq!(
            popped.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![200, 300]
        );
        assert!(!tile.is_selected());

        // clean_borders only takes the leading run.
        let mut borders = Tile {
            items: vec![Item::new(600), Item::new(200), Item::new(600)],
            ..Tile::default()
        };
        borders.clean_borders(classify);
        assert_eq!(borders.items.len(), 2);
        borders.clean_walls(classify);
        assert_eq!(borders.items[0].id, 600);

        // Top visible item skips metaitems; PZ property short-circuits.
        let mut top = Tile {
            ground: Some(Item::new(100)),
            items: vec![Item::new(200), Item::new(700)],
            ..Tile::default()
        };
        assert_eq!(top.top_visible_item(classify).unwrap().id, 200);
        assert!(!top.has_property(ItemProperty::ProtectionZone, |_, _| false));
        top.set_pz(true);
        assert!(top.is_pz());
        assert!(top.has_property(ItemProperty::ProtectionZone, |_, _| false));

        // Merge: PZ OR-ed, house/ground overwritten, items appended
        // through the caller's addItem; zones do not merge.
        let mut other = Tile {
            ground: Some(Item::new(100)),
            items: vec![Item::new(400)],
            ..Tile::default()
        };
        other.set_pz(true);
        other.set_house(Some(7));
        other.add_zone(3);
        other.add_zone(0);
        let mut merged = Tile {
            items: vec![Item::new(200)],
            ..Tile::default()
        };
        merged.merge(other, |tile, item| tile.items.push(item));
        assert!(merged.is_pz() && merged.house_id() == 7 && merged.is_house_tile());
        assert_eq!(merged.ground.as_ref().unwrap().id, 100);
        assert_eq!(merged.items.len(), 2);
        assert!(!merged.has_zone());

        // deep_copy: flags/zones carry, minimap cache resets,
        // equality ignores editor-only statflags/cache.
        merged.update(classify, false);
        let copy = merged.deep_copy();
        assert_eq!(copy.cached_minimap_color, INVALID_MINIMAP_COLOR);
        assert_eq!(copy, merged);
        assert!(copy.has_carpet());
    }

    #[test]
    fn map_state_dimensions_filenames_and_cleaning() {
        // Fresh editor map (`Editor(CopyBuffer&)`).
        let untitled = Map::new_untitled(3);
        assert_eq!(untitled.otbm_version, 4);
        assert_eq!((untitled.width, untitled.height), (2048, 2048));
        assert_eq!(untitled.name, "Untitled-3.otbm");
        assert_eq!(untitled.spawn_monster_filename(), b"Untitled-3-monster.xml");
        assert_eq!(untitled.spawn_npc_filename(), b"Untitled-3-npc.xml");
        assert_eq!(untitled.house_filename(), b"Untitled-3-house.xml");
        assert_eq!(untitled.zone_filename(), b"Untitled-3-zones.xml");
        assert_eq!(untitled.map_description(), "No map description available.");
        assert!(untitled.unnamed && untitled.has_changed());

        let mut map = Map::default();
        assert!(!map.has_changed() && !map.has_file() && !map.has_error() && !map.has_warnings());
        assert!(map.do_change());
        assert!(!map.do_change());
        assert!(map.has_changed());
        assert!(map.clear_changes());
        assert!(!map.clear_changes());

        map.set_width(10);
        assert_eq!(map.width, 64);
        map.set_width(100_000);
        assert_eq!(map.width, 65_000);
        map.set_height(512);
        assert_eq!(map.height, 512);
        assert!(map.convert_to_version(5));
        assert_eq!(map.otbm_version, 5);

        map.unnamed = true;
        map.set_house_filename(b"houses.xml".to_vec());
        assert!(!map.unnamed);
        assert_eq!(map.house_filename(), b"houses.xml");
        map.unnamed = true;
        map.flag_as_named();
        assert!(!map.unnamed);
        map.set_map_description(b"hello".to_vec());
        assert_eq!(map.map_description(), "hello");
        map.set_name("world.otbm");
        assert_eq!(map.name, "world.otbm");

        // cleanInvalidTiles: top-level items only, ground and
        // container contents kept; cleanDeletedZones and
        // getZonePosition skip groundless/itemless tiles.
        let mut container = Item::new(1988);
        container.children.push(Item::new(9999));
        map.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                ground: Some(Item::new(9999)),
                items: vec![Item::new(200), Item::new(9999), container],
                zones: [1, 9].into_iter().collect(),
                ..Tile::default()
            },
        );
        map.tiles.insert(
            Position::new(99, 99, 7),
            Tile {
                zones: [9].into_iter().collect(),
                ..Tile::default()
            },
        );
        map.add_zone_with_id("arena", 1);
        assert_eq!(map.clean_invalid_tiles(|id| id != 9999), 1);
        let tile = &map.tiles[&Position::new(100, 100, 7)];
        assert_eq!(tile.ground.as_ref().unwrap().id, 9999);
        assert_eq!(tile.items.len(), 2);
        assert_eq!(tile.items[1].children[0].id, 9999);
        assert_eq!(map.clean_deleted_zones(), 1);
        assert_eq!(
            map.tiles[&Position::new(100, 100, 7)].zones,
            [1].into_iter().collect()
        );
        // The empty tile at (99,99) still carries zone 9 (skipped
        // by the clean, as in the original) but zone_position
        // skips it too and finds nothing.
        assert_eq!(map.zone_position(9), Position::default());
        assert_eq!(map.zone_position(1), Position::new(100, 100, 7));

        // Editor-only state does not affect equality.
        let mut renamed = map.clone();
        renamed.name = "other.otbm".to_owned();
        renamed.filename = "/tmp/other.otbm".to_owned();
        renamed.do_change();
        renamed.unnamed = true;
        renamed.error = "boom".to_owned();
        assert_eq!(renamed, map);
        assert!(renamed.has_file() && renamed.has_error());
    }

    #[test]
    fn map_spawn_lists_unique_ids_traversals_and_minimap() {
        let mut map = Map::default();
        // Two overlapping monster spawns: one centred on the
        // query tile, one on its west side (ring 1 side scan).
        assert!(map.add_spawn_monster(SpawnArea::new(Position::new(100, 100, 7), 3)));
        assert!(map.add_spawn_monster(SpawnArea::new(Position::new(99, 100, 7), 3)));
        assert_eq!(map.spawn_monster_count_at(Position::new(100, 100, 7)), 2);
        // The duplicated side scan lists the west spawn twice and
        // the found counter overshoots the cover count.
        assert_eq!(
            map.spawn_monster_list(Position::new(100, 100, 7)),
            vec![
                Position::new(100, 100, 7),
                Position::new(99, 100, 7),
                Position::new(99, 100, 7),
            ]
        );
        // NPC list has no duplication.
        map.add_spawn_npc(SpawnArea::new(Position::new(100, 100, 7), 3));
        map.add_spawn_npc(SpawnArea::new(Position::new(99, 100, 7), 3));
        assert_eq!(
            map.spawn_npc_list(Position::new(100, 100, 7)),
            vec![Position::new(100, 100, 7), Position::new(99, 100, 7)]
        );
        assert!(map.spawn_npc_list(Position::new(200, 200, 7)).is_empty());
        assert!(map.remove_spawn_npc(Position::new(99, 100, 7)));
        assert!(!map.remove_spawn_npc(Position::new(99, 100, 7)));
        assert_eq!(map.spawn_npc_count_at(Position::new(100, 100, 7)), 1);

        // Unique ids through set_tile/swap_tile/clear_tiles.
        let unique_tile = |uid: u16| {
            let mut item = Item::new(200);
            item.set_unique_id(uid);
            let mut tile = Tile {
                ground: Some(Item::new(100)),
                items: vec![item],
                ..Tile::default()
            };
            tile.update(|_| TileItemClass::default(), false);
            tile
        };
        let pos = Position::new(100, 100, 7);
        map.set_tile(pos, Some(unique_tile(1500)), false);
        assert!(map.has_unique_id(1500));
        assert!(!map.has_unique_id(999));
        map.add_unique_id(1500);
        assert_eq!(map.unique_ids, vec![1500]);
        // Replacing without `remove` leaves the old id registered.
        map.set_tile(pos, Some(unique_tile(1600)), false);
        assert!(map.has_unique_id(1500) && map.has_unique_id(1600));
        // swap_tile unregisters the old tile's ids.
        let old = map.swap_tile(pos, Some(unique_tile(1700))).unwrap();
        assert_eq!(old.items[0].unique_id(), Some(1600));
        assert!(!map.has_unique_id(1600) && map.has_unique_id(1700));
        // clear without delete keeps ids; with delete drops them.
        map.clear_tiles(false);
        assert!(map.tiles.is_empty() && map.has_unique_id(1700));
        map.set_tile(pos, Some(unique_tile(1700)), false);
        map.clear_tiles(true);
        assert!(!map.has_unique_id(1700) && map.has_unique_id(1500));

        // foreach_ItemOnMap: ground, then item + container
        // subtree (breadth-first) before the next top-level item.
        let mut container = Item::new(1988);
        let mut inner = Item::new(1987);
        inner.children.push(Item::new(300));
        container.children = vec![Item::new(200), inner];
        map.tiles.insert(
            pos,
            Tile {
                ground: Some(Item::new(100)),
                items: vec![container, Item::new(400)],
                ..Tile::default()
            },
        );
        let mut visited = Vec::new();
        map.for_each_item(false, |_, _, item, done| visited.push((item.id, done)));
        assert_eq!(
            visited,
            vec![(100, 1), (1988, 1), (200, 1), (1987, 1), (300, 1), (400, 1)]
        );
        let mut tiles_seen = Vec::new();
        map.for_each_tile(|position, _, done| tiles_seen.push((position, done)));
        assert_eq!(tiles_seen, vec![(pos, 1)]);

        // RemoveItemOnMap / duplicate variant / remove_if tiles.
        assert_eq!(
            map.remove_items_if(false, |_, item, _, _| item.id == 400),
            1
        );
        assert_eq!(
            map.remove_item_duplicates_if(false, |_, tile, item, _, _| {
                tile.items
                    .iter()
                    .filter(|other| other.id == item.id)
                    .count()
                    > 1
            }),
            0
        );
        assert_eq!(map.remove_tiles_if(|_, _, _, _, _| true), 1);
        assert!(map.tiles.is_empty());

        // Monster remove/count/spawn-time, selected tiles only.
        let creature = |name: &str, x: i32| SpawnedCreature {
            name: name.to_owned(),
            x,
            z: 7,
            ..SpawnedCreature::default()
        };
        map.monster_spawns[0].creatures = vec![creature("Rat", 0), creature("Rat", 1)];
        let mut selected_tile = Tile {
            ground: Some(Item::new(100)),
            ..Tile::default()
        };
        selected_tile.select();
        map.tiles.insert(pos, selected_tile);
        assert_eq!(
            map.count_monsters_on_map(true),
            (1, [("Rat".to_owned(), 1)].into_iter().collect())
        );
        assert_eq!(map.edit_monster_spawn_time(true, 120), 1);
        assert_eq!(map.monster_spawns[0].creatures[0].spawn_time, 120);
        assert_eq!(map.monster_spawns[0].creatures[1].spawn_time, 0);
        assert_eq!(map.remove_monsters_on_map(true), 1);
        assert_eq!(map.count_monsters_on_map(false).0, 1);

        // Map::exportMinimap BMP: bounds over all floors, pixels
        // from the chosen floor, palette R,G,B,0, file size from
        // the map height member.
        let mut minimap = Map {
            height: 512,
            ..Map::default()
        };
        assert_eq!(minimap.export_minimap_bmp(7, |_| 0), None);
        minimap.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                ground: Some(Item::new(100)),
                items: vec![Item::new(200), Item::new(300)],
                ..Tile::default()
            },
        );
        minimap.tiles.insert(
            Position::new(102, 101, 6),
            Tile {
                ground: Some(Item::new(100)),
                ..Tile::default()
            },
        );
        let bmp = minimap
            .export_minimap_bmp(7, |id| match id {
                100 => 36,
                200 => 7,
                _ => 0,
            })
            .unwrap();
        // 3x2 image (bounds include the floor-6 tile), row padded
        // to 4: header 14 + 40 + palette 1024 + 4*2 pixels.
        assert_eq!(bmp.len(), 14 + 40 + 1024 + 8);
        assert_eq!(&bmp[0..2], b"BM");
        let file_size = u32::from_le_bytes(bmp[2..6].try_into().unwrap());
        assert_eq!(file_size as usize, 14 + 40 + 1024 + 4 * 512);
        assert_eq!(u32::from_le_bytes(bmp[18..22].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(bmp[22..26].try_into().unwrap()), 2);
        // Palette entry 36 = (51,0,0) stored R,G,B,0.
        let palette = 14 + 40;
        assert_eq!(&bmp[palette + 36 * 4..palette + 36 * 4 + 4], &[51, 0, 0, 0]);
        // Bottom row first: y=101 all zero, then y=100 with the
        // topmost coloured item (200 -> 7) at x=100.
        let pixels = palette + 1024;
        assert_eq!(&bmp[pixels..pixels + 4], &[0, 0, 0, 0]);
        assert_eq!(&bmp[pixels + 4..pixels + 8], &[7, 0, 0, 0]);
    }

    #[test]
    fn classified_load_and_canonical_save() {
        // Classification: 100 ground, 101 border -> ground 100,
        // 102 stackable, 103 container, 104 teleport, 105 rejected
        // (spriteless), 106 metaitem, 107 charged.
        let mut class = OtbmItemClassification::default();
        class.ground_ids.insert(100);
        class.ground_equivalents.insert(101, 100);
        class.has_equivalent_ids.insert(100);
        class.subtype_byte_ids.insert(102);
        class.has_subtype_ids.extend([102, 107]);
        class.charged_ids.insert(107);
        class.rejected_ids.insert(105);
        class.metaitem_ids.insert(106);
        class.kinds.insert(103, OtbmItemKind::Container);
        class.kinds.insert(104, OtbmItemKind::Teleport);
        let options = LoadOptions {
            classification: Some(class.clone()),
            ..Default::default()
        };

        let item_node_raw = |id: u16, attrs: &[u8], children: Vec<Node>| {
            let mut payload = vec![node_type::ITEM];
            payload.extend_from_slice(&id.to_le_bytes());
            payload.extend_from_slice(attrs);
            Node { payload, children }
        };
        // Tile: compact border 101 (synthesizes ground 100), then
        // children: ground 100 node (replaces), rejected 105 and
        // id 0 dropped, plain 108 with a depot attr (discarded),
        // container 103 with [102, rejected 105, 108] (contents
        // abort at the rejected child), teleport 104 without dest.
        let mut tile_payload = vec![node_type::TILE, 0, 0, attribute::ITEM];
        tile_payload.extend_from_slice(&101u16.to_le_bytes());
        let mut depot_attr = vec![attribute::DEPOT_ID];
        depot_attr.extend_from_slice(&7u16.to_le_bytes());
        let tile = Node {
            payload: tile_payload,
            children: vec![
                item_node_raw(100, &[], vec![]),
                item_node_raw(105, &[], vec![]),
                item_node_raw(0, &[], vec![]),
                item_node_raw(108, &depot_attr, vec![]),
                item_node_raw(
                    103,
                    &[],
                    vec![
                        item_node_raw(102, &[5], vec![]), // OTBM 1 subtype byte
                        item_node_raw(105, &[], vec![]),
                        item_node_raw(108, &[], vec![]),
                    ],
                ),
                item_node_raw(104, &[], vec![item_node_raw(108, &[], vec![])]),
            ],
        };
        let mut area_payload = vec![node_type::TILE_AREA];
        area_payload.extend_from_slice(&100u16.to_le_bytes());
        area_payload.extend_from_slice(&100u16.to_le_bytes());
        area_payload.push(7);
        let mut root_payload = vec![0u8];
        root_payload.extend_from_slice(&0u32.to_le_bytes()); // OTBM 1
        root_payload.extend_from_slice(&1000u16.to_le_bytes());
        root_payload.extend_from_slice(&1000u16.to_le_bytes());
        let document = Document {
            identifier: *b"OTBM",
            root: Node {
                payload: root_payload,
                children: vec![Node {
                    payload: vec![node_type::MAP_DATA],
                    children: vec![Node {
                        payload: area_payload,
                        children: vec![tile],
                    }],
                }],
            },
        };
        let map = Map::from_document(&document, &options).unwrap();
        let tile = &map.tiles[&Position::new(100, 100, 7)];
        assert_eq!(tile.ground.as_ref().map(|item| item.id), Some(100));
        let ids: Vec<u16> = tile.items.iter().map(|item| item.id).collect();
        assert_eq!(ids, [101, 108, 103, 104]);
        assert!(tile.items[1].attributes.is_empty(), "depot attr discarded");
        assert_eq!(
            tile.items[2].children.len(),
            1,
            "contents abort at rejected"
        );
        assert!(
            tile.items[3].children.is_empty(),
            "teleport ignores children"
        );

        // Canonical save of an OTBM 1 map: header floored to raw 4,
        // identifier zeroed (magic off), stamp + last description,
        // external basenames always written, ground suppressed
        // behind its border, teleport dest always written.
        let mut map = map;
        map.descriptions = vec![b"old stamp".to_vec(), b"mine".to_vec()];
        map.house_file = Some(b"some/dir/houses.xml".to_vec());
        let bytes = map.save_bytes_with(&SaveOptions {
            classification: Some(class.clone()),
            save_with_otb_magic_number: false,
        });
        assert_eq!(&bytes[..4], &[0, 0, 0, 0]);
        let reloaded = Map::load_bytes_with(&bytes, &options).unwrap();
        assert_eq!(reloaded.otbm_version, 4, "header floored to OTBM 5");
        // Single description in the classified load: the stamp
        // tag is overwritten by the map's own, as in the
        // original's `map.description`.
        assert_eq!(reloaded.descriptions, [b"mine".to_vec()]);
        assert_eq!(
            reloaded.house_file.as_deref(),
            Some(b"houses.xml".as_slice())
        );
        assert_eq!(reloaded.spawn_monster_file.as_deref(), Some(b"".as_slice()));
        let tile = &reloaded.tiles[&Position::new(100, 100, 7)];
        assert_eq!(tile.ground.as_ref().map(|item| item.id), Some(100));
        let teleport = tile.items.iter().find(|item| item.id == 104).unwrap();
        assert_eq!(teleport.teleport_destination(), Position::default());

        // OTBM 6 encoding: typed attrs fold into the attribute map,
        // count synthesized, arbitrary map keys kept; OTBM 5 does
        // the inverse (legacy extraction, arbitrary keys dropped).
        let mut map = Map {
            otbm_version: 5,
            ..Map::default()
        };
        let mut item = Item::new(102);
        item.attributes = vec![
            ItemAttribute::Count(9),
            ItemAttribute::ActionId(3),
            ItemAttribute::AttributeMap(vec![NamedAttribute {
                key: b"custom".to_vec(),
                value: AttributeValue::Float(1.5),
            }]),
        ];
        map.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                ground: Some(Item::new(100)),
                items: vec![item, Item::new(106), Item::new(0)],
                ..Tile::default()
            },
        );
        let save = SaveOptions {
            classification: Some(class),
            save_with_otb_magic_number: true,
        };
        let reloaded = Map::load_bytes_with(&map.save_bytes_with(&save), &options).unwrap();
        let tile = &reloaded.tiles[&Position::new(100, 100, 7)];
        assert_eq!(tile.items.len(), 1, "meta/id-0 dropped");
        let item = &tile.items[0];
        assert_eq!(item.count(), Some(9));
        assert!(item.attributes.iter().any(|attr| matches!(
            attr,
            ItemAttribute::AttributeMap(entries)
                if entries.iter().any(|e| e.key == b"aid")
                    && entries.iter().any(|e| e.key == b"custom"
                        && e.value == AttributeValue::Double(1.5))
        )));
        map.otbm_version = 4; // OTBM 5: legacy branch
        let reloaded = Map::load_bytes_with(&map.save_bytes_with(&save), &options).unwrap();
        let item = &reloaded.tiles[&Position::new(100, 100, 7)].items[0];
        assert_eq!(item.action_id(), Some(3));
        assert!(!item
            .attributes
            .iter()
            .any(|attr| matches!(attr, ItemAttribute::AttributeMap(_))));

        // getVersionInfo probe: truncated file succeeds, bad
        // prefix fails, raw version unchecked.
        let mut probe = b"OTBM".to_vec();
        probe.push(rme_otbm::NODE_START);
        probe.push(9); // root type unchecked
                       // 0xFFFF_FFFF, escaped as in a real file.
        probe.extend_from_slice(&[0xFD, 0xFF, 0xFD, 0xFF, 0xFD, 0xFF, 0xFD, 0xFF]);
        assert_eq!(Map::otbm_version_info(&probe), Some(0xFFFF_FFFF));
        assert_eq!(Map::otbm_version_info(&probe[..9]), None);
        assert_eq!(Map::otbm_version_info(b"XXXX\xfe\x00\x01\0\0\0"), None);
    }

    #[test]
    fn fresh_vs_loaded_subtype_synthesis() {
        // 102 stackable (fresh default 1), 107 charged (fresh
        // default 3), 103 stackable container (subclass ctor
        // passes 0 even when fresh).
        let mut class = OtbmItemClassification::default();
        class.ground_ids.insert(100);
        class.subtype_byte_ids.extend([102, 103]);
        class.has_subtype_ids.extend([102, 103, 107]);
        class.charged_ids.insert(107);
        class
            .default_subtypes
            .extend([(102, 1), (103, 1), (107, 3)]);
        class.kinds.insert(103, OtbmItemKind::Container);
        let load = LoadOptions {
            classification: Some(class.clone()),
            ..Default::default()
        };
        let save = SaveOptions {
            classification: Some(class),
            save_with_otb_magic_number: false,
        };
        let map_with = |items: Vec<Item>| {
            let mut map = Map {
                otbm_version: 4, // OTBM 5: COUNT + legacy CHARGES
                ..Map::default()
            };
            map.tiles.insert(
                Position::new(100, 100, 7),
                Tile {
                    ground: Some(Item::new(100)),
                    items,
                    ..Tile::default()
                },
            );
            map
        };
        let subtypes = |map: &Map| {
            map.tiles[&Position::new(100, 100, 7)]
                .items
                .iter()
                .map(|item| (item.id, item.subtype()))
                .collect::<Vec<_>>()
        };

        // Fresh items without attributes synthesize the Create
        // defaults (container: 0).
        let fresh = map_with(vec![Item::new(102), Item::new(107), Item::new(103)]);
        let reloaded = Map::load_bytes_with(&fresh.save_bytes_with(&save), &load).unwrap();
        assert_eq!(
            subtypes(&reloaded),
            [(102, Some(1)), (107, Some(3)), (103, Some(0))]
        );

        // The same items loaded from a file without count/charges
        // attributes (Create_OTBM count 0) synthesize 0, and a
        // deep copy keeps that loaded 0.
        let loaded = Map::load_bytes_with(&fresh.save_bytes(), &load).unwrap();
        assert!(loaded.tiles[&Position::new(100, 100, 7)]
            .items
            .iter()
            .all(|item| item.loaded_without_subtype));
        let copied = map_with(
            loaded.tiles[&Position::new(100, 100, 7)]
                .items
                .iter()
                .map(Item::deep_copy)
                .collect(),
        );
        let reloaded = Map::load_bytes_with(&copied.save_bytes_with(&save), &load).unwrap();
        assert_eq!(
            subtypes(&reloaded),
            [(102, Some(0)), (107, Some(0)), (103, Some(0))]
        );

        // OTBM 1 subtype byte: fresh stackable writes its
        // default (the floored OTBM 5 header makes a reload read
        // the byte as an attribute, as in the original, so check
        // the document payload directly).
        let mut otbm1 = map_with(vec![Item::new(102)]);
        otbm1.otbm_version = 0;
        let document = otbm1.to_document_with(&save);
        let mut payloads = Vec::new();
        fn collect(node: &Node, payloads: &mut Vec<Vec<u8>>) {
            payloads.push(node.payload.clone());
            for child in &node.children {
                collect(child, payloads);
            }
        }
        collect(&document.root, &mut payloads);
        assert!(payloads.contains(&vec![node_type::ITEM, 102, 0, 1]));
    }

    #[test]
    fn streaming_partial_load_and_header_resync() {
        let mut class = OtbmItemClassification::default();
        class.ground_ids.insert(100);
        class.kinds.insert(101, OtbmItemKind::Container);
        let options = LoadOptions {
            classification: Some(class),
            ..Default::default()
        };
        // A node start + escaped payload, without the end marker.
        let open_node = |payload: Vec<u8>| {
            let mut bytes = Node::new(payload).serialize_bytes();
            bytes.pop();
            bytes
        };
        let root_payload = |version: u32| {
            let mut payload = vec![0u8];
            payload.extend_from_slice(&version.to_le_bytes());
            payload.extend_from_slice(&1000u16.to_le_bytes());
            payload.extend_from_slice(&1000u16.to_le_bytes());
            payload
        };
        let area = |base_x: u16| {
            let mut payload = vec![node_type::TILE_AREA];
            payload.extend_from_slice(&base_x.to_le_bytes());
            payload.extend_from_slice(&100u16.to_le_bytes());
            payload.push(7);
            let mut item_payload = vec![node_type::ITEM];
            item_payload.extend_from_slice(&100u16.to_le_bytes());
            Node {
                payload,
                children: vec![Node {
                    payload: vec![node_type::TILE, 0, 0],
                    children: vec![
                        Node::new(item_payload),
                        // Unknown tile child: warned and dropped.
                        Node::new(vec![99]),
                    ],
                }],
            }
            .serialize_bytes()
        };
        // Header: description, unknown attribute (resync on the
        // next byte), second description wins, house file, two
        // more unknown bytes.
        let mut header = vec![node_type::MAP_DATA, attribute::DESCRIPTION, 5, 0];
        header.extend_from_slice(b"first");
        header.push(99);
        header.extend_from_slice(&[attribute::DESCRIPTION, 6, 0]);
        header.extend_from_slice(b"second");
        header.extend_from_slice(&[attribute::EXT_HOUSE_FILE, 5, 0]);
        header.extend_from_slice(b"h.xml");
        header.extend_from_slice(&[77, 78]);
        let assemble = |version: u32, header: Vec<u8>, children: &[u8]| {
            let mut bytes = b"OTBM".to_vec();
            bytes.extend(open_node(root_payload(version)));
            bytes.extend(open_node(header));
            bytes.extend_from_slice(children);
            bytes.extend_from_slice(&[rme_otbm::NODE_END, rme_otbm::NODE_END]);
            bytes
        };

        // Intact, with an unknown map node and an empty one
        // between the areas, plus garbage after the map-data
        // node that is never read.
        let mut children = area(100);
        children.extend(Node::new(vec![99, 1, 2]).serialize_bytes());
        children.extend(Node::new(Vec::new()).serialize_bytes());
        children.extend(area(200));
        let mut bytes = assemble(4, header.clone(), &children);
        bytes.extend_from_slice(&[0x00, 0xFE, 0xFF, 0x42]);
        let map = Map::load_bytes_with(&bytes, &options).unwrap();
        assert_eq!(map.descriptions, [b"second".to_vec()]);
        assert_eq!(map.house_file.as_deref(), Some(b"h.xml".as_slice()));
        assert!(map.tiles.contains_key(&Position::new(100, 100, 7)));
        assert!(map.tiles.contains_key(&Position::new(200, 100, 7)));
        assert!(map.unknown_children.is_empty());
        assert_eq!(
            map.warnings
                .iter()
                .filter(|w| w.as_str() == "Unknown header node.")
                .count(),
            3
        );
        assert!(map.warnings.iter().any(|w| w == "Invalid map node"));
        assert!(map
            .warnings
            .iter()
            .any(|w| w == "Unknown type of tile child node"));
        // The strict preservational parse rejects the trailing
        // garbage the streaming load never looked at.
        assert!(Map::load_bytes(&bytes).is_err());

        // Syntax error between the areas: the second area is
        // dropped silently, the first tile stays.
        let mut children = area(100);
        children.push(0x00);
        children.extend(area(200));
        let map = Map::load_bytes_with(&assemble(4, header.clone(), &children), &options).unwrap();
        assert!(map.tiles.contains_key(&Position::new(100, 100, 7)));
        assert!(!map.tiles.contains_key(&Position::new(200, 100, 7)));

        // Premature end inside the second area's payload: the
        // partial area warns, the first tile stays.
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(root_payload(4)));
        bytes.extend(open_node(header.clone()));
        bytes.extend(area(100));
        bytes.extend_from_slice(&[rme_otbm::NODE_START, node_type::TILE_AREA, 200]);
        let map = Map::load_bytes_with(&bytes, &options).unwrap();
        assert!(map.tiles.contains_key(&Position::new(100, 100, 7)));
        assert!(map
            .warnings
            .iter()
            .any(|w| w == "Invalid map node (type 4), no base coordinate"));

        // Premature end inside a tile payload: the partial tile
        // is still placed.
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(root_payload(4)));
        bytes.extend(open_node(vec![node_type::MAP_DATA]));
        let mut area_payload = vec![node_type::TILE_AREA];
        area_payload.extend_from_slice(&100u16.to_le_bytes());
        area_payload.extend_from_slice(&100u16.to_le_bytes());
        area_payload.push(7);
        bytes.extend(open_node(area_payload.clone()));
        bytes.extend_from_slice(&[rme_otbm::NODE_START, node_type::TILE, 0, 0]);
        let map = Map::load_bytes_with(&bytes, &options).unwrap();
        assert!(map.tiles.contains_key(&Position::new(100, 100, 7)));
        // The stale `last_was_start` hands the tile loop one
        // empty child, which fails its type check.
        assert_eq!(map.warnings, ["Unknown item type 100:100:7"]);

        // Premature end at every other level likewise warns
        // once, with that level's wording: inside the area
        // payload (empty tile), the towns/waypoints payloads
        // (empty town/waypoint) and the map-data payload
        // (empty map node).
        let truncated = |tail: &[u8]| {
            let mut bytes = b"OTBM".to_vec();
            bytes.extend(open_node(root_payload(4)));
            bytes.extend(open_node(vec![node_type::MAP_DATA]));
            bytes.extend_from_slice(tail);
            Map::load_bytes_with(&bytes, &options).unwrap()
        };
        let mut tail = vec![rme_otbm::NODE_START];
        tail.extend_from_slice(&area_payload);
        assert_eq!(
            truncated(&tail).warnings,
            ["Invalid tile type in area 100:100:7"]
        );
        assert_eq!(
            truncated(&[rme_otbm::NODE_START, node_type::TOWNS]).warnings,
            ["Invalid town type (1)"]
        );
        assert_eq!(
            truncated(&[rme_otbm::NODE_START, node_type::WAYPOINTS]).warnings,
            ["Invalid waypoint type (1)"]
        );
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(root_payload(4)));
        bytes.extend_from_slice(&[rme_otbm::NODE_START, node_type::MAP_DATA]);
        assert_eq!(
            Map::load_bytes_with(&bytes, &options).unwrap().warnings,
            ["Invalid map node"]
        );

        // Loops that `continue` before `getChild()` never see
        // the empty child: an area without base coordinates, a
        // duplicate tile, an unknown map node and a partial
        // town warn only for themselves.
        let map = truncated(&[rme_otbm::NODE_START, node_type::TILE_AREA, 100]);
        assert_eq!(
            map.warnings,
            ["Invalid map node (type 4), no base coordinate"]
        );
        let mut tail = open_node(area_payload.clone());
        tail.extend(Node::new(vec![node_type::TILE, 0, 0]).serialize_bytes());
        tail.extend_from_slice(&[rme_otbm::NODE_START, node_type::TILE, 0, 0]);
        assert_eq!(
            truncated(&tail).warnings,
            ["Duplicate tile at 100:100:7, discarding duplicate"]
        );
        assert!(truncated(&[rme_otbm::NODE_START, 99, 1])
            .warnings
            .is_empty());
        let mut tail = open_node(vec![node_type::TOWNS]);
        tail.extend_from_slice(&[rme_otbm::NODE_START, node_type::TOWN, 1, 0, 0, 0]);
        let map = truncated(&tail);
        assert_eq!(map.warnings, ["Invalid town name"]);
        assert_eq!(map.towns.len(), 1);

        // A container whose payload ends prematurely reads the
        // empty child as its contents and fails to unserialize
        // (the item is still placed); a plain item never reads
        // children, so it stays silent.
        for (id, expected) in [
            (
                101u16,
                vec!["Couldn't unserialize item attributes at 100:100:7"],
            ),
            (102, Vec::new()),
        ] {
            let mut tail = open_node(area_payload.clone());
            tail.extend(open_node(vec![node_type::TILE, 0, 0]));
            tail.extend_from_slice(&[rme_otbm::NODE_START, node_type::ITEM]);
            tail.extend_from_slice(&id.to_le_bytes());
            let map = truncated(&tail);
            assert_eq!(map.warnings, expected, "item {id}");
            assert_eq!(map.tiles[&Position::new(100, 100, 7)].items.len(), 1);
        }

        // MAP_DATA must be the root's first child.
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(root_payload(4)));
        bytes.extend(Node::new(vec![node_type::TOWNS]).serialize_bytes());
        bytes.extend(open_node(vec![node_type::MAP_DATA]));
        bytes.extend_from_slice(&[rme_otbm::NODE_END, rme_otbm::NODE_END]);
        assert!(Map::load_bytes_with(&bytes, &options).is_err());
        assert!(Map::load_bytes(&bytes).is_ok(), "preservational searches");

        // Invalid description string: warned, header loop ends,
        // tiles still load.
        let header = vec![
            node_type::MAP_DATA,
            attribute::DESCRIPTION,
            10,
            0,
            b'a',
            b'b',
        ];
        let map = Map::load_bytes_with(&assemble(4, header, &area(100)), &options).unwrap();
        assert!(map.descriptions.is_empty());
        assert!(map
            .warnings
            .iter()
            .any(|w| w == "Invalid map description tag"));
        assert!(map.tiles.contains_key(&Position::new(100, 100, 7)));

        // Signed version compare: raw 6 warns, 0xFFFF_FFFF (-1)
        // does not.
        let map =
            Map::load_bytes_with(&assemble(6, vec![node_type::MAP_DATA], &[]), &options).unwrap();
        assert!(map
            .warnings
            .iter()
            .any(|w| w == "Unsupported or damaged map version"));
        let map = Map::load_bytes_with(
            &assemble(0xFFFF_FFFF, vec![node_type::MAP_DATA], &[]),
            &options,
        )
        .unwrap();
        assert!(!map
            .warnings
            .iter()
            .any(|w| w == "Unsupported or damaged map version"));

        // Answering No to the prompt fails with the original
        // error, before width/height are even read (the payload
        // here ends right after the version); Yes loads warned.
        let mut no = options.clone();
        no.allow_unsupported_version = Some(false);
        let error =
            Map::load_bytes_with(&assemble(6, vec![node_type::MAP_DATA], &[]), &no).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Unsupported OTBM version, could not load map"
        );
        let mut truncated = b"OTBM".to_vec();
        truncated.extend_from_slice(&[rme_otbm::NODE_START, 0]);
        truncated.extend_from_slice(&6u32.to_le_bytes());
        truncated.push(rme_otbm::NODE_END);
        assert_eq!(
            Map::load_bytes_with(&truncated, &no)
                .unwrap_err()
                .to_string(),
            "Unsupported OTBM version, could not load map"
        );
        // A supported version never consults the answer.
        assert!(Map::load_bytes_with(&assemble(5, vec![node_type::MAP_DATA], &[]), &no).is_ok());
        // -1 is not past the last version, No or not.
        assert!(
            Map::load_bytes_with(&assemble(0xFFFF_FFFF, vec![node_type::MAP_DATA], &[]), &no)
                .is_ok()
        );
        let mut yes = options.clone();
        yes.allow_unsupported_version = Some(true);
        let map = Map::load_bytes_with(&assemble(6, vec![node_type::MAP_DATA], &[]), &yes).unwrap();
        assert!(map
            .warnings
            .iter()
            .any(|w| w == "Unsupported or damaged map version"));
        // Preservational (unclassified) load honours No too.
        assert_eq!(
            Map::load_bytes_with(
                &assemble(6, vec![node_type::MAP_DATA], &[]),
                &LoadOptions {
                    allow_unsupported_version: Some(false),
                    ..LoadOptions::default()
                }
            )
            .unwrap_err()
            .to_string(),
            "Unsupported OTBM version, could not load map"
        );
    }
}
