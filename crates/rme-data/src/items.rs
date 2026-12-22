//! The item database: `ItemDatabase` / `ItemType` from the original
//! `items.cpp`, merged from the three sources the editor loads, in the
//! order it loads them:
//!
//! 1. `items.otb` (legacy clients) or `appearances.dat` (Tibia 11+)
//!    creates the types and their classification;
//! 2. `items.xml` (`loadFromGameXml`) overlays names and the
//!    depot/mailbox/door/teleport/... kind on existing types;
//! 3. `materials.xml` metaitems (`loadMetaItem`) add invisible types,
//!    and tileset `<items>`/`<raw>` ranges mark types `has_raw`, which
//!    decides the synthetic "Others" raw tileset
//!    (`Materials::populateRawBrushes`).
//!
//! Sprite pointers, brushes and animation phases stay with the
//! appearances/sprite modules; everything classification-shaped lives
//! here so brushes, properties and palettes can share it.

use std::collections::BTreeMap;

use rme_core::{Item, ItemAttribute, ItemProperty, Map, Position, Tile, TileItemClass};

use crate::appearances::Appearances;
use crate::materials::{BrushDef, MaterialsDatabase};
use crate::{otb_attribute, otb_flag, Error, ItemXmlEntry, OtbDatabase, Result};

/// `ItemGroup_t` from `items.h` (the OTB node type byte).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ItemGroup {
    #[default]
    None,
    Ground,
    Container,
    Weapon,
    Ammunition,
    Armor,
    Rune,
    Teleport,
    MagicField,
    Writeable,
    Key,
    Splash,
    Fluid,
    Door,
    Deprecated,
    /// A group byte the original only warns about
    /// ("Unknown item group declaration").
    Unknown(u8),
}

impl ItemGroup {
    fn from_otb(group: u8) -> Self {
        match group {
            0 => Self::None,
            1 => Self::Ground,
            2 => Self::Container,
            3 => Self::Weapon,
            4 => Self::Ammunition,
            5 => Self::Armor,
            6 => Self::Rune,
            7 => Self::Teleport,
            8 => Self::MagicField,
            9 => Self::Writeable,
            10 => Self::Key,
            11 => Self::Splash,
            12 => Self::Fluid,
            13 => Self::Door,
            14 => Self::Deprecated,
            other => Self::Unknown(other),
        }
    }
}

/// `ItemTypes_t`: the complex-item kind `Item::Create` dispatches on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ItemKind {
    #[default]
    None,
    Depot,
    Mailbox,
    TrashHolder,
    Container,
    Door,
    MagicField,
    Teleport,
    Bed,
    Key,
}

/// `ItemHook_t`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ItemHook {
    #[default]
    None,
    South,
    East,
}

/// One item type (`ItemType`), classification fields only.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemType {
    pub id: u16,
    pub client_id: u16,
    pub name: String,
    pub editor_suffix: String,
    pub description: String,
    pub group: ItemGroup,
    pub kind: ItemKind,
    pub hook: ItemHook,
    /// Container volume (`containersize` / OTB max-items).
    pub volume: u16,
    pub max_text_len: u16,
    pub rotate_to: u16,
    pub weight: f32,
    pub attack: i32,
    pub defense: i32,
    pub armor: i32,
    /// `alwaysOnTopOrder`: 1 clip/border, 2 bottom, 3 top.
    pub always_on_top_order: i32,
    pub charges: u32,
    pub ground_speed: u16,
    /// Border pieces: the ground item they stand in for
    /// (`AutoBorder::load`), 0 for ordinary items.
    pub ground_equivalent: u16,
    pub is_border: bool,
    pub is_optional_border: bool,
    /// `ItemType::isWall` / `isTable` / `isCarpet`: set by the
    /// wall/table/carpet brush loaders for every piece (wall doors
    /// and windows included), so `apply_materials` fills them.
    pub is_wall: bool,
    pub is_table: bool,
    pub is_carpet: bool,
    /// `isBrushDoor` / `isOpen` / `wall_hate_me`: stamped by
    /// `WallBrush::load` for every door/window piece (last
    /// definition wins), so `apply_materials` fills them.
    pub is_brush_door: bool,
    pub is_open: bool,
    pub wall_hate_me: bool,
    /// `has_equivalent`: some border piece stands in for this
    /// ground item (`AutoBorder::load`).
    pub has_equivalent: bool,
    /// `border_alignment` (`BorderType` byte): borders stamp it
    /// only while still 0, wall pieces/doors overwrite it with
    /// the wall alignment (0..=16, overlapping the border enum).
    pub border_alignment: u8,
    pub border_group: u32,
    pub minimap_color: u16,
    pub is_metaitem: bool,
    /// `ItemType::sprite != nullptr`: the appearances loader
    /// registers a `GameSprite` for every object, the OTB loader
    /// resolves `clientID` in the sprite space (see
    /// [`SpriteSpace`]). `Item::Create` refuses a known
    /// spriteless type unless it is a metaitem.
    pub has_sprite: bool,
    /// Listed in a tileset's raw section (or already given a raw
    /// brush); decides the "Others" tileset, see module docs.
    pub has_raw: bool,
    pub in_other_tileset: bool,
    pub client_chargeable: bool,
    pub extra_chargeable: bool,
    pub ignore_look: bool,
    pub hangable: bool,
    pub corpse: bool,
    pub podium: bool,
    pub hook_east: bool,
    pub hook_south: bool,
    pub can_read_text: bool,
    pub can_write_text: bool,
    pub allow_dist_read: bool,
    pub decays: bool,
    pub stackable: bool,
    pub moveable: bool,
    pub always_on_bottom: bool,
    pub pickupable: bool,
    pub rotable: bool,
    pub floor_change_down: bool,
    pub floor_change_north: bool,
    pub floor_change_east: bool,
    pub floor_change_south: bool,
    pub floor_change_west: bool,
    pub floor_change: bool,
    pub unpassable: bool,
    pub block_missiles: bool,
    pub block_pathfinder: bool,
    pub has_elevation: bool,
    pub force_use: bool,
    pub has_height: bool,
    pub no_move_animation: bool,
    /// Remaining `ItemType` fields no loader in `items.cpp`
    /// stamps; kept so the type mirrors the original layout.
    /// `replaceable` defaults true, the rest false/0.
    pub write_once_item_id: u16,
    pub is_vertical: bool,
    pub is_horizontal: bool,
    pub replaceable: bool,
    pub block_pickupable: bool,
    pub walk_stack: bool,
    pub sprite_info_flag: bool,
    /// Sprite geometry `loadFromProtobuf` copies from the last
    /// frame group (pattern/layers/sprite ids/animation), plus
    /// `async_animation`; the renderer reads the same data from
    /// `appearances`, this mirrors the original's copy.
    pub pattern_width: u32,
    pub pattern_height: u32,
    pub pattern_depth: u32,
    pub layers: u32,
    pub sprite_id: u32,
    pub sprite_ids: Vec<i32>,
    pub animation_phases: Vec<(i32, i32)>,
    pub loop_count: u32,
    pub start_frame: i32,
    pub async_animation: bool,
}

impl Default for ItemType {
    fn default() -> Self {
        Self {
            id: 0,
            client_id: 0,
            name: String::new(),
            editor_suffix: String::new(),
            description: String::new(),
            group: ItemGroup::None,
            kind: ItemKind::None,
            hook: ItemHook::None,
            volume: 0,
            max_text_len: 0,
            rotate_to: 0,
            weight: 0.0,
            attack: 0,
            defense: 0,
            armor: 0,
            always_on_top_order: 0,
            charges: 0,
            ground_speed: 0,
            ground_equivalent: 0,
            is_border: false,
            is_optional_border: false,
            is_wall: false,
            is_table: false,
            is_carpet: false,
            is_brush_door: false,
            is_open: false,
            wall_hate_me: false,
            has_equivalent: false,
            border_alignment: 0,
            border_group: 0,
            minimap_color: 0,
            is_metaitem: false,
            has_sprite: false,
            has_raw: false,
            in_other_tileset: false,
            client_chargeable: false,
            extra_chargeable: false,
            ignore_look: false,
            hangable: false,
            corpse: false,
            podium: false,
            hook_east: false,
            hook_south: false,
            can_read_text: false,
            can_write_text: false,
            allow_dist_read: false,
            decays: false,
            stackable: false,
            // The C++ default is `moveable = true`; OTB flags and
            // appearances `unmove` clear it.
            moveable: true,
            always_on_bottom: false,
            pickupable: false,
            rotable: false,
            floor_change_down: false,
            floor_change_north: false,
            floor_change_east: false,
            floor_change_south: false,
            floor_change_west: false,
            floor_change: false,
            unpassable: false,
            block_missiles: false,
            block_pathfinder: false,
            has_elevation: false,
            force_use: false,
            has_height: false,
            no_move_animation: false,
            write_once_item_id: 0,
            is_vertical: false,
            is_horizontal: false,
            replaceable: true,
            block_pickupable: false,
            walk_stack: false,
            sprite_info_flag: false,
            pattern_width: 0,
            pattern_height: 0,
            pattern_depth: 0,
            layers: 0,
            sprite_id: 0,
            sprite_ids: Vec::new(),
            animation_phases: Vec::new(),
            loop_count: 0,
            start_frame: 0,
            async_animation: false,
        }
    }
}

impl ItemType {
    /// Whether `Item::Create(id, type)` succeeds for this known
    /// type: spriteless types refuse, metaitems (invisible wall
    /// posts) are exempt. Unknown ids create regardless; that
    /// case has no `ItemType` here.
    pub fn can_create(&self) -> bool {
        self.has_sprite || self.is_metaitem
    }

    pub fn is_ground_tile(&self) -> bool {
        self.group == ItemGroup::Ground
    }

    pub fn is_splash(&self) -> bool {
        self.group == ItemGroup::Splash
    }

    pub fn is_fluid_container(&self) -> bool {
        self.group == ItemGroup::Fluid
    }

    pub fn is_depot(&self) -> bool {
        self.kind == ItemKind::Depot
    }

    pub fn is_mailbox(&self) -> bool {
        self.kind == ItemKind::Mailbox
    }

    pub fn is_trash_holder(&self) -> bool {
        self.kind == ItemKind::TrashHolder
    }

