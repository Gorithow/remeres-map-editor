//! Minimap colours, OTMM export and minimap image export.
//!
//! Port of the original `iominimap.cpp` (`IOMinimap`), `Tile::getMiniMapColor`
//! / `Tile::update` colour caching, `colorFromEightBit` (`common.cpp`) and
//! the item-type fields they read: in the protobuf client the sprite's
//! `minimap_color` is `flags.automap.color`, `ground_speed` is
//! `flags.bank.waypoints` and `unpassable` is `flags.unpass`
//! (`ItemDatabase::loadFromProtobuf`); in the legacy client they come from
//! `items.otb` (minimap-colour / speed attributes, unpassable flag).
//!
//! The original only *writes* OTMM; [`MinimapBlocks::parse_otmm`] exists so
//! the export can be verified by roundtrip.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;

use rme_core::{Map, Position, Tile};

use crate::{otb_flag, Appearances, Error, ItemDatabase, OtbDatabase, Result};

/// `MMBLOCK_SIZE`: OTMM blocks are 64x64 tiles.
pub const BLOCK_SIZE: i32 = 64;
/// `OTMM_SIGNATURE` ("OTMM" little-endian).
pub const OTMM_SIGNATURE: u32 = 0x4D4D_544F;
pub const OTMM_VERSION: u16 = 1;
/// `INVALID_MINIMAP_COLOR`: the colour of a never-seen OTMM tile.
pub const INVALID_MINIMAP_COLOR: u8 = 0xFF;
/// `rme::MapGroundLayer`.
pub const GROUND_FLOOR: i32 = 7;

/// `MinimapTileFlags`.
pub mod tile_flags {
    pub const WAS_SEEN: u8 = 1;
    pub const NOT_PATHABLE: u8 = 2;
    pub const NOT_WALKABLE: u8 = 4;
}

/// `MinimapExportMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MinimapExportMode {
    AllFloors,
    GroundFloor,
    SpecificFloor(i32),
    SelectedArea,
}

impl MinimapExportMode {
    /// Floor filter from `IOMinimap::saveMinimap`: `None` = every floor.
    /// An out-of-range specific floor falls back to the ground floor.
    pub fn floor(self) -> Option<i32> {
        match self {
            Self::AllFloors | Self::SelectedArea => None,
            Self::GroundFloor => Some(GROUND_FLOOR),
            Self::SpecificFloor(floor) if (0..=15).contains(&floor) => Some(floor),
            Self::SpecificFloor(_) => Some(GROUND_FLOOR),
        }
    }
}

/// `MinimapExportFormat` (the Export Minimap dialog's format choice).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MinimapExportFormat {
    Otmm,
    Png,
    Bmp,
}

impl MinimapExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Otmm => "otmm",
            Self::Png => "png",
            Self::Bmp => "bmp",
        }
    }
}

/// The item-type fields the minimap reads (`GameSprite::minimap_color`,
/// `GameSprite::ground_speed`, `ItemType::unpassable`,
/// `ItemType::blockPathfinder` — the last for Cyclopedia navigation
/// chunks, `Item::isAvoidable`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MinimapItemInfo {
    pub color: u8,
    pub unpassable: bool,
    pub ground_speed: u16,
    pub block_pathfinder: bool,
}

/// Item id -> minimap fields. Ids are the ids stored on map tiles, the
/// same convention the GUI sprite renderer uses for `appearances.dat`
/// object ids.
#[derive(Debug, Clone, Default)]
pub struct MinimapDatabase {
    items: HashMap<u16, MinimapItemInfo>,
}

impl MinimapDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, id: u16, info: MinimapItemInfo) {
        self.items.insert(id, info);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn info(&self, id: u16) -> MinimapItemInfo {
        self.items.get(&id).copied().unwrap_or_default()
    }

    /// Protobuf client (`loadFromProtobuf`): automap colour, bank
    /// waypoints as ground speed, `unpass` as unpassable. The original
    /// stores colour/speed in `uint16_t` sprite fields and returns the
    /// colour as `uint8_t`, so both truncate the same way here.
    pub fn from_appearances(appearances: &Appearances) -> Self {
        let mut database = Self::new();
        database.overlay_appearances(appearances);
        database
    }

    pub fn overlay_appearances(&mut self, appearances: &Appearances) {
        for object in &appearances.objects {
            let Ok(id) = u16::try_from(object.id) else {
                continue;
            };
            let flags = object.flags.as_ref();
            self.insert(
                id,
                MinimapItemInfo {
                    color: flags.and_then(|flags| flags.automap_color).unwrap_or(0) as u16 as u8,
                    unpassable: flags.is_some_and(|flags| flags.unpass),
                    ground_speed: flags
                        .and_then(|flags| flags.bank_waypoints)
                        .unwrap_or(0)
                        .min(u32::from(u16::MAX)) as u16,
                    block_pathfinder: flags.is_some_and(|flags| flags.avoid),
                },
            );
        }
    }

    /// Legacy client: `items.otb` server ids with the minimap-colour and
    /// speed attributes and the unpassable flag.
    pub fn from_otb(otb: &OtbDatabase) -> Self {
        let mut database = Self::new();
        database.overlay_otb(otb);
        database
    }

