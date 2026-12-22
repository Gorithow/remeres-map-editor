//! Cyclopedia `mapdata` core: floor/chunk planning, minimap and
//! navigation chunk rasters, chunk resampling and the `mapdata`
//! protobuf codec, ported from the `Cyclopedia*` helpers and
//! `IOMapOTBM::serializeCyclopediaMapData` in `iomap_otbm.cpp`
//! (schema: `source/protobuf/mapdata.proto`).
//!
//! Satellite rendering is in [`crate::satellite`]; not here yet: the template
//! merge/restore around `saveCyclopediaMapData`. Asset encoding
//! (BMP V4 + CIP LZMA wrapper) is here; note the filename hash is
//! the SHA-256 of the *uncompressed BMP* bytes
//! (`encodeCyclopediaAssetBytes` hashes `bmpBytes`, not the LZMA
//! payload), so asset names are encoder-independent.
//!
//! Wire format is proto2 like [`crate::static_data`]: optional
//! fields are serialized even when zero/empty, in field-number
//! order, and unknown fields are kept verbatim at every message
//! level. `AreaData.subarea` has no `[packed = true]`, so it is
//! written one tag per value; decoding also accepts the packed
//! form (re-encoding then normalizes it to unpacked).
//!
//! Alpha note: `buildCyclopediaMinimapChunk` creates its image
//! with `wxImage::Create(width, height, true)`, whose bool is
//! `clear`, not alpha (alpha is added elsewhere via `InitAlpha()`
//! after `Create(..., false)`), and the navigation chunk uses
//! `Create(..., false)`. Neither raster has an alpha channel;
//! the BMP encoder writes 255 where alpha is absent, so this is
//! byte-equivalent downstream. [`resample_chunk`] still carries
//! alpha through when the source has one (the satellite path).

use std::collections::HashSet;

use rme_core::{Map, Position, Tile, MAP_MAX_HEIGHT, MAP_MAX_WIDTH};

use crate::minimap::{rgb_cube, MinimapDatabase, GROUND_FLOOR};
use crate::static_data::{
    read_fields, read_varint, take_field, write_bool_field, write_bytes_field, write_tag,
    write_u32_field, write_varint, Field, ProtoString, WireValue,
};
use crate::Result;

/// `CyclopediaMinFloor`.
pub const MIN_FLOOR: i32 = 0;
/// `CyclopediaMaxFloor` (`rme::MapMaxLayer`).
pub const MAX_FLOOR: i32 = 15;
/// `CyclopediaFloorCount`.
pub const FLOOR_COUNT: usize = (MAX_FLOOR - MIN_FLOOR + 1) as usize;
/// `CyclopediaChunkSizes`.
pub const CHUNK_SIZES: [i32; 3] = [1024, 512, 256];
/// `CyclopediaMinimapSeaColor{R,G,B}` (`fillCyclopediaSea`).
pub const SEA_COLOR: [u8; 3] = [51, 102, 153];
/// `CyclopediaMinPixelsPerSquare`.
pub const MIN_PIXELS_PER_SQUARE: f64 = 0.5;

/// `AreaData.AreaType` raw values.
pub mod area_type {
    pub const UNDEFINED: i32 = 0;
    pub const AREA: i32 = 1;
    pub const SUBAREA: i32 = 2;
}

/// `MapAssets.AssetsType` raw values.
pub mod asset_type {
    pub const SUBAREA: i32 = 0;
    pub const SATELLITE: i32 = 1;
    pub const MINIMAP: i32 = 2;
}

/// `CyclopediaAssetLayerConfig`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AssetLayerConfig {
    pub minimap: bool,
    pub scale: f64,
    pub chunk_size: i32,
    pub pixels_per_square: f64,
    pub navigation: bool,
}

/// `CyclopediaMinimapLayers`.
pub const MINIMAP_LAYERS: [AssetLayerConfig; 3] = [
    AssetLayerConfig {
        minimap: true,
        scale: 1.0 / 64.0,
        chunk_size: 1024,
        pixels_per_square: 0.5,
        navigation: false,
    },
    AssetLayerConfig {
        minimap: true,
        scale: 1.0 / 32.0,
        chunk_size: 512,
        pixels_per_square: 1.0,
        navigation: false,
    },
    AssetLayerConfig {
        minimap: true,
        scale: 1.0 / 16.0,
        chunk_size: 256,
        pixels_per_square: 2.0,
        navigation: false,
    },
];

/// `CyclopediaSatelliteLayers` (rendering not ported yet).
pub const SATELLITE_LAYERS: [AssetLayerConfig; 3] = [
    AssetLayerConfig {
        minimap: false,
        scale: 1.0 / 64.0,
        chunk_size: 1024,
        pixels_per_square: 0.5,
        navigation: false,
    },
    AssetLayerConfig {
        minimap: false,
        scale: 1.0 / 32.0,
        chunk_size: 512,
        pixels_per_square: 1.0,
        navigation: false,
    },
    AssetLayerConfig {
        minimap: false,
        scale: 1.0 / 16.0,
        chunk_size: 256,
        pixels_per_square: 2.0,
        navigation: false,
    },
];

/// `CyclopediaNavigationLayer`.
pub const NAVIGATION_LAYER: AssetLayerConfig = AssetLayerConfig {
    minimap: true,
    scale: 1.0 / 32.0,
    chunk_size: 512,
    pixels_per_square: 1.0,
    navigation: true,
};

/// `CyclopediaChunkArea`: a chunk's tile rectangle on one floor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChunkArea {
    pub floor: i32,
    pub start_x: i32,
    pub start_y: i32,
    pub width: i32,
    pub height: i32,
}

/// `buildCyclopediaAssetFilename`. `asset_x`/`asset_y` are the
/// chunk's world start; the name carries `start / 32` (truncating,
/// clamped at 0). `hash_hex` is the SHA-256 of the uncompressed
/// BMP bytes (see [`EncodedAsset`]).
pub fn asset_filename(
    minimap: bool,
    scale: f64,
    asset_x: i32,
    asset_y: i32,
    floor: i32,
    hash_hex: &str,
    navigation: bool,
) -> String {
    // llround: half away from zero, like f64::round.
    let scale_prefix = ((1.0 / scale.max(0.000001)).round() as i64).max(1);
    let chunk_x = (asset_x / 32).max(0);
    let chunk_y = (asset_y / 32).max(0);
    let prefix = if navigation {
        "navigation-"
    } else if minimap {
        "minimap-"
    } else {
        "satellite-"
    };
    format!("{prefix}{scale_prefix:02}-{chunk_x:04}-{chunk_y:04}-{floor:02}-{hash_hex}.bmp.lzma")
}

/// `getCyclopediaAssetOrigin`: CIP origins use ground-floor
/// projection (`start + (7 - floor)`); both coordinates must land
/// in `0..=65535`.
pub fn asset_origin(area: &ChunkArea) -> Option<(u32, u32)> {
    let floor_offset = i64::from(GROUND_FLOOR - area.floor);
    let projected_x = i64::from(area.start_x) + floor_offset;
    let projected_y = i64::from(area.start_y) + floor_offset;
    if !(0..=65535).contains(&projected_x) || !(0..=65535).contains(&projected_y) {
        return None;
    }
    Some((projected_x as u32, projected_y as u32))
}

/// `hasCyclopediaTileData`.
pub(crate) fn has_tile_data(tile: &Tile) -> bool {
    tile.ground.is_some() || !tile.items.is_empty()
}

/// `isValidMapTilePosition`. Note this is *not*
/// `Position::is_valid`: `(0, 0, 0)` is valid here.
pub(crate) fn is_valid_tile_position(position: Position) -> bool {
    (0..=MAP_MAX_WIDTH).contains(&position.x)
        && (0..=MAP_MAX_HEIGHT).contains(&position.y)
        && (MIN_FLOOR..=MAX_FLOOR).contains(&position.z)
}

/// `CyclopediaFloorBounds` for a floor with data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorBounds {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

/// `CyclopediaFloorPlan`: per-floor bounds plus the chunk starts
/// that contain data, per [`CHUNK_SIZES`] index. Chunk starts are
/// relative to the floor bounds' min corner, not world-aligned,
/// and sorted by `(y, x)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FloorPlan {
    pub bounds: Option<FloorBounds>,
    pub chunk_starts: [Vec<(i32, i32)>; 3],
}

