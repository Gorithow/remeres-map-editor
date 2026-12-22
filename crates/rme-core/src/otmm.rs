//! The legacy OTMM map format (`iomap_otmm.cpp` in the C++ original).
//!
//! OTMM is dead code upstream: it is not in the build, it no longer
//! compiles (`npc_list` is undeclared, the node-file handles have no
//! default identifier arguments), and nothing in the GUI offers it. It is
//! ported anyway for full parity and so old `.otmm` maps can be imported.
//!
//! The original reader and writer disagree, so a file written by the
//! original writer does not load back correctly in the original reader:
//!
//! - Tile payload: the writer emits tile flags *before* the ground id,
//!   the reader expects the ground id first and flags after it.
//! - House node: the writer emits town id / rent / beds as `u16`, the
//!   reader reads them as `u32`.
//!
//! Decisions taken here (documented in `docs/WORKLOG.md`): the writer
//! emits the *reader* layout, so our files round-trip and the original
//! reader could load them; the loader additionally accepts the writer
//! layout when it can be told apart unambiguously (tile payload that
//! does not parse exactly in reader layout, house payload of exactly
//! the `u16` length). The file identifier is `OTMM` (the original had
//! no default; the wildcard identifier is also accepted on load, as in
//! the original node-file handle).
//!
//! Behaviour that needs the item database is driven by
//! [`OtmmItemClassification`], built from the loaded item database by
//! the caller (`rme-data`): meta items are not saved, a ground with a
//! border equivalent is omitted when a border piece on the tile
//! already stands in for it (the loader recreates the ground from the
//! border's `ground_equivalent`), a complex or subtype-carrying
//! ground is written as a child item node and loads back as the
//! ground, and depot / door / teleport attributes are only read and
//! written for items of that kind (the original subclasses), other
//! items skip them. Without a classification (`None`, no database
//! loaded) everything is preserved verbatim instead: a ground with
//! attributes is written as a child item node and loads back as a
//! regular item, and typed attributes are kept regardless of kind.
//! Item attributes OTMM cannot express (charges, attribute maps, ...)
//! are dropped on save; the item description is written with
//! `OTMM_ATTR_DESC`, which the original reader understands but its
//! writer never emitted.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rme_otbm::{Cursor, Document, Node, WILDCARD_IDENTIFIER};

use crate::{
    Error, House, Item, ItemAttribute, Map, Position, Result, SpawnArea, SpawnedCreature, Tile,
    TileFlags, Town,
};

pub const OTMM_IDENTIFIER: [u8; 4] = *b"OTMM";

/// Whether a path names a legacy OTMM map by extension (the client
/// minimap format shares the extension; the two are told apart by
/// content, see `Map::load_otmm_bytes`).
pub fn is_otmm_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("otmm"))
}
pub const OTMM_VERSION: u32 = 1;

pub mod node_type {
    pub const ROOT: u8 = 1;
    pub const MAP_DATA: u8 = 2;
    pub const TILE_DATA: u8 = 3;
    pub const TILE: u8 = 4;
    pub const HOUSE_TILE: u8 = 5;
    pub const ITEM: u8 = 6;
    pub const SPAWN_MONSTER_DATA: u8 = 7;
    pub const SPAWN_MONSTER_AREA: u8 = 8;
    pub const MONSTER: u8 = 9;
    pub const TOWN_DATA: u8 = 11;
    pub const TOWN: u8 = 12;
    pub const HOUSE_DATA: u8 = 13;
    pub const HOUSE: u8 = 14;
    pub const DESCRIPTION: u8 = 15;
    pub const EDITOR: u8 = 16;
    pub const NPC: u8 = 17;
    pub const SPAWN_NPC_DATA: u8 = 18;
    pub const SPAWN_NPC_AREA: u8 = 19;
}

mod attr {
    pub const TILE_FLAGS: u8 = 1;
    pub const ACTION_ID: u8 = 2;
    pub const UNIQUE_ID: u8 = 3;
    pub const TEXT: u8 = 4;
    pub const DESC: u8 = 5;
    pub const TELE_DEST: u8 = 6;
    pub const SUBTYPE: u8 = 8;
    pub const DEPOT_ID: u8 = 9;
    pub const DOOR_ID: u8 = 10;
}

/// `IOMapOTMM::saveMap`'s editor string (`__RME_VERSION__`).
const EDITOR_STRING: &str = "Saved with Remere's Map Editor 4.0.0";

/// Which subclass `Item::Create` would make for a type, deciding
/// which OTMM attributes the item reads and writes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OtmmItemKind {
    #[default]
    Plain,
    Container,
    Teleport,
    Door,
    Depot,
}

/// The item-database facts OTMM load/save consults, extracted by the
/// caller so `rme-core` stays database-free. An id absent from every
/// set is an unknown/plain type, as `g_items.getItemType` returning
/// the dummy type in the original.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OtmmItemClassification {
    /// `ItemType::isMetaItem`: never saved (ground or item).
    pub metaitem_ids: BTreeSet<u16>,
    /// Border piece id -> the ground id it stands in for
    /// (`ItemType::ground_equivalent`, nonzero values only).
    pub ground_equivalents: BTreeMap<u16, u16>,
    /// `ITEM_GROUP_GROUND` types (`isGroundTile`): a loaded item of
    /// such a type becomes the tile ground.
    pub ground_ids: BTreeSet<u16>,
    /// Types carrying a subtype (`itemTypeHasSubtype`): a ground of
    /// such a type is saved as a child node, and a loaded subtype is
    /// only kept for such types (`getSubtype` gates on it).
    pub subtype_ids: BTreeSet<u16>,
    /// Non-plain kinds by id; absent means [`OtmmItemKind::Plain`].
    pub kinds: BTreeMap<u16, OtmmItemKind>,
}

impl OtmmItemClassification {
    pub fn is_metaitem(&self, id: u16) -> bool {
        self.metaitem_ids.contains(&id)
    }

    /// `Item::getGroundEquivalent`.
    pub fn ground_equivalent(&self, id: u16) -> u16 {
        self.ground_equivalents.get(&id).copied().unwrap_or(0)
    }

    /// `Item::hasBorderEquivalent`: some border piece stands in for
    /// this ground (`has_equivalent`, set by `AutoBorder::load`).
    pub fn has_border_equivalent(&self, id: u16) -> bool {
        id != 0 && self.ground_equivalents.values().any(|ground| *ground == id)
    }

    pub fn is_ground(&self, id: u16) -> bool {
        self.ground_ids.contains(&id)
    }

    pub fn has_subtype(&self, id: u16) -> bool {
        self.subtype_ids.contains(&id)
    }

    pub fn kind(&self, id: u16) -> OtmmItemKind {
        self.kinds.get(&id).copied().unwrap_or_default()
    }
}

