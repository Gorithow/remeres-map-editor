//! Data loaders: `clients.xml`, `items.xml`, materials/tilesets XML and
//! `items.otb`. These mirror the C++ `ItemDatabase` / materials loading,
//! keeping unknown attributes instead of dropping them.

use std::fmt;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use rme_otbm::Document;

pub mod animator;
pub mod appearances;
pub mod brush_database;
pub mod creatures;
pub mod cyclopedia;
pub mod external;
pub mod grisu2;
pub mod iomap;
pub mod items;
pub mod lzma_encode;
pub mod map_data;
pub mod materials;
pub mod menubar;
pub mod minimap;
pub mod mt19937;
pub mod otgz;
pub mod otml;
pub mod outfit;
pub mod satellite;
pub mod sprites;
pub mod sqlite_bootstrap;
pub mod sqlite_inspector;
pub mod static_data;
pub mod templates;

pub use animator::{Animator, FrameDuration, ITEM_FRAME_DURATION};
pub use appearances::{liquid_subtype, stackable_subtype, Appearance, Appearances, HangHook};
pub use brush_database::{
    BorderSetItemRecord, BorderSetRecord, BrushDatabase, BrushItemRecord, BrushLinkRecord,
    BrushRecord, BrushStorageRecord, BrushTypeCountRecord, CarpetNodeItemRecord, CarpetNodeRecord,
    DoodadAlternativeRecord, DoodadCompositeRecord, DoodadCompositeTileItemRecord,
    DoodadCompositeTileRecord, DoodadSingleItemRecord, GroundBorderCaseActionRecord,
    GroundBorderCaseConditionRecord, GroundBorderCaseRecord, GroundBrushBorderRecord,
    MaterialsDatabaseAuditReport, TableNodeItemRecord, TableNodeRecord, TilesetEntryRecord,
    TilesetSectionRecord, TilesetStorageRecord, WallPartDoorRecord, WallPartItemRecord,
    WallPartRecord,
};
pub use creatures::{
    adopt_creature_directories, find_creature_directories, parse_create_call, parse_local_string,
    parse_lua_outfit, CreatureDatabase, CreatureDirectories, CreatureImportReport, CreatureKind,
    CreatureType, Outfit,
};
pub use cyclopedia::{
    asset_replacement_key, backup_catalog_file_if_replaced, backup_file_if_exists,
    backup_map_assets_from_previous, backup_stale_asset_files, backup_stale_catalog_data_files,
    build_static_house_export_summary, catalog_data_filename, collect_asset_backup_keys,
    collect_backup_snapshots, create_backup_run_path, extract_sha256_from_filename,
    find_valid_template_asset_sibling, has_matching_embedded_sha256, load_catalog_files,
    merge_template_map_data, parse_house_names_filter, read_template_file_bytes,
    resolve_catalog_base_path, restore_backup_snapshot, restore_map_assets,
    save_cyclopedia_map_data, save_static_data, save_static_data_checked,
    serialize_cyclopedia_map_data, sha256_hex, update_catalog_files, AssetsBackupSnapshot,
    CatalogFiles, CyclopediaMapExportReport, RestoreBackupReport, SatelliteContext,
    SerializedMapData, StaticHouseExportReport,
};
pub use iomap::{ImportType, IoMap, MapFormat, MapVersion, MapVersionId, VirtualIoMap};
pub use items::{ItemDatabase, ItemGroup, ItemHook, ItemKind, ItemType, SpriteSpace};
pub use map_data::{
    asset_filename, asset_origin, build_minimap_chunk, build_navigation_chunk, chunk_asset,
    chunk_jobs, chunk_pixel_dimension, collect_floor_plans, decode_cip_lzma_asset, encode_asset,
    encode_asset_bytes, encode_bmp_v4, encode_cip_lzma_asset, map_data_skeleton, navigation_tile,
    resample_chunk, AreaData, AssetLayerConfig, ChunkArea, ChunkJob, EncodedAsset, FloorBounds,
    FloorPlan, MapAsset, MapData, MapPosition, NpcData, Raster, CHUNK_SIZES, CIP_HEADER_SIZE,
    CIP_LZMA_SIGNATURE, MAX_FLOOR, MINIMAP_LAYERS, MIN_FLOOR, NAVIGATION_LAYER, SATELLITE_LAYERS,
    SEA_COLOR,
};
pub use materials::{
    monster_name_matches, AddToTilesetOutcome, AutoBorderRef, BorderAlignment, BorderDef,
    BorderTarget, BrushBorder, BrushConstruction, BrushDef, BrushItem, CarpetAlignment,
    CreatureTilesetGroup, DoodadAlternative, DoodadComposite, DoodadCompositeTile, DoodadItem,
    DoorKind, MaterialsDatabase, SpecificCase, SpecificMatch, SpecificReplace, TableAlignment,
    TileAlignment, Tileset, TilesetCategoryType, TilesetEntry, WallAlignment, WallDoor, WallStamp,
    WallTileAlignment,
};
pub use menubar::{
    floor_menu_checked, menu_action_enabled, menu_action_kind, Hotkey, HotkeyKey, MenuBar,
    MenuItemKind, MenuNode, MenuUpdateState, NamedHotkeyKey, MENU_ACTIONS,
};
pub use minimap::{
    color_to_rgb, export_images as export_minimap_images,
    export_images_with_progress as export_minimap_images_with_progress, save_minimap,
    save_minimap_with_progress, window_bounds as minimap_window_bounds, MinimapBlock,
    MinimapBlocks, MinimapDatabase, MinimapExportFormat, MinimapExportMode, MinimapImage,
    MinimapItemInfo, MinimapTile,
};
pub use mt19937::Mt19937;
pub use otgz::{
    extract_otbm, is_otgz_path, load_otgz, load_otgz_with, otgz_entries, otgz_otbm_version,
    save_otgz, save_otgz_with, save_otgz_with_classification, OtgzEntry,
};
pub use otml::{
    create_document as create_otml_document, emit_document as emit_otml_document,
    parse as parse_otml, parse_file as parse_otml_file, save_document as save_otml_document, Otfi,
    OtmlNode,
};
pub use outfit::{
    colorize_outfit_sprite, composite_over, template_color, OutfitSprite, DIRECTION_SOUTH,
    FALLBACK_LOOK_TYPE, TEMPLATE_COLORS,
};
pub use satellite::{
    build_satellite_chunk, resample_tiny_sprite, sample_sprite_to_tiny, satellite_base_pixel,
    SatelliteDatabase, SatelliteItemInfo, SatellitePixel, SatelliteRenderCache, SatelliteSprites,
    BASE_PIXELS_PER_SQUARE, SATELLITE_SEA_COLOR,
};
pub use sprites::{
    assets_data_dirs_setting, parse_assets_data_dirs, ClientAssets, SpriteCatalog, SpriteImage,
    SpriteLayout, SpriteSheetMeta, SpriteStore,
};
pub use sqlite_bootstrap::{
    BootstrapSkip, SqliteBootstrap, DATABASE_NOT_OPEN_ERROR as SQLITE_DATABASE_NOT_OPEN_ERROR,
};
pub use sqlite_inspector::{
    format_audit_report, format_brush_details, format_tileset_details, SqliteMaterialsInspector,
    BOOTSTRAP_RUNNING_MESSAGE, DATABASE_NOT_OPEN_MESSAGE, INSPECTOR_BRUSH_TYPES,
    INSPECTOR_DEFAULT_SIZE, INSPECTOR_LIST_PANE_WIDTH, INSPECTOR_MIN_PANE_WIDTH, INSPECTOR_TITLE,
};
pub use static_data::{
    build_static_map_house_templates, generate_static_data, generate_static_data_with,
    generate_static_map_data, generate_static_map_data_with_templates, merge_static_data_template,
    merge_static_map_data_template, normalize_house_name, normalize_house_name_alias,
    normalize_house_name_alias_bytes, normalize_house_name_bytes, remap_static_map_house_ids,
    reorder_static_map_houses, HousePositionDelta, ProtoPosition, ProtoString, StaticData,
    StaticDataMerge, StaticDataMergeStats, StaticHouse, StaticMapData, StaticMapHouse,
    StaticMapItem, StaticMapReport, StaticMapTile,
};
pub use templates::{
    replacement_map_classic, replacement_map_from_760_to_740, replacement_map_from_800_to_810,
    replacement_map_from_854_to_854, ConversionMap,
};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Xml(quick_xml::Error),
    Otbm(rme_otbm::Error),
    Invalid(&'static str),
    Message(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Xml(error) => write!(f, "XML error: {error}"),
            Self::Otbm(error) => write!(f, "{error}"),
            Self::Invalid(message) => write!(f, "invalid data: {message}"),
            Self::Message(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<quick_xml::Error> for Error {
    fn from(error: quick_xml::Error) -> Self {
        Self::Xml(error)
    }
}

impl From<rme_otbm::Error> for Error {
    fn from(error: rme_otbm::Error) -> Self {
        Self::Otbm(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

// ---------------------------------------------------------------------------
// Generic XML tree (the editor's data files are attribute-heavy and evolve
// independently, so a lossless tree beats rigid structs for most of them).

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmlElement {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<XmlElement>,
    pub text: String,
}

/// pugixml `as_uint` on a raw attribute value.
pub fn parse_pugi_u32(value: &str) -> u32 {
    let value = value.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut parsed: u64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        if !byte.is_ascii_digit() {
            break;
        }
        any = true;
        parsed = parsed
            .saturating_mul(10)
            .saturating_add(u64::from(byte - b'0'));
        if parsed > u64::from(u32::MAX) + 1 {
            parsed = u64::from(u32::MAX) + 1;
        }
    }
    if !any {
        return 0;
    }
    if negative {
        // pugixml wraps the magnitude modulo 2^32 (clamped first).
        let magnitude = parsed.min(u64::from(u32::MAX)) as u32;
        magnitude.wrapping_neg()
    } else {
        parsed.min(u64::from(u32::MAX)) as u32
    }
}

/// pugixml `as_int` on a raw attribute value: leading whitespace
/// skipped, optional sign, digit prefix parsed (`"12abc"` → 12),
/// overflow clamped to `i32` range, no digits → 0.
pub fn parse_pugi_i32(value: &str) -> i32 {
    let value = value.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut parsed: i64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        if !byte.is_ascii_digit() {
            break;
        }
        any = true;
        parsed = parsed
            .saturating_mul(10)
            .saturating_add(i64::from(byte - b'0'));
        if parsed > i64::from(i32::MAX) + 1 {
            parsed = i64::from(i32::MAX) + 1;
        }
    }
    if !any {
        return 0;
    }
    let signed = if negative { -parsed } else { parsed };
    signed.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

impl XmlElement {
    /// pugixml `attribute(name)`: exact, case-sensitive.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// pugixml `as_uint`: a present attribute always yields a value
    /// (prefix parse, sign wraps, overflow clamps to `u32::MAX`);
    /// `None` only when the attribute is absent.
    pub fn attr_u32(&self, name: &str) -> Option<u32> {
        self.attr(name).map(parse_pugi_u32)
    }

    /// pugixml `as_int`: absent attribute → 0 (the default the
    /// original's call sites rely on).
    pub fn attr_i32(&self, name: &str) -> i32 {
        self.attr(name).map(parse_pugi_i32).unwrap_or_default()
    }

    /// pugixml `as_bool`: only the first character decides
    /// (`1`/`t`/`T`/`y`/`Y` true, no trim).
    pub fn attr_bool(&self, name: &str) -> bool {
        matches!(
            self.attr(name).and_then(|value| value.as_bytes().first()),
            Some(b'1' | b't' | b'T' | b'y' | b'Y')
        )
    }

    pub fn child(&self, name: &str) -> Option<&XmlElement> {
        self.children
            .iter()
            .find(|child| child.name.eq_ignore_ascii_case(name))
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlElement> {
        self.children
            .iter()
            .filter(move |child| child.name.eq_ignore_ascii_case(name))
    }

    pub fn find_all<'a>(&'a self, name: &'a str, out: &mut Vec<&'a XmlElement>) {
        if self.name.eq_ignore_ascii_case(name) {
            out.push(self);
        }
        for child in &self.children {
            child.find_all(name, out);
        }
    }
}

pub fn parse_xml(bytes: &[u8]) -> Result<XmlElement> {
    // Data files declare ISO-8859-1; decoding non-UTF-8 input as Latin-1
    // preserves every byte as the matching code point.
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| byte as char).collect(),
    };

    let mut reader = Reader::from_str(&text);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<XmlElement> = vec![XmlElement {
        name: String::new(),
        ..XmlElement::default()
    }];
    let mut buffer = Vec::new();

    loop {
        match reader.read_event_into(&mut buffer)? {
            Event::Start(event) => stack.push(element_from(&event)?),
            Event::Empty(event) => {
                let element = element_from(&event)?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(element);
                }
            }
            Event::End(_) => {
                if stack.len() > 1 {
                    let element = stack.pop().unwrap();
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(element);
                    }
                }
            }
            Event::Text(event) => {
                if let Some(current) = stack.last_mut() {
                    let raw = String::from_utf8_lossy(event.as_ref());
                    // The editor's data files contain bare '&' characters
                    // that pugixml tolerates; keep them verbatim.
                    let unescaped = quick_xml::escape::unescape(&raw)
                        .map(|value| value.into_owned())
                        .unwrap_or_else(|_| raw.into_owned());
                    current.text.push_str(&unescaped);
                }
            }
            Event::CData(event) => {
                if let Some(current) = stack.last_mut() {
                    current.text.push_str(&String::from_utf8_lossy(&event));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }

    stack
        .pop()
        .and_then(|root| root.children.into_iter().next())
        .ok_or(Error::Invalid("XML document has no root element"))
}

fn element_from(event: &quick_xml::events::BytesStart<'_>) -> Result<XmlElement> {
    let mut element = XmlElement {
        name: String::from_utf8_lossy(event.name().as_ref()).into_owned(),
        ..XmlElement::default()
    };
    for attribute in event.attributes() {
        let attribute = attribute.map_err(|error| Error::Xml(quick_xml::Error::from(error)))?;
        let value = match attribute.unescape_value() {
            Ok(value) => value.into_owned(),
            // Bare '&' in attribute values (present in the original data
            // files) is kept verbatim, matching pugixml's tolerance.
            Err(_) => String::from_utf8_lossy(&attribute.value).into_owned(),
        };
        element.attributes.push((
            String::from_utf8_lossy(attribute.key.as_ref()).into_owned(),
            value,
        ));
    }
    Ok(element)
}

pub fn load_xml_file(path: &Path) -> Result<XmlElement> {
    parse_xml(&std::fs::read(path)?)
}

// ---------------------------------------------------------------------------
// clients.xml

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OtbVersion {
    pub client: String,
    pub version: String,
    pub id: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientVersion {
    pub name: String,
    pub otb: String,
    pub default: bool,
    pub visible: bool,
    pub data_directory: Option<String>,
    pub otbm_versions: Vec<String>,
    pub data_format: Option<String>,
    pub dat_signature: Option<String>,
    pub spr_signature: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientConfig {
    pub otbs: Vec<OtbVersion>,
    pub clients: Vec<ClientVersion>,
    pub conversions: Vec<XmlElement>,
}

impl ClientConfig {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let root = parse_xml(bytes)?;
        let mut config = ClientConfig::default();

        if let Some(otbs) = root.child("otbs") {
            for otb in otbs.children_named("otb") {
                config.otbs.push(OtbVersion {
                    client: otb.attr("client").unwrap_or_default().to_owned(),
                    version: otb.attr("version").unwrap_or_default().to_owned(),
                    id: otb.attr_u32("id").unwrap_or_default(),
                });
            }
        }

        if let Some(clients) = root.child("clients") {
            for client in clients.children_named("client") {
                let data = client.child("data");
                config.clients.push(ClientVersion {
                    name: client.attr("name").unwrap_or_default().to_owned(),
                    otb: client.attr("otb").unwrap_or_default().to_owned(),
                    default: client.attr_bool("default"),
                    visible: client.attr_bool("visible"),
                    data_directory: client.attr("data_directory").map(str::to_owned),
                    otbm_versions: client
                        .children_named("otbm")
                        .filter_map(|otbm| otbm.attr("version").map(str::to_owned))
                        .collect(),
                    data_format: data.and_then(|data| data.attr("format")).map(str::to_owned),
                    dat_signature: data.and_then(|data| data.attr("dat")).map(str::to_owned),
                    spr_signature: data.and_then(|data| data.attr("spr")).map(str::to_owned),
                });
            }
        }

        if let Some(conversions) = root.child("conversions") {
            config.conversions = conversions.children.clone();
        }

        Ok(config)
    }

    pub fn default_client(&self) -> Option<&ClientVersion> {
        self.clients
            .iter()
            .find(|client| client.default)
            .or_else(|| self.clients.first())
    }
}

// ---------------------------------------------------------------------------
// items.xml

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemXmlEntry {
    pub from_id: u32,
    pub to_id: u32,
    pub name: String,
    pub article: Option<String>,
    pub editor_suffix: Option<String>,
    /// Nested `<attribute>` elements, kept as a tree.
    pub attributes: Vec<XmlElement>,
}

impl ItemXmlEntry {
    pub fn attribute(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|attribute| {
                attribute
                    .attr("key")
                    .is_some_and(|value| value.eq_ignore_ascii_case(key))
            })
            .and_then(|attribute| attribute.attr("value"))
    }
}

pub fn parse_items_xml(bytes: &[u8]) -> Result<Vec<ItemXmlEntry>> {
    let root = parse_xml(bytes)
        .map_err(|_| Error::Message("Could not load items.xml (Syntax error?)".to_owned()))?;
    // `doc.child("items")` is case-sensitive; item element names
    // are lowercased before comparing, attribute names are not.
    if root.name != "items" {
        return Err(Error::Message("items.xml, invalid root node.".to_owned()));
    }
    fn exact<'a>(element: &'a XmlElement, name: &str) -> Option<&'a str> {
        element
            .attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
    // pugixml `as_uint` prefix parse; a present but unparsable
    // attribute reads as 0 rather than falling through.
    let as_uint = |value: &str| -> u32 {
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
    };
    let mut entries = Vec::new();
    for item in root
        .children
        .iter()
        .filter(|child| child.name.eq_ignore_ascii_case("item"))
    {
        // A present `id` wins outright (`fromId = toId = id`);
        // `toid` is only read on the fromid/toid path.
        let (from_id, to_id) = match exact(item, "id") {
            Some(id) => {
                let id = as_uint(id);
                (id, id)
            }
            None => (
                exact(item, "fromid").map_or(0, as_uint),
                exact(item, "toid").map_or(0, as_uint),
            ),
        };
        entries.push(ItemXmlEntry {
            from_id,
            to_id,
            name: exact(item, "name").unwrap_or_default().to_owned(),
            article: exact(item, "article").map(str::to_owned),
            editor_suffix: exact(item, "editorsuffix").map(str::to_owned),
            attributes: item.children.clone(),
        });
    }
    Ok(entries)
}

// ---------------------------------------------------------------------------
// materials.xml and friends

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MaterialsFile {
    pub metaitem_ids: Vec<u32>,
    pub includes: Vec<String>,
    pub root: XmlElement,
}

impl MaterialsFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let root = parse_xml(bytes)?;
        let mut metaitems = Vec::new();
        root.find_all("metaitem", &mut metaitems);
        let mut includes = Vec::new();
        root.find_all("include", &mut includes);
        Ok(Self {
            metaitem_ids: metaitems
                .iter()
                .filter_map(|element| element.attr_u32("id"))
                .collect(),
            includes: includes
                .iter()
                .filter_map(|element| element.attr("file").map(str::to_owned))
                .collect(),
            root,
        })
    }
}

// ---------------------------------------------------------------------------
// items.otb

pub mod otb_attribute {
    pub const SERVER_ID: u8 = 0x10;
    pub const CLIENT_ID: u8 = 0x11;
    pub const NAME: u8 = 0x12;
    pub const DESCRIPTION: u8 = 0x13;
    pub const SPEED: u8 = 0x14;
    pub const SLOT: u8 = 0x15;
    pub const MAX_ITEMS: u8 = 0x16;
    pub const WEIGHT: u8 = 0x17;
    pub const WEAPON: u8 = 0x18;
    pub const AMU: u8 = 0x19;
    pub const ARMOR: u8 = 0x1A;
    pub const MAGLEVEL: u8 = 0x1B;
    pub const MAGFIELDTYPE: u8 = 0x1C;
    pub const WRITEABLE: u8 = 0x1D;
    pub const ROTATE_TO: u8 = 0x1E;
    pub const DECAY: u8 = 0x1F;
    pub const SPRITEHASH: u8 = 0x20;
    pub const MINIMAP_COLOR: u8 = 0x21;
    pub const LIGHT: u8 = 0x24;
    pub const DECAY2: u8 = 0x25;
    pub const WEAPON2: u8 = 0x26;
    pub const AMU2: u8 = 0x27;
    pub const ARMOR2: u8 = 0x28;
    pub const WRITEABLE2: u8 = 0x29;
    pub const LIGHT2: u8 = 0x2A;
    pub const TOP_ORDER: u8 = 0x2B;
    pub const WRITEABLE3: u8 = 0x2C;
}

pub mod otb_flag {
    pub const UNPASSABLE: u32 = 1 << 0;
    pub const BLOCK_MISSILES: u32 = 1 << 1;
    pub const BLOCK_PATHFINDER: u32 = 1 << 2;
    pub const HAS_ELEVATION: u32 = 1 << 3;
    pub const USEABLE: u32 = 1 << 4;
    pub const PICKUPABLE: u32 = 1 << 5;
    pub const MOVEABLE: u32 = 1 << 6;
    pub const STACKABLE: u32 = 1 << 7;
    pub const FLOOR_CHANGE_DOWN: u32 = 1 << 8;
    pub const FLOOR_CHANGE_NORTH: u32 = 1 << 9;
    pub const FLOOR_CHANGE_EAST: u32 = 1 << 10;
    pub const FLOOR_CHANGE_SOUTH: u32 = 1 << 11;
    pub const FLOOR_CHANGE_WEST: u32 = 1 << 12;
    pub const ALWAYS_ON_TOP: u32 = 1 << 13;
    pub const READABLE: u32 = 1 << 14;
    pub const ROTABLE: u32 = 1 << 15;
    pub const HANGABLE: u32 = 1 << 16;
    pub const CANNOT_DECAY: u32 = 1 << 19;
    pub const ALLOW_DIST_READ: u32 = 1 << 20;
    pub const HOOK_EAST: u32 = 1 << 17;
    pub const HOOK_SOUTH: u32 = 1 << 18;
    pub const CLIENT_CHARGES: u32 = 1 << 22;
    pub const IGNORE_LOOK: u32 = 1 << 23;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OtbItemType {
    pub group: u8,
    pub flags: u32,
    /// `(attribute, raw value)` pairs in file order.
    pub attributes: Vec<(u8, Vec<u8>)>,
}

impl OtbItemType {
    pub fn attribute(&self, attribute: u8) -> Option<&[u8]> {
        self.attributes
            .iter()
            .find(|(key, _)| *key == attribute)
            .map(|(_, value)| value.as_slice())
    }

    fn attribute_u16(&self, attribute: u8) -> Option<u16> {
        let bytes = self.attribute(attribute)?;
        Some(u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?]))
    }

    pub fn server_id(&self) -> Option<u16> {
        self.attribute_u16(otb_attribute::SERVER_ID)
    }

    pub fn client_id(&self) -> Option<u16> {
        self.attribute_u16(otb_attribute::CLIENT_ID)
    }

    pub fn ground_speed(&self) -> Option<u16> {
        self.attribute_u16(otb_attribute::SPEED)
    }

    pub fn minimap_color(&self) -> Option<u16> {
        self.attribute_u16(otb_attribute::MINIMAP_COLOR)
    }

    pub fn name(&self) -> Option<String> {
        self.attribute(otb_attribute::NAME)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn has_flag(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    pub fn is_ground(&self) -> bool {
        self.group == 1
    }

    pub fn is_container(&self) -> bool {
        self.group == 2
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OtbDatabase {
    pub major_version: u32,
    pub minor_version: u32,
    pub build_number: u32,
    pub csd_version: Vec<u8>,
    pub items: Vec<OtbItemType>,
    pub warnings: Vec<String>,
}

impl OtbDatabase {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let document =
            Document::parse_with_identifiers(bytes, &[*b"OTBI", rme_otbm::WILDCARD_IDENTIFIER])?;
        let mut database = OtbDatabase::default();

        let mut root = document.root.cursor();
        let _ = root.u8(); // node type
        let _ = root.u32(); // unused flags
        match root.u8() {
            Some(0x01) => {
                let datalen = root.u16().ok_or(Error::Invalid("OTB version header"))?;
                if usize::from(datalen) != 4 + 4 + 4 + 128 {
                    return Err(Error::Invalid("OTB version header size"));
                }
                database.major_version = root.u32().ok_or(Error::Invalid("OTB major"))?;
                database.minor_version = root.u32().ok_or(Error::Invalid("OTB minor"))?;
                database.build_number = root.u32().ok_or(Error::Invalid("OTB build"))?;
                database.csd_version = root
                    .bytes(128)
                    .ok_or(Error::Invalid("OTB CSD version"))?
                    .to_vec();
            }
            _ => database
                .warnings
                .push("items.otb: expected ROOT_ATTR_VERSION".into()),
        }

        for node in &document.root.children {
            let mut cursor = node.cursor();
            let Some(group) = cursor.u8() else {
                database
                    .warnings
                    .push("Invalid item type encountered...".into());
                continue;
            };
            if group == 14 {
                continue; // ITEM_GROUP_DEPRECATED (door is 13)
            }
            // A truncated flags word leaves the ItemType
            // defaults in the original (moveable, rest false);
            // the moveable bit alone reproduces that here.
            let flags = cursor.u32().unwrap_or(otb_flag::MOVEABLE);
            let mut attributes = Vec::new();
            // `handleAttributes` consumption quirks: several
            // branches `break` out of the switch without skipping
            // the payload (wrong length, or a version-1-only
            // attribute in a newer file), so the next attribute
            // byte is read from the payload itself. Server/client
            // id and speed length errors abort the whole load.
            while let Some(attribute) = cursor.u8() {
                let Some(datalen) = cursor.u16() else {
                    database.warnings.push("Invalid item type property".into());
                    break;
                };
                let major = database.major_version;
                let consume: Option<usize> = match attribute {
                    otb_attribute::SERVER_ID if datalen != 2 => {
                        return Err(Error::Message(
                            "items.otb: Unexpected data length of server id block (Should be 2 bytes)"
                                .into(),
                        ));
                    }
                    otb_attribute::CLIENT_ID if datalen != 2 => {
                        return Err(Error::Message(
                            "items.otb: Unexpected data length of client id block (Should be 2 bytes)"
                                .into(),
                        ));
                    }
                    otb_attribute::SPEED if datalen != 2 => {
                        return Err(Error::Message(
                            "items.otb: Unexpected data length of speed block (Should be 2 bytes)"
                                .into(),
                        ));
                    }
                    otb_attribute::LIGHT2 if datalen != 4 => {
                        database.warnings.push(format!(
                            "items.otb: Unexpected data length of item light (2) block (Should be {} bytes)",
                            4
                        ));
                        Some(0)
                    }
                    otb_attribute::TOP_ORDER if datalen != 1 => {
                        database.warnings.push(
                            "items.otb: Unexpected data length of item toporder block (Should be 1 byte)"
                                .into(),
                        );
                        Some(0)
                    }
                    otb_attribute::NAME | otb_attribute::DESCRIPTION => {
                        if major != 1 {
                            Some(0)
                        } else if datalen >= 128 {
                            let what = if attribute == otb_attribute::NAME {
                                "name"
                            } else {
                                "descr"
                            };
                            database.warnings.push(format!(
                                "items.otb: Unexpected data length of item {what} block (Should be 128 bytes)"
                            ));
                            Some(0)
                        } else {
                            None
                        }
                    }
                    otb_attribute::MAX_ITEMS | otb_attribute::ROTATE_TO => {
                        if major != 1 {
                            Some(0)
                        } else if datalen != 2 {
                            let what = if attribute == otb_attribute::MAX_ITEMS {
                                "volume"
                            } else {
                                "rotateTo"
                            };
                            database.warnings.push(format!(
                                "items.otb: Unexpected data length of item {what} block (Should be 2 bytes)"
                            ));
                            Some(0)
                        } else {
                            None
                        }
                    }
                    otb_attribute::WEIGHT => {
                        if major != 1 {
                            Some(0)
                        } else if datalen != 8 {
                            database.warnings.push(
                                "items.otb: Unexpected data length of item weight block (Should be 8 bytes)"
                                    .into(),
                            );
                            Some(0)
                        } else {
                            None
                        }
                    }
                    otb_attribute::WRITEABLE3 => {
                        if major != 1 {
                            Some(0)
                        } else if datalen != 4 {
                            // The original's warning text here
                            // really does say toporder/1 byte.
                            database.warnings.push(
                                "items.otb: Unexpected data length of item toporder block (Should be 1 byte)"
                                    .into(),
                            );
                            Some(0)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                match consume {
                    Some(0) => {}
                    Some(count) => {
                        let _ = cursor.bytes(count);
                    }
                    None => match cursor.bytes(usize::from(datalen)) {
                        Some(value) => attributes.push((attribute, value.to_vec())),
                        None => {
                            // A truncated top-order byte still
                            // assigns 0 in the original.
                            if attribute == otb_attribute::TOP_ORDER {
                                attributes.push((attribute, vec![0]));
                            }
                            database.warnings.push("Invalid item type property".into());
                            break;
                        }
                    },
                }
            }
            database.items.push(OtbItemType {
                group,
                flags,
                attributes,
            });
        }

        Ok(database)
    }

    pub fn by_server_id(&self, id: u16) -> Option<&OtbItemType> {
        self.items.iter().find(|item| item.server_id() == Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clients_xml() {
        let config = ClientConfig::parse(
            br#"<client_config>
                <otbs><otb client="11" version="3" id="62"/></otbs>
                <clients>
                  <client name="Client 11" otb="11" default="true" visible="true" data_directory="materials">
                    <otbm version="3"/>
                    <data format="11" dat="0x4A10" spr="0x59E48E02"/>
                  </client>
                </clients>
            </client_config>"#,
        )
        .unwrap();
        assert_eq!(config.otbs[0].id, 62);
        let client = config.default_client().unwrap();
        assert_eq!(client.name, "Client 11");
        assert_eq!(client.otbm_versions, vec!["3"]);
        assert_eq!(client.spr_signature.as_deref(), Some("0x59E48E02"));
    }

    #[test]
    fn parses_items_and_materials_xml() {
        let items = parse_items_xml(
            br#"<?xml version="1.0" encoding="ISO-8859-1"?>
            <items>
              <item id="102" article="a" name="white flower">
                <attribute key="weight" value="10"/>
              </item>
              <item fromid="108" toid="109" name="flowers"/>
            </items>"#,
        )
        .unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].attribute("weight"), Some("10"));
        assert_eq!((items[1].from_id, items[1].to_id), (108, 109));

        let materials = MaterialsFile::parse(
            br#"<materials><metaitem id="80"/><include file="borders.xml"/></materials>"#,
        )
        .unwrap();
        assert_eq!(materials.metaitem_ids, vec![80]);
        assert_eq!(materials.includes, vec!["borders.xml"]);
    }

    #[test]
    fn tolerates_bare_ampersand_like_original_data() {
        let root =
            parse_xml(br#"<materials><tileset name="Plants & Flowers" /></materials>"#).unwrap();
        assert_eq!(
            root.child("tileset").unwrap().attr("name"),
            Some("Plants & Flowers")
        );
    }

    #[test]
    fn parses_otb() {
        let mut root_payload = vec![0u8];
        root_payload.extend_from_slice(&0u32.to_le_bytes());
        root_payload.push(0x01);
        root_payload.extend_from_slice(&140u16.to_le_bytes());
        root_payload.extend_from_slice(&3u32.to_le_bytes());
        root_payload.extend_from_slice(&62u32.to_le_bytes());
        root_payload.extend_from_slice(&1u32.to_le_bytes());
        root_payload.extend_from_slice(&[0u8; 128]);

        let mut item_payload = vec![1u8]; // ground group
        item_payload.extend_from_slice(&otb_flag::STACKABLE.to_le_bytes());
        item_payload.push(otb_attribute::SERVER_ID);
        item_payload.extend_from_slice(&2u16.to_le_bytes());
        item_payload.extend_from_slice(&4526u16.to_le_bytes());
        item_payload.push(otb_attribute::SPEED);
        item_payload.extend_from_slice(&2u16.to_le_bytes());
        item_payload.extend_from_slice(&220u16.to_le_bytes());

        let document = Document {
            identifier: *b"OTBI",
            root: rme_otbm::Node {
                payload: root_payload,
                children: vec![rme_otbm::Node::new(item_payload)],
            },
        };
        let database = OtbDatabase::parse(&document.serialize()).unwrap();
        assert_eq!(database.major_version, 3);
        let item = database.by_server_id(4526).unwrap();
        assert!(item.is_ground());
        assert_eq!(item.ground_speed(), Some(220));
        assert!(item.has_flag(otb_flag::STACKABLE));
    }

    #[test]
    fn otb_attribute_length_quirks() {
        let document = |major: u32, item_payload: Vec<u8>| {
            let mut root_payload = vec![0u8];
            root_payload.extend_from_slice(&0u32.to_le_bytes());
            root_payload.push(0x01);
            root_payload.extend_from_slice(&140u16.to_le_bytes());
            root_payload.extend_from_slice(&major.to_le_bytes());
            root_payload.extend_from_slice(&62u32.to_le_bytes());
            root_payload.extend_from_slice(&1u32.to_le_bytes());
            root_payload.extend_from_slice(&[0u8; 128]);
            Document {
                identifier: *b"OTBI",
                root: rme_otbm::Node {
                    payload: root_payload,
                    children: vec![rme_otbm::Node::new(item_payload)],
                },
            }
            .serialize()
        };
        // Major 3: a NAME attribute is not skipped, so its payload
        // is re-read as attributes -- here a server id 4660.
        let mut item = vec![1u8];
        item.extend_from_slice(&0u32.to_le_bytes());
        item.push(otb_attribute::NAME);
        item.extend_from_slice(&5u16.to_le_bytes());
        item.extend_from_slice(&[otb_attribute::SERVER_ID, 2, 0, 0x34, 0x12]);
        let database = OtbDatabase::parse(&document(3, item)).unwrap();
        assert_eq!(database.items[0].server_id(), Some(4660));
        // Server id with a wrong length aborts the load.
        let mut item = vec![1u8];
        item.extend_from_slice(&0u32.to_le_bytes());
        item.push(otb_attribute::SERVER_ID);
        item.extend_from_slice(&3u16.to_le_bytes());
        item.extend_from_slice(&[1, 2, 3]);
        assert!(OtbDatabase::parse(&document(3, item)).is_err());
    }
}