/// `collectCyclopediaFloorPlans`: plans for all 16 floors plus the
/// overall `(min_x, min_y, max_x, max_y)` over floors with data.
/// Only tiles with a ground or items count; `None` when no floor
/// has data. Like the original, x/y validity is not checked here
/// (only the floor range), so out-of-range tiles still widen the
/// bounds even though chunk rasters later skip them.
pub fn collect_floor_plans(map: &Map) -> Option<([FloorPlan; FLOOR_COUNT], i32, i32, i32, i32)> {
    let mut plans: [FloorPlan; FLOOR_COUNT] = Default::default();
    for (position, tile) in &map.tiles {
        if !(MIN_FLOOR..=MAX_FLOOR).contains(&position.z) || !has_tile_data(tile) {
            continue;
        }
        let bounds = plans[(position.z - MIN_FLOOR) as usize]
            .bounds
            .get_or_insert(FloorBounds {
                min_x: position.x,
                min_y: position.y,
                max_x: position.x,
                max_y: position.y,
            });
        bounds.min_x = bounds.min_x.min(position.x);
        bounds.min_y = bounds.min_y.min(position.y);
        bounds.max_x = bounds.max_x.max(position.x);
        bounds.max_y = bounds.max_y.max(position.y);
    }

    let mut overall: Option<FloorBounds> = None;
    for plan in &plans {
        if let Some(bounds) = plan.bounds {
            let overall = overall.get_or_insert(bounds);
            overall.min_x = overall.min_x.min(bounds.min_x);
            overall.min_y = overall.min_y.min(bounds.min_y);
            overall.max_x = overall.max_x.max(bounds.max_x);
            overall.max_y = overall.max_y.max(bounds.max_y);
        }
    }
    let overall = overall?;

    let mut seen: [[HashSet<(i32, i32)>; 3]; FLOOR_COUNT] = Default::default();
    for (position, tile) in &map.tiles {
        if !(MIN_FLOOR..=MAX_FLOOR).contains(&position.z) || !has_tile_data(tile) {
            continue;
        }
        let floor_index = (position.z - MIN_FLOOR) as usize;
        let bounds = plans[floor_index].bounds.expect("floor has data");
        for (size_index, chunk_size) in CHUNK_SIZES.iter().enumerate() {
            seen[floor_index][size_index].insert((
                (position.x - bounds.min_x) / chunk_size,
                (position.y - bounds.min_y) / chunk_size,
            ));
        }
    }
    for (floor_index, plan) in plans.iter_mut().enumerate() {
        let Some(bounds) = plan.bounds else {
            continue;
        };
        for (size_index, chunk_size) in CHUNK_SIZES.iter().enumerate() {
            let mut starts: Vec<(i32, i32)> = seen[floor_index][size_index]
                .iter()
                .map(|(index_x, index_y)| {
                    (
                        bounds.min_x + index_x * chunk_size,
                        bounds.min_y + index_y * chunk_size,
                    )
                })
                .collect();
            starts.sort_by_key(|(x, y)| (*y, *x));
            plan.chunk_starts[size_index] = starts;
        }
    }

    Some((
        plans,
        overall.min_x,
        overall.min_y,
        overall.max_x,
        overall.max_y,
    ))
}

/// One render job (`CyclopediaRenderJob` in
/// `serializeCyclopediaMapData`): a [`MINIMAP_LAYERS`] index and
/// its chunk area (the satellite layer with the same index and,
/// for the 512 layer, the navigation layer share the area).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkJob {
    pub layer_index: usize,
    pub area: ChunkArea,
}

/// `getCyclopediaChunkSizeIndex`.
fn chunk_size_index(chunk_size: i32) -> Option<usize> {
    CHUNK_SIZES.iter().position(|size| *size == chunk_size)
}

/// The job list `serializeCyclopediaMapData` builds: floor, then
/// layer, then chunk starts in plan order; width/height clipped
/// to the floor bounds' max corner, non-positive chunks skipped.
/// Origin validation is the caller's ([`asset_origin`]), as the
/// original aborts the whole export on the first bad origin.
pub fn chunk_jobs(plans: &[FloorPlan; FLOOR_COUNT]) -> Vec<ChunkJob> {
    let mut jobs = Vec::new();
    for (floor_index, plan) in plans.iter().enumerate() {
        let Some(bounds) = plan.bounds else {
            continue;
        };
        let floor = MIN_FLOOR + floor_index as i32;
        for (layer_index, config) in MINIMAP_LAYERS.iter().enumerate() {
            let Some(size_index) = chunk_size_index(config.chunk_size) else {
                continue;
            };
            for (chunk_start_x, chunk_start_y) in &plan.chunk_starts[size_index] {
                let width = config.chunk_size.min(bounds.max_x - chunk_start_x + 1);
                let height = config.chunk_size.min(bounds.max_y - chunk_start_y + 1);
                if width <= 0 || height <= 0 {
                    continue;
                }
                jobs.push(ChunkJob {
                    layer_index,
                    area: ChunkArea {
                        floor,
                        start_x: *chunk_start_x,
                        start_y: *chunk_start_y,
                        width,
                        height,
                    },
                });
            }
        }
    }
    jobs
}

/// A chunk image: row-major RGB plus optional alpha, the
/// headless `wxImage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    pub width: i32,
    pub height: i32,
    pub rgb: Vec<u8>,
    pub alpha: Option<Vec<u8>>,
}

impl Raster {
    fn filled(width: i32, height: i32, color: [u8; 3]) -> Self {
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for _ in 0..width * height {
            rgb.extend_from_slice(&color);
        }
        Self {
            width,
            height,
            rgb,
            alpha: None,
        }
    }

    pub fn pixel(&self, x: i32, y: i32) -> [u8; 3] {
        let index = ((y * self.width + x) * 3) as usize;
        [self.rgb[index], self.rgb[index + 1], self.rgb[index + 2]]
    }

    fn set_pixel(&mut self, x: i32, y: i32, color: [u8; 3]) {
        let index = ((y * self.width + x) * 3) as usize;
        self.rgb[index..index + 3].copy_from_slice(&color);
    }

    fn is_well_formed(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.rgb.len() == (self.width * self.height * 3) as usize
            && self.alpha.as_ref().map_or(true, |alpha| {
                alpha.len() == (self.width * self.height) as usize
            })
    }
}

/// Tiles of `map` inside `area` that the original's
/// `getCyclopediaMapTile` would return (valid positions only).
/// Iterating the tile map's range instead of every pixel is
/// equivalent — each tile writes only its own pixel — and avoids
/// scanning mostly-empty 1024x1024 chunks pixel by pixel.
fn tiles_in_area<'a>(map: &'a Map, area: &ChunkArea) -> Vec<(Position, &'a Tile)> {
    let (start_x, start_y) = (area.start_x, area.start_y);
    let end_x = area.start_x.saturating_add(area.width);
    let end_y = area.start_y.saturating_add(area.height);
    let start = Position::new(start_x, start_y, area.floor);
    let end = Position::new(end_x - 1, end_y - 1, area.floor);
    map.tiles
        .range(start..=end)
        .filter(move |(position, _)| {
            position.x >= start_x
                && position.x < end_x
                && position.y >= start_y
                && position.y < end_y
                && is_valid_tile_position(**position)
        })
        .map(|(position, tile)| (*position, tile))
        .collect()
}

/// `buildCyclopediaMinimapChunk` (+ `fillCyclopediaSea`,
/// `writeCyclopediaMinimapTile`, `mapColorToRgb` — the raw colour
/// cube, no 0/216 guard): sea-filled, then every tile with data
/// and a non-zero minimap colour writes its colour. Returns the
/// raster and `hasData`; `None` for a non-positive area.
pub fn build_minimap_chunk(
    map: &Map,
    database: &MinimapDatabase,
    area: &ChunkArea,
) -> Option<(Raster, bool)> {
    if area.width <= 0 || area.height <= 0 {
        return None;
    }
    let mut raster = Raster::filled(area.width, area.height, SEA_COLOR);
    let mut has_data = false;
    for (position, tile) in tiles_in_area(map, area) {
        if !has_tile_data(tile) {
            continue;
        }
        let color = database.tile_color(tile);
        if color == 0 {
            continue;
        }
        raster.set_pixel(
            position.x - area.start_x,
            position.y - area.start_y,
            rgb_cube(color),
        );
        has_data = true;
    }
    Some((raster, has_data))
}