/// Load-time inputs that come from outside the file: the loaded
/// items.otb version (`g_items.MajorVersion`/`MinorVersion`) and the
/// spawn settings. Defaults mirror `Settings::IO`.
#[derive(Debug, Clone)]
pub struct OtmmLoadOptions {
    pub items_major_version: Option<u32>,
    pub items_minor_version: Option<u32>,
    /// The original asked the user whether to load a map whose items.otb
    /// major version is newer than the loaded one; headless callers opt
    /// in explicitly instead.
    pub allow_newer_items: bool,
    pub max_spawn_monster_radius: i32,
    pub max_spawn_npc_radius: i32,
    pub monster_default_weight: u8,
    /// Item-database classification; `None` preserves everything
    /// verbatim (see module docs).
    pub classification: Option<OtmmItemClassification>,
}

impl Default for OtmmLoadOptions {
    fn default() -> Self {
        Self {
            items_major_version: None,
            items_minor_version: None,
            allow_newer_items: false,
            max_spawn_monster_radius: 30,
            max_spawn_npc_radius: 30,
            monster_default_weight: 100,
            classification: None,
        }
    }
}

impl Map {
    /// `IOMapOTMM::getVersionInfo`: the items.otb minor version from the
    /// root header, or `None` for a missing/unsupported file.
    pub fn otmm_version_info(bytes: &[u8]) -> Option<u32> {
        let document = parse_document(bytes).ok()?;
        let mut root = document.root.cursor();
        root.skip(1)?; // type byte
        if root.u32()? != OTMM_VERSION {
            return None;
        }
        root.u16()?;
        root.u16()?;
        root.u32()?;
        root.u32()
    }

    pub fn load_otmm_bytes(bytes: &[u8]) -> Result<Self> {
        Self::load_otmm_bytes_with(bytes, &OtmmLoadOptions::default())
    }

    pub fn load_otmm_bytes_with(bytes: &[u8], options: &OtmmLoadOptions) -> Result<Self> {
        let document = parse_document(bytes)?;
        let mut map = Map {
            identifier: document.identifier,
            root_type: 0,
            ..Map::default()
        };

        let mut root = document.root.cursor();
        let _ = root.u8(); // type byte, skipped by the original
        if root.u32() != Some(OTMM_VERSION) {
            return Err(Error::InvalidOtmm("Unsupported or damaged map version."));
        }
        map.width = root
            .u16()
            .ok_or(Error::InvalidOtmm("Could not read root header."))?;
        map.height = root
            .u16()
            .ok_or(Error::InvalidOtmm("Could not read root header."))?;

        map.major_item_version = root.u32();
        match (map.major_item_version, options.items_major_version) {
            (Some(major), Some(loaded)) if major > loaded => {
                if options.allow_newer_items {
                    map.warnings
                        .push("Unsupported or damaged map version".to_owned());
                } else {
                    return Err(Error::InvalidOtmm(
                        "Outdated items.otb, could not load map.",
                    ));
                }
            }
            (None, _) => map
                .warnings
                .push("Unsupported or damaged map version".to_owned()),
            _ => {}
        }
        map.minor_item_version = root.u32();
        if let (Some(minor), Some(loaded)) = (map.minor_item_version, options.items_minor_version) {
            if minor > loaded {
                map.warnings
                    .push("The editor needs an updated items.otb version.".to_owned());
            }
        }

        let Some(map_data) = document.root.children.first() else {
            return Err(Error::InvalidOtmm(
                "Could not get root child node. Cannot recover from fatal error!",
            ));
        };
        if map_data.node_type() != Some(node_type::MAP_DATA) {
            return Err(Error::InvalidOtmm(
                "Could not get root child node. Cannot recover from fatal error!",
            ));
        }
        for extra in document.root.children.iter().skip(1) {
            map.unknown_children.push(extra.clone());
        }

        for section in &map_data.children {
            match section.node_type() {
                Some(node_type::EDITOR) => {}
                Some(node_type::DESCRIPTION) => {
                    let mut cursor = section.cursor();
                    let _ = cursor.u8();
                    if let Some(description) = cursor.string_bytes() {
                        // The original keeps one description string; an
                        // empty one is indistinguishable from none.
                        map.descriptions = if description.is_empty() {
                            Vec::new()
                        } else {
                            vec![description.to_vec()]
                        };
                    }
                }
                Some(node_type::TILE_DATA) => {
                    for tile_node in &section.children {
                        map.load_otmm_tile(tile_node, options);
                    }
                }
                Some(node_type::SPAWN_MONSTER_DATA) => {
                    for area_node in &section.children {
                        map.load_otmm_spawn_area(area_node, SpawnKind::Monster, options);
                    }
                }
                Some(node_type::SPAWN_NPC_DATA) => {
                    for area_node in &section.children {
                        map.load_otmm_spawn_area(area_node, SpawnKind::Npc, options);
                    }
                }
                Some(node_type::TOWN_DATA) => {
                    for town_node in &section.children {
                        map.load_otmm_town(town_node);
                    }
                }
                Some(node_type::HOUSE_DATA) => {
                    for house_node in &section.children {
                        map.load_otmm_house(house_node);
                    }
                }
                // The original silently ignores unknown sections; keep
                // them verbatim so a re-save does not lose data.
                _ => map.unknown_children.push(section.clone()),
            }
        }

        map.houses.sort_by_key(|house| house.id);
        Ok(map)
    }

    fn load_otmm_tile(&mut self, tile_node: &Node, options: &OtmmLoadOptions) {
        let tile_type = tile_node.node_type();
        if !matches!(
            tile_type,
            Some(node_type::TILE) | Some(node_type::HOUSE_TILE)
        ) {
            self.warnings.push("Unknown type of tile node".to_owned());
            return;
        }
        let mut cursor = tile_node.cursor();
        let _ = cursor.u8();
        let (Some(x), Some(y), Some(z)) = (cursor.u16(), cursor.u16(), cursor.u8()) else {
            self.warnings.push(
                "Could not read position of tile (OTMM format, corrupted tile node)".to_owned(),
            );
            return;
        };
        let position = Position::new(i32::from(x), i32::from(y), i32::from(z));
        if self.tiles.contains_key(&position) {
            self.warnings.push(format!(
                "Duplicate tile at {position}, discarding duplicate"
            ));
            return;
        }

        let mut tile = Tile::default();
        if tile_type == Some(node_type::HOUSE_TILE) {
            let Some(id) = cursor.u32() else {
                self.warnings
                    .push("House tile without house data, discarding tile".to_owned());
                return;
            };
            if id == 0 {
                self.warnings
                    .push(format!("Invalid house id from tile {position}"));
            } else {
                tile.house_id = Some(id);
                if !self.houses.iter().any(|house| house.id == id) {
                    self.add_house(House {
                        id,
                        ..House::default()
                    });
                }
            }
        }

        let (ground_id, flags) = parse_tile_payload(cursor.rest());
        if ground_id != 0 {
            // `tile->addItem(Item::Create(ground_id))`: with a
            // classification a non-ground header id goes through the
            // same ground/border placement as a loaded item.
            match &options.classification {
                Some(classification) => {
                    add_item(&mut tile, Item::new(ground_id), classification, true)
                }
                None => tile.ground = Some(Item::new(ground_id)),
            }
        }
        tile.flags = TileFlags(flags);

        for child in &tile_node.children {
            if child.node_type() == Some(node_type::ITEM) {
                match parse_item_node(child, options.classification.as_ref()) {
                    Some((item, true)) => match &options.classification {
                        // `tile->addLoadedItem(item, item->getItemType())`.
                        Some(classification) => add_item(&mut tile, item, classification, false),
                        None => tile.items.push(item),
                    },
                    Some((item, false)) => {
                        self.warnings.push(format!(
                            "Couldn't unserialize item attributes at {position}"
                        ));
                        match &options.classification {
                            Some(classification) => {
                                add_item(&mut tile, item, classification, false)
                            }
                            None => tile.items.push(item),
                        }
                    }
                    None => tile.unknown_children.push(child.clone()),
                }
            } else {
                self.warnings
                    .push("Unknown type of tile child node".to_owned());
                tile.unknown_children.push(child.clone());
            }
        }

        self.tiles.insert(position, tile);
    }