    pub fn is_container(&self) -> bool {
        self.kind == ItemKind::Container
    }

    pub fn is_door(&self) -> bool {
        self.kind == ItemKind::Door
    }

    pub fn is_magic_field(&self) -> bool {
        self.kind == ItemKind::MagicField
    }

    pub fn is_teleport(&self) -> bool {
        self.kind == ItemKind::Teleport
    }

    pub fn is_bed(&self) -> bool {
        self.kind == ItemKind::Bed
    }

    pub fn is_key(&self) -> bool {
        self.kind == ItemKind::Key
    }

    pub fn is_client_charged(&self) -> bool {
        self.client_chargeable
    }

    pub fn is_extra_charged(&self) -> bool {
        !self.client_chargeable && self.extra_chargeable
    }

    pub fn is_floor_change(&self) -> bool {
        self.floor_change
            || self.floor_change_down
            || self.floor_change_north
            || self.floor_change_south
            || self.floor_change_east
            || self.floor_change_west
    }

    /// `itemTypeHasSubtype` from `item.cpp`: whether a freshly created
    /// item carries a subtype (count / liquid / charges).
    pub fn has_subtype(&self) -> bool {
        self.is_fluid_container()
            || self.stackable
            || self.charges != 0
            || self.is_splash()
            || self.is_client_charged()
            || self.is_extra_charged()
    }

    /// Default subtype `Item::Create(id)` stamps on a new item:
    /// liquid none for fluid containers, water for splashes, the
    /// charge count for charged items, 1 otherwise. `None` when the
    /// type carries no subtype at all.
    pub fn default_subtype(&self) -> Option<u16> {
        if !self.has_subtype() {
            return None;
        }
        Some(if self.is_fluid_container() {
            0 // LIQUID_NONE
        } else if self.is_splash() {
            1 // LIQUID_WATER
        } else if self.charges > 0 {
            self.charges.min(u32::from(u16::MAX)) as u16
        } else {
            1
        })
    }

    /// `Item::getFullName`: name plus editor suffix.
    pub fn full_name(&self) -> String {
        format!("{}{}", self.name, self.editor_suffix)
    }

    /// `Item::canHoldText` (`isReadable() || canWriteText()`).
    pub fn can_hold_text(&self) -> bool {
        self.can_read_text || self.can_write_text
    }

    /// `Item::canHoldDescription` (`allowDistRead`).
    pub fn can_hold_description(&self) -> bool {
        self.allow_dist_read
    }

    /// `Item::hasWeight`: only pickupables report a weight.
    pub fn has_weight(&self) -> bool {
        self.pickupable
    }

    /// The item's subtype as the original's `subtype` field holds
    /// it: the count/charges attribute when present, else what
    /// creation stamped — 0 for a loaded item (`Create_OTBM`
    /// passes count 0) and for subclass kinds (their
    /// constructors pass 0), the `Item::Create(id)` type default
    /// for a fresh plain item (1 internally for non-subtype
    /// types too — `getSubtype` masks that to 0, see
    /// `subtype_of`).
    fn raw_subtype(&self, item: &Item) -> u16 {
        // Duplicate attributes: the original's setters overwrite
        // one field, so the last occurrence wins.
        item.attributes
            .iter()
            .rev()
            .find_map(|attr| match attr {
                ItemAttribute::Count(value) | ItemAttribute::RuneCharges(value) => {
                    Some(u16::from(*value))
                }
                ItemAttribute::Charges(value) => Some(*value),
                _ => None,
            })
            .or_else(|| item.legacy_subtype.map(u16::from))
            .unwrap_or_else(|| {
                if item.loaded_without_subtype
                    || self.is_depot()
                    || self.is_container()
                    || self.is_teleport()
                    || self.is_door()
                {
                    // Subclass constructors pass 0, but the field
                    // initializer is 1 for non-subtype types.
                    u16::from(!self.has_subtype())
                } else {
                    self.default_subtype().unwrap_or(1)
                }
            })
    }

    /// `Item::getSubtype`: 0 for types without a subtype.
    pub fn subtype_of(&self, item: &Item) -> u16 {
        if self.has_subtype() {
            self.raw_subtype(item)
        } else {
            0
        }
    }

    /// `Item::getCount`: the subtype for stackable/charged types,
    /// 1 for everything else.
    pub fn count_of(&self, item: &Item) -> i32 {
        if self.stackable || self.is_extra_charged() || self.is_client_charged() {
            i32::from(self.raw_subtype(item))
        } else {
            1
        }
    }

    /// `Item::getWeight` (the non-const overload the status bar
    /// calls): stackables weigh type weight times subtype as-is
    /// (a count of 0 weighs nothing). Containers use the
    /// `Container::getWeight` override — own weight only, contents
    /// never counted.
    pub fn weight_of(&self, item: &Item) -> f64 {
        if self.is_container() {
            return f64::from(self.weight);
        }
        if self.stackable {
            f64::from(self.weight) * f64::from(self.raw_subtype(item))
        } else {
            f64::from(self.weight)
        }
    }

    /// `Item::getWeight() const`: like `weight_of`, but the
    /// stackable multiplier is clamped to at least 1. No caller in
    /// the original reaches this overload on a mutable item; it is
    /// kept for parity.
    pub fn weight_of_const(&self, item: &Item) -> f64 {
        if self.stackable {
            f64::from(self.weight) * f64::from(self.raw_subtype(item).max(1))
        } else {
            f64::from(self.weight)
        }
    }

    /// `Item::hasProperty`. `HASHEIGHT` is commented out and
    /// `PROTECTIONZONE` unhandled in the original, so both read
    /// false for every item; a unique id makes an item not
    /// moveable here even when its type is moveable.
    pub fn has_property(&self, property: ItemProperty, item: &Item) -> bool {
        match property {
            ItemProperty::BlockSolid => self.unpassable,
            ItemProperty::BlockProjectile => self.block_missiles,
            ItemProperty::BlockPathfind => self.block_pathfinder,
            ItemProperty::HookSouth => self.hook_south || self.hook == ItemHook::South,
            ItemProperty::HookEast => self.hook_east || self.hook == ItemHook::East,
            ItemProperty::Moveable => self.moveable && item.unique_id().unwrap_or(0) == 0,
            ItemProperty::BlockingAndNotMoveable => {
                self.unpassable && (!self.moveable || item.unique_id().unwrap_or(0) != 0)
            }
            ItemProperty::HasHeight | ItemProperty::ProtectionZone => false,
        }
    }

    /// `RAWBrush::getName`: `"id - name"` plus hook/editor suffix.
    pub fn raw_brush_name(&self) -> String {
        let base = format!("{} - {}", self.id, self.name);
        if self.hook_south || self.hook == ItemHook::South {
            format!("{base} (Hook South)")
        } else if self.hook_east || self.hook == ItemHook::East {
            format!("{base} (Hook East)")
        } else {
            format!("{base}{}", self.editor_suffix)
        }
    }
}

/// Liquid ids `items.xml` may name even though no item type exists
/// for them (`LIQUID_FIRST..=LIQUID_LAST`).
const LIQUID_FIRST: u32 = 1;
const LIQUID_LAST: u32 = 20;

/// The keys of `GraphicManager::sprite_space` an OTB `clientID`
/// can resolve to (`getSprite` is a plain map lookup).
///
/// In this fork the whole legacy path is compiled out
/// (`CLIENT_VERSION 1100`: `loadFromOtb` and `loadSpriteMetadata`
/// sit under `#if CLIENT_VERSION < 1100`), and the live
/// appearances loader registers a sprite for every object, so
/// `has_sprite` there is unconditionally true. The OTB database
/// is still loadable standalone here, so its sprite resolution
/// is modelled exactly for the spaces that can occur:
///
/// - [`SpriteSpace::Dat`]: `loadSpriteMetadata` registers ids
///   `100..=item_count + creature_count` from the `Tibia.dat`
///   header — creature sprites share the space past
///   `item_count`, so a client id in the creature range still
///   resolves. Editor sprites live at negative ids and never
///   match a `uint16_t` client id.
/// - [`SpriteSpace::Empty`]: no client loaded (editor sprites
///   only), so every type is spriteless.
/// - [`SpriteSpace::Assumed`]: standalone `items.otb` with no
///   `.dat` at hand; any non-zero client id is assumed to
///   resolve. This is the one deliberate approximation, kept so
///   the standalone database stays usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteSpace {
    Assumed,
    Empty,
    Dat {
        item_count: u16,
        creature_count: u16,
    },
}

impl SpriteSpace {
    /// The space `loadSpriteMetadata` builds from a `Tibia.dat`
    /// header: signature `u32`, then item/creature/effect/
    /// distance counts as `u16`s. Only the counts are read; the
    /// original also rejects an unknown signature for the
    /// selected client version before registering anything,
    /// which needs the version table and is not modelled here.
    pub fn from_dat_header(bytes: &[u8]) -> Result<Self> {
        let count = |offset: usize| -> Result<u16> {
            let raw = bytes
                .get(offset..offset + 2)
                .ok_or(Error::Invalid("truncated Tibia.dat header"))?;
            Ok(u16::from_le_bytes([raw[0], raw[1]]))
        };
        Ok(Self::Dat {
            item_count: count(4)?,
            creature_count: count(6)?,
        })
    }