/// `buildCyclopediaNavigationTile`: channel 0 is geometry bits
/// (2 = not pathable / `blockPathfinder`, 4 = not walkable /
/// `unpassable`, 8 = empty), channel 1 the ground speed in tens
/// (`clamp((speed + 9) / 10, 1, 255)`), channel 2 the minimap
/// colour. Absent tile: `[4 | 8, 10, 255]`; a tile without ground
/// only replaces the colour.
pub fn navigation_tile(database: &MinimapDatabase, tile: Option<&Tile>) -> [u8; 3] {
    const NOT_PATHABLE: u8 = 2;
    const NOT_WALKABLE: u8 = 4;
    const EMPTY: u8 = 8;
    let mut channels = [NOT_WALKABLE | EMPTY, 10, 255];
    let Some(tile) = tile else {
        return channels;
    };
    channels[2] = database.tile_color(tile);
    if tile.ground.is_none() {
        return channels;
    }
    channels[0] = 0;
    channels[1] = ((i32::from(database.ground_speed(tile)) + 9) / 10).clamp(1, 255) as u8;
    for item in tile.ground.iter().chain(tile.items.iter()) {
        let info = database.info(item.id);
        if info.unpassable {
            channels[0] |= NOT_WALKABLE;
        }
        if info.block_pathfinder {
            channels[0] |= NOT_PATHABLE;
        }
    }
    channels
}

/// `buildCyclopediaNavigationChunk`: one [`navigation_tile`] per
/// pixel, absent/invalid tiles at the default. `None` when the
/// area is non-positive or larger than the navigation chunk size.
pub fn build_navigation_chunk(
    map: &Map,
    database: &MinimapDatabase,
    area: &ChunkArea,
) -> Option<Raster> {
    if area.width <= 0
        || area.height <= 0
        || area.width > NAVIGATION_LAYER.chunk_size
        || area.height > NAVIGATION_LAYER.chunk_size
    {
        return None;
    }
    let mut raster = Raster::filled(area.width, area.height, navigation_tile(database, None));
    for (position, tile) in tiles_in_area(map, area) {
        raster.set_pixel(
            position.x - area.start_x,
            position.y - area.start_y,
            navigation_tile(database, Some(tile)),
        );
    }
    Some(raster)
}

/// `computeCyclopediaChunkPixelDimension`.
pub fn chunk_pixel_dimension(tile_dimension: i32, pixels_per_square: f64) -> i32 {
    if tile_dimension <= 0 {
        return 0;
    }
    let clamped = pixels_per_square.max(MIN_PIXELS_PER_SQUARE);
    ((f64::from(tile_dimension) * clamped).ceil() as i32).max(1)
}

struct SampleRange {
    begin: f64,
    end: f64,
    first: i32,
    last: i32,
}

/// `getCyclopediaSampleRange`.
fn sample_range(target_index: i32, target_size: i32, source_size: i32) -> SampleRange {
    let begin = f64::from(target_index) * f64::from(source_size) / f64::from(target_size);
    let end = f64::from(target_index + 1) * f64::from(source_size) / f64::from(target_size);
    let first = (begin.floor() as i32).clamp(0, source_size - 1);
    let last = (end.ceil() as i32).clamp(first + 1, source_size);
    SampleRange {
        begin,
        end,
        first,
        last,
    }
}

/// `getCyclopediaSampleWeight`.
fn sample_weight(range: &SampleRange, source_index: i32) -> f64 {
    range.end.min(f64::from(source_index + 1)) - range.begin.max(f64::from(source_index))
}

/// `normalizeCyclopediaChannel` (`lround`: half away from zero,
/// like `f64::round`).
fn normalize_channel(value: f64, weight: f64) -> u8 {
    if weight <= 0.0 {
        return 0;
    }
    ((value / weight).round() as i32).clamp(0, 255) as u8
}

/// `downsampleCyclopediaChunk`: area-weighted average with
/// alpha-weighted colour (`accumulateCyclopediaSample` /
/// `sampleCyclopediaRegion` / `writeCyclopediaSample`); absent
/// alpha counts as 255 and stays absent.
fn downsample_chunk(source: &Raster, target_width: i32, target_height: i32) -> Raster {
    let mut target = Raster {
        width: target_width,
        height: target_height,
        rgb: vec![0; (target_width * target_height * 3) as usize],
        alpha: source
            .alpha
            .as_ref()
            .map(|_| vec![0; (target_width * target_height) as usize]),
    };
    for target_y in 0..target_height {
        let y_range = sample_range(target_y, target_height, source.height);
        for target_x in 0..target_width {
            let x_range = sample_range(target_x, target_width, source.width);
            let (mut red, mut green, mut blue, mut alpha_sum, mut color_weight, mut weight) =
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            for source_y in y_range.first..y_range.last {
                let y_weight = sample_weight(&y_range, source_y);
                for source_x in x_range.first..x_range.last {
                    let sample_weight = y_weight * sample_weight(&x_range, source_x);
                    if sample_weight <= 0.0 {
                        continue;
                    }
                    let pixel_index = (source_y * source.width + source_x) as usize;
                    let alpha = source
                        .alpha
                        .as_ref()
                        .map_or(255.0, |alpha| f64::from(alpha[pixel_index]));
                    let sample_color_weight = sample_weight * (alpha / 255.0);
                    red += f64::from(source.rgb[pixel_index * 3]) * sample_color_weight;
                    green += f64::from(source.rgb[pixel_index * 3 + 1]) * sample_color_weight;
                    blue += f64::from(source.rgb[pixel_index * 3 + 2]) * sample_color_weight;
                    alpha_sum += alpha * sample_weight;
                    color_weight += sample_color_weight;
                    weight += sample_weight;
                }
            }
            target.set_pixel(
                target_x,
                target_y,
                [
                    normalize_channel(red, color_weight),
                    normalize_channel(green, color_weight),
                    normalize_channel(blue, color_weight),
                ],
            );
            if let Some(alpha) = &mut target.alpha {
                alpha[(target_y * target_width + target_x) as usize] =
                    normalize_channel(alpha_sum, weight);
            }
        }
    }
    target
}

/// `resampleCyclopediaChunk`: same-size passthrough, weighted
/// downsample when either dimension shrinks, otherwise
/// nearest-neighbour upscale (`wxIMAGE_QUALITY_NEAREST`; target
/// pixel `(x, y)` samples source
/// `(x * src_w / tgt_w, y * src_h / tgt_h)` floored, alpha
/// included). `None` for a malformed raster or non-positive
/// target dimension.
pub fn resample_chunk(
    raster: &Raster,
    tile_width: i32,
    tile_height: i32,
    pixels_per_square: f64,
) -> Option<Raster> {
    if !raster.is_well_formed() {
        return None;
    }
    let target_width = chunk_pixel_dimension(tile_width, pixels_per_square);
    let target_height = chunk_pixel_dimension(tile_height, pixels_per_square);
    if target_width <= 0 || target_height <= 0 {
        return None;
    }
    if raster.width == target_width && raster.height == target_height {
        return Some(raster.clone());
    }
    if target_width < raster.width || target_height < raster.height {
        return Some(downsample_chunk(raster, target_width, target_height));
    }
    let mut target = Raster {
        width: target_width,
        height: target_height,
        rgb: vec![0; (target_width * target_height * 3) as usize],
        alpha: raster
            .alpha
            .as_ref()
            .map(|_| vec![0; (target_width * target_height) as usize]),
    };
    for y in 0..target_height {
        let source_y = y * raster.height / target_height;
        for x in 0..target_width {
            let source_x = x * raster.width / target_width;
            target.set_pixel(x, y, raster.pixel(source_x, source_y));
            if let (Some(target_alpha), Some(source_alpha)) = (&mut target.alpha, &raster.alpha) {
                target_alpha[(y * target_width + x) as usize] =
                    source_alpha[(source_y * raster.width + source_x) as usize];
            }
        }
    }
    Some(target)
}

// ---- mapdata protobuf ------------------------------------------------

fn write_i32_field(out: &mut Vec<u8>, field: u32, value: i32) {
    // Proto enums/int32 sign-extend to a 64-bit varint.
    write_tag(out, field, 0);
    write_varint(out, i64::from(value) as u64);
}

fn write_f64_field(out: &mut Vec<u8>, field: u32, value: f64) {
    write_tag(out, field, 1);
    out.extend_from_slice(&value.to_le_bytes());
}