    fn load_otmm_spawn_area(
        &mut self,
        area_node: &Node,
        kind: SpawnKind,
        options: &OtmmLoadOptions,
    ) {
        let (area_type, creature_type) = match kind {
            SpawnKind::Monster => (node_type::SPAWN_MONSTER_AREA, node_type::MONSTER),
            SpawnKind::Npc => (node_type::SPAWN_NPC_AREA, node_type::NPC),
        };
        if area_node.node_type() != Some(area_type) {
            self.warnings.push(match kind {
                SpawnKind::Monster => "Invalid monster spawn type.".to_owned(),
                SpawnKind::Npc => "Invalid spawnNpc type.".to_owned(),
            });
            return;
        }
        let mut cursor = area_node.cursor();
        let _ = cursor.u8();
        let (Some(x), Some(y), Some(z)) = (cursor.u16(), cursor.u16(), cursor.u8()) else {
            self.warnings.push(match kind {
                SpawnKind::Monster => "Could not read monster spawn position.".to_owned(),
                SpawnKind::Npc => "Could not read spawnNpc position.".to_owned(),
            });
            return;
        };
        let center = Position::new(i32::from(x), i32::from(y), i32::from(z));
        let Some(radius) = cursor.u32() else {
            self.warnings.push(match kind {
                SpawnKind::Monster => "Could not read monster spawn radius.".to_owned(),
                SpawnKind::Npc => "Could not read spawnNpc radius.".to_owned(),
            });
            return;
        };
        let max_radius = match kind {
            SpawnKind::Monster => options.max_spawn_monster_radius,
            SpawnKind::Npc => options.max_spawn_npc_radius,
        };
        let radius = radius.min(u32::try_from(max_radius.max(0)).unwrap_or(0)) as i32;

        if self
            .spawn_areas(kind)
            .iter()
            .any(|area| area.center == center)
        {
            self.warnings.push(format!(
                "Duplicate {} spawn on position {center}",
                kind.label()
            ));
            return;
        }
        // The original creates the centre tile if it does not exist yet.
        self.tiles.entry(center).or_default();
        self.spawn_areas_mut(kind).push(SpawnArea {
            center,
            radius,
            creatures: Vec::new(),
            ..Default::default()
        });
        let area_index = self.spawn_areas(kind).len() - 1;

        for creature_node in &area_node.children {
            if creature_node.node_type() != Some(creature_type) {
                // The original aborts the whole load here; keep the map
                // usable and stop reading this area instead.
                self.warnings.push(format!(
                    "Unknown {} node type (0x{:.2x}).",
                    kind.label(),
                    creature_node.node_type().unwrap_or(0)
                ));
                break;
            }
            let mut cursor = creature_node.cursor();
            let _ = cursor.u8();
            let Some(name) = cursor.string() else {
                self.warnings
                    .push(format!("Could not read name of {}.", kind.label()));
                break;
            };
            let spawn_time = match kind {
                SpawnKind::Monster => {
                    let Some(spawn_time) = cursor.u32() else {
                        self.warnings
                            .push("Could not read spawntime of monster.".to_owned());
                        break;
                    };
                    spawn_time as i32
                }
                SpawnKind::Npc => 0,
            };
            let (Some(x), Some(y), Some(z)) = (cursor.u16(), cursor.u16(), cursor.u8()) else {
                self.warnings
                    .push(format!("Could not read {} position.", kind.label()));
                continue;
            };
            let position = Position::new(i32::from(x), i32::from(y), i32::from(z));
            if !self.tiles.contains_key(&position) {
                self.warnings.push(format!(
                    "Discarding {} \"{name}\" at {position} due to invalid position",
                    kind.label()
                ));
                // Original: `break`, dropping the rest of the area.
                break;
            }
            if self.creature_at(kind, position) {
                self.warnings.push(format!(
                    "Duplicate {} \"{name}\" at {position}, discarding",
                    kind.label()
                ));
                break;
            }
            let creature = SpawnedCreature {
                name,
                x: position.x - center.x,
                y: position.y - center.y,
                z: position.z,
                spawn_time,
                direction: None,
                weight: match kind {
                    SpawnKind::Monster => Some(options.monster_default_weight),
                    SpawnKind::Npc => None,
                },
                ..SpawnedCreature::default()
            };
            if self.covered_by_spawn(kind, position) {
                self.spawn_areas_mut(kind)[area_index]
                    .creatures
                    .push(creature);
            } else {
                // No spawn covers the creature (e.g. the radius was
                // clamped by settings): the original creates a fresh
                // spawn on the creature's tile, radius 5 / 1.
                let fallback_radius = match kind {
                    SpawnKind::Monster => 5,
                    SpawnKind::Npc => 1,
                };
                let mut creature = creature;
                creature.x = 0;
                creature.y = 0;
                creature.z = position.z;
                self.spawn_areas_mut(kind).push(SpawnArea {
                    center: position,
                    radius: fallback_radius,
                    creatures: vec![creature],
                    ..Default::default()
                });
            }
        }
    }

    fn load_otmm_town(&mut self, town_node: &Node) {
        if town_node.node_type() != Some(node_type::TOWN) {
            self.warnings.push("Unknown town type".to_owned());
            return;
        }
        let mut cursor = town_node.cursor();
        let _ = cursor.u8();
        let Some(id) = cursor.u32() else {
            self.warnings.push("Invalid town id".to_owned());
            return;
        };
        if self.towns.iter().any(|town| town.id == id) {
            self.warnings
                .push(format!("Duplicate town id {id}, discarding duplicate"));
            return;
        }
        let Some(name) = cursor.string_bytes().map(<[u8]>::to_vec) else {
            self.warnings.push("Invalid town name".to_owned());
            return;
        };
        let (Some(x), Some(y), Some(z)) = (cursor.u16(), cursor.u16(), cursor.u8()) else {
            self.warnings
                .push("Invalid town temple position".to_owned());
            return;
        };
        self.towns.push(Town {
            id,
            name,
            temple: Position::new(i32::from(x), i32::from(y), i32::from(z)),
            unknown_tail: cursor.take_rest().to_vec(),
        });
    }