    pub fn overlay_otb(&mut self, otb: &OtbDatabase) {
        for item in &otb.items {
            let Some(id) = item.server_id() else {
                continue;
            };
            self.insert(
                id,
                MinimapItemInfo {
                    color: item.minimap_color().unwrap_or(0) as u8,
                    unpassable: item.has_flag(otb_flag::UNPASSABLE),
                    ground_speed: item.ground_speed().unwrap_or(0),
                    block_pathfinder: item.has_flag(otb_flag::BLOCK_PATHFINDER),
                },
            );
        }
    }

    /// The merged item database the GUI holds (appearances or OTB
    /// base, items.xml overlay): the same fields the original reads
    /// off `ItemType`/`GameSprite`.
    pub fn from_item_database(items: &ItemDatabase) -> Self {
        let mut database = Self::new();
        for item in items.iter() {
            database.insert(
                item.id,
                MinimapItemInfo {
                    color: item.minimap_color as u8,
                    unpassable: item.unpassable,
                    ground_speed: item.ground_speed,
                    block_pathfinder: item.block_pathfinder,
                },
            );
        }
        database
    }

    /// `Tile::getMiniMapColor` with the `Tile::update` cache filled:
    /// ground first, then items in order, the last non-zero colour wins.
    /// (The uncached fallback scans items in reverse, then ground, which
    /// agrees whenever the cache is current.)
    pub fn tile_color(&self, tile: &Tile) -> u8 {
        let mut color = 0;
        if let Some(ground) = &tile.ground {
            let ground_color = self.info(ground.id).color;
            if ground_color != 0 {
                color = ground_color;
            }
        }
        for item in &tile.items {
            let item_color = self.info(item.id).color;
            if item_color != 0 {
                color = item_color;
            }
        }
        color
    }

    /// `Tile::isBlocking` (`TILESTATE_BLOCKING`): any unpassable ground
    /// or item. A tile with neither ground nor items is blocking too
    /// (`Tile::finalizeLoadedState` / `Tile::update`).
    pub fn tile_blocking(&self, tile: &Tile) -> bool {
        if tile.ground.is_none() && tile.items.is_empty() {
            return true;
        }
        tile.ground
            .iter()
            .chain(tile.items.iter())
            .any(|item| self.info(item.id).unpassable)
    }

    /// `Tile::getGroundSpeed`: the ground item's speed, 0 without ground.
    /// (The original also returns 0 for meta-item grounds; meta items
    /// are a materials concept the item database here does not carry.)
    pub fn ground_speed(&self, tile: &Tile) -> u16 {
        tile.ground
            .as_ref()
            .map_or(0, |ground| self.info(ground.id).ground_speed)
    }
}

/// `colorFromEightBit` (`common.cpp`): the 6x6x6 colour cube the minimap
/// window paints with; 0 and anything from 216 up are black.
pub fn color_to_rgb(color: u8) -> [u8; 3] {
    if color == 0 || color >= 216 {
        return [0, 0, 0];
    }
    rgb_cube(color)
}

/// The unguarded cube formula `IOMinimap::exportMinimap` /
/// `exportSelection` write into image pixels (no 216 guard there);
/// also `mapColorToRgb` in `iomap_otbm.cpp` (Cyclopedia minimap
/// chunks), which likewise has no 0/216 guard.
pub(crate) fn rgb_cube(color: u8) -> [u8; 3] {
    let color = i32::from(color);
    [
        ((color / 36) % 6 * 51) as u8,
        ((color / 6) % 6 * 51) as u8,
        (color % 6 * 51) as u8,
    ]
}

/// One OTMM tile (`MinimapTile`, packed flags/color/speed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinimapTile {
    pub flags: u8,
    pub color: u8,
    pub speed: u8,
}

impl Default for MinimapTile {
    fn default() -> Self {
        Self {
            flags: 0,
            color: INVALID_MINIMAP_COLOR,
            speed: 10,
        }
    }
}

/// One 64x64 OTMM block (`MinimapBlock`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinimapBlock {
    tiles: Box<[MinimapTile; (BLOCK_SIZE * BLOCK_SIZE) as usize]>,
}

impl Default for MinimapBlock {
    fn default() -> Self {
        Self {
            tiles: Box::new([MinimapTile::default(); (BLOCK_SIZE * BLOCK_SIZE) as usize]),
        }
    }
}

impl MinimapBlock {
    fn index(x: i32, y: i32) -> usize {
        ((y % BLOCK_SIZE) * BLOCK_SIZE + (x % BLOCK_SIZE)) as usize
    }

    pub fn tile(&self, x: i32, y: i32) -> MinimapTile {
        self.tiles[Self::index(x, y)]
    }