fn field_i32(field: &Field<'_>) -> Option<i32> {
    match field.value {
        WireValue::Varint(value) => Some(value as i32),
        _ => None,
    }
}

fn field_f64(field: &Field<'_>) -> Option<f64> {
    match field.value {
        WireValue::Fixed64(bytes) => Some(f64::from_le_bytes(
            bytes.try_into().expect("fixed64 is 8 bytes"),
        )),
        _ => None,
    }
}

/// Merge one occurrence of a singular `Position` submessage into
/// its slot, or keep a wrong-wire occurrence as unknown.
fn take_position(
    slot: &mut Option<MapPosition>,
    field: &Field<'_>,
    unknown_fields: &mut Vec<Vec<u8>>,
) -> Result<()> {
    match field.bytes() {
        Some(bytes) => slot
            .get_or_insert_with(MapPosition::default)
            .decode_into(bytes),
        None => {
            unknown_fields.push(field.raw.to_vec());
            Ok(())
        }
    }
}

/// One `mapdata.Position`. `None` means the optional field was
/// absent (generated data always sets all three).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapPosition {
    pub x: Option<u32>,
    pub y: Option<u32>,
    pub z: Option<u32>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl MapPosition {
    pub fn new(x: u32, y: u32, z: u32) -> Self {
        Self {
            x: Some(x),
            y: Some(y),
            z: Some(z),
            unknown_fields: Vec::new(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(value) = self.x {
            write_u32_field(&mut out, 1, value);
        }
        if let Some(value) = self.y {
            write_u32_field(&mut out, 2, value);
        }
        if let Some(value) = self.z {
            write_u32_field(&mut out, 3, value);
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut position = Self::default();
        position.decode_into(bytes)?;
        Ok(position)
    }

    /// Merge one occurrence into `self` (duplicate singular
    /// submessages merge in proto2, they do not replace).
    fn decode_into(&mut self, bytes: &[u8]) -> Result<()> {
        for field in read_fields(bytes)? {
            match field.number {
                1 => take_field(
                    &mut self.x,
                    field.varint_u32(),
                    &mut self.unknown_fields,
                    field.raw,
                ),
                2 => take_field(
                    &mut self.y,
                    field.varint_u32(),
                    &mut self.unknown_fields,
                    field.raw,
                ),
                3 => take_field(
                    &mut self.z,
                    field.varint_u32(),
                    &mut self.unknown_fields,
                    field.raw,
                ),
                _ => self.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(())
    }
}

/// One `mapdata.AreaData`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AreaData {
    pub area_id: Option<u32>,
    pub name: Option<ProtoString>,
    /// `AreaData.AreaType` raw value (see [`area_type`]).
    pub area_type: Option<i32>,
    pub subarea: Vec<u32>,
    pub area_position: Option<MapPosition>,
    pub donate: Option<bool>,
    pub aka_name: Option<ProtoString>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl AreaData {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(value) = self.area_id {
            write_u32_field(&mut out, 1, value);
        }
        if let Some(value) = &self.name {
            write_bytes_field(&mut out, 2, value.as_bytes());
        }
        if let Some(value) = self.area_type {
            write_i32_field(&mut out, 3, value);
        }
        for value in &self.subarea {
            write_u32_field(&mut out, 4, *value);
        }
        if let Some(position) = &self.area_position {
            write_bytes_field(&mut out, 5, &position.encode());
        }
        if let Some(value) = self.donate {
            write_bool_field(&mut out, 6, value);
        }
        if let Some(value) = &self.aka_name {
            write_bytes_field(&mut out, 7, value.as_bytes());
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut area = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => take_field(
                    &mut area.area_id,
                    field.varint_u32(),
                    &mut area.unknown_fields,
                    field.raw,
                ),
                2 => take_field(
                    &mut area.name,
                    field.proto_string(),
                    &mut area.unknown_fields,
                    field.raw,
                ),
                3 => {
                    // Proto2: an unknown enum value (or a wrong
                    // wire type) lands in the unknown fields and
                    // the getter returns the default (UNDEFINED).
                    match field_i32(&field) {
                        Some(value)
                            if (area_type::UNDEFINED..=area_type::SUBAREA).contains(&value) =>
                        {
                            area.area_type = Some(value);
                        }
                        _ => area.unknown_fields.push(field.raw.to_vec()),
                    }
                }
                4 => match field.value {
                    WireValue::Varint(_) => area
                        .subarea
                        .push(field.varint_u32().expect("varint checked")),
                    WireValue::Bytes(packed) => {
                        let mut pos = 0;
                        while pos < packed.len() {
                            // Packed values truncate to uint32
                            // like the generated parser's cast.
                            area.subarea.push(read_varint(packed, &mut pos)? as u32);
                        }
                    }
                    _ => area.unknown_fields.push(field.raw.to_vec()),
                },
                5 => take_position(&mut area.area_position, &field, &mut area.unknown_fields)?,
                6 => take_field(
                    &mut area.donate,
                    field.varint_bool(),
                    &mut area.unknown_fields,
                    field.raw,
                ),
                7 => take_field(
                    &mut area.aka_name,
                    field.proto_string(),
                    &mut area.unknown_fields,
                    field.raw,
                ),
                _ => area.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(area)
    }
}

/// One `mapdata.NpcData`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NpcData {
    pub name: Option<ProtoString>,
    pub position: Option<MapPosition>,
    pub subarea_id: Option<u32>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl NpcData {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(value) = &self.name {
            write_bytes_field(&mut out, 1, value.as_bytes());
        }
        if let Some(position) = &self.position {
            write_bytes_field(&mut out, 2, &position.encode());
        }
        if let Some(value) = self.subarea_id {
            write_u32_field(&mut out, 3, value);
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut npc = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => take_field(
                    &mut npc.name,
                    field.proto_string(),
                    &mut npc.unknown_fields,
                    field.raw,
                ),
                2 => take_position(&mut npc.position, &field, &mut npc.unknown_fields)?,
                3 => take_field(
                    &mut npc.subarea_id,
                    field.varint_u32(),
                    &mut npc.unknown_fields,
                    field.raw,
                ),
                _ => npc.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(npc)
    }
}

/// One `mapdata.MapAssets` entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapAsset {
    /// `MapAssets.AssetsType` raw value (see [`asset_type`]).
    pub asset_type: Option<i32>,
    pub top_left: Option<MapPosition>,
    pub filename: Option<ProtoString>,
    pub width_square: Option<u32>,
    pub height_square: Option<u32>,
    pub area_id: Option<u32>,
    pub scale: Option<f64>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl MapAsset {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(value) = self.asset_type {
            write_i32_field(&mut out, 1, value);
        }
        if let Some(position) = &self.top_left {
            write_bytes_field(&mut out, 2, &position.encode());
        }
        if let Some(value) = &self.filename {
            write_bytes_field(&mut out, 3, value.as_bytes());
        }
        if let Some(value) = self.width_square {
            write_u32_field(&mut out, 4, value);
        }
        if let Some(value) = self.height_square {
            write_u32_field(&mut out, 5, value);
        }
        if let Some(value) = self.area_id {
            write_u32_field(&mut out, 6, value);
        }
        if let Some(value) = self.scale {
            write_f64_field(&mut out, 7, value);
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut asset = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => {
                    // Proto2: an unknown enum value (or a wrong
                    // wire type) lands in the unknown fields and
                    // the getter returns the default (SUBAREA).
                    match field_i32(&field) {
                        Some(value)
                            if (asset_type::SUBAREA..=asset_type::MINIMAP).contains(&value) =>
                        {
                            asset.asset_type = Some(value);
                        }
                        _ => asset.unknown_fields.push(field.raw.to_vec()),
                    }
                }
                2 => take_position(&mut asset.top_left, &field, &mut asset.unknown_fields)?,
                3 => take_field(
                    &mut asset.filename,
                    field.proto_string(),
                    &mut asset.unknown_fields,
                    field.raw,
                ),
                4 => take_field(
                    &mut asset.width_square,
                    field.varint_u32(),
                    &mut asset.unknown_fields,
                    field.raw,
                ),
                5 => take_field(
                    &mut asset.height_square,
                    field.varint_u32(),
                    &mut asset.unknown_fields,
                    field.raw,
                ),
                6 => take_field(
                    &mut asset.area_id,
                    field.varint_u32(),
                    &mut asset.unknown_fields,
                    field.raw,
                ),
                7 => take_field(
                    &mut asset.scale,
                    field_f64(&field),
                    &mut asset.unknown_fields,
                    field.raw,
                ),
                _ => asset.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(asset)
    }
}

/// `mapdata.MapData`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapData {
    pub area_data: Vec<AreaData>,
    pub npc_data: Vec<NpcData>,
    pub map_assets: Vec<MapAsset>,
    pub top_left_edge: Option<MapPosition>,
    pub bottom_right_edge: Option<MapPosition>,
    pub navigation_assets: Vec<MapAsset>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl MapData {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for area in &self.area_data {
            write_bytes_field(&mut out, 1, &area.encode());
        }
        for npc in &self.npc_data {
            write_bytes_field(&mut out, 2, &npc.encode());
        }
        for asset in &self.map_assets {
            write_bytes_field(&mut out, 3, &asset.encode());
        }
        if let Some(position) = &self.top_left_edge {
            write_bytes_field(&mut out, 4, &position.encode());
        }
        if let Some(position) = &self.bottom_right_edge {
            write_bytes_field(&mut out, 5, &position.encode());
        }
        for asset in &self.navigation_assets {
            write_bytes_field(&mut out, 6, &asset.encode());
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut data = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => match field.bytes() {
                    Some(bytes) => data.area_data.push(AreaData::decode(bytes)?),
                    None => data.unknown_fields.push(field.raw.to_vec()),
                },
                2 => match field.bytes() {
                    Some(bytes) => data.npc_data.push(NpcData::decode(bytes)?),
                    None => data.unknown_fields.push(field.raw.to_vec()),
                },
                3 => match field.bytes() {
                    Some(bytes) => data.map_assets.push(MapAsset::decode(bytes)?),
                    None => data.unknown_fields.push(field.raw.to_vec()),
                },
                4 => take_position(&mut data.top_left_edge, &field, &mut data.unknown_fields)?,
                5 => take_position(
                    &mut data.bottom_right_edge,
                    &field,
                    &mut data.unknown_fields,
                )?,
                6 => match field.bytes() {
                    Some(bytes) => data.navigation_assets.push(MapAsset::decode(bytes)?),
                    None => data.unknown_fields.push(field.raw.to_vec()),
                },
                _ => data.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(data)
    }
}

/// The `MapData` skeleton `serializeCyclopediaMapData` starts
/// from: only the edges, from the overall floor-plan bounds
/// (`max(min, 0)` per coordinate, floors 0 and 15). Area/NPC data
/// and template `SUBAREA` assets come from the template merge,
/// not ported yet.
pub fn map_data_skeleton(min_x: i32, min_y: i32, max_x: i32, max_y: i32) -> MapData {
    MapData {
        top_left_edge: Some(MapPosition::new(
            min_x.max(0) as u32,
            min_y.max(0) as u32,
            MIN_FLOOR as u32,
        )),
        bottom_right_edge: Some(MapPosition::new(
            max_x.max(0) as u32,
            max_y.max(0) as u32,
            MAX_FLOOR as u32,
        )),
        ..MapData::default()
    }
}

/// The `MapAssets` entry `flushPendingCyclopediaAsset` writes for
/// one chunk asset: type from the layer's minimap flag (the
/// navigation layer is `minimap = true`, so navigation assets are
/// also type `MINIMAP`), `area_id` 0, top-left the projected
/// origin on the chunk's floor. The caller puts navigation
/// entries in `navigation_assets`, the rest in `map_assets`.
pub fn chunk_asset(
    config: &AssetLayerConfig,
    area: &ChunkArea,
    origin: (u32, u32),
    filename: String,
) -> MapAsset {
    MapAsset {
        asset_type: Some(if config.minimap {
            asset_type::MINIMAP
        } else {
            asset_type::SATELLITE
        }),
        top_left: Some(MapPosition::new(
            origin.0,
            origin.1,
            area.floor.max(0) as u32,
        )),
        filename: Some(filename.into()),
        width_square: Some(area.width as u32),
        height_square: Some(area.height as u32),
        area_id: Some(0),
        scale: Some(config.scale),
        unknown_fields: Vec::new(),
    }
}

/// `CyclopediaCipHeaderSize`.
pub const CIP_HEADER_SIZE: usize = 32;
/// `CyclopediaCipLzmaSignature` (note: sprite sheets use `0x24` as
/// the last byte, Cyclopedia assets `0x40`).
pub const CIP_LZMA_SIGNATURE: [u8; 5] = [0x70, 0x0A, 0xFA, 0x80, 0x40];
/// `CyclopediaVirtualCameraHeight`, for BMP pixels-per-metre.
const VIRTUAL_CAMERA_HEIGHT: f64 = 0.175;

/// `encodeBmpV4`: 122-byte header (BITMAPV4HEADER, 32bpp,
/// BI_BITFIELDS with BGRA masks, the original's endpoint/gamma
/// constants verbatim), then bottom-up BGRA rows; alpha defaults
/// to 255 when the raster has none. `None` for a malformed raster
/// or a size that overflows `u32`, like the original's `false`.
pub fn encode_bmp_v4(raster: &Raster) -> Option<Vec<u8>> {
    if !raster.is_well_formed() {
        return None;
    }
    let (width, height) = (raster.width, raster.height);
    let pixel_bytes = (width as usize) * (height as usize) * 4;
    let total_size = 122usize.checked_add(pixel_bytes)?;
    if total_size > u32::MAX as usize {
        return None;
    }
    let x_ppm = (f64::from(width) / VIRTUAL_CAMERA_HEIGHT) as i32;
    let y_ppm = (f64::from(height) / VIRTUAL_CAMERA_HEIGHT) as i32;

    let mut bytes = Vec::with_capacity(total_size);
    let u16le = |bytes: &mut Vec<u8>, value: u16| bytes.extend_from_slice(&value.to_le_bytes());
    let u32le = |bytes: &mut Vec<u8>, value: u32| bytes.extend_from_slice(&value.to_le_bytes());
    bytes.extend_from_slice(b"BM");
    u32le(&mut bytes, total_size as u32);
    u16le(&mut bytes, 0);
    u16le(&mut bytes, 0);
    u32le(&mut bytes, 122);
    u32le(&mut bytes, 108);
    u32le(&mut bytes, width as u32);
    u32le(&mut bytes, height as u32);
    u16le(&mut bytes, 1);
    u16le(&mut bytes, 32);
    u32le(&mut bytes, 3); // BI_BITFIELDS
    u32le(&mut bytes, 0);
    u32le(&mut bytes, x_ppm as u32);
    u32le(&mut bytes, y_ppm as u32);
    u32le(&mut bytes, 0);
    u32le(&mut bytes, 0);
    u32le(&mut bytes, 0x00FF_0000);
    u32le(&mut bytes, 0x0000_FF00);
    u32le(&mut bytes, 0x0000_00FF);
    u32le(&mut bytes, 0xFF00_0000);
    u32le(&mut bytes, 0x0000_0001); // LCS_CALIBRATED_RGB-ish, verbatim
                                    // Endpoints + gamma, verbatim from the original.
    for value in [0u32, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0] {
        u32le(&mut bytes, value);
    }
    debug_assert_eq!(bytes.len(), 122);

    for y in (0..height).rev() {
        for x in 0..width {
            let index = (y * width + x) as usize;
            bytes.push(raster.rgb[index * 3 + 2]);
            bytes.push(raster.rgb[index * 3 + 1]);
            bytes.push(raster.rgb[index * 3]);
            bytes.push(raster.alpha.as_ref().map_or(255, |alpha| alpha[index]));
        }
    }
    debug_assert_eq!(bytes.len(), total_size);
    Some(bytes)
}

/// `write7BitEncodedInt`.
fn write_7bit_encoded_int(mut value: u32, bytes: &mut Vec<u8>) {
    loop {
        let mut current = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            current |= 0x80;
        }
        bytes.push(current);
        if value == 0 {
            break;
        }
    }
}

/// `encodeCipLzmaAsset`: 32-byte CIP header (zero padding, then
/// the signature and the 7-bit LZMA payload size right-aligned to
/// the header end) + LZMA-Alone payload. The payload header our
/// encoder writes (props, 8 MiB dictionary, unknown size) is
/// byte-identical to the one the original assembles by hand.
pub fn encode_cip_lzma_asset(bmp_bytes: &[u8]) -> Option<Vec<u8>> {
    let payload = crate::lzma_encode::compress_lzma_alone(bmp_bytes);
    if payload.len() > u32::MAX as usize {
        return None;
    }
    let mut encoded_size = Vec::new();
    write_7bit_encoded_int(payload.len() as u32, &mut encoded_size);
    if CIP_LZMA_SIGNATURE.len() + encoded_size.len() > CIP_HEADER_SIZE {
        return None;
    }
    let mut asset = vec![0u8; CIP_HEADER_SIZE];
    let header_offset = CIP_HEADER_SIZE - CIP_LZMA_SIGNATURE.len() - encoded_size.len();
    asset[header_offset..header_offset + CIP_LZMA_SIGNATURE.len()]
        .copy_from_slice(&CIP_LZMA_SIGNATURE);
    asset[header_offset + CIP_LZMA_SIGNATURE.len()..].copy_from_slice(&encoded_size);
    asset.extend_from_slice(&payload);
    Some(asset)
}

/// `CyclopediaEncodedAsset`: the `.bmp.lzma` file bytes plus the
/// filename hash (SHA-256 of the uncompressed BMP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedAsset {
    pub bytes: Vec<u8>,
    pub hash_hex: String,
}

/// `encodeCyclopediaAssetBytes` over an already-encoded BMP.
pub fn encode_asset_bytes(bmp_bytes: &[u8]) -> Option<EncodedAsset> {
    Some(EncodedAsset {
        bytes: encode_cip_lzma_asset(bmp_bytes)?,
        hash_hex: crate::cyclopedia::sha256_hex(bmp_bytes),
    })
}

/// Raster → BMP V4 → CIP LZMA asset, the original's
/// `appendCyclopediaAsset` encoding half.
pub fn encode_asset(raster: &Raster) -> Option<EncodedAsset> {
    encode_asset_bytes(&encode_bmp_v4(raster)?)
}

/// Inverse of [`encode_cip_lzma_asset`] for verification and the
/// future template-asset restore: validates the CIP header
/// (padding, signature, declared payload size) and returns the
/// decompressed BMP bytes. The original has no such reader for
/// assets; sprite sheets are read the same way in
/// [`crate::sprites`].
pub fn decode_cip_lzma_asset(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() <= CIP_HEADER_SIZE {
        return None;
    }
    let mut pos = 0;
    while bytes.get(pos) == Some(&0) {
        pos += 1;
    }
    if bytes.get(pos..pos + CIP_LZMA_SIGNATURE.len()) != Some(&CIP_LZMA_SIGNATURE[..]) {
        return None;
    }
    pos += CIP_LZMA_SIGNATURE.len();
    let mut declared = 0u64;
    let mut shift = 0;
    loop {
        let byte = *bytes.get(pos)?;
        pos += 1;
        declared |= u64::from(byte & 0x7F) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            break;
        }
        if pos > CIP_HEADER_SIZE || shift > 35 {
            return None;
        }
    }
    if pos != CIP_HEADER_SIZE || declared != (bytes.len() - CIP_HEADER_SIZE) as u64 {
        return None;
    }
    let mut reader = std::io::BufReader::new(&bytes[CIP_HEADER_SIZE..]);
    let mut out = Vec::new();
    lzma_rs::lzma_decompress(&mut reader, &mut out).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minimap::MinimapItemInfo;
    use rme_core::Item;

    fn database() -> MinimapDatabase {
        let mut database = MinimapDatabase::new();
        // Ground: green (30), speed 220.
        database.insert(
            100,
            MinimapItemInfo {
                color: 30,
                unpassable: false,
                ground_speed: 220,
                block_pathfinder: false,
            },
        );
        // Blocking + avoidable, no colour.
        database.insert(
            101,
            MinimapItemInfo {
                color: 0,
                unpassable: true,
                ground_speed: 0,
                block_pathfinder: true,
            },
        );
        // White (215), no speed.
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

    fn area(floor: i32, start_x: i32, start_y: i32, width: i32, height: i32) -> ChunkArea {
        ChunkArea {
            floor,
            start_x,
            start_y,
            width,
            height,
        }
    }

    #[test]
    fn asset_filename_formats() {
        assert_eq!(
            asset_filename(true, 1.0 / 32.0, 320, 64, 7, "abc", false),
            "minimap-32-0010-0002-07-abc.bmp.lzma"
        );
        assert_eq!(
            asset_filename(false, 1.0 / 16.0, 0, 0, 15, "abc", false),
            "satellite-16-0000-0000-15-abc.bmp.lzma"
        );
        // Navigation prefix wins over the minimap flag.
        assert_eq!(
            asset_filename(true, 1.0 / 32.0, 320, 64, 7, "abc", true),
            "navigation-32-0010-0002-07-abc.bmp.lzma"
        );
        // Chunk coordinates truncate toward zero and clamp at 0;
        // scale prefix is llround(1/scale), at least 1.
        assert_eq!(
            asset_filename(true, 2.0, -100, 31, 0, "h", false),
            "minimap-01-0000-0000-00-h.bmp.lzma"
        );
        assert_eq!(
            asset_filename(true, 1.0 / 64.0, 65536, 65536, 7, "h", false),
            "minimap-64-2048-2048-07-h.bmp.lzma"
        );
    }

    #[test]
    fn asset_origin_projection() {
        assert_eq!(asset_origin(&area(7, 100, 200, 1, 1)), Some((100, 200)));
        assert_eq!(asset_origin(&area(0, 100, 200, 1, 1)), Some((107, 207)));
        assert_eq!(asset_origin(&area(15, 100, 200, 1, 1)), Some((92, 192)));
        assert_eq!(asset_origin(&area(15, 7, 8, 1, 1)), None);
        assert_eq!(asset_origin(&area(15, 8, 8, 1, 1)), Some((0, 0)));
        assert_eq!(asset_origin(&area(0, 65528, 0, 1, 1)), Some((65535, 7)));
        assert_eq!(asset_origin(&area(0, 65529, 0, 1, 1)), None);
    }

    #[test]
    fn floor_plans_relative_chunks_and_sorting() {
        let mut map = Map::default();
        // Floor 7 bounds min (100, 200); tiles 300 right and 600
        // down (in a second row of 256-chunks, inserted first to
        // prove the (y, x) sort).
        map.tiles
            .insert(Position::new(100, 800, 7), tile(Some(100), &[]));
        map.tiles
            .insert(Position::new(400, 200, 7), tile(Some(100), &[]));
        map.tiles
            .insert(Position::new(100, 200, 7), tile(Some(100), &[]));
        // Empty tile and out-of-range floor do not count.
        map.tiles
            .insert(Position::new(5000, 5000, 7), Tile::default());
        map.tiles
            .insert(Position::new(5000, 5000, 16), tile(Some(100), &[]));
        // Floor 6 single tile.
        map.tiles
            .insert(Position::new(50, 60, 6), tile(None, &[102]));

        let (plans, min_x, min_y, max_x, max_y) = collect_floor_plans(&map).unwrap();
        assert_eq!((min_x, min_y, max_x, max_y), (50, 60, 400, 800));
        let floor7 = &plans[7];
        assert_eq!(
            floor7.bounds,
            Some(FloorBounds {
                min_x: 100,
                min_y: 200,
                max_x: 400,
                max_y: 800
            })
        );
        // 1024: one bounds-relative chunk. 512: the tile 600 down
        // starts a second row.
        assert_eq!(floor7.chunk_starts[0], [(100, 200)]);
        assert_eq!(floor7.chunk_starts[1], [(100, 200), (100, 712)]);
        // 256: (100,200), (356,200), then next row (100,712).
        assert_eq!(floor7.chunk_starts[2], [(100, 200), (356, 200), (100, 712)]);
        assert_eq!(plans[6].chunk_starts[2], [(50, 60)]);
        assert!(plans[0].bounds.is_none());

        // Jobs: floor 6 first, then floor 7 layers in order,
        // clipped to bounds (max 400/800).
        let jobs = chunk_jobs(&plans);
        assert_eq!(jobs.len(), 3 + 1 + 2 + 3);
        assert_eq!(jobs[0].area, area(6, 50, 60, 1, 1));
        assert_eq!(jobs[3].area, area(7, 100, 200, 301, 601));
        assert_eq!(jobs[3].layer_index, 0);
        assert_eq!(jobs[4].area, area(7, 100, 200, 301, 512));
        assert_eq!(jobs[5].area, area(7, 100, 712, 301, 89));
        assert_eq!(jobs[6].area, area(7, 100, 200, 256, 256));
        assert_eq!(jobs[7].area, area(7, 356, 200, 45, 256));
        assert_eq!(jobs[8].area, area(7, 100, 712, 256, 89));

        assert!(collect_floor_plans(&Map::default()).is_none());
        let mut empty = Map::default();
        empty.tiles.insert(Position::new(1, 1, 7), Tile::default());
        assert!(collect_floor_plans(&empty).is_none());
    }

    #[test]
    fn navigation_tile_cases() {
        let database = database();
        assert_eq!(navigation_tile(&database, None), [12, 10, 255]);
        // No ground: only the colour is replaced.
        assert_eq!(
            navigation_tile(&database, Some(&tile(None, &[102]))),
            [12, 10, 215]
        );
        assert_eq!(
            navigation_tile(&database, Some(&Tile::default())),
            [12, 10, 0]
        );
        // Ground speed 220 -> (220 + 9) / 10 = 22.
        assert_eq!(
            navigation_tile(&database, Some(&tile(Some(100), &[]))),
            [0, 22, 30]
        );
        // Blocking + avoidable item sets both bits; colour stays
        // the ground's (item has none).
        assert_eq!(
            navigation_tile(&database, Some(&tile(Some(100), &[101]))),
            [6, 22, 30]
        );
        // Speed 0 clamps to 1.
        assert_eq!(
            navigation_tile(&database, Some(&tile(Some(102), &[]))),
            [0, 1, 215]
        );
    }

    #[test]
    fn minimap_and_navigation_chunks() {
        let database = database();
        let mut map = Map::default();
        map.tiles
            .insert(Position::new(10, 10, 7), tile(Some(100), &[]));
        map.tiles
            .insert(Position::new(11, 10, 7), tile(Some(100), &[101]));
        // Colour-0 tile: present for navigation, invisible here.
        map.tiles
            .insert(Position::new(10, 11, 7), tile(Some(101), &[]));

        let chunk = area(7, 10, 10, 2, 2);
        let (raster, has_data) = build_minimap_chunk(&map, &database, &chunk).unwrap();
        assert!(has_data);
        assert_eq!(raster.alpha, None);
        assert_eq!(raster.pixel(0, 0), [0, 255, 0]); // colour 30 cube
        assert_eq!(raster.pixel(1, 0), [0, 255, 0]);
        assert_eq!(raster.pixel(0, 1), SEA_COLOR);
        assert_eq!(raster.pixel(1, 1), SEA_COLOR);

        let navigation = build_navigation_chunk(&map, &database, &chunk).unwrap();
        assert_eq!(navigation.alpha, None);
        assert_eq!(navigation.pixel(0, 0), [0, 22, 30]);
        assert_eq!(navigation.pixel(1, 0), [6, 22, 30]);
        assert_eq!(navigation.pixel(0, 1), [6, 1, 0]);
        assert_eq!(navigation.pixel(1, 1), [12, 10, 255]);

        // No coloured tile -> no data, all sea.
        let (raster, has_data) =
            build_minimap_chunk(&map, &database, &area(7, 10, 11, 1, 1)).unwrap();
        assert!(!has_data);
        assert_eq!(raster.pixel(0, 0), SEA_COLOR);

        // Tiles outside 0..=65000 are skipped by both builders.
        let mut edge = Map::default();
        edge.tiles
            .insert(Position::new(65001, 10, 7), tile(Some(100), &[]));
        let (_, has_data) =
            build_minimap_chunk(&edge, &database, &area(7, 65000, 10, 2, 1)).unwrap();
        assert!(!has_data);
        let navigation =
            build_navigation_chunk(&edge, &database, &area(7, 65000, 10, 2, 1)).unwrap();
        assert_eq!(navigation.pixel(1, 0), [12, 10, 255]);

        assert!(build_minimap_chunk(&map, &database, &area(7, 0, 0, 0, 1)).is_none());
        assert!(build_navigation_chunk(&map, &database, &area(7, 0, 0, 513, 1)).is_none());
        assert!(build_navigation_chunk(&map, &database, &area(7, 0, 0, 512, 512)).is_some());
    }

    #[test]
    fn resample_dimensions_down_and_up() {
        assert_eq!(chunk_pixel_dimension(0, 1.0), 0);
        assert_eq!(chunk_pixel_dimension(3, 0.5), 2);
        assert_eq!(chunk_pixel_dimension(256, 2.0), 512);
        assert_eq!(chunk_pixel_dimension(10, 0.1), 5); // pps clamped to 0.5
        assert_eq!(chunk_pixel_dimension(1, 0.5), 1);

        // 2x2 -> 1x1 weighted average: (0+100+200+255)/4 = 138.75.
        let source = Raster {
            width: 2,
            height: 2,
            rgb: vec![0, 0, 0, 100, 100, 100, 200, 200, 200, 255, 255, 255],
            alpha: None,
        };
        let down = resample_chunk(&source, 2, 2, 0.5).unwrap();
        assert_eq!((down.width, down.height), (1, 1));
        assert_eq!(down.pixel(0, 0), [139, 139, 139]);
        assert_eq!(down.alpha, None);

        // Alpha-weighted colour: the transparent pixel contributes
        // nothing to colour, alpha averages to 128 (127.5 rounds
        // away from zero).
        let source = Raster {
            width: 2,
            height: 1,
            rgb: vec![255, 0, 0, 0, 0, 255],
            alpha: Some(vec![255, 0]),
        };
        let down = resample_chunk(&source, 2, 1, 0.5).unwrap();
        assert_eq!(down.pixel(0, 0), [255, 0, 0]);
        assert_eq!(down.alpha, Some(vec![128]));

        // Same size passes through; upscale is nearest-neighbour.
        let same = resample_chunk(&source, 2, 1, 1.0).unwrap();
        assert_eq!(same, source);
        let up = resample_chunk(&source, 2, 1, 2.0).unwrap();
        assert_eq!((up.width, up.height), (4, 2));
        assert_eq!(up.pixel(0, 0), [255, 0, 0]);
        assert_eq!(up.pixel(1, 1), [255, 0, 0]);
        assert_eq!(up.pixel(2, 0), [0, 0, 255]);
        assert_eq!(up.pixel(3, 1), [0, 0, 255]);
        assert_eq!(up.alpha, Some(vec![255, 255, 0, 0, 255, 255, 0, 0]));

        assert!(resample_chunk(&source, 0, 1, 1.0).is_none());
    }

    #[test]
    fn map_data_codec_roundtrip() {
        let data = MapData {
            area_data: vec![AreaData {
                area_id: Some(1),
                name: Some("Thais".into()),
                area_type: Some(area_type::AREA),
                subarea: vec![2, 3, 300],
                area_position: Some(MapPosition::new(32369, 32241, 7)),
                donate: Some(false),
                aka_name: Some(ProtoString::default()),
                unknown_fields: vec![vec![0x48, 0x01]], // field 9 varint
            }],
            npc_data: vec![NpcData {
                name: Some("Cipfried".into()),
                position: Some(MapPosition::new(32360, 31782, 7)),
                subarea_id: Some(2),
                unknown_fields: Vec::new(),
            }],
            map_assets: vec![MapAsset {
                asset_type: Some(asset_type::MINIMAP),
                top_left: Some(MapPosition {
                    x: Some(32000),
                    y: Some(32000),
                    z: Some(7),
                    unknown_fields: vec![vec![0x20, 0x05]],
                }),
                filename: Some("minimap-32-1000-1000-07-abc.bmp.lzma".into()),
                width_square: Some(512),
                height_square: Some(512),
                area_id: Some(0),
                scale: Some(1.0 / 32.0),
                unknown_fields: vec![vec![0x42, 0x01, 0x78]],
            }],
            top_left_edge: Some(MapPosition::new(0, 0, 0)),
            bottom_right_edge: Some(MapPosition::new(65000, 65000, 15)),
            navigation_assets: vec![chunk_asset(
                &NAVIGATION_LAYER,
                &area(7, 32000, 32000, 512, 256),
                (32000, 32000),
                "navigation-32-1000-1000-07-abc.bmp.lzma".to_owned(),
            )],
            unknown_fields: vec![vec![0x38, 0x2a]], // field 7 varint
        };
        // Navigation assets carry type MINIMAP like the original.
        assert_eq!(
            data.navigation_assets[0].asset_type,
            Some(asset_type::MINIMAP)
        );
        assert_eq!(data.navigation_assets[0].scale, Some(1.0 / 32.0));

        let bytes = data.encode();
        let decoded = MapData::decode(&bytes).unwrap();
        assert_eq!(decoded, data);
        assert_eq!(decoded.encode(), bytes);

        // Packed subarea (field 4, wire type 2) decodes too.
        let packed = [0x22, 0x04, 0x01, 0x02, 0xac, 0x02];
        let area = AreaData::decode(&packed).unwrap();
        assert_eq!(area.subarea, [1, 2, 300]);
        // Re-encoding writes one tag per value (proto2, not packed).
        assert_eq!(area.encode(), [0x20, 0x01, 0x20, 0x02, 0x20, 0xac, 0x02]);

        // Unknown enum values (proto2) decode into the unknown
        // fields with the field unset (getter default), and the
        // raw bytes still roundtrip.
        let area = AreaData {
            area_type: Some(-1),
            ..AreaData::default()
        };
        let decoded = AreaData::decode(&area.encode()).unwrap();
        assert_eq!(decoded.area_type, None);
        assert_eq!(decoded.encode(), area.encode());

        // Wrong wire types land in the unknown fields instead of
        // failing the parse; duplicate positions merge.
        let mut area = Vec::new();
        write_bytes_field(&mut area, 3, b"x"); // type, wire 2
        write_tag(&mut area, 4, 5); // subarea, wire 5 (fixed32)
        area.extend_from_slice(&[1, 0, 0, 0]);
        let mut packed = Vec::new();
        write_varint(&mut packed, u64::from(u32::MAX) + 2);
        write_bytes_field(&mut area, 4, &packed); // packed subarea
        let mut position = Vec::new();
        write_u32_field(&mut position, 1, 100);
        write_bytes_field(&mut area, 5, &position);
        let mut position = Vec::new();
        write_u32_field(&mut position, 3, 7);
        write_bytes_field(&mut area, 5, &position);
        let decoded = AreaData::decode(&area).unwrap();
        assert_eq!(decoded.area_type, None);
        assert_eq!(decoded.subarea, [1]); // packed value truncates
        assert_eq!(decoded.unknown_fields.len(), 2);
        let position = decoded.area_position.as_ref().unwrap();
        assert_eq!(position.x, Some(100));
        assert_eq!(position.y, None);
        assert_eq!(position.z, Some(7));
        let again = AreaData::decode(&decoded.encode()).unwrap();
        assert_eq!(again, decoded);

        // Scale as varint and name as varint are unknown fields.
        let mut asset = Vec::new();
        write_u32_field(&mut asset, 7, 3);
        let decoded = MapAsset::decode(&asset).unwrap();
        assert_eq!(decoded.scale, None);
        assert_eq!(decoded.unknown_fields.len(), 1);
        let mut npc = Vec::new();
        write_u32_field(&mut npc, 1, 3);
        let decoded = NpcData::decode(&npc).unwrap();
        assert_eq!(decoded.name, None);
        assert_eq!(decoded.unknown_fields.len(), 1);

        // Skeleton edges clamp negative bounds at 0.
        let skeleton = map_data_skeleton(-5, 10, 400, 800);
        assert_eq!(skeleton.top_left_edge, Some(MapPosition::new(0, 10, 0)));
        assert_eq!(
            skeleton.bottom_right_edge,
            Some(MapPosition::new(400, 800, 15))
        );
    }

    #[test]
    fn bmp_v4_layout() {
        // 2x2, top row red/green, bottom blue/white, alpha on one.
        let raster = Raster {
            width: 2,
            height: 2,
            rgb: vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255],
            alpha: Some(vec![255, 128, 255, 255]),
        };
        let bmp = encode_bmp_v4(&raster).unwrap();
        assert_eq!(bmp.len(), 122 + 16);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(u32::from_le_bytes(bmp[2..6].try_into().unwrap()), 138);
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 122);
        assert_eq!(u32::from_le_bytes(bmp[14..18].try_into().unwrap()), 108);
        assert_eq!(u32::from_le_bytes(bmp[18..22].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(bmp[22..26].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(bmp[30..34].try_into().unwrap()), 3);
        // Pixels per metre: trunc(2 / 0.175) = 11.
        assert_eq!(u32::from_le_bytes(bmp[38..42].try_into().unwrap()), 11);
        assert_eq!(u32::from_le_bytes(bmp[42..46].try_into().unwrap()), 11);
        // Masks BGRA.
        assert_eq!(
            u32::from_le_bytes(bmp[54..58].try_into().unwrap()),
            0x00FF_0000
        );
        assert_eq!(
            u32::from_le_bytes(bmp[66..70].try_into().unwrap()),
            0xFF00_0000
        );
        // Bottom-up BGRA: blue, white, then red, green(alpha 128).
        assert_eq!(
            &bmp[122..],
            [255, 0, 0, 255, 255, 255, 255, 255, 0, 0, 255, 255, 0, 255, 0, 128]
        );
        // No alpha channel -> 255 everywhere.
        let opaque = Raster {
            alpha: None,
            ..raster.clone()
        };
        assert_eq!(encode_bmp_v4(&opaque).unwrap()[122 + 15], 255);
        // Malformed rasters fail like the original's false.
        assert!(encode_bmp_v4(&Raster {
            width: 0,
            height: 2,
            rgb: vec![],
            alpha: None,
        })
        .is_none());
        assert!(encode_bmp_v4(&Raster {
            width: 2,
            height: 2,
            rgb: vec![0; 5],
            alpha: None,
        })
        .is_none());
    }

    #[test]
    fn cip_asset_roundtrip_and_hash() {
        let raster = Raster::filled(512, 512, SEA_COLOR);
        let bmp = encode_bmp_v4(&raster).unwrap();
        let asset = encode_asset(&raster).unwrap();
        // Hash is over the BMP, not the compressed bytes.
        assert_eq!(asset.hash_hex, crate::cyclopedia::sha256_hex(&bmp));
        assert_ne!(asset.hash_hex, crate::cyclopedia::sha256_hex(&asset.bytes));
        // A sea chunk compresses to almost nothing.
        assert!(asset.bytes.len() < bmp.len() / 100);
        // CIP header: zeros, signature, 7-bit payload size, then
        // the LZMA-Alone header (props/dict/unknown size).
        let payload_len = asset.bytes.len() - CIP_HEADER_SIZE;
        let mut size_field = Vec::new();
        write_7bit_encoded_int(payload_len as u32, &mut size_field);
        let offset = CIP_HEADER_SIZE - CIP_LZMA_SIGNATURE.len() - size_field.len();
        assert!(asset.bytes[..offset].iter().all(|byte| *byte == 0));
        assert_eq!(&asset.bytes[offset..offset + 5], &CIP_LZMA_SIGNATURE[..]);
        assert_eq!(&asset.bytes[offset + 5..CIP_HEADER_SIZE], &size_field[..]);
        assert_eq!(asset.bytes[CIP_HEADER_SIZE], crate::lzma_encode::PROPERTIES);
        assert_eq!(
            &asset.bytes[CIP_HEADER_SIZE + 1..CIP_HEADER_SIZE + 5],
            &crate::lzma_encode::DICT_SIZE.to_le_bytes()
        );
        assert_eq!(
            &asset.bytes[CIP_HEADER_SIZE + 5..CIP_HEADER_SIZE + 13],
            &[0xFF; 8]
        );
        // Decode validates and reproduces the BMP exactly.
        assert_eq!(decode_cip_lzma_asset(&asset.bytes).unwrap(), bmp);
        // Tampering is rejected: signature, declared size, padding.
        let mut bad = asset.bytes.clone();
        bad[offset] ^= 1;
        assert!(decode_cip_lzma_asset(&bad).is_none());
        let mut bad = asset.bytes.clone();
        bad[CIP_HEADER_SIZE - 1] ^= 1;
        assert!(decode_cip_lzma_asset(&bad).is_none());
        let mut bad = asset.bytes.clone();
        bad[0] = 1;
        assert!(decode_cip_lzma_asset(&bad).is_none());
        assert!(decode_cip_lzma_asset(&asset.bytes[..20]).is_none());
    }
}