    fn load_otmm_house(&mut self, house_node: &Node) {
        if house_node.node_type() != Some(node_type::HOUSE) {
            self.warnings.push("Unknown house type.".to_owned());
            return;
        }
        let mut cursor = house_node.cursor();
        let _ = cursor.u8();
        let Some(id) = cursor.u32() else {
            self.warnings.push("Could not read house id.".to_owned());
            return;
        };
        // The original only fills in houses already created by house
        // tiles; a house node without tiles is silently dropped.
        let Some(index) = self.houses.iter().position(|house| house.id == id) else {
            return;
        };
        let Some(name) = cursor.string() else {
            self.warnings.push("Could not read house name.".to_owned());
            return;
        };
        // Reader layout: town/rent/beds as u32 (17 bytes with the exit
        // position). Writer layout: u16 each (11 bytes). Anything else
        // is read as the reader layout, like the original.
        let (town_id, rent, beds) = if cursor.remaining() == 11 {
            let (Some(town), Some(rent), Some(beds)) = (cursor.u16(), cursor.u16(), cursor.u16())
            else {
                return;
            };
            (u32::from(town), i32::from(rent), u32::from(beds))
        } else {
            let (Some(town), Some(rent), Some(beds)) = (cursor.u32(), cursor.u32(), cursor.u32())
            else {
                self.warnings
                    .push("Could not read house town id / rent / max beds.".to_owned());
                return;
            };
            (town, rent as i32, beds)
        };
        let house = &mut self.houses[index];
        house.name = name;
        house.town_id = town_id;
        house.rent = rent;
        house.beds = beds;
        let (Some(x), Some(y), Some(z)) = (cursor.u16(), cursor.u16(), cursor.u8()) else {
            self.warnings
                .push("Invalid town temple position".to_owned());
            return;
        };
        self.houses[index].exit = Position::new(i32::from(x), i32::from(y), i32::from(z));
    }

    fn spawn_areas(&self, kind: SpawnKind) -> &[SpawnArea] {
        match kind {
            SpawnKind::Monster => &self.monster_spawns,
            SpawnKind::Npc => &self.npc_spawns,
        }
    }

    fn spawn_areas_mut(&mut self, kind: SpawnKind) -> &mut Vec<SpawnArea> {
        match kind {
            SpawnKind::Monster => &mut self.monster_spawns,
            SpawnKind::Npc => &mut self.npc_spawns,
        }
    }

    fn creature_at(&self, kind: SpawnKind, position: Position) -> bool {
        self.spawn_areas(kind).iter().any(|area| {
            area.creatures
                .iter()
                .any(|creature| creature.position(area.center) == position)
        })
    }

    fn covered_by_spawn(&self, kind: SpawnKind, position: Position) -> bool {
        self.spawn_areas(kind).iter().any(|area| {
            area.center.z == position.z
                && (position.x - area.center.x).abs() <= area.radius
                && (position.y - area.center.y).abs() <= area.radius
        })
    }

    /// `IOMapOTMM::saveMap`, emitting the reader layout (see module
    /// docs). Tiles with no ground/items are skipped unless a spawn
    /// centre or creature needs the tile to exist on reload.
    pub fn save_otmm_bytes(&self) -> Vec<u8> {
        self.save_otmm_bytes_with(None)
    }

    /// `save_otmm_bytes` with the item-database classification the
    /// original consulted through `g_items` (meta items skipped,
    /// border-equivalent ground omitted when a border piece stands
    /// in for it, complex/subtype ground as a child node, subclass
    /// attributes gated by kind).
    pub fn save_otmm_bytes_with(&self, classification: Option<&OtmmItemClassification>) -> Vec<u8> {
        let mut root_payload = vec![0];
        root_payload.extend_from_slice(&OTMM_VERSION.to_le_bytes());
        root_payload.extend_from_slice(&self.width.to_le_bytes());
        root_payload.extend_from_slice(&self.height.to_le_bytes());
        root_payload.extend_from_slice(&self.major_item_version.unwrap_or(0).to_le_bytes());
        root_payload.extend_from_slice(&self.minor_item_version.unwrap_or(0).to_le_bytes());

        let mut sections = Vec::new();
        sections.push(Node::new(string_payload(
            node_type::EDITOR,
            EDITOR_STRING.as_bytes(),
        )));
        let description = self.descriptions.first().map_or(&[][..], Vec::as_slice);
        sections.push(Node::new(string_payload(
            node_type::DESCRIPTION,
            description,
        )));
        sections.push(Node {
            payload: vec![node_type::TILE_DATA],
            children: self.otmm_tile_nodes(classification),
        });
        sections.push(Node {
            payload: vec![node_type::SPAWN_MONSTER_DATA],
            children: self.otmm_spawn_nodes(SpawnKind::Monster),
        });
        sections.push(Node {
            payload: vec![node_type::SPAWN_NPC_DATA],
            children: self.otmm_spawn_nodes(SpawnKind::Npc),
        });
        sections.push(Node {
            payload: vec![node_type::TOWN_DATA],
            children: self
                .towns
                .iter()
                .map(|town| {
                    let mut payload = vec![node_type::TOWN];
                    payload.extend_from_slice(&town.id.to_le_bytes());
                    push_string(&mut payload, &town.name);
                    push_position(&mut payload, town.temple);
                    payload.extend_from_slice(&town.unknown_tail);
                    Node::new(payload)
                })
                .collect(),
        });
        sections.push(Node {
            payload: vec![node_type::HOUSE_DATA],
            children: self
                .houses
                .iter()
                .map(|house| {
                    let mut payload = vec![node_type::HOUSE];
                    payload.extend_from_slice(&house.id.to_le_bytes());
                    push_string(&mut payload, house.name.as_bytes());
                    payload.extend_from_slice(&house.town_id.to_le_bytes());
                    payload.extend_from_slice(&(house.rent as u32).to_le_bytes());
                    payload.extend_from_slice(&house.beds.to_le_bytes());
                    push_position(&mut payload, house.exit);
                    Node::new(payload)
                })
                .collect(),
        });
        sections.extend(self.unknown_children.iter().cloned());

        Document {
            identifier: OTMM_IDENTIFIER,
            root: Node {
                payload: root_payload,
                children: vec![Node {
                    payload: vec![node_type::MAP_DATA],
                    children: sections,
                }],
            },
        }
        .serialize()
    }