    pub fn update_tile(&mut self, x: i32, y: i32, tile: MinimapTile) {
        self.tiles[Self::index(x, y)] = tile;
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.tiles.len() * 3);
        for tile in self.tiles.iter() {
            bytes.extend_from_slice(&[tile.flags, tile.color, tile.speed]);
        }
        bytes
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != (BLOCK_SIZE * BLOCK_SIZE * 3) as usize {
            return Err(Error::Invalid("OTMM block size"));
        }
        let mut block = Self::default();
        for (index, chunk) in bytes.chunks_exact(3).enumerate() {
            block.tiles[index] = MinimapTile {
                flags: chunk[0],
                color: chunk[1],
                speed: chunk[2],
            };
        }
        Ok(block)
    }
}

/// All OTMM blocks of a map, per floor (`IOMinimap::m_blocks`). Block
/// keys are the original block index `(y/64) * 1024 + (x/64)`; a
/// `BTreeMap` keeps the written order deterministic where the original
/// iterates an unordered map.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MinimapBlocks {
    pub floors: [BTreeMap<u32, MinimapBlock>; 16],
}

impl MinimapBlocks {
    fn block_index(position: Position) -> u32 {
        ((position.y / BLOCK_SIZE) * (65536 / BLOCK_SIZE) + (position.x / BLOCK_SIZE)) as u32
    }

    /// `IOMinimap::readBlocks`. `selection` is only consulted in
    /// `SelectedArea` mode; without one that mode reads nothing, as the
    /// original returns early when there is no selection.
    pub fn build(
        map: &Map,
        database: &MinimapDatabase,
        mode: MinimapExportMode,
        selection: Option<&HashSet<Position>>,
    ) -> Self {
        Self::build_with_progress(map, database, mode, selection, &mut |_| {})
    }

    /// `readBlocks` with the load-bar updates (`updateLoadbar`): every
    /// iterated map tile counts (empty ones too), and every 8192nd
    /// reports `int(iterated / map.size() * 90)`, so the bar tops out
    /// at 90 while blocks are read.
    pub fn build_with_progress(
        map: &Map,
        database: &MinimapDatabase,
        mode: MinimapExportMode,
        selection: Option<&HashSet<Position>>,
        progress: &mut dyn FnMut(i32),
    ) -> Self {
        let mut blocks = Self::default();
        if mode == MinimapExportMode::SelectedArea && selection.is_none() {
            return blocks;
        }
        let floor = mode.floor();
        let mut tiles_iterated = 0usize;
        for (position, tile) in &map.tiles {
            tiles_iterated += 1;
            if tiles_iterated % 8192 == 0 {
                progress((tiles_iterated as f64 / map.tiles.len() as f64 * 90.0) as i32);
            }
            if tile.ground.is_none() && tile.items.is_empty() {
                continue;
            }
            // The original's positions are uint16 x/y on floors 0..=15;
            // anything outside cannot be represented in a block (and a
            // negative coordinate would index the block negatively).
            if !(0..=15).contains(&position.z)
                || !(0..=65535).contains(&position.x)
                || !(0..=65535).contains(&position.y)
            {
                continue;
            }
            if mode == MinimapExportMode::SelectedArea {
                if !selection.is_some_and(|selection| selection.contains(position)) {
                    continue;
                }
            } else if floor.is_some_and(|floor| position.z != floor) {
                continue;
            }
            let mut flags = tile_flags::WAS_SEEN;
            if database.tile_blocking(tile) {
                flags |= tile_flags::NOT_WALKABLE;
            }
            // ceil(groundSpeed / 10), capped at 0xFF.
            let speed = u32::from(database.ground_speed(tile)).div_ceil(10);
            let minimap_tile = MinimapTile {
                flags,
                color: database.tile_color(tile),
                speed: speed.min(0xFF) as u8,
            };
            let index = Self::block_index(*position);
            blocks.floors[position.z as usize]
                .entry(index)
                .or_default()
                .update_tile(position.x, position.y, minimap_tile);
        }
        blocks
    }

    pub fn block_count(&self) -> usize {
        self.floors.iter().map(BTreeMap::len).sum()
    }

    /// Tiles marked seen across all blocks.
    pub fn seen_tiles(&self) -> usize {
        self.floors
            .iter()
            .flat_map(BTreeMap::values)
            .flat_map(|block| block.tiles.iter())
            .filter(|tile| tile.flags & tile_flags::WAS_SEEN != 0)
            .count()
    }