    /// Whether `gfx.getSprite(client_id)` returns a sprite.
    pub fn contains(&self, client_id: u16) -> bool {
        match *self {
            Self::Assumed => client_id != 0,
            Self::Empty => false,
            Self::Dat {
                item_count,
                creature_count,
            } => {
                let last = u32::from(item_count) + u32::from(creature_count);
                (100..=last).contains(&u32::from(client_id))
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemDatabase {
    items: BTreeMap<u16, ItemType>,
    max_item_id: u16,
    /// The original's shared `dummy` type: `getItemType` returns
    /// it for unknown ids, and liquid items.xml entries without
    /// a type write into it, accumulating across entries.
    dummy: ItemType,
    /// OTB version triple; zero for the appearances source.
    pub major_version: u32,
    pub minor_version: u32,
    pub build_number: u32,
    pub warnings: Vec<String>,
}

impl ItemDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// `getMinID` is a constant 100 in the original.
    pub fn min_id(&self) -> u16 {
        100
    }

    pub fn max_id(&self) -> u16 {
        self.max_item_id
    }

    /// `getRawItemType`: `None` for id 0, past the maximum, or absent.
    pub fn get(&self, id: u16) -> Option<&ItemType> {
        if id == 0 || id > self.max_item_id {
            return None;
        }
        self.items.get(&id)
    }

    pub fn get_mut(&mut self, id: u16) -> Option<&mut ItemType> {
        if id == 0 || id > self.max_item_id {
            return None;
        }
        self.items.get_mut(&id)
    }

    /// A stored type regardless of the `maxItemId` gate (the
    /// original's direct `items[id]` slot check, e.g. in
    /// `loadMetaItem`); `get` is the gated lookup.
    pub fn stored(&self, id: u16) -> Option<&ItemType> {
        self.items.get(&id)
    }

    /// `isValidID`.
    pub fn is_valid_id(&self, id: u16) -> bool {
        self.get(id).is_some()
    }

    pub fn iter(&self) -> impl Iterator<Item = &ItemType> {
        self.items.values()
    }

    /// `ItemDatabase::clear`: drops every type but keeps the
    /// version triple and `maxItemId` (the original only resets
    /// the pointers), so a later reload still gates ids by the
    /// old maximum until a larger id loads.
    /// The shared dummy type unknown ids read as.
    pub fn dummy(&self) -> &ItemType {
        &self.dummy
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Whether a stored type is reachable through the original's
    /// `getItemType`/`getRawItemType` gate (id 0 and ids past
    /// `maxItemId` read as the dummy / null there, even when a
    /// metaitem or an id-0 OTB entry is stored).
    fn reachable(&self, item: &ItemType) -> bool {
        item.id != 0 && item.id <= self.max_item_id
    }

    pub(crate) fn insert(&mut self, item: ItemType) {
        if self.max_item_id < item.id {
            self.max_item_id = item.id;
        }
        if self.items.insert(item.id, item).is_some() {
            self.warnings.push("duplicate item type".to_owned());
        }
    }

    // -----------------------------------------------------------------
    // items.otb (`loadFromOtb` + group/flags/attributes by version)

    /// Standalone `items.otb` without a client: the sprite space
    /// is assumed populated for every non-zero client id (see
    /// [`SpriteSpace::Assumed`]).
    pub fn from_otb(otb: &OtbDatabase) -> Self {
        Self::from_otb_in_sprite_space(otb, &SpriteSpace::Assumed)
    }

    /// `loadFromOtb` with the `GraphicManager::sprite_space` the
    /// `ITEM_ATTR_CLIENTID` handler resolves `clientID` in
    /// (`item->sprite = gfx.getSprite(clientID)`, re-resolved on
    /// every client-id attribute, so the last one wins).
    pub fn from_otb_in_sprite_space(otb: &OtbDatabase, sprite_space: &SpriteSpace) -> Self {
        let mut database = Self {
            major_version: otb.major_version,
            minor_version: otb.minor_version,
            build_number: otb.build_number,
            warnings: otb.warnings.clone(),
            ..Self::default()
        };
        for raw in &otb.items {
            // `ITEM_GROUP_DEPRECATED` nodes are skipped before
            // any classification or warning.
            if raw.group == 14 {
                continue;
            }
            let mut item = ItemType {
                group: ItemGroup::from_otb(raw.group),
                ..ItemType::default()
            };
            database.load_group(&mut item);
            load_otb_flags(&mut item, raw.flags, otb.major_version);
            // `handleAttributes`: only a few attributes are read, and
            // name/description/volume/weight/rotate/writeable only in
            // OTB major version 1; the rest is skipped verbatim.
            for (attribute, value) in &raw.attributes {
                let u16_value = |value: &[u8]| -> Option<u16> {
                    Some(u16::from_le_bytes([*value.first()?, *value.get(1)?]))
                };
                match *attribute {
                    otb_attribute::SERVER_ID => {
                        if let Some(id) = u16_value(value) {
                            item.id = id;
                            if database.max_item_id < id {
                                database.max_item_id = id;
                            }
                        }
                    }
                    otb_attribute::CLIENT_ID => {
                        if let Some(id) = u16_value(value) {
                            item.client_id = id;
                        }
                    }
                    otb_attribute::SPEED => {
                        if let Some(speed) = u16_value(value) {
                            item.ground_speed = speed;
                        }
                    }
                    otb_attribute::MINIMAP_COLOR => {
                        if let Some(color) = u16_value(value) {
                            item.minimap_color = color;
                        }
                    }
                    otb_attribute::TOP_ORDER => {
                        if let Some(order) = value.first() {
                            item.always_on_top_order = i32::from(*order);
                        }
                    }
                    otb_attribute::NAME if otb.major_version == 1 && value.len() < 128 => {
                        item.name = c_string(value);
                    }
                    otb_attribute::DESCRIPTION if otb.major_version == 1 && value.len() < 128 => {
                        item.description = c_string(value);
                    }
                    otb_attribute::MAX_ITEMS if otb.major_version == 1 => {
                        if let Some(volume) = u16_value(value) {
                            item.volume = volume;
                        }
                    }
                    otb_attribute::WEIGHT if otb.major_version == 1 && value.len() == 8 => {
                        let weight = f64::from_le_bytes(value.as_slice().try_into().unwrap());
                        item.weight = weight as f32;
                    }
                    otb_attribute::ROTATE_TO if otb.major_version == 1 => {
                        if let Some(rotate) = u16_value(value) {
                            item.rotate_to = rotate;
                        }
                    }
                    // ITEM_ATTR_WRITEABLE3: readOnlyId + maxTextLen.
                    otb_attribute::WRITEABLE3 if otb.major_version == 1 && value.len() == 4 => {
                        item.max_text_len = u16::from_le_bytes([value[2], value[3]]);
                    }
                    _ => {}
                }
            }
            // `item->sprite = gfx.getSprite(clientID)`: no client
            // id attribute leaves `client_id` 0, which no sprite
            // space contains.
            item.has_sprite = sprite_space.contains(item.client_id);
            if database.items.contains_key(&item.id) {
                database
                    .warnings
                    .push("items.otb: Duplicate items".to_owned());
            }
            database.items.insert(item.id, item);
        }
        database
    }

    /// `loadGroupByOtbVersion`.
    fn load_group(&mut self, item: &mut ItemType) {
        match item.group {
            ItemGroup::None
            | ItemGroup::Ground
            | ItemGroup::Splash
            | ItemGroup::Fluid
            | ItemGroup::Weapon
            | ItemGroup::Ammunition
            | ItemGroup::Armor
            | ItemGroup::Writeable
            | ItemGroup::Key => {}
            ItemGroup::Door => {
                if self.major_version < 3 {
                    item.kind = ItemKind::Door;
                }
            }
            ItemGroup::Container => item.kind = ItemKind::Container,
            ItemGroup::Rune => {
                if self.major_version < 3 {
                    item.client_chargeable = true;
                }
            }
            ItemGroup::Teleport => {
                if self.major_version < 3 {
                    item.kind = ItemKind::Teleport;
                }
            }
            ItemGroup::MagicField => {
                if self.major_version < 3 {
                    item.kind = ItemKind::MagicField;
                }
            }
            // Deprecated nodes never reach here (`from_otb`
            // skips them); unknown groups warn and still load.
            ItemGroup::Deprecated => {}
            ItemGroup::Unknown(_) => {
                self.warnings
                    .push("Unknown item group declaration".to_owned());
            }
        }
    }

    // -----------------------------------------------------------------
    // appearances.dat (`loadFromProtobuf`)

    pub fn from_appearances(appearances: &Appearances) -> Self {
        let mut database = Self::new();
        // The original loops `uint16_t it < (uint16_t)object_size`,
        // so a file with 65536 objects loads none of them.
        let count = appearances.objects.len() as u16 as usize;
        for object in appearances.objects.iter().take(count) {
            // Objects without flags are invalid and ignored.
            let Some(flags) = &object.flags else {
                database
                    .warnings
                    .push(format!("appearances.dat: item {} has no flags", object.id));
                continue;
            };
            // Objects without an id field are skipped after the
            // flags check; the parser does not track presence, so
            // an explicit id 0 is dropped with them (it would be
            // unreachable through `getItemType` anyway).
            if object.id == 0 {
                continue;
            }
            let mut item = ItemType {
                // The original casts the protobuf id to uint16_t.
                id: object.id as u16,
                client_id: object.id as u16,
                name: object.name.clone(),
                description: object.description.clone(),
                // `loadItemSpriteMetadata` registers a sprite for
                // every appearances object unconditionally.
                has_sprite: true,
                ..ItemType::default()
            };
            if flags.container {
                item.kind = ItemKind::Container;
                item.group = ItemGroup::Container;
            } else if flags.bank_waypoints.is_some() {
                item.group = ItemGroup::Ground;
                item.ground_speed = flags.bank_waypoints.unwrap_or_default().min(0xFFFF) as u16;
            } else if flags.liquidcontainer {
                item.group = ItemGroup::Fluid;
            } else if flags.liquidpool {
                item.group = ItemGroup::Splash;
            }
            if flags.clip_present
                || flags.top_present
                || flags.bottom_present
                || flags.clip
                || flags.top
                || flags.bottom
            {
                item.always_on_bottom = true;
            }
            item.always_on_top_order = if flags.clip {
                1
            } else if flags.top {
                3
            } else if flags.bottom {
                2
            } else {
                0
            };
            // Frame groups overwrite pattern/layers/sprite ids in
            // turn (last group wins); animation phases append
            // across groups and only a group with phases stamps
            // start frame / loop count / async.
            for group in &object.frame_groups {
                let Some(info) = &group.sprite_info else {
                    continue;
                };
                item.pattern_width = info.pattern_width;
                item.pattern_height = info.pattern_height;
                item.pattern_depth = info.pattern_depth;
                item.layers = info.layers;
                if let Some(animation) = &info.animation {
                    if !animation.phases.is_empty() {
                        item.start_frame = animation.default_start_phase as i8 as i32;
                        item.loop_count = animation.loop_count;
                        item.async_animation = !animation.synchronized;
                        item.animation_phases.extend(
                            animation.phases.iter().map(|phase| {
                                (phase.duration_min as i32, phase.duration_max as i32)
                            }),
                        );
                    }
                }
                item.sprite_id = info.sprite_ids.first().copied().unwrap_or(0);
                item.sprite_ids = info.sprite_ids.iter().map(|id| *id as i32).collect();
            }
            item.no_move_animation = flags.no_movement_animation;
            item.corpse = flags.corpse || flags.player_corpse;
            item.force_use = flags.forceuse;
            item.has_height = flags.height_elevation.is_some();
            item.unpassable = flags.unpass;
            item.block_missiles = flags.unsight;
            item.block_pathfinder = flags.avoid;
            item.pickupable = flags.take;
            item.moveable = !flags.unmove;
            // The original assigns canReadText twice; the second
            // assignment (write/write-once presence) wins, and
            // canWriteText is never set on this path.
            item.can_read_text =
                flags.write_max_text_length.is_some() || flags.write_once_max_text_length.is_some();
            item.hangable = flags.hang;
            item.stackable = flags.cumulative;
            item.podium = flags.show_off_socket;
            item.rotable = flags.rotate;
            item.ignore_look = flags.ignore_look;
            item.has_elevation = flags.height_elevation.is_some();
            if let Some(direction) = flags.hook_direction {
                // HOOK_TYPE_SOUTH = 1; anything else becomes east.
                item.hook = if direction == 1 {
                    ItemHook::South
                } else {
                    ItemHook::East
                };
            }
            if let Some(color) = flags.automap_color {
                // uint32 -> uint16 truncation, as in the original.
                item.minimap_color = color as u16;
            }
            if database.items.contains_key(&item.id) {
                database
                    .warnings
                    .push("appearances.dat: Duplicate items".to_owned());
            }
            database.insert(item);
        }
        database
    }

    // -----------------------------------------------------------------
    // items.xml (`loadFromGameXml` / `loadItemFromGameXml`)

    /// Overlay `items.xml` entries on existing types. Fails like the
    /// original on an unreadable id range or an id with no type
    /// (liquid ids 1–20 excepted); entries before the failure stay
    /// applied, as in the original.
    pub fn apply_items_xml(&mut self, entries: &[ItemXmlEntry]) -> Result<()> {
        for entry in entries {
            // `uint16_t fromId/toId = attribute.as_uint()` truncates.
            let from_id = entry.from_id as u16;
            let to_id = entry.to_id as u16;
            if from_id == 0 || to_id == 0 {
                return Err(Error::Message(format!(
                    "Could not read item id from item node, fromid {from_id}, toid {to_id}."
                )));
            }
            for id in from_id..=to_id {
                if !self.load_item_from_xml(entry, u32::from(id)) {
                    return Err(Error::Message(format!(
                        "Could not load item id {id}. Item id not found."
                    )));
                }
            }
            // The original's `uint16_t id` loop wraps past 65535
            // to 0, which then fails as an unknown id.
            if from_id <= to_id && to_id == u16::MAX {
                return Err(Error::Message(
                    "Could not load item id 0. Item id not found.".to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn load_item_from_xml(&mut self, entry: &ItemXmlEntry, id: u32) -> bool {
        let liquid = (LIQUID_FIRST..=LIQUID_LAST).contains(&id);
        if !liquid && (id > u32::from(u16::MAX) || !self.is_valid_id(id as u16)) {
            return false;
        }
        // A liquid id without a reachable type writes into the
        // shared dummy (accumulating there); that is not an error.
        let item = if self.is_valid_id(id as u16) {
            self.items.get_mut(&(id as u16)).unwrap()
        } else {
            &mut self.dummy
        };
        item.name.clone_from(&entry.name);
        item.editor_suffix = entry.editor_suffix.clone().unwrap_or_default();
        for attribute in &entry.attributes {
            // pugixml attribute names are case-sensitive.
            let exact = |name: &str| {
                attribute
                    .attributes
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str())
            };
            let Some(key) = exact("key") else {
                continue;
            };
            let key = key.to_ascii_lowercase();
            let value = exact("value");
            match key.as_str() {
                "type" => {
                    // The original lowercases `key` again instead of
                    // the value, so type values match case-sensitively.
                    match value {
                        Some("depot") => item.kind = ItemKind::Depot,
                        Some("mailbox") => item.kind = ItemKind::Mailbox,
                        Some("trashholder") => item.kind = ItemKind::TrashHolder,
                        Some("container") => item.kind = ItemKind::Container,
                        Some("door") => item.kind = ItemKind::Door,
                        Some("magicfield") => {
                            item.group = ItemGroup::MagicField;
                            item.kind = ItemKind::MagicField;
                        }
                        Some("teleport") => item.kind = ItemKind::Teleport,
                        Some("bed") => item.kind = ItemKind::Bed,
                        Some("key") => item.kind = ItemKind::Key,
                        _ => {}
                    }
                }
                "name" => {
                    if let Some(value) = value {
                        item.name = value.to_owned();
                    }
                }
                "description" => {
                    if let Some(value) = value {
                        item.description = value.to_owned();
                    }
                }
                // pugixml `as_int`/`as_uint`: a present value
                // always assigns (garbage reads as 0, a numeric
                // prefix wins, uint16 fields truncate).
                "weight" => {
                    if let Some(value) = value {
                        item.weight = parse_pugi_i32(value) as f32 / 100.0;
                    }
                }
                "armor" => {
                    if let Some(value) = value {
                        item.armor = parse_pugi_i32(value);
                    }
                }
                "defense" => {
                    if let Some(value) = value {
                        item.defense = parse_pugi_i32(value);
                    }
                }
                "rotateto" => {
                    if let Some(value) = value {
                        item.rotate_to = parse_pugi_u32(value) as u16;
                    }
                }
                "containersize" => {
                    if let Some(value) = value {
                        item.volume = parse_pugi_u32(value) as u16;
                    }
                }
                "readable" => {
                    if let Some(readable) = value.and_then(parse_xml_bool) {
                        item.can_read_text = readable;
                    }
                }
                "writeable" => {
                    if let Some(writeable) = value.and_then(parse_xml_bool) {
                        item.can_write_text = writeable;
                        item.can_read_text = writeable;
                    }
                }
                "decayto" => item.decays = true,
                "maxtextlen" | "maxtextlength" => {
                    if let Some(value) = value {
                        item.max_text_len = parse_pugi_u32(value) as u16;
                        item.can_read_text = item.max_text_len > 0;
                    }
                }
                "allowdistread" => {
                    if let Some(allow) = value.and_then(parse_xml_bool) {
                        item.allow_dist_read = allow;
                    }
                }
                "charges" => {
                    if let Some(value) = value {
                        item.charges = parse_pugi_u32(value);
                        item.extra_chargeable = true;
                    }
                }
                "floorchange" => match value {
                    Some("down") => {
                        item.floor_change_down = true;
                        item.floor_change = true;
                    }
                    Some("north") => {
                        item.floor_change_north = true;
                        item.floor_change = true;
                    }
                    Some("south") => {
                        item.floor_change_south = true;
                        item.floor_change = true;
                    }
                    Some("west") => {
                        item.floor_change_west = true;
                        item.floor_change = true;
                    }
                    Some("east") => {
                        item.floor_change_east = true;
                        item.floor_change = true;
                    }
                    Some("northex" | "southex" | "westex" | "eastex" | "southalt" | "eastalt") => {
                        item.floor_change = true;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        true
    }

    // -----------------------------------------------------------------
    // materials.xml: metaitems + raw tilesets

    /// `loadMetaItem`: adds an invisible type unless the id is 0 or
    /// already taken. Returns whether it was added.
    pub fn load_meta_item(&mut self, id: u32) -> bool {
        // `uint16_t id = attribute.as_uint()` truncates, and the
        // original does not raise `maxItemId`: a metaitem past
        // the maximum is stored but unreachable via `get`.
        let id = id as u16;
        if id == 0 || self.items.contains_key(&id) {
            return false;
        }
        self.items.insert(
            id,
            ItemType {
                id,
                is_metaitem: true,
                ..ItemType::default()
            },
        );
        true
    }

    /// Mark every existing type in the tilesets' raw item ranges
    /// `has_raw` (`TilesetCategory::loadBrush` creating RAWBrushes).
    /// Returns how many types the ranges named that do not exist
    /// (the original silently skips those).
    pub fn mark_raw_ranges<'a>(
        &mut self,
        ranges: impl IntoIterator<Item = &'a (u32, u32)>,
    ) -> usize {
        let mut missing = 0;
        let max_item_id = self.max_item_id;
        for &(from, to) in ranges {
            for id in from..=to.max(from) {
                match u16::try_from(id)
                    .ok()
                    .and_then(|id| self.items.get_mut(&id))
                {
                    // `getRawItemType` gate: id 0 / past the
                    // maximum read as null in the original.
                    Some(item) if item.id != 0 && item.id <= max_item_id => item.has_raw = true,
                    _ => missing += 1,
                }
            }
        }
        missing
    }

    /// Everything `materials.xml` does to the item database:
    /// metaitems, tileset raw ranges, and border classification
    /// (`AutoBorder::load`: border pieces are always-on-bottom,
    /// inline ground borders record their ground equivalent).
    /// Returns the number of raw-range ids with no item type.
    pub fn apply_materials(&mut self, materials: &MaterialsDatabase) -> usize {
        for &id in &materials.metaitem_ids {
            self.load_meta_item(id);
        }
        let ranges: Vec<(u32, u32)> = materials
            .tilesets
            .iter()
            .flat_map(|tileset| tileset.item_ranges.iter().copied())
            .collect();
        let missing = self.mark_raw_ranges(&ranges);
        for border in &materials.borders {
            if let Some(equivalent) = border.ground_equivalent {
                if let Some(item) = u16::try_from(equivalent)
                    .ok()
                    .and_then(|id| self.items.get_mut(&id))
                {
                    item.has_equivalent = item.id != 0;
                }
            }
            for &(alignment, item_id) in &border.items {
                let Some(item) = u16::try_from(item_id)
                    .ok()
                    .and_then(|id| self.items.get_mut(&id))
                else {
                    continue;
                };
                if item.id == 0 || item.id > self.max_item_id {
                    continue;
                }
                if let Some(equivalent) = border.ground_equivalent {
                    item.group = ItemGroup::None;
                    item.ground_equivalent = equivalent as u16;
                }
                item.always_on_bottom = true;
                item.is_border = true;
                if item.border_alignment == 0 {
                    item.border_alignment = alignment as u8;
                }
                item.is_optional_border |= border.optional;
                if border.group.is_some_and(|group| group != 0) && item.border_group == 0 {
                    item.border_group = border.group.unwrap_or_default();
                }
            }
        }
        // Wall/table/carpet brush loaders flag every piece's type
        // (`type->isWall = true` etc.), wall doors included.
        for brush in &materials.brushes {
            let max_item_id = self.max_item_id;
            let flag = |database: &mut Self, id: u32, set: fn(&mut ItemType)| {
                if let Some(item) = u16::try_from(id)
                    .ok()
                    .and_then(|id| database.items.get_mut(&id))
                {
                    if item.id != 0 && item.id <= max_item_id {
                        set(item);
                    }
                }
            };
            if brush.is_wall() {
                for (alignment, piece) in &brush.wall_items {
                    let alignment = *alignment as u8;
                    if let Some(item) = u16::try_from(piece.id)
                        .ok()
                        .and_then(|id| self.items.get_mut(&id))
                    {
                        if item.id != 0 && item.id <= max_item_id {
                            item.is_wall = true;
                            item.border_alignment = alignment;
                        }
                    }
                }
                for door in &brush.wall_doors {
                    if let Some(item) = u16::try_from(door.id)
                        .ok()
                        .and_then(|id| self.items.get_mut(&id))
                    {
                        if item.id != 0 && item.id <= max_item_id {
                            item.is_wall = true;
                            item.is_brush_door = true;
                            item.wall_hate_me = door.hate;
                            item.is_open = door.open;
                            item.border_alignment = door.alignment as u8;
                        }
                    }
                }
            }
            if brush.is_table() {
                for (_, piece) in &brush.table_items {
                    flag(self, piece.id, |item| item.is_table = true);
                }
            }
            if brush.is_carpet() {
                for (_, piece, _) in &brush.carpet_items {
                    flag(self, piece.id, |item| item.is_carpet = true);
                }
            }
        }
        missing
    }

    /// The `TileItemClass` `Tile::update` reads for one item id;
    /// unknown ids classify as a plain item, like a type without
    /// sprite/brush in the original.
    pub fn tile_item_class(&self, id: u16) -> TileItemClass {
        match self.get(id) {
            Some(item) => TileItemClass {
                unpassable: item.unpassable,
                optional_border: item.is_optional_border,
                table: item.is_table,
                carpet: item.is_carpet,
                wall: item.is_wall,
                border: item.is_border,
                metaitem: item.is_metaitem,
                minimap_color: item.minimap_color as u8,
                ground_speed: item.ground_speed,
            },
            None => TileItemClass::default(),
        }
    }

    /// `Tile::update` for one tile against this database.
    pub fn update_tile(&self, tile: &mut Tile, creature_selected: bool) {
        tile.update(|id| self.tile_item_class(id), creature_selected);
    }

    /// `Tile::update` for every tile of a map, as the original
    /// loader leaves them: statflags (blocking/unique/table/
    /// carpet/optional-border), cached minimap colours, and the
    /// selected flag from selected creatures/spawns landing on
    /// the tile. No-op without a database, so an unclassified map
    /// keeps whatever state it had instead of clearing it.
    pub fn update_map_tiles(&self, map: &mut Map) {
        if self.items.is_empty() {
            return;
        }
        let mut creature_selected: std::collections::BTreeSet<Position> =
            std::collections::BTreeSet::new();
        for area in map.monster_spawns.iter().chain(map.npc_spawns.iter()) {
            if area.selected {
                creature_selected.insert(area.center);
            }
            for creature in &area.creatures {
                if creature.selected {
                    creature_selected.insert(creature.position(area.center));
                }
            }
        }
        for (position, tile) in &mut map.tiles {
            let selected = creature_selected.contains(position);
            tile.update(|id| self.tile_item_class(id), selected);
        }
    }

    /// The classification legacy OTMM load/save consults through
    /// `g_items` (meta items, border ground equivalents, ground
    /// group, subtype types, depot/container/teleport/door kinds).
    /// `None` when no database is loaded, so OTMM keeps everything
    /// verbatim instead of treating every type as unknown.
    pub fn otmm_classification(&self) -> Option<rme_core::otmm::OtmmItemClassification> {
        if self.items.is_empty() {
            return None;
        }
        use rme_core::otmm::OtmmItemKind;
        let mut classification = rme_core::otmm::OtmmItemClassification::default();
        for item in self.items.values().filter(|item| self.reachable(item)) {
            if item.is_metaitem {
                classification.metaitem_ids.insert(item.id);
            }
            if item.ground_equivalent != 0 {
                classification
                    .ground_equivalents
                    .insert(item.id, item.ground_equivalent);
            }
            if item.is_ground_tile() {
                classification.ground_ids.insert(item.id);
            }
            if item.has_subtype() {
                classification.subtype_ids.insert(item.id);
            }
            // `Item::Create` order: depot, container, teleport, door.
            let kind = if item.is_depot() {
                OtmmItemKind::Depot
            } else if item.is_container() {
                OtmmItemKind::Container
            } else if item.is_teleport() {
                OtmmItemKind::Teleport
            } else if item.is_door() {
                OtmmItemKind::Door
            } else {
                OtmmItemKind::Plain
            };
            if kind != OtmmItemKind::Plain {
                classification.kinds.insert(item.id, kind);
            }
        }
        Some(classification)
    }

    /// The classification OTBM load/save consults through
    /// `g_items` (meta/rejected/ground/border/subtype-byte/
    /// charged/kind facts). `None` when no database is loaded, so
    /// OTBM keeps the preservational load/save instead of treating
    /// every type as unknown.
    pub fn otbm_classification(&self) -> Option<rme_core::OtbmItemClassification> {
        if self.items.is_empty() {
            return None;
        }
        use rme_core::OtbmItemKind;
        let mut classification = rme_core::OtbmItemClassification::default();
        for item in self.items.values().filter(|item| self.reachable(item)) {
            if item.is_metaitem {
                classification.metaitem_ids.insert(item.id);
            }
            if !item.can_create() {
                classification.rejected_ids.insert(item.id);
            }
            if item.is_ground_tile() {
                classification.ground_ids.insert(item.id);
            }
            if item.ground_equivalent != 0 {
                classification
                    .ground_equivalents
                    .insert(item.id, item.ground_equivalent);
                classification
                    .has_equivalent_ids
                    .insert(item.ground_equivalent);
            }
            // Exact `Create_OTBM` predicate, narrower than
            // `has_subtype` (which adds charged types).
            if item.stackable || item.is_splash() || item.is_fluid_container() {
                classification.subtype_byte_ids.insert(item.id);
            }
            if item.has_subtype() {
                classification.has_subtype_ids.insert(item.id);
                if let Some(default) = item.default_subtype() {
                    classification.default_subtypes.insert(item.id, default);
                }
            }
            if item.is_client_charged() || item.is_extra_charged() {
                classification.charged_ids.insert(item.id);
            }
            let kind = if item.is_depot() {
                OtbmItemKind::Depot
            } else if item.is_container() {
                OtbmItemKind::Container
            } else if item.is_teleport() {
                OtbmItemKind::Teleport
            } else if item.is_door() {
                OtbmItemKind::Door
            } else {
                OtbmItemKind::Plain
            };
            if kind != OtbmItemKind::Plain {
                classification.kinds.insert(item.id, kind);
            }
        }
        Some(classification)
    }

    /// The classification `House::size()` consults (`isWall` /
    /// `isTable` from the brush loaders, door kind, metaitems).
    /// `None` when no database is loaded, matching the original's
    /// default `ItemType` for every id.
    pub fn house_classification(&self) -> Option<rme_core::HouseItemClassification> {
        if self.items.is_empty() {
            return None;
        }
        let mut classification = rme_core::HouseItemClassification::default();
        for item in self.items.values().filter(|item| self.reachable(item)) {
            if item.is_wall {
                classification.wall_ids.insert(item.id);
            }
            if item.is_table {
                classification.table_ids.insert(item.id);
            }
            if item.is_door() {
                classification.door_ids.insert(item.id);
            }
            if item.is_metaitem {
                classification.metaitem_ids.insert(item.id);
            }
        }
        Some(classification)
    }

    /// The synthetic "Others" raw tileset (`populateRawBrushes`):
    /// every non-metaitem type that no tileset listed, in id order.
    /// Marks them `in_other_tileset`/`has_raw` like the original, so
    /// a second call returns the same list.
    pub fn others_tileset(&mut self) -> Vec<u16> {
        let mut others = Vec::new();
        let max_item_id = self.max_item_id;
        for item in self.items.values_mut() {
            if item.is_metaitem || item.id == 0 || item.id > max_item_id {
                continue;
            }
            if item.in_other_tileset {
                others.push(item.id);
            } else if !item.has_raw {
                item.has_raw = true;
                item.in_other_tileset = true;
                others.push(item.id);
            }
        }
        others
    }

    /// Palette search: id or name substring, case-insensitive, in id
    /// order (the original palette filters its brush list the same
    /// way). Metaitems are included; callers filter them out.
    pub fn search<'a>(&'a self, query: &str) -> impl Iterator<Item = &'a ItemType> + 'a {
        let needle = query.trim().to_ascii_lowercase();
        self.items.values().filter(move |item| {
            needle.is_empty()
                || item.id.to_string().contains(&needle)
                || item.name.to_ascii_lowercase().contains(&needle)
        })
    }

    /// The client id whose sprite a brush palette shows for this
    /// brush (`TerrainBrush::getLookID` after the per-kind `load`):
    ///
    /// - ground brushes read only `lookid` (`GroundBrush::load`);
    /// - table brushes resolve `server_lookid` first and fall back to
    ///   `lookid` only when that resolves to 0 (`TableBrush::load`);
    /// - wall/carpet/doodad brushes read `lookid`, then a present
    ///   `server_lookid` overwrites it with the resolved client id,
    ///   even when the server id is unknown and resolves to 0.
    ///
    /// `None` is look id 0: the original palette draws no sprite.
    /// Without an item database a `server_lookid` cannot resolve, so
    /// wall/carpet/doodad brushes with one report `None` here too,
    /// matching a load against an empty `g_items`.
    pub fn brush_look_id(&self, brush: &BrushDef) -> Option<u32> {
        // `getItemType(uint16_t)` and every brush's `look_id` field
        // truncate to 16 bits.
        let resolved = brush.server_look_id.map(|server_id| {
            self.get(server_id as u16)
                .map_or(0, |item| u32::from(item.client_id))
        });
        let look_id = if brush.is_ground() {
            brush.look_id.unwrap_or(0)
        } else if brush.is_table() {
            match resolved {
                Some(client_id) if client_id != 0 => client_id,
                _ => brush.look_id.unwrap_or(0),
            }
        } else {
            resolved.unwrap_or_else(|| brush.look_id.unwrap_or(0))
        };
        let look_id = u32::from(look_id as u16);
        (look_id != 0).then_some(look_id)
    }
}

/// `loadFlagsByOtbVersion`.
fn load_otb_flags(item: &mut ItemType, flags: u32, major_version: u32) {
    let has = |flag: u32| flags & flag == flag;
    item.unpassable = has(otb_flag::UNPASSABLE);
    item.block_missiles = has(otb_flag::BLOCK_MISSILES);
    item.block_pathfinder = has(otb_flag::BLOCK_PATHFINDER);
    item.has_elevation = has(otb_flag::HAS_ELEVATION);
    item.pickupable = has(otb_flag::PICKUPABLE);
    item.moveable = has(otb_flag::MOVEABLE);
    item.stackable = has(otb_flag::STACKABLE);
    item.floor_change_down = has(1 << 8);
    item.floor_change_north = has(1 << 9);
    item.floor_change_east = has(1 << 10);
    item.floor_change_south = has(1 << 11);
    item.floor_change_west = has(1 << 12);
    item.floor_change = item.floor_change_down
        || item.floor_change_north
        || item.floor_change_east
        || item.floor_change_south
        || item.floor_change_west;
    // "Now this is confusing, just accept that the ALWAYSONTOP flag
    // means it's always on bottom, got it?!" — original comment.
    item.always_on_bottom = has(otb_flag::ALWAYS_ON_TOP);
    item.hangable = has(otb_flag::HANGABLE);
    item.hook_east = has(otb_flag::HOOK_EAST);
    item.hook_south = has(otb_flag::HOOK_SOUTH);
    item.allow_dist_read = has(1 << 20);
    item.rotable = has(otb_flag::ROTABLE);
    item.can_read_text = has(otb_flag::READABLE);
    if major_version == 3 {
        item.client_chargeable = has(otb_flag::CLIENT_CHARGES);
        item.ignore_look = has(otb_flag::IGNORE_LOOK);
    }
}

fn c_string(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// pugixml `as_bool`: only the first character decides
/// (`1`/`t`/`T`/`y`/`Y` true, everything else false, no trim,
/// so "on" and " true" are false); the original only assigns
/// when the attribute exists.
fn parse_xml_bool(value: &str) -> Option<bool> {
    Some(matches!(
        value.as_bytes().first(),
        Some(b'1' | b't' | b'T' | b'y' | b'Y')
    ))
}

/// pugixml `as_int`: `strtol` prefix semantics (leading ASCII
/// whitespace/sign/digits, 0 on no digits), clamped to `int`.
fn parse_pugi_i32(value: &str) -> i32 {
    let value = value.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let (radix, digits) = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => (16, hex),
        None => (10, digits),
    };
    let mut result: i64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        let Some(digit) = (byte as char).to_digit(radix) else {
            break;
        };
        any = true;
        result = result
            .saturating_mul(i64::from(radix))
            .saturating_add(i64::from(digit))
            .min(i64::from(i32::MAX) + 1);
    }
    if !any {
        return 0;
    }
    if negative {
        (-result).max(i64::from(i32::MIN)) as i32
    } else {
        result.min(i64::from(i32::MAX)) as i32
    }
}

/// pugixml `as_uint`: `strtoul` prefix semantics, negative wraps.
fn parse_pugi_u32(value: &str) -> u32 {
    let value = value.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let (radix, digits) = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => (16, hex),
        None => (10, digits),
    };
    let mut result: u64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        let Some(digit) = (byte as char).to_digit(radix) else {
            break;
        };
        any = true;
        result = result
            .saturating_mul(u64::from(radix))
            .saturating_add(u64::from(digit));
    }
    if !any {
        return 0;
    }
    if negative {
        result = result.wrapping_neg();
    }
    result as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearances::{Appearance, AppearanceFlags};
    use crate::{parse_items_xml, OtbItemType};

    fn appearances(objects: Vec<Appearance>) -> Appearances {
        let mut appearances = Appearances::default();
        appearances.objects = objects;
        appearances
    }

    fn otb_item(group: u8, flags: u32, id: u16, extra: &[(u8, Vec<u8>)]) -> OtbItemType {
        let mut attributes = vec![
            (otb_attribute::SERVER_ID, id.to_le_bytes().to_vec()),
            (otb_attribute::CLIENT_ID, (id + 1000).to_le_bytes().to_vec()),
        ];
        attributes.extend(extra.iter().cloned());
        OtbItemType {
            group,
            flags,
            attributes,
        }
    }

    #[test]
    fn otb_classification_by_version() {
        let otb = OtbDatabase {
            major_version: 3,
            minor_version: 62,
            items: vec![
                // Ground, always-on-bottom + top order 2 (a border).
                otb_item(
                    1,
                    otb_flag::ALWAYS_ON_TOP,
                    4526,
                    &[(otb_attribute::TOP_ORDER, vec![2])],
                ),
                // Container group sets the kind at any version.
                otb_item(2, otb_flag::MOVEABLE | otb_flag::PICKUPABLE, 1988, &[]),
                // Door/teleport groups only classify before OTB 3.
                otb_item(13, 0, 5129, &[]),
                otb_item(7, 0, 1387, &[]),
                // Rune charges are a flag in OTB 3.
                otb_item(6, otb_flag::CLIENT_CHARGES, 2268, &[]),
            ],
            ..OtbDatabase::default()
        };
        let database = ItemDatabase::from_otb(&otb);
        let grass = database.get(4526).unwrap();
        assert!(grass.is_ground_tile() && grass.always_on_bottom);
        assert_eq!(grass.always_on_top_order, 2);
        assert_eq!(grass.client_id, 5526);
        assert!(grass.has_sprite && grass.can_create());
        assert!(database.get(1988).unwrap().is_container());
        assert!(!database.get(5129).unwrap().is_door());
        assert!(!database.get(1387).unwrap().is_teleport());
        assert!(database.get(2268).unwrap().is_client_charged());
        assert_eq!(database.max_id(), 5129);
        assert!(database.get(0).is_none() && database.get(9999).is_none());

        // Same file as OTB 2: door/teleport/rune classify from group.
        let old = ItemDatabase::from_otb(&OtbDatabase {
            major_version: 2,
            ..otb
        });
        assert!(old.get(5129).unwrap().is_door());
        assert!(old.get(1387).unwrap().is_teleport());
        assert!(old.get(2268).unwrap().is_client_charged());
    }

    #[test]
    fn otb_sprite_space_resolution() {
        // Client ids at the edges of the dat sprite space:
        // below 100, first item sprite, last item sprite, the
        // creature range past item_count, and past the end.
        let with_client = |id: u16, client_id: u16| OtbItemType {
            group: 0,
            flags: 0,
            attributes: vec![
                (otb_attribute::SERVER_ID, id.to_le_bytes().to_vec()),
                (otb_attribute::CLIENT_ID, client_id.to_le_bytes().to_vec()),
            ],
        };
        let otb = OtbDatabase {
            major_version: 3,
            items: vec![
                with_client(1000, 99),
                with_client(1001, 100),
                with_client(1002, 500),
                with_client(1003, 501),
                with_client(1004, 600),
                with_client(1005, 601),
                // No client-id attribute at all.
                OtbItemType {
                    group: 0,
                    flags: 0,
                    attributes: vec![(otb_attribute::SERVER_ID, 1006u16.to_le_bytes().to_vec())],
                },
                // A second client-id attribute re-resolves the
                // sprite; the last one wins both ways.
                OtbItemType {
                    group: 0,
                    flags: 0,
                    attributes: vec![
                        (otb_attribute::SERVER_ID, 1007u16.to_le_bytes().to_vec()),
                        (otb_attribute::CLIENT_ID, 100u16.to_le_bytes().to_vec()),
                        (otb_attribute::CLIENT_ID, 99u16.to_le_bytes().to_vec()),
                    ],
                },
            ],
            ..OtbDatabase::default()
        };
        let space = SpriteSpace::Dat {
            item_count: 500,
            creature_count: 100,
        };
        let database = ItemDatabase::from_otb_in_sprite_space(&otb, &space);
        let has_sprite = |id: u16| database.get(id).unwrap().has_sprite;
        assert!(!has_sprite(1000) && !database.get(1000).unwrap().can_create());
        assert!(has_sprite(1001) && has_sprite(1002));
        // Creature sprites share the space past item_count.
        assert!(has_sprite(1003) && has_sprite(1004));
        assert!(!has_sprite(1005) && !has_sprite(1006) && !has_sprite(1007));

        // No client loaded: editor sprites only, all spriteless.
        let database = ItemDatabase::from_otb_in_sprite_space(&otb, &SpriteSpace::Empty);
        assert!(database.iter().all(|item| !item.has_sprite));

        // Standalone default: any non-zero client id resolves.
        let database = ItemDatabase::from_otb(&otb);
        assert!(database.get(1000).unwrap().has_sprite);
        assert!(!database.get(1006).unwrap().has_sprite);

        // The dat header carries the counts after the signature.
        let mut header = Vec::new();
        header.extend_from_slice(&0x1234_5678u32.to_le_bytes());
        header.extend_from_slice(&500u16.to_le_bytes());
        header.extend_from_slice(&100u16.to_le_bytes());
        header.extend_from_slice(&7u16.to_le_bytes());
        header.extend_from_slice(&9u16.to_le_bytes());
        assert_eq!(SpriteSpace::from_dat_header(&header).unwrap(), space);
        assert!(SpriteSpace::from_dat_header(&header[..6]).is_err());
    }

    #[test]
    fn appearances_classification() {
        let appearances = appearances(vec![
            Appearance {
                id: 4526,
                name: "grass".into(),
                flags: Some(AppearanceFlags {
                    bank_waypoints: Some(150),
                    ..AppearanceFlags::default()
                }),
                ..Appearance::default()
            },
            Appearance {
                id: 1988,
                name: "bag".into(),
                flags: Some(AppearanceFlags {
                    container: true,
                    take: true,
                    unmove: false,
                    ..AppearanceFlags::default()
                }),
                ..Appearance::default()
            },
            Appearance {
                id: 6299,
                name: "border".into(),
                flags: Some(AppearanceFlags {
                    bottom: true,
                    hook_direction: Some(2),
                    hang: true,
                    ..AppearanceFlags::default()
                }),
                ..Appearance::default()
            },
            // No flags: ignored with a warning.
            Appearance {
                id: 7000,
                ..Appearance::default()
            },
        ]);
        let database = ItemDatabase::from_appearances(&appearances);
        assert_eq!(database.len(), 3);
        assert_eq!(database.warnings.len(), 1);
        let grass = database.get(4526).unwrap();
        assert!(grass.is_ground_tile());
        assert!(grass.has_sprite && grass.can_create());
        assert_eq!(grass.ground_speed, 150);
        assert!(database.get(1988).unwrap().is_container());
        let border = database.get(6299).unwrap();
        assert!(border.always_on_bottom && border.always_on_top_order == 2);
        assert_eq!(border.raw_brush_name(), "6299 - border (Hook East)");
    }

    #[test]
    fn item_property_weight_and_count() {
        use rme_core::ItemProperty::*;
        let wall = ItemType {
            id: 1000,
            unpassable: true,
            block_missiles: true,
            block_pathfinder: true,
            moveable: false,
            hook_south: true,
            has_height: true,
            ..ItemType::default()
        };
        let item = Item::new(1000);
        assert!(wall.has_property(BlockSolid, &item));
        assert!(wall.has_property(BlockProjectile, &item));
        assert!(wall.has_property(BlockPathfind, &item));
        assert!(wall.has_property(HookSouth, &item));
        assert!(!wall.has_property(HookEast, &item));
        assert!(!wall.has_property(Moveable, &item));
        assert!(wall.has_property(BlockingAndNotMoveable, &item));
        // HASHEIGHT is commented out, PROTECTIONZONE unhandled.
        assert!(!wall.has_property(HasHeight, &item));
        assert!(!wall.has_property(ProtectionZone, &item));

        // A unique id makes a moveable type not moveable, and a
        // blocking one blocking-and-not-moveable.
        let mut coin_type = ItemType {
            id: 2148,
            name: "gold coin".into(),
            editor_suffix: " (test)".into(),
            stackable: true,
            pickupable: true,
            weight: 0.1,
            ..ItemType::default()
        };
        let mut coins = Item::new(2148);
        coins.attributes.push(ItemAttribute::Count(50));
        assert!(coin_type.has_property(Moveable, &coins));
        assert_eq!(coin_type.count_of(&coins), 50);
        assert_eq!(coin_type.subtype_of(&coins), 50);
        assert!((coin_type.weight_of(&coins) - 5.0).abs() < 1e-6);
        assert!(coin_type.has_weight());
        assert_eq!(coin_type.full_name(), "gold coin (test)");
        coins.set_unique_id(1);
        assert!(!coin_type.has_property(Moveable, &coins));
        coin_type.unpassable = true;
        assert!(coin_type.has_property(BlockingAndNotMoveable, &coins));

        // Count 0 weighs nothing through the non-const overload,
        // one coin through the const one; no count attribute
        // reads as the constructor subtype 1.
        let mut empty = Item::new(2148);
        empty.attributes.push(ItemAttribute::Count(0));
        assert_eq!(coin_type.weight_of(&empty), 0.0);
        assert!((coin_type.weight_of_const(&empty) - 0.1).abs() < 1e-6);
        assert_eq!(coin_type.count_of(&Item::new(2148)), 1);
        // Loaded without a count attribute (Create_OTBM count 0)
        // the same type reads subtype/count 0.
        let mut loaded = Item::new(2148);
        loaded.loaded_without_subtype = true;
        assert_eq!(coin_type.count_of(&loaded), 0);
        assert_eq!(coin_type.subtype_of(&loaded), 0);

        // Containers weigh their own weight only; plain types
        // count 1 and report subtype 0.
        let bag_type = ItemType {
            id: 1988,
            kind: ItemKind::Container,
            pickupable: true,
            weight: 8.0,
            ..ItemType::default()
        };
        let mut bag = Item::new(1988);
        bag.children.push(coins);
        assert_eq!(bag_type.weight_of(&bag), 8.0);
        assert_eq!(bag_type.count_of(&bag), 1);
        assert_eq!(bag_type.subtype_of(&bag), 0);
        assert!(!bag_type.can_hold_text() && !bag_type.can_hold_description());
    }

    #[test]
    fn items_xml_overlay() {
        let mut database = ItemDatabase::from_appearances(&appearances(
            [100, 1988, 1387, 2268]
                .into_iter()
                .map(|id| Appearance {
                    id,
                    flags: Some(AppearanceFlags::default()),
                    ..Appearance::default()
                })
                .collect(),
        ));
        let entries = parse_items_xml(
            br#"<items>
              <item id="1" name="water"/>
              <item id="1988" article="a" name="bag">
                <attribute key="type" value="container"/>
                <attribute key="weight" value="800"/>
                <attribute key="containersize" value="8"/>
              </item>
              <item id="1387" name="magic forcefield">
                <attribute key="type" value="teleport"/>
                <attribute key="floorchange" value="down"/>
              </item>
              <item id="2268" name="sudden death rune">
                <attribute key="charges" value="3"/>
              </item>
            </items>"#,
        )
        .unwrap();
        database.apply_items_xml(&entries).unwrap();
        let bag = database.get(1988).unwrap();
        assert!(bag.is_container());
        assert_eq!(bag.volume, 8);
        assert!((bag.weight - 8.0).abs() < f32::EPSILON);
        let teleport = database.get(1387).unwrap();
        assert!(teleport.is_teleport() && teleport.floor_change_down);
        let rune = database.get(2268).unwrap();
        assert!(rune.is_extra_charged());
        assert_eq!(rune.default_subtype(), Some(3));

        // Unknown id fails like the original; liquid ids do not.
        let bad = parse_items_xml(br#"<items><item id="4242" name="nope"/></items>"#).unwrap();
        assert!(database.apply_items_xml(&bad).is_err());
        let zero = parse_items_xml(br#"<items><item name="nope"/></items>"#).unwrap();
        assert!(database.apply_items_xml(&zero).is_err());
    }

    #[test]
    fn otmm_classification_from_database() {
        assert!(ItemDatabase::new().otmm_classification().is_none());
        let mut database = ItemDatabase::new();
        database.insert(ItemType {
            id: 4526,
            group: ItemGroup::Ground,
            ..ItemType::default()
        });
        database.insert(ItemType {
            id: 6299,
            ground_equivalent: 4526,
            ..ItemType::default()
        });
        database.insert(ItemType {
            id: 1988,
            kind: ItemKind::Container,
            ..ItemType::default()
        });
        database.insert(ItemType {
            id: 2160,
            stackable: true,
            ..ItemType::default()
        });
        assert!(database.load_meta_item(80));
        let classification = database.otmm_classification().unwrap();
        assert!(classification.is_metaitem(80));
        assert_eq!(classification.ground_equivalent(6299), 4526);
        assert!(classification.has_border_equivalent(4526));
        assert!(classification.is_ground(4526));
        assert!(classification.has_subtype(2160));
        assert_eq!(
            classification.kind(1988),
            rme_core::otmm::OtmmItemKind::Container
        );
        assert_eq!(
            classification.kind(2160),
            rme_core::otmm::OtmmItemKind::Plain
        );
    }

    #[test]
    fn otbm_classification_from_database() {
        assert!(ItemDatabase::new().otbm_classification().is_none());
        let mut database = ItemDatabase::new();
        database.insert(ItemType {
            id: 100,
            group: ItemGroup::Ground,
            has_sprite: true,
            ..ItemType::default()
        });
        database.insert(ItemType {
            id: 101,
            ground_equivalent: 100,
            has_sprite: true,
            ..ItemType::default()
        });
        database.insert(ItemType {
            id: 102,
            stackable: true,
            has_sprite: true,
            ..ItemType::default()
        });
        // Spriteless known type: Create refuses it.
        database.insert(ItemType {
            id: 103,
            ..ItemType::default()
        });
        database.insert(ItemType {
            id: 104,
            kind: ItemKind::Teleport,
            client_chargeable: true,
            has_sprite: true,
            ..ItemType::default()
        });
        let class = database.otbm_classification().unwrap();
        assert!(class.ground_ids.contains(&100));
        assert_eq!(class.ground_equivalents.get(&101), Some(&100));
        assert!(class.has_equivalent_ids.contains(&100));
        assert!(class.subtype_byte_ids.contains(&102));
        assert!(
            !class.subtype_byte_ids.contains(&104),
            "charged is not subtype-byte"
        );
        assert!(class.charged_ids.contains(&104));
        // Fresh-create defaults: stackable 1, charged (no charge
        // count) 1; plain/ground types carry none.
        assert_eq!(class.default_subtypes.get(&102), Some(&1));
        assert_eq!(class.default_subtypes.get(&104), Some(&1));
        assert!(!class.default_subtypes.contains_key(&100));
        assert!(class.rejects(103) && class.rejects(0) && !class.rejects(9999));
        assert_eq!(class.kind(104), rme_core::OtbmItemKind::Teleport);
    }

    #[test]
    fn metaitems_raw_ranges_and_others() {
        let mut database = ItemDatabase::from_appearances(&appearances(
            [100, 101, 102, 103]
                .into_iter()
                .map(|id| Appearance {
                    id,
                    name: format!("item {id}"),
                    flags: Some(AppearanceFlags::default()),
                    ..Appearance::default()
                })
                .collect(),
        ));
        assert!(database.load_meta_item(80));
        assert!(!database.load_meta_item(80));
        assert!(!database.load_meta_item(100));
        // Tileset lists 101-102 and a missing 500.
        let missing = database.mark_raw_ranges(&[(101, 102), (500, 500)]);
        assert_eq!(missing, 1);
        // Others = everything else except the metaitem, id order,
        // stable across calls.
        assert_eq!(database.others_tileset(), vec![100, 103]);
        assert_eq!(database.others_tileset(), vec![100, 103]);
        assert_eq!(database.search("item 10").count(), 4);
        assert_eq!(database.search("102").count(), 1);
    }

    #[test]
    fn brush_look_id_precedence_by_kind() {
        // Server 1295 -> client 2295 in this database.
        let otb = OtbDatabase {
            major_version: 3,
            items: vec![otb_item(0, 0, 1295, &[])],
            ..OtbDatabase::default()
        };
        let database = ItemDatabase::from_otb(&otb);
        let brush = |kind: &str, look_id: Option<u32>, server_look_id: Option<u32>| BrushDef {
            name: "b".to_owned(),
            kind: kind.to_owned(),
            look_id,
            server_look_id,
            ..BrushDef::default()
        };
        // Ground ignores server_lookid entirely.
        assert_eq!(
            database.brush_look_id(&brush("ground", Some(4515), Some(1295))),
            Some(4515)
        );
        assert_eq!(
            database.brush_look_id(&brush("ground", None, Some(1295))),
            None
        );
        // Wall/carpet/doodad: server_lookid overwrites lookid, and an
        // unknown server id overwrites it with 0 (no icon).
        for kind in ["wall", "carpet", "doodad"] {
            assert_eq!(
                database.brush_look_id(&brush(kind, Some(111), Some(1295))),
                Some(2295),
                "{kind}"
            );
            assert_eq!(
                database.brush_look_id(&brush(kind, Some(111), Some(4242))),
                None,
                "{kind}"
            );
            assert_eq!(
                database.brush_look_id(&brush(kind, Some(111), None)),
                Some(111),
                "{kind}"
            );
        }
        // Table: server first, lookid only when it resolves to 0.
        assert_eq!(
            database.brush_look_id(&brush("table", Some(111), Some(1295))),
            Some(2295)
        );
        assert_eq!(
            database.brush_look_id(&brush("table", Some(111), Some(4242))),
            Some(111)
        );
        assert_eq!(database.brush_look_id(&brush("table", None, None)), None);
        // look_id / getItemType truncate to uint16_t: 65647 -> 111,
        // server 66831 -> 1295.
        assert_eq!(
            database.brush_look_id(&brush("table", Some(65647), None)),
            Some(111)
        );
        assert_eq!(
            database.brush_look_id(&brush("table", Some(111), Some(66831))),
            Some(2295)
        );
        assert_eq!(database.brush_look_id(&brush("wall", Some(0), None)), None);
    }
    #[test]
    fn materials_flag_wall_table_carpet_and_tile_update() {
        use crate::materials::{
            BrushItem, CarpetAlignment, TableAlignment, WallAlignment, WallDoor,
        };
        use rme_core::{Item, Map, Position, Tile};

        let object = |id: u32| Appearance {
            id,
            flags: Some(AppearanceFlags::default()),
            ..Appearance::default()
        };
        let mut database = ItemDatabase::from_appearances(&appearances(vec![
            object(100),
            object(200),
            object(201),
            object(300),
            object(400),
            object(500),
        ]));
        let piece = |id: u32| BrushItem { id, chance: 1 };
        let materials = MaterialsDatabase {
            brushes: vec![
                BrushDef {
                    kind: "wall".to_owned(),
                    wall_items: vec![(WallAlignment::Horizontal, piece(200))],
                    wall_doors: vec![WallDoor {
                        alignment: WallAlignment::Horizontal,
                        kind: crate::materials::DoorKind::Normal,
                        id: 201,
                        open: true,
                        hate: true,
                    }],
                    ..BrushDef::default()
                },
                BrushDef {
                    kind: "table".to_owned(),
                    table_items: vec![(TableAlignment::Alone, piece(300))],
                    ..BrushDef::default()
                },
                BrushDef {
                    kind: "carpet".to_owned(),
                    carpet_items: vec![(CarpetAlignment::Center, piece(400), true)],
                    ..BrushDef::default()
                },
            ],
            borders: vec![crate::materials::BorderDef {
                id: 1,
                ground_equivalent: Some(100),
                items: vec![(crate::materials::BorderAlignment::North, 500)],
                ..crate::materials::BorderDef::default()
            }],
            ..MaterialsDatabase::default()
        };
        database.apply_materials(&materials);
        assert!(database.get(200).unwrap().is_wall);
        let door = database.get(201).unwrap();
        assert!(door.is_wall && door.is_brush_door && door.is_open && door.wall_hate_me);
        assert!(database.get(100).unwrap().has_equivalent);
        assert_eq!(database.get(500).unwrap().border_alignment, 1);
        // Wall pieces overwrite border_alignment (horizontal = 6).
        assert_eq!(database.get(200).unwrap().border_alignment, 6);
        assert!(database.get(300).unwrap().is_table);
        assert!(database.get(400).unwrap().is_carpet);
        assert!(!database.get(100).unwrap().is_wall);

        let mut map = Map::default();
        map.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                ground: Some(Item::new(100)),
                items: vec![Item::new(300), Item::new(400)],
                ..Tile::default()
            },
        );
        database.update_map_tiles(&mut map);
        let tile = &map.tiles[&Position::new(100, 100, 7)];
        assert!(tile.has_table() && tile.has_carpet() && !tile.is_blocking());
        // Empty database leaves tile state alone.
        let mut untouched = map.clone();
        ItemDatabase::default().update_map_tiles(&mut untouched);
        assert_eq!(untouched.tiles, map.tiles);
    }

    #[test]
    fn audit_quirks_deprecated_clear_metaitem_xml_and_frame_groups() {
        use crate::appearances::{FrameGroup, SpriteAnimation, SpriteInfo, SpritePhase};
        // Deprecated OTB nodes vanish silently; unknown groups
        // warn and still load.
        let otb = OtbDatabase {
            major_version: 3,
            items: vec![otb_item(14, 0, 100, &[]), otb_item(99, 0, 101, &[])],
            ..OtbDatabase::default()
        };
        let mut database = ItemDatabase::from_otb(&otb);
        assert_eq!(database.len(), 1);
        assert!(database.get(100).is_none() && database.get(101).is_some());
        assert_eq!(database.warnings, ["Unknown item group declaration"]);
        // clear() drops types, keeps the maximum.
        database.clear();
        assert!(database.is_empty() && database.max_id() == 101);

        // Metaitems truncate to uint16 and do not raise the max.
        let mut database = ItemDatabase::from_appearances(&appearances(vec![Appearance {
            id: 103,
            flags: Some(AppearanceFlags::default()),
            ..Appearance::default()
        }]));
        assert!(database.load_meta_item(5000));
        assert_eq!(database.max_id(), 103);
        assert!(database.get(5000).is_none() && !database.is_valid_id(5000));
        assert_eq!(database.others_tileset(), vec![103]);
        assert!(database.load_meta_item(65536 + 80));
        assert!(database.get(80).unwrap().is_metaitem);

        // items.xml: pugixml bool/numeric prefix semantics,
        // uint16 truncation, exact attribute names.
        let entries = parse_items_xml(
            br#"<items><ITEM id="103" toid="999" name="x">
              <attribute key="readable" value="yep"/>
              <attribute key="weight" value="12x"/>
              <attribute key="armor" value="junk"/>
              <attribute key="containersize" value="70000"/>
              <attribute key="charges" value="-1"/>
              <attribute KEY="type" value="depot"/>
            </ITEM></items>"#,
        )
        .unwrap();
        assert_eq!((entries[0].from_id, entries[0].to_id), (103, 103));
        database.apply_items_xml(&entries).unwrap();
        let item = database.get(103).unwrap();
        assert!(item.can_read_text && !item.is_depot());
        assert!((item.weight - 0.12).abs() < f32::EPSILON);
        assert_eq!(item.armor, 0);
        assert_eq!(item.volume, 4464);
        assert_eq!(item.charges, u32::MAX);
        assert!(parse_items_xml(br#"<Items/>"#).is_err());
        // Liquid entries without a type accumulate in the dummy;
        // hex values parse like pugixml.
        let liquid = parse_items_xml(
            br#"<items><item id="1" name="water"><attribute key="weight" value="0x64"/></item></items>"#,
        )
        .unwrap();
        database.apply_items_xml(&liquid).unwrap();
        assert_eq!(database.dummy().name, "water");
        assert!((database.dummy().weight - 1.0).abs() < f32::EPSILON);

        // Frame groups: last wins for pattern/sprites, phases append.
        let group = |pattern: u32, sprites: Vec<u32>, phases: Vec<SpritePhase>| FrameGroup {
            sprite_info: Some(SpriteInfo {
                pattern_width: pattern,
                sprite_ids: sprites,
                animation: Some(SpriteAnimation {
                    default_start_phase: 200,
                    synchronized: false,
                    loop_count: 3,
                    phases,
                    ..SpriteAnimation::default()
                }),
                ..SpriteInfo::default()
            }),
            ..FrameGroup::default()
        };
        let database = ItemDatabase::from_appearances(&appearances(vec![Appearance {
            id: 200,
            flags: Some(AppearanceFlags::default()),
            frame_groups: vec![
                group(
                    1,
                    vec![10],
                    vec![SpritePhase {
                        duration_min: 100,
                        duration_max: 200,
                    }],
                ),
                group(2, vec![20, 21], vec![]),
            ],
            ..Appearance::default()
        }]));
        let item = database.get(200).unwrap();
        assert_eq!(item.pattern_width, 2);
        assert_eq!(item.sprite_id, 20);
        assert_eq!(item.sprite_ids, vec![20, 21]);
        assert_eq!(item.animation_phases, vec![(100, 200)]);
        assert_eq!(item.start_frame, -56); // int8 cast of 200
        assert!(item.async_animation && item.loop_count == 3);
        assert!(item.replaceable);
    }
}