    fn otmm_tile_nodes(&self, classification: Option<&OtmmItemClassification>) -> Vec<Node> {
        let mut needed = std::collections::BTreeSet::new();
        for kind in [SpawnKind::Monster, SpawnKind::Npc] {
            for area in self.spawn_areas(kind) {
                needed.insert(area.center);
                for creature in &area.creatures {
                    needed.insert(creature.position(area.center));
                }
            }
        }
        let mut nodes = Vec::new();
        for (position, tile) in &self.tiles {
            let has_content = tile.ground.is_some()
                || !tile.items.is_empty()
                || !tile.unknown_children.is_empty();
            if !has_content && !needed.contains(position) {
                continue;
            }
            let house_id = tile.house_id.filter(|id| *id != 0);
            let mut payload = vec![if house_id.is_some() {
                node_type::HOUSE_TILE
            } else {
                node_type::TILE
            }];
            push_position(&mut payload, *position);
            if let Some(id) = house_id {
                payload.extend_from_slice(&id.to_le_bytes());
            }
            // Reader layout: ground id first, then the flags attribute.
            let mut children = Vec::new();
            match &tile.ground {
                // `ground->isMetaItem()`: metaitems are not saved.
                Some(ground) if classification.is_some_and(|c| c.is_metaitem(ground.id)) => {
                    payload.extend_from_slice(&0u16.to_le_bytes());
                }
                // `ground->hasBorderEquivalent()`: when a border
                // piece on the tile already stands in for this
                // ground, the loader recreates it from the piece,
                // so the ground id is omitted (its attributes go
                // with it, as in the original).
                Some(ground)
                    if classification.is_some_and(|c| c.has_border_equivalent(ground.id)) =>
                {
                    let classification = classification.expect("checked above");
                    let found = tile
                        .items
                        .iter()
                        .any(|item| classification.ground_equivalent(item.id) == ground.id);
                    let written = if found { 0 } else { ground.id };
                    payload.extend_from_slice(&written.to_le_bytes());
                }
                // `ground->isComplex() || ground->hasSubtype()`: the
                // ground is written as a child item node. Without a
                // classification a subtype value stands in for the
                // type check.
                Some(ground)
                    if !ground.is_simple()
                        || ground.legacy_subtype.is_some()
                        || classification.is_some_and(|c| c.has_subtype(ground.id)) =>
                {
                    payload.extend_from_slice(&0u16.to_le_bytes());
                    children.push(item_node(ground, classification));
                }
                Some(ground) => {
                    payload.extend_from_slice(&ground.id.to_le_bytes());
                }
                None => payload.extend_from_slice(&0u16.to_le_bytes()),
            }
            if !tile.flags.is_empty() {
                payload.push(attr::TILE_FLAGS);
                payload.extend_from_slice(&tile.flags.0.to_le_bytes());
            }
            children.extend(
                tile.items
                    .iter()
                    .filter(|item| !classification.is_some_and(|c| c.is_metaitem(item.id)))
                    .map(|item| item_node(item, classification)),
            );
            children.extend(tile.unknown_children.iter().cloned());
            nodes.push(Node { payload, children });
        }
        nodes
    }