    /// `IOMinimap::saveOtmm`: header, then per floor each block as
    /// x/y/z + zlib-compressed (level 3) packed tiles, terminated by
    /// the invalid position 65535/65535/255. All integers little-endian
    /// (`FileWriteHandle` writes native order on the supported targets).
    pub fn to_otmm(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&OTMM_SIGNATURE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // data start, patched below
        out.extend_from_slice(&OTMM_VERSION.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // flags
        let description = b"OTMM 1.0";
        out.extend_from_slice(&(description.len() as u16).to_le_bytes());
        out.extend_from_slice(description);
        let start = out.len() as u16;
        out[4..6].copy_from_slice(&start.to_le_bytes());

        for (z, floor) in self.floors.iter().enumerate() {
            for (index, block) in floor {
                let x = ((index % (65536 / BLOCK_SIZE as u32)) * BLOCK_SIZE as u32) as u16;
                let y = ((index / (65536 / BLOCK_SIZE as u32)) * BLOCK_SIZE as u32) as u16;
                out.extend_from_slice(&x.to_le_bytes());
                out.extend_from_slice(&y.to_le_bytes());
                out.push(z as u8);
                let compressed = zlib_compress(&block.to_bytes(), 3);
                out.extend_from_slice(&(compressed.len() as u16).to_le_bytes());
                out.extend_from_slice(&compressed);
            }
        }
        out.extend_from_slice(&65535u16.to_le_bytes());
        out.extend_from_slice(&65535u16.to_le_bytes());
        out.push(255);
        out
    }

    /// Read back what [`Self::to_otmm`] wrote (the original has no OTMM
    /// reader; this is for verification and future import).
    pub fn parse_otmm(bytes: &[u8]) -> Result<Self> {
        let mut cursor = Cursor::new(bytes);
        if cursor.u32()? != OTMM_SIGNATURE {
            return Err(Error::Invalid("OTMM signature"));
        }
        let start = usize::from(cursor.u16()?);
        if cursor.u16()? != OTMM_VERSION {
            return Err(Error::Invalid("OTMM version"));
        }
        let _flags = cursor.u32()?;
        if start > bytes.len() {
            return Err(Error::Invalid("OTMM data start"));
        }
        cursor.seek(start);
        let mut blocks = Self::default();
        loop {
            let x = cursor.u16()?;
            let y = cursor.u16()?;
            let z = cursor.u8()?;
            if x == 65535 && y == 65535 && z == 255 {
                break;
            }
            if z > 15 {
                return Err(Error::Invalid("OTMM floor"));
            }
            let len = usize::from(cursor.u16()?);
            let compressed = cursor.bytes(len)?;
            let raw = zlib_decompress(compressed)?;
            let block = MinimapBlock::from_bytes(&raw)?;
            let index = Self::block_index(Position::new(i32::from(x), i32::from(y), i32::from(z)));
            blocks.floors[z as usize].insert(index, block);
        }
        Ok(blocks)
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn seek(&mut self, offset: usize) {
        self.offset = offset;
    }

    fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .offset
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(Error::Invalid("OTMM truncated"))?;
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        let bytes = self.bytes(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32> {
        let bytes = self.bytes(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

fn zlib_compress(data: &[u8], level: u32) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(level));
    // Writing to a Vec cannot fail.
    let _ = encoder.write_all(data);
    encoder.finish().unwrap_or_default()
}

fn zlib_decompress(data: &[u8]) -> Result<Vec<u8>> {
    let mut decoder = flate2::read::ZlibDecoder::new(data);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|_| Error::Invalid("OTMM zlib stream"))?;
    Ok(out)
}

/// One exported minimap image (`IOMinimap::saveImage` output file):
/// row-major RGB, black where no tile contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MinimapImage {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl MinimapImage {
    fn new(name: String, width: u32, height: u32) -> Self {
        Self {
            name,
            width,
            height,
            rgb: vec![0; (width * height * 3) as usize],
        }
    }

    fn set(&mut self, x: u32, y: u32, color: u8) {
        let index = ((y * self.width + x) * 3) as usize;
        self.rgb[index..index + 3].copy_from_slice(&rgb_cube(color));
    }

    /// 24-bit BMP (bottom-up BGR), the `wxBITMAP_TYPE_BMP` output.
    pub fn to_bmp(&self) -> Vec<u8> {
        let row = (self.width * 3).div_ceil(4) * 4;
        let data_size = row * self.height;
        let mut out = Vec::with_capacity(54 + data_size as usize);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + data_size).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(self.width as i32).to_le_bytes());
        out.extend_from_slice(&(self.height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&data_size.to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        for y in (0..self.height).rev() {
            let start = (y * self.width * 3) as usize;
            for x in 0..self.width as usize {
                let pixel = &self.rgb[start + x * 3..start + x * 3 + 3];
                out.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
            out.resize(out.len() + (row - self.width * 3) as usize, 0);
        }
        out
    }

    /// 8-bit RGB PNG, the `wxBITMAP_TYPE_PNG` output.
    pub fn to_png(&self) -> Vec<u8> {
        rgb_png(self.width, self.height, &self.rgb)
    }
}

/// 8-bit RGB PNG (`wxBITMAP_TYPE_PNG`) from packed RGB rows;
/// shared with the sprite-sheet/sprite PNG saves.
pub(crate) fn rgb_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(((width * 3 + 1) * height) as usize);
    for y in 0..height {
        raw.push(0); // filter: none
        let start = (y * width * 3) as usize;
        raw.extend_from_slice(&rgb[start..start + (width * 3) as usize]);
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib_compress(&raw, 6));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// `IOMinimap::exportMinimap` / `exportSelection`: the images the
/// original would write, with their file names (`extension` without the
/// dot, e.g. `"png"`). Empty images are skipped, as in the original.
pub fn export_images(
    map: &Map,
    database: &MinimapDatabase,
    mode: MinimapExportMode,
    image_size: u32,
    selection: Option<&HashSet<Position>>,
    name: &str,
    extension: &str,
) -> Result<Vec<MinimapImage>> {
    export_images_with_progress(
        map,
        database,
        mode,
        image_size,
        selection,
        name,
        extension,
        &mut |_| {},
    )
}

/// [`export_images`] with the load-bar updates (`updateLoadbar`).
/// Tiled export counts only contributing tiles against every map
/// tile (`int(processed / map.size() * 100)`, reported when the
/// percent rises, so it can stop short of 100); selection export
/// counts iterated selected tiles (empty ones too, per floor)
/// against the whole selection, every 8192nd, scaled to 90.
#[allow(clippy::too_many_arguments)]
pub fn export_images_with_progress(
    map: &Map,
    database: &MinimapDatabase,
    mode: MinimapExportMode,
    image_size: u32,
    selection: Option<&HashSet<Position>>,
    name: &str,
    extension: &str,
    progress: &mut dyn FnMut(i32),
) -> Result<Vec<MinimapImage>> {
    if mode == MinimapExportMode::SelectedArea {
        return export_selection(map, database, selection, name, extension, progress);
    }
    let mut images = Vec::new();
    if map.tiles.is_empty() || image_size == 0 {
        return Ok(images);
    }
    // Bounds span every non-empty tile on any floor, as in the original.
    let (mut max_x, mut max_y) = (0i32, 0i32);
    for (position, tile) in &map.tiles {
        if tile.ground.is_none() && tile.items.is_empty() {
            continue;
        }
        max_x = max_x.max(position.x);
        max_y = max_y.max(position.y);
    }
    let size = image_size as i32;
    let floor = mode.floor();
    // Bucket tiles into their image instead of scanning every pixel of
    // every image tile (the original scans, but its tile lookup is a
    // hash map and the map extent can be 65000x65000). Images are
    // created only for buckets with a contributing tile, which is the
    // original's skip-empty rule; order stays z, then h, then w.
    let mut buckets: BTreeMap<(i32, i32, i32), MinimapImage> = BTreeMap::new();
    let mut processed_tiles = 0usize;
    let mut last_shown_progress = -1i32;
    for (position, tile) in &map.tiles {
        if tile.ground.is_none() && tile.items.is_empty() {
            continue;
        }
        // The original scans floors min_z..=max_z within 0..=15 and
        // x/y from 0, so tiles outside that never contribute (nor
        // count as processed).
        if !(0..=15).contains(&position.z) || floor.is_some_and(|floor| position.z != floor) {
            continue;
        }
        if position.x < 0 || position.y < 0 || position.x > max_x || position.y > max_y {
            continue;
        }
        processed_tiles += 1;
        let percent = (processed_tiles as f64 / map.tiles.len() as f64 * 100.0) as i32;
        if percent > last_shown_progress {
            progress(percent);
            last_shown_progress = percent;
        }
        let (w, h) = (position.x / size * size, position.y / size * size);
        let image = buckets.entry((position.z, h, w)).or_insert_with(|| {
            MinimapImage::new(
                format!("Minimap_Color_{w}_{h}_{}.{extension}", position.z),
                image_size,
                image_size,
            )
        });
        image.set(
            (position.x - w) as u32,
            (position.y - h) as u32,
            database.tile_color(tile),
        );
    }
    images.extend(buckets.into_values());
    Ok(images)
}

fn export_selection(
    map: &Map,
    database: &MinimapDatabase,
    selection: Option<&HashSet<Position>>,
    name: &str,
    extension: &str,
    progress: &mut dyn FnMut(i32),
) -> Result<Vec<MinimapImage>> {
    // Every selected tile object, empty ones included: the original
    // bounds skip empty tiles, but its load-bar denominator and
    // iteration count them.
    let selected_all: Vec<Position> = map
        .tiles
        .keys()
        .filter(|position| selection.is_some_and(|selection| selection.contains(position)))
        .copied()
        .collect();
    let selected: Vec<(Position, &Tile)> = map
        .tiles
        .iter()
        .filter(|(position, tile)| {
            selection.is_some_and(|selection| selection.contains(position))
                && (tile.ground.is_some() || !tile.items.is_empty())
        })
        .map(|(position, tile)| (*position, tile))
        .collect();
    if selected.is_empty() {
        return Err(Error::Invalid("minimap selection is empty"));
    }
    let (mut min_x, mut min_y, mut min_z) = (i32::MAX, i32::MAX, i32::MAX);
    let (mut max_x, mut max_y, mut max_z) = (i32::MIN, i32::MIN, i32::MIN);
    for (position, _) in &selected {
        min_x = min_x.min(position.x);
        max_x = max_x.max(position.x);
        min_y = min_y.min(position.y);
        max_y = max_y.max(position.y);
        min_z = min_z.min(position.z);
        max_z = max_z.max(position.z);
    }
    // The original rejects a degenerate (single row/column) selection
    // via numtiles == 0 and anything over 2048px. Differences in i64:
    // selected positions are i32 and the product must not overflow.
    let (span_x, span_y) = (
        i64::from(max_x) - i64::from(min_x),
        i64::from(max_y) - i64::from(min_y),
    );
    if span_x * span_y == 0 {
        return Err(Error::Invalid("minimap selection is degenerate"));
    }
    if span_x + 1 > 2048 || span_y + 1 > 2048 {
        return Err(Error::Invalid("minimap size greater than 2048px"));
    }
    let (width, height) = ((span_x + 1) as u32, (span_y + 1) as u32);
    let mut images = Vec::new();
    let mut tiles_iterated = 0usize;
    for z in min_z..=max_z {
        // Load bar: iterated counts selected tiles on this floor
        // (empty included) against the whole selection, every 8192nd.
        for position in &selected_all {
            if position.z != z {
                continue;
            }
            tiles_iterated += 1;
            if tiles_iterated % 8192 == 0 {
                progress((tiles_iterated as f64 / selected_all.len() as f64 * 90.0) as i32);
            }
        }
        let mut image = MinimapImage::new(format!("{name}-{z}.{extension}"), width, height);
        let mut empty = true;
        for (position, tile) in &selected {
            if position.z != z {
                continue;
            }
            image.set(
                (position.x - min_x) as u32,
                (position.y - min_y) as u32,
                database.tile_color(tile),
            );
            empty = false;
        }
        if !empty {
            images.push(image);
        }
    }
    Ok(images)
}

/// `IOMinimap::saveMinimap`: write the export into `directory`
/// under `name` (OTMM: `<name>.otmm`; images: the
/// `Minimap_Color_<x>_<y>_<z>` tiles, or `<name>-<z>` for a
/// selection) and return the files written, in write order. The
/// original reports success even when an image write fails; here a
/// failed write is an error, and a degenerate/oversized selection
/// errors instead of the original's silent false / popup.
#[allow(clippy::too_many_arguments)]
pub fn save_minimap(
    map: &Map,
    database: &MinimapDatabase,
    mode: MinimapExportMode,
    format: MinimapExportFormat,
    image_size: u32,
    selection: Option<&HashSet<Position>>,
    directory: &std::path::Path,
    name: &str,
) -> Result<Vec<std::path::PathBuf>> {
    save_minimap_with_progress(
        map,
        database,
        mode,
        format,
        image_size,
        selection,
        directory,
        name,
        &mut |_| {},
    )
}

/// [`save_minimap`] with the load-bar updates (`updateLoadbar=true`,
/// as the Export Minimap dialog passes): see
/// [`MinimapBlocks::build_with_progress`] and
/// [`export_images_with_progress`] for the exact percent sequences.
#[allow(clippy::too_many_arguments)]
pub fn save_minimap_with_progress(
    map: &Map,
    database: &MinimapDatabase,
    mode: MinimapExportMode,
    format: MinimapExportFormat,
    image_size: u32,
    selection: Option<&HashSet<Position>>,
    directory: &std::path::Path,
    name: &str,
    progress: &mut dyn FnMut(i32),
) -> Result<Vec<std::path::PathBuf>> {
    if format == MinimapExportFormat::Otmm {
        let blocks = MinimapBlocks::build_with_progress(map, database, mode, selection, progress);
        let path = directory.join(format!("{name}.otmm"));
        std::fs::write(&path, blocks.to_otmm())?;
        return Ok(vec![path]);
    }
    let images = export_images_with_progress(
        map,
        database,
        mode,
        image_size,
        selection,
        name,
        format.extension(),
        progress,
    )?;
    let mut written = Vec::new();
    for image in &images {
        let bytes = if format == MinimapExportFormat::Png {
            image.to_png()
        } else {
            image.to_bmp()
        };
        let path = directory.join(&image.name);
        std::fs::write(&path, bytes)?;
        written.push(path);
    }
    Ok(written)
}

/// The minimap window's visible tile window (`MinimapWindow::OnPaint`):
/// centred on the canvas centre, clamped to the map, one pixel per tile.
/// Returns `(start_x, start_y, end_x, end_y)` inclusive.
pub fn window_bounds(
    center_x: i32,
    center_y: i32,
    window_width: i32,
    window_height: i32,
    map_width: i32,
    map_height: i32,
) -> (i32, i32, i32, i32) {
    let (mut start_x, mut start_y) = (center_x - window_width / 2, center_y - window_height / 2);
    let (mut end_x, mut end_y) = (center_x + window_width / 2, center_y + window_height / 2);
    if start_x < 0 {
        start_x = 0;
        end_x = window_width;
    } else if end_x > map_width {
        start_x = map_width - window_width;
        end_x = map_width;
    }
    if start_y < 0 {
        start_y = 0;
        end_y = window_height;
    } else if end_y > map_height {
        start_y = map_height - window_height;
        end_y = map_height;
    }
    (
        start_x.max(0),
        start_y.max(0),
        end_x.min(map_width),
        end_y.min(map_height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::Item;

    fn database() -> MinimapDatabase {
        let mut database = MinimapDatabase::new();
        database.insert(
            100,
            MinimapItemInfo {
                color: 30,
                unpassable: false,
                ground_speed: 220,
                block_pathfinder: false,
            },
        );
        database.insert(
            101,
            MinimapItemInfo {
                color: 0,
                unpassable: true,
                ground_speed: 0,
                block_pathfinder: true,
            },
        );
        database.insert(
            102,
            MinimapItemInfo {
                color: 215,
                unpassable: false,
                ground_speed: 0,
                block_pathfinder: false,
            },
        );
        database
    }

    fn tile(ground: Option<u16>, items: &[u16]) -> Tile {
        Tile {
            ground: ground.map(Item::new),
            items: items.iter().map(|id| Item::new(*id)).collect(),
            ..Tile::default()
        }
    }

    fn map() -> Map {
        let mut map = Map::default();
        map.tiles
            .insert(Position::new(10, 10, 7), tile(Some(100), &[]));
        map.tiles
            .insert(Position::new(11, 10, 7), tile(Some(100), &[101, 102]));
        map.tiles
            .insert(Position::new(70, 130, 7), tile(Some(101), &[]));
        map.tiles
            .insert(Position::new(10, 10, 6), tile(Some(102), &[]));
        map.tiles.insert(Position::new(12, 10, 7), Tile::default());
        map
    }

    #[test]
    fn tile_color_blocking_and_speed() {
        let database = database();
        // Last non-zero colour wins (ground, then items in order).
        assert_eq!(database.tile_color(&tile(Some(100), &[101])), 30);
        assert_eq!(database.tile_color(&tile(Some(100), &[102])), 215);
        assert_eq!(database.tile_color(&tile(None, &[101])), 0);
        assert!(database.tile_blocking(&tile(Some(100), &[101])));
        assert!(!database.tile_blocking(&tile(Some(100), &[])));
        assert!(database.tile_blocking(&Tile::default()));
        assert_eq!(database.ground_speed(&tile(Some(100), &[])), 220);
        assert_eq!(database.ground_speed(&tile(None, &[100])), 0);
        assert_eq!(color_to_rgb(0), [0, 0, 0]);
        assert_eq!(color_to_rgb(216), [0, 0, 0]);
        assert_eq!(color_to_rgb(215), [255, 255, 255]);
        assert_eq!(color_to_rgb(30), [0, 255, 0]);
    }

    #[test]
    fn otmm_roundtrip_and_modes() {
        let database = database();
        let map = map();
        let blocks = MinimapBlocks::build(&map, &database, MinimapExportMode::AllFloors, None);
        // Floors 6 and 7; floor 7 spans blocks (0,0) and (1,2).
        assert_eq!(blocks.block_count(), 3);
        assert_eq!(blocks.seen_tiles(), 4);
        let block = &blocks.floors[7][&0];
        assert_eq!(
            block.tile(10, 10),
            MinimapTile {
                flags: tile_flags::WAS_SEEN,
                color: 30,
                speed: 22
            }
        );
        assert_eq!(block.tile(11, 10).flags, 1 | tile_flags::NOT_WALKABLE);
        assert_eq!(block.tile(0, 0), MinimapTile::default());

        let bytes = blocks.to_otmm();
        assert_eq!(&bytes[0..4], b"OTMM");
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 22);
        assert_eq!(&bytes[bytes.len() - 5..], &[255, 255, 255, 255, 255]);
        assert_eq!(MinimapBlocks::parse_otmm(&bytes).unwrap(), blocks);

        let ground = MinimapBlocks::build(&map, &database, MinimapExportMode::GroundFloor, None);
        assert_eq!(ground.seen_tiles(), 3);
        let specific =
            MinimapBlocks::build(&map, &database, MinimapExportMode::SpecificFloor(99), None);
        assert_eq!(specific.seen_tiles(), 3);
        let selected = MinimapBlocks::build(&map, &database, MinimapExportMode::SelectedArea, None);
        assert_eq!(selected.seen_tiles(), 0);
        let selection: HashSet<Position> = [Position::new(10, 10, 7)].into();
        let selected = MinimapBlocks::build(
            &map,
            &database,
            MinimapExportMode::SelectedArea,
            Some(&selection),
        );
        assert_eq!(selected.seen_tiles(), 1);
    }

    #[test]
    fn image_export_tiles_and_selection() {
        let database = database();
        let map = map();
        let images = export_images(
            &map,
            &database,
            MinimapExportMode::GroundFloor,
            64,
            None,
            "map",
            "png",
        )
        .unwrap();
        // max 70/130 -> tiles at w 0,64 and h 0,64,128; only non-empty kept.
        let names: Vec<&str> = images.iter().map(|image| image.name.as_str()).collect();
        assert_eq!(
            names,
            ["Minimap_Color_0_0_7.png", "Minimap_Color_64_128_7.png"]
        );
        let first = &images[0];
        let pixel = |x: u32, y: u32| &first.rgb[((y * 64 + x) * 3) as usize..][..3];
        assert_eq!(pixel(10, 10), [0, 255, 0]);
        assert_eq!(pixel(11, 10), [255, 255, 255]);
        assert_eq!(pixel(0, 0), [0, 0, 0]);

        let png = first.to_png();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let bmp = first.to_bmp();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 54 + 64 * 3 * 64);

        let selection: HashSet<Position> = [
            Position::new(10, 10, 7),
            Position::new(11, 10, 7),
            Position::new(70, 130, 7),
        ]
        .into();
        let images = export_images(
            &map,
            &database,
            MinimapExportMode::SelectedArea,
            1024,
            Some(&selection),
            "sel",
            "bmp",
        )
        .unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].name, "sel-7.bmp");
        assert_eq!((images[0].width, images[0].height), (61, 121));
    }

    #[test]
    fn save_minimap_writes_otmm_and_images() {
        let dir = std::env::temp_dir().join(format!("rme-minimap-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let database = database();
        let map = map();
        let written = save_minimap(
            &map,
            &database,
            MinimapExportMode::GroundFloor,
            MinimapExportFormat::Otmm,
            64,
            None,
            &dir,
            "mymap",
        )
        .unwrap();
        assert_eq!(written, [dir.join("mymap.otmm")]);
        let bytes = std::fs::read(&written[0]).unwrap();
        assert_eq!(&bytes[0..4], b"OTMM");
        let written = save_minimap(
            &map,
            &database,
            MinimapExportMode::GroundFloor,
            MinimapExportFormat::Png,
            64,
            None,
            &dir,
            "mymap",
        )
        .unwrap();
        let names: Vec<String> = written
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["Minimap_Color_0_0_7.png", "Minimap_Color_64_128_7.png"]
        );
        assert!(written.iter().all(|path| path.is_file()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn loadbar_progress_sequences_and_position_ranges() {
        let database = database();
        // Tiled export: contributing tiles against every map tile,
        // reported on each rise. The z=20 tile counts in the
        // denominator but never contributes (floors scan 0..=15), and
        // the empty tile likewise, so the bar stops at 66.
        let mut map = map();
        map.tiles
            .insert(Position::new(20, 20, 20), tile(Some(100), &[]));
        let mut percents = Vec::new();
        let images = export_images_with_progress(
            &map,
            &database,
            MinimapExportMode::AllFloors,
            64,
            None,
            "map",
            "png",
            &mut |percent| percents.push(percent),
        )
        .unwrap();
        assert_eq!(percents, [16, 33, 50, 66]);
        assert!(images.iter().all(|image| !image.name.ends_with("_20.png")));

        // OTMM readBlocks: every iterated tile counts (empty too),
        // every 8192nd reports iterated/map.size()*90.
        let mut big = Map::default();
        for index in 0..16384 {
            big.tiles
                .insert(Position::new(index % 128, index / 128, 7), Tile::default());
        }
        let mut percents = Vec::new();
        let blocks = MinimapBlocks::build_with_progress(
            &big,
            &database,
            MinimapExportMode::AllFloors,
            None,
            &mut |percent| percents.push(percent),
        );
        assert_eq!(percents, [45, 90]);
        assert_eq!(blocks.seen_tiles(), 0);
        // SelectedArea without a selection returns before iterating.
        let mut percents = Vec::new();
        MinimapBlocks::build_with_progress(
            &big,
            &database,
            MinimapExportMode::SelectedArea,
            None,
            &mut |percent| percents.push(percent),
        );
        assert!(percents.is_empty());

        // Out-of-uint16 positions cannot enter an OTMM block.
        let mut ranged = Map::default();
        ranged
            .tiles
            .insert(Position::new(-1, 10, 7), tile(Some(100), &[]));
        ranged
            .tiles
            .insert(Position::new(70000, 10, 7), tile(Some(100), &[]));
        ranged
            .tiles
            .insert(Position::new(10, 10, 7), tile(Some(100), &[]));
        let blocks = MinimapBlocks::build(&ranged, &database, MinimapExportMode::AllFloors, None);
        assert_eq!(blocks.seen_tiles(), 1);

        // Selection export: the denominator is every selected tile
        // object, empty ones included (8192 iterated of 8193 selected
        // reports 89, not 90).
        let mut selected_map = Map::default();
        let mut selection = HashSet::new();
        for index in 0..8192 {
            let position = Position::new(index % 128, index / 128, 7);
            selected_map.tiles.insert(position, tile(Some(100), &[]));
            selection.insert(position);
        }
        let empty_position = Position::new(500, 500, 7);
        selected_map.tiles.insert(empty_position, Tile::default());
        selection.insert(empty_position);
        let mut percents = Vec::new();
        let images = export_images_with_progress(
            &selected_map,
            &database,
            MinimapExportMode::SelectedArea,
            1024,
            Some(&selection),
            "sel",
            "png",
            &mut |percent| percents.push(percent),
        )
        .unwrap();
        assert_eq!(percents, [89]);
        assert_eq!(images.len(), 1);
        assert_eq!((images[0].width, images[0].height), (128, 64));
    }

    #[test]
    fn window_bounds_clamp() {
        assert_eq!(
            window_bounds(1000, 1000, 205, 130, 2048, 2048),
            (898, 935, 1102, 1065)
        );
        assert_eq!(
            window_bounds(10, 10, 205, 130, 2048, 2048),
            (0, 0, 205, 130)
        );
        assert_eq!(
            window_bounds(2040, 2040, 205, 130, 2048, 2048),
            (1843, 1918, 2048, 2048)
        );
    }
}