    fn otmm_spawn_nodes(&self, kind: SpawnKind) -> Vec<Node> {
        // The original scans the square around each spawn centre and
        // writes every creature found there once, whichever spawn the
        // creature belongs to; creatures outside every square (or on
        // another floor) are not written.
        let mut creatures: BTreeMap<Position, &SpawnedCreature> = BTreeMap::new();
        for area in self.spawn_areas(kind) {
            for creature in &area.creatures {
                creatures
                    .entry(creature.position(area.center))
                    .or_insert(creature);
            }
        }
        let mut written = std::collections::BTreeSet::new();
        let mut nodes = Vec::new();
        for area in self.spawn_areas(kind) {
            let mut payload = vec![match kind {
                SpawnKind::Monster => node_type::SPAWN_MONSTER_AREA,
                SpawnKind::Npc => node_type::SPAWN_NPC_AREA,
            }];
            push_position(&mut payload, area.center);
            payload.extend_from_slice(&(area.radius.max(0) as u32).to_le_bytes());
            let mut children = Vec::new();
            for dy in -area.radius..=area.radius {
                for dx in -area.radius..=area.radius {
                    let position = area.center.offset(dx, dy, 0);
                    let Some(creature) = creatures.get(&position) else {
                        continue;
                    };
                    if !written.insert(position) {
                        continue;
                    }
                    let mut payload = vec![match kind {
                        SpawnKind::Monster => node_type::MONSTER,
                        SpawnKind::Npc => node_type::NPC,
                    }];
                    push_string(&mut payload, creature.name.as_bytes());
                    if kind == SpawnKind::Monster {
                        payload.extend_from_slice(&(creature.spawn_time as u32).to_le_bytes());
                    }
                    push_position(&mut payload, position);
                    children.push(Node::new(payload));
                }
            }
            nodes.push(Node { payload, children });
        }
        nodes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpawnKind {
    Monster,
    Npc,
}

impl SpawnKind {
    fn label(self) -> &'static str {
        match self {
            Self::Monster => "monster",
            Self::Npc => "npc",
        }
    }
}

/// `Tile::addItem` (`header = true`, the tile payload ground id) and
/// `Tile::addLoadedItem` (`header = false`, child item nodes): a
/// ground-group item becomes the ground (replacing any previous
/// one), a border piece recreates its ground equivalent as the
/// ground and is inserted at the bottom by `addItem` but appended
/// by `addLoadedItem` (the file already holds the draw order), and
/// anything else is appended. The original's always-on-bottom
/// insert ordering only matters for `addItem` on a non-empty tile,
/// which the header ground never is.
fn add_item(tile: &mut Tile, item: Item, classification: &OtmmItemClassification, header: bool) {
    if classification.is_ground(item.id) {
        tile.ground = Some(item);
        return;
    }
    let equivalent = classification.ground_equivalent(item.id);
    if equivalent != 0 {
        tile.ground = Some(Item::new(equivalent));
        if header {
            tile.items.insert(0, item);
            return;
        }
    }
    tile.items.push(item);
}

fn parse_document(bytes: &[u8]) -> Result<Document> {
    Ok(Document::parse_with_identifiers(
        bytes,
        &[OTMM_IDENTIFIER, WILDCARD_IDENTIFIER],
    )?)
}

/// Tile payload after position/house id: `(ground_id, flags)`.
///
/// Reader layout `ground u16, (1, flags u32)*` is preferred; the
/// writer layout `(1, flags u32)?, ground u16` is used when the reader
/// layout does not consume the payload exactly.
fn parse_tile_payload(rest: &[u8]) -> (u16, u32) {
    if let Some(parsed) = parse_tile_reader_layout(rest) {
        return parsed;
    }
    if let Some(parsed) = parse_tile_writer_layout(rest) {
        return parsed;
    }
    // Corrupted payload: mirror the original reader as far as possible
    // (ground id, then attribute bytes it does not understand are
    // warned about and skipped one by one).
    let mut cursor = Cursor::new(rest);
    let ground_id = cursor.u16().unwrap_or(0);
    let mut flags = 0;
    while let Some(attribute) = cursor.u8() {
        if attribute == attr::TILE_FLAGS {
            flags = cursor.u32().unwrap_or(0);
        }
    }
    (ground_id, flags)
}

fn parse_tile_reader_layout(rest: &[u8]) -> Option<(u16, u32)> {
    let mut cursor = Cursor::new(rest);
    let ground_id = cursor.u16()?;
    let mut flags = 0;
    while !cursor.is_empty() {
        if cursor.u8()? != attr::TILE_FLAGS {
            return None;
        }
        flags = cursor.u32()?;
    }
    Some((ground_id, flags))
}

fn parse_tile_writer_layout(rest: &[u8]) -> Option<(u16, u32)> {
    let mut cursor = Cursor::new(rest);
    let mut flags = 0;
    if cursor.rest().first() == Some(&attr::TILE_FLAGS) && cursor.remaining() == 7 {
        let _ = cursor.u8();
        flags = cursor.u32()?;
    }
    let ground_id = cursor.u16()?;
    if cursor.is_empty() {
        Some((ground_id, flags))
    } else {
        None
    }
}

/// `Item::Create_OTMM` + `unserializeItemNode_OTMM`. The boolean is
/// false when attribute parsing failed partway (the original still
/// adds the item and warns); the unparsed remainder is kept verbatim.
fn parse_item_node(
    node: &Node,
    classification: Option<&OtmmItemClassification>,
) -> Option<(Item, bool)> {
    let mut cursor = node.cursor();
    let _ = cursor.u8();
    let id = cursor.u16()?;
    let mut item = Item::new(id);
    // The subclass `Item::Create` would make; without a
    // classification every typed attribute is kept.
    let kind = classification.map(|c| c.kind(id));
    let mut ok = true;
    while !cursor.is_empty() {
        let start = cursor.position();
        let attribute = cursor.u8().unwrap_or(0);
        let parsed = match attribute {
            attr::SUBTYPE => cursor.u16().map(|subtype| {
                let subtype = (subtype & 0xf) as u8;
                // `getSubtype` returns 0 for types without a
                // subtype, so the value would not survive a save.
                let keep = classification.map_or(true, |c| c.has_subtype(id));
                item.legacy_subtype = (subtype != 0 && keep).then_some(subtype);
            }),
            attr::ACTION_ID => cursor
                .u16()
                .map(|value| item.attributes.push(ItemAttribute::ActionId(value))),
            attr::UNIQUE_ID => cursor
                .u16()
                .map(|value| item.attributes.push(ItemAttribute::UniqueId(value))),
            attr::TEXT => cursor
                .string_bytes()
                .map(|value| item.attributes.push(ItemAttribute::Text(value.to_vec()))),
            attr::DESC => cursor.string_bytes().map(|value| {
                item.attributes
                    .push(ItemAttribute::Description(value.to_vec()))
            }),
            // Only the matching subclass reads these; the base
            // `Item::readItemAttribute_OTMM` skips their bytes.
            attr::DEPOT_ID => cursor.u16().map(|value| {
                if kind.map_or(true, |kind| kind == OtmmItemKind::Depot) {
                    item.attributes.push(ItemAttribute::DepotId(value));
                }
            }),
            attr::DOOR_ID => cursor.u8().map(|value| {
                if kind.map_or(true, |kind| kind == OtmmItemKind::Door) {
                    item.attributes.push(ItemAttribute::HouseDoorId(value));
                }
            }),
            attr::TELE_DEST => {
                let position = match (cursor.u16(), cursor.u16(), cursor.u8()) {
                    (Some(x), Some(y), Some(z)) => {
                        Some(Position::new(i32::from(x), i32::from(y), i32::from(z)))
                    }
                    _ => None,
                };
                position.map(|value| {
                    if kind.map_or(true, |kind| kind == OtmmItemKind::Teleport) {
                        item.attributes
                            .push(ItemAttribute::TeleportDestination(value));
                    }
                })
            }
            // OTMM_ATTR_DESCRIPTION (1), OTMM_ATTR_ITEM (7),
            // OTMM_ATTR_DURATION (11) and anything unknown: the
            // original's default branch fails the item.
            _ => None,
        };
        if parsed.is_none() {
            item.attributes
                .push(ItemAttribute::UnknownTail(node.payload[start..].to_vec()));
            ok = false;
            break;
        }
    }
    // Only `Container::unserializeItemNode_OTMM` reads child nodes;
    // other kinds silently ignore them in the original.
    let read_children = kind.map_or(true, |kind| kind == OtmmItemKind::Container);
    for child in &node.children {
        if !read_children {
            break;
        }
        if child.node_type() == Some(node_type::ITEM) {
            match parse_item_node(child, classification) {
                Some((child_item, child_ok)) => {
                    ok &= child_ok;
                    item.children.push(child_item);
                }
                None => item.unknown_children.push(child.clone()),
            }
        } else {
            item.unknown_children.push(child.clone());
            ok = false;
        }
    }
    Some((item, ok))
}

/// `Item::serializeItemNode_OTMM` (+ container contents). Attribute
/// order follows the original: subtype, action, unique, text, then the
/// subclass attribute (teleport destination always, door/depot only
/// when nonzero). Description is written as `OTMM_ATTR_DESC` even
/// though the original writer dropped it.
fn item_node(item: &Item, classification: Option<&OtmmItemClassification>) -> Node {
    let kind = classification.map(|c| c.kind(item.id));
    let mut payload = vec![node_type::ITEM];
    payload.extend_from_slice(&item.id.to_le_bytes());
    // `getSubtype` is 0 for types without a subtype.
    let subtype = classification
        .map_or(true, |c| c.has_subtype(item.id))
        .then(|| {
            item.legacy_subtype.or_else(|| match item.count() {
                Some(count) if count != 0 => Some(count),
                _ => None,
            })
        })
        .flatten();
    if let Some(subtype) = subtype.filter(|subtype| *subtype != 0) {
        payload.push(attr::SUBTYPE);
        payload.extend_from_slice(&u16::from(subtype).to_le_bytes());
    }
    for attribute in &item.attributes {
        match attribute {
            ItemAttribute::ActionId(value) => {
                payload.push(attr::ACTION_ID);
                payload.extend_from_slice(&value.to_le_bytes());
            }
            ItemAttribute::UniqueId(value) => {
                payload.push(attr::UNIQUE_ID);
                payload.extend_from_slice(&value.to_le_bytes());
            }
            _ => {}
        }
    }
    for attribute in &item.attributes {
        if let ItemAttribute::Text(value) = attribute {
            if !value.is_empty() {
                payload.push(attr::TEXT);
                push_string(&mut payload, value);
            }
        }
    }
    for attribute in &item.attributes {
        match attribute {
            ItemAttribute::Description(value) => {
                payload.push(attr::DESC);
                push_string(&mut payload, value);
            }
            // Only the matching subclass writes these.
            ItemAttribute::TeleportDestination(position)
                if kind.map_or(true, |kind| kind == OtmmItemKind::Teleport) =>
            {
                payload.push(attr::TELE_DEST);
                push_position(&mut payload, *position);
            }
            ItemAttribute::HouseDoorId(value)
                if *value != 0 && kind.map_or(true, |kind| kind == OtmmItemKind::Door) =>
            {
                payload.push(attr::DOOR_ID);
                payload.push(*value);
            }
            ItemAttribute::DepotId(value)
                if *value != 0 && kind.map_or(true, |kind| kind == OtmmItemKind::Depot) =>
            {
                payload.push(attr::DEPOT_ID);
                payload.extend_from_slice(&value.to_le_bytes());
            }
            ItemAttribute::UnknownTail(bytes) => payload.extend_from_slice(bytes),
            _ => {}
        }
    }
    // `Teleport::serializeItemAttributes_OTMM` always writes the
    // destination, (0, 0, 0) when never set.
    if kind == Some(OtmmItemKind::Teleport)
        && !item
            .attributes
            .iter()
            .any(|attribute| matches!(attribute, ItemAttribute::TeleportDestination(_)))
    {
        payload.push(attr::TELE_DEST);
        push_position(&mut payload, Position::new(0, 0, 0));
    }
    // Only containers serialize contents; other kinds' children
    // (kept verbatim in the model) are not written, as in the
    // original. Unknown children stay verbatim either way.
    let mut children: Vec<Node> = if kind.map_or(true, |kind| kind == OtmmItemKind::Container) {
        item.children
            .iter()
            .map(|child| item_node(child, classification))
            .collect()
    } else {
        Vec::new()
    };
    children.extend(item.unknown_children.iter().cloned());
    Node { payload, children }
}

fn push_string(payload: &mut Vec<u8>, value: &[u8]) {
    payload.extend_from_slice(&(value.len() as u16).to_le_bytes());
    payload.extend_from_slice(value);
}

fn string_payload(node_type: u8, value: &[u8]) -> Vec<u8> {
    let mut payload = vec![node_type];
    push_string(&mut payload, value);
    payload
}

fn push_position(payload: &mut Vec<u8>, position: Position) {
    payload.extend_from_slice(&(position.x as u16).to_le_bytes());
    payload.extend_from_slice(&(position.y as u16).to_le_bytes());
    payload.push((position.z & 0xf) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TileFlags;

    fn sample_map() -> Map {
        let mut map = Map {
            identifier: OTMM_IDENTIFIER,
            descriptions: vec![b"old map".to_vec()],
            width: 2000,
            height: 1500,
            major_item_version: Some(3),
            minor_item_version: Some(57),
            ..Map::default()
        };
        let mut container = Item::new(1988);
        container.legacy_subtype = Some(3);
        container.attributes = vec![
            ItemAttribute::ActionId(100),
            ItemAttribute::UniqueId(200),
            ItemAttribute::Text(b"hello".to_vec()),
            ItemAttribute::Description(b"a bag".to_vec()),
        ];
        container.children.push(Item::new(2148));
        let mut teleport = Item::new(5023);
        teleport
            .attributes
            .push(ItemAttribute::TeleportDestination(Position::new(10, 20, 7)));
        let tile = Tile {
            flags: TileFlags(TileFlags::PROTECTION_ZONE.0 | TileFlags::NO_LOGOUT.0),
            ground: Some(Item::new(4526)),
            items: vec![container, teleport],
            ..Tile::default()
        };
        map.tiles.insert(Position::new(100, 200, 7), tile);
        let house_tile = Tile {
            house_id: Some(42),
            ground: Some(Item::new(4526)),
            ..Tile::default()
        };
        map.tiles.insert(Position::new(101, 200, 7), house_tile);
        map.houses.push(House {
            id: 42,
            name: "Villa".to_owned(),
            exit: Position::new(99, 200, 7),
            rent: 500,
            town_id: 1,
            beds: 2,
            ..House::default()
        });
        map.towns.push(Town {
            id: 1,
            name: b"Thais".to_vec(),
            temple: Position::new(32369, 32241, 7),
            unknown_tail: Vec::new(),
        });
        map.monster_spawns.push(SpawnArea {
            center: Position::new(100, 200, 7),
            radius: 2,
            creatures: vec![SpawnedCreature {
                name: "Rat".to_owned(),
                x: 1,
                y: 0,
                z: 7,
                spawn_time: 60,
                direction: None,
                weight: Some(100),
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        map.npc_spawns.push(SpawnArea {
            center: Position::new(101, 200, 7),
            radius: 1,
            creatures: vec![SpawnedCreature {
                name: "Cipfried".to_owned(),
                z: 7,
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        map
    }

    #[test]
    fn otmm_roundtrip_is_semantic_and_byte_stable() {
        let map = sample_map();
        let bytes = map.save_otmm_bytes();
        assert_eq!(&bytes[0..4], b"OTMM");
        assert_eq!(Map::otmm_version_info(&bytes), Some(57));
        let loaded = Map::load_otmm_bytes(&bytes).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!(map.semantic_eq(&loaded), "{map:#?}\nvs\n{loaded:#?}");
        assert_eq!(loaded.save_otmm_bytes(), bytes);
    }

    #[test]
    fn writer_layout_tiles_and_houses_load() {
        // Hand-built file in the original writer's layout: flags before
        // ground id, house town/rent/beds as u16.
        let mut tile_payload = vec![node_type::HOUSE_TILE];
        push_position(&mut tile_payload, Position::new(100, 200, 7));
        tile_payload.extend_from_slice(&42u32.to_le_bytes());
        tile_payload.push(attr::TILE_FLAGS);
        tile_payload.extend_from_slice(&TileFlags::PROTECTION_ZONE.0.to_le_bytes());
        tile_payload.extend_from_slice(&4526u16.to_le_bytes());

        let mut house_payload = vec![node_type::HOUSE];
        house_payload.extend_from_slice(&42u32.to_le_bytes());
        push_string(&mut house_payload, b"Villa");
        house_payload.extend_from_slice(&1u16.to_le_bytes());
        house_payload.extend_from_slice(&500u16.to_le_bytes());
        house_payload.extend_from_slice(&2u16.to_le_bytes());
        push_position(&mut house_payload, Position::new(99, 200, 7));

        let mut root_payload = vec![0];
        root_payload.extend_from_slice(&1u32.to_le_bytes());
        root_payload.extend_from_slice(&2000u16.to_le_bytes());
        root_payload.extend_from_slice(&1500u16.to_le_bytes());
        root_payload.extend_from_slice(&3u32.to_le_bytes());
        root_payload.extend_from_slice(&57u32.to_le_bytes());
        let document = Document {
            identifier: OTMM_IDENTIFIER,
            root: Node {
                payload: root_payload,
                children: vec![Node {
                    payload: vec![node_type::MAP_DATA],
                    children: vec![
                        Node {
                            payload: vec![node_type::TILE_DATA],
                            children: vec![Node::new(tile_payload)],
                        },
                        Node {
                            payload: vec![node_type::HOUSE_DATA],
                            children: vec![Node::new(house_payload)],
                        },
                    ],
                }],
            },
        };
        let map = Map::load_otmm_bytes(&document.serialize()).unwrap();
        let tile = &map.tiles[&Position::new(100, 200, 7)];
        assert_eq!(tile.ground.as_ref().unwrap().id, 4526);
        assert_eq!(tile.flags, TileFlags::PROTECTION_ZONE);
        assert_eq!(tile.house_id, Some(42));
        let house = &map.houses[0];
        assert_eq!(house.name, "Villa");
        assert_eq!(house.town_id, 1);
        assert_eq!(house.rent, 500);
        assert_eq!(house.beds, 2);
        assert_eq!(house.exit, Position::new(99, 200, 7));
    }

    #[test]
    fn spawn_radius_clamp_and_fallback_area() {
        let mut map = sample_map();
        map.monster_spawns[0].radius = 99;
        map.monster_spawns[0].creatures[0].x = 1;
        // Creature tile must exist for the creature to survive.
        map.tiles
            .insert(Position::new(101, 200, 7), Tile::default());
        let bytes = map.save_otmm_bytes();
        let options = OtmmLoadOptions {
            max_spawn_monster_radius: 0,
            ..OtmmLoadOptions::default()
        };
        let loaded = Map::load_otmm_bytes_with(&bytes, &options).unwrap();
        assert_eq!(loaded.monster_spawns.len(), 2);
        assert_eq!(loaded.monster_spawns[0].radius, 0);
        assert!(loaded.monster_spawns[0].creatures.is_empty());
        assert_eq!(loaded.monster_spawns[1].center, Position::new(101, 200, 7));
        assert_eq!(loaded.monster_spawns[1].radius, 5);
        assert_eq!(loaded.monster_spawns[1].creatures[0].name, "Rat");
        assert_eq!(loaded.monster_spawns[1].creatures[0].weight, Some(100));
    }

    #[test]
    fn newer_items_version_is_rejected_unless_allowed() {
        let bytes = sample_map().save_otmm_bytes();
        let options = OtmmLoadOptions {
            items_major_version: Some(2),
            items_minor_version: Some(1),
            ..OtmmLoadOptions::default()
        };
        assert!(Map::load_otmm_bytes_with(&bytes, &options).is_err());
        let options = OtmmLoadOptions {
            allow_newer_items: true,
            ..options
        };
        let loaded = Map::load_otmm_bytes_with(&bytes, &options).unwrap();
        assert_eq!(loaded.warnings.len(), 2);
    }

    #[test]
    fn unknown_item_attribute_is_kept_and_warned() {
        let mut map = sample_map();
        map.tiles
            .get_mut(&Position::new(100, 200, 7))
            .unwrap()
            .items
            .push({
                let mut item = Item::new(2160);
                item.attributes.push(ItemAttribute::UnknownTail(vec![
                    1, /* OTMM_ATTR_DESCRIPTION, unhandled by the original reader */
                    1, 2,
                ]));
                item
            });
        let bytes = map.save_otmm_bytes();
        let loaded = Map::load_otmm_bytes(&bytes).unwrap();
        assert_eq!(loaded.warnings.len(), 1);
        let items = &loaded.tiles[&Position::new(100, 200, 7)].items;
        assert_eq!(
            items.last().unwrap().attributes,
            vec![ItemAttribute::UnknownTail(vec![
                1, /* OTMM_ATTR_DESCRIPTION, unhandled by the original reader */
                1, 2
            ])]
        );
    }
    #[test]
    fn classified_save_and_load_follow_item_database() {
        let classification = OtmmItemClassification {
            metaitem_ids: [80].into_iter().collect(),
            ground_equivalents: [(6299, 4526)].into_iter().collect(),
            ground_ids: [4526, 103, 104].into_iter().collect(),
            subtype_ids: [104].into_iter().collect(),
            kinds: [
                (1988, OtmmItemKind::Container),
                (5023, OtmmItemKind::Teleport),
                (5129, OtmmItemKind::Door),
                (2594, OtmmItemKind::Depot),
            ]
            .into_iter()
            .collect(),
        };
        let mut map = Map::default();
        // Border piece stands in for the ground; the metaitem and
        // the ground id are not saved, the ground is recreated.
        map.tiles.insert(
            Position::new(100, 200, 7),
            Tile {
                ground: Some(Item::new(4526)),
                items: vec![Item::new(6299), Item::new(80)],
                ..Tile::default()
            },
        );
        // Same ground without a border piece: the id is written.
        map.tiles.insert(
            Position::new(101, 200, 7),
            Tile {
                ground: Some(Item::new(4526)),
                ..Tile::default()
            },
        );
        // Complex and subtype grounds go as child nodes and load
        // back as the ground, attributes and subtype intact.
        let mut complex = Item::new(103);
        complex.attributes.push(ItemAttribute::ActionId(7));
        map.tiles.insert(
            Position::new(102, 200, 7),
            Tile {
                ground: Some(complex),
                ..Tile::default()
            },
        );
        let mut subtype_ground = Item::new(104);
        subtype_ground.legacy_subtype = Some(3);
        map.tiles.insert(
            Position::new(103, 200, 7),
            Tile {
                ground: Some(subtype_ground),
                ..Tile::default()
            },
        );
        // Meta ground is dropped; a plain item's door id and
        // children are not written (only Door/Container carry
        // them), a teleport without a destination writes (0,0,0),
        // door/depot ids survive on their own kinds.
        let mut plain = Item::new(2160);
        plain.attributes.push(ItemAttribute::HouseDoorId(9));
        plain.children.push(Item::new(2148));
        let mut door = Item::new(5129);
        door.attributes.push(ItemAttribute::HouseDoorId(5));
        let mut depot = Item::new(2594);
        depot.attributes.push(ItemAttribute::DepotId(2));
        let mut container = Item::new(1988);
        container.children.push(Item::new(2148));
        map.tiles.insert(
            Position::new(104, 200, 7),
            Tile {
                ground: Some(Item::new(80)),
                items: vec![plain, Item::new(5023), door, depot, container],
                ..Tile::default()
            },
        );

        let bytes = map.save_otmm_bytes_with(Some(&classification));
        let options = OtmmLoadOptions {
            classification: Some(classification.clone()),
            ..OtmmLoadOptions::default()
        };
        let loaded = Map::load_otmm_bytes_with(&bytes, &options).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);

        let tile = &loaded.tiles[&Position::new(100, 200, 7)];
        assert_eq!(tile.ground.as_ref().unwrap().id, 4526);
        assert_eq!(
            tile.items.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![6299]
        );
        let tile = &loaded.tiles[&Position::new(101, 200, 7)];
        assert_eq!(tile.ground.as_ref().unwrap().id, 4526);
        let tile = &loaded.tiles[&Position::new(102, 200, 7)];
        assert!(tile.items.is_empty());
        assert_eq!(
            tile.ground.as_ref().unwrap().attributes,
            vec![ItemAttribute::ActionId(7)]
        );
        let tile = &loaded.tiles[&Position::new(103, 200, 7)];
        assert_eq!(tile.ground.as_ref().unwrap().legacy_subtype, Some(3));
        let tile = &loaded.tiles[&Position::new(104, 200, 7)];
        assert!(tile.ground.is_none());
        assert!(tile.items[0].attributes.is_empty());
        assert!(tile.items[0].children.is_empty());
        assert_eq!(
            tile.items[1].attributes,
            vec![ItemAttribute::TeleportDestination(Position::new(0, 0, 0))]
        );
        assert_eq!(
            tile.items[2].attributes,
            vec![ItemAttribute::HouseDoorId(5)]
        );
        assert_eq!(tile.items[3].attributes, vec![ItemAttribute::DepotId(2)]);
        assert_eq!(tile.items[4].children.len(), 1);
        // Classified roundtrip is byte-stable.
        assert_eq!(loaded.save_otmm_bytes_with(Some(&classification)), bytes);
    }
}
