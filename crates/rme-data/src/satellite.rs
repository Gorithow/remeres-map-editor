//! Cyclopedia satellite chunk rendering, ported from the
//! `CyclopediaSatellite*` helpers and `buildCyclopediaSatelliteChunk`
//! in `iomap_otbm.cpp`.
//!
//! A satellite chunk starts from the minimap chunk's colours
//! reclassified into a fixed satellite palette (sea, stone, sand,
//! grass, dirt, snow, red-dominant), then blends every tile item's
//! sprite over its tile at `outputPixelsPerSquare` resolution.
//! Sprites are sampled to a 32x32 "tiny" footprint first
//! (`sampleSpriteToTiny`: the footprint origin is the sprite's draw
//! offset, edge-connected opaque black becomes transparent), then
//! area-resampled down to the output resolution
//! (`resampleTinySprite`) and alpha-blended (`blendTinyPixel`).
//! Items on the south/east neighbour tiles also spill into a tile:
//! their footprint origin shifts by -32 px per neighbour step, so
//! the part of a 64px sprite hanging over the tile edge shows.
//!
//! Sprite pixels come through [`SatelliteSprites`] so the renderer
//! stays headless; [`SpriteStore`] is the real implementation.
//! The image the original samples is
//! `getWxImageBySpriteId(id, true)`: magenta / light-magenta pixels
//! become the `ICON_BACKGROUND` grey (default 0, i.e. black — which
//! the edge-black flood then treats as transparent padding), alpha
//! is kept, and 64px sprites are *not* cropped.
//!
//! Deviations: item animation frame is always 0 (the original
//! reads `Item::getFrame`, which only advances while the GUI
//! animates; a freshly loaded map is at frame 0), and a sprite id
//! whose sheet is unknown yields draw offset `(0, 0)` exactly like
//! `GameSprite::getDrawOffset` returning early.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use rme_core::{Item, Map, Position, Tile};

use crate::appearances::{liquid_subtype, Appearances};
use crate::items::{ItemDatabase, ItemHook};
use crate::map_data::{
    has_tile_data, is_valid_tile_position, resample_chunk, ChunkArea, Raster, MIN_PIXELS_PER_SQUARE,
};
use crate::minimap::GROUND_FLOOR;
use crate::sprites::{SpriteImage, SpriteStore};

/// `CyclopediaSatelliteBasePixelsPerSquare`.
pub const BASE_PIXELS_PER_SQUARE: i32 = 32;
/// `CyclopediaSatelliteSeaColor{R,G,B}`.
pub const SATELLITE_SEA_COLOR: [u8; 3] = [39, 77, 166];

/// One RGBA pixel (`SatelliteTinyPixel`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SatellitePixel {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// The item-type fields satellite rendering reads: `clientID`,
/// `isBorder`, hook flags, splash/fluid/hangable/stackable
/// classification, and the client sprite (`GameSprite` pattern
/// dimensions, sprite ids, phase count, draw offset shift).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SatelliteItemInfo {
    pub client_id: u16,
    pub is_border: bool,
    pub hook_south: bool,
    pub hook_east: bool,
    pub splash: bool,
    pub fluid_container: bool,
    pub hangable: bool,
    pub stackable: bool,
    pub pattern_width: u32,
    pub pattern_height: u32,
    pub pattern_depth: u32,
    pub layers: u32,
    pub phases: u32,
    pub sprite_ids: Vec<u32>,
    /// `flags.shift` (`GameSprite::draw_offset` before the sheet
    /// size adjustment in `getDrawOffset`).
    pub shift: (i32, i32),
}

/// Item id -> satellite fields, keyed by the ids stored on tiles.
#[derive(Debug, Clone, Default)]
pub struct SatelliteDatabase {
    items: HashMap<u16, SatelliteItemInfo>,
}

impl SatelliteDatabase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, id: u16, info: SatelliteItemInfo) {
        self.items.insert(id, info);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn info(&self, id: u16) -> Option<&SatelliteItemInfo> {
        self.items.get(&id)
    }

    /// Protobuf client alone (`ItemDatabase::loadFromProtobuf`):
    /// the object id is both the tile id and the client id, borders
    /// are unknown (materials mark those), classification comes
    /// from appearance flags.
    pub fn from_appearances(appearances: &Appearances) -> Self {
        let mut database = Self::new();
        for object in &appearances.objects {
            let Ok(id) = u16::try_from(object.id) else {
                continue;
            };
            let flags = object.flags.as_ref();
            let mut info = SatelliteItemInfo {
                client_id: id,
                hook_south: flags
                    .and_then(|flags| flags.hook_direction)
                    .is_some_and(|direction| direction == 1),
                hook_east: flags
                    .and_then(|flags| flags.hook_direction)
                    .is_some_and(|direction| direction != 1),
                splash: flags.is_some_and(|flags| flags.liquidpool),
                fluid_container: flags.is_some_and(|flags| flags.liquidcontainer),
                hangable: flags.is_some_and(|flags| flags.hang),
                stackable: flags.is_some_and(|flags| flags.cumulative),
                ..SatelliteItemInfo::default()
            };
            fill_sprite_fields(&mut info, object);
            database.insert(id, info);
        }
        database
    }

    /// The merged item database plus appearances, as the original
    /// holds them: classification and `clientID` from `ItemType`,
    /// the sprite from the appearance with that client id.
    pub fn from_item_database(items: &ItemDatabase, appearances: &Appearances) -> Self {
        let mut database = Self::new();
        for item in items.iter() {
            let mut info = SatelliteItemInfo {
                client_id: item.client_id,
                is_border: item.is_border,
                hook_south: item.hook_south || item.hook == ItemHook::South,
                hook_east: item.hook_east || item.hook == ItemHook::East,
                splash: item.is_splash(),
                fluid_container: item.is_fluid_container(),
                hangable: item.hangable,
                stackable: item.stackable,
                ..SatelliteItemInfo::default()
            };
            if let Some(object) = appearances.object(u32::from(item.client_id)) {
                fill_sprite_fields(&mut info, object);
            }
            database.insert(item.id, info);
        }
        database
    }
}

fn fill_sprite_fields(info: &mut SatelliteItemInfo, object: &crate::appearances::Appearance) {
    if let Some(sprite_info) = object.sprite_info() {
        info.pattern_width = sprite_info.pattern_width;
        info.pattern_height = sprite_info.pattern_height;
        info.pattern_depth = sprite_info.pattern_depth;
        info.layers = sprite_info.layers;
        info.phases = sprite_info
            .animation
            .as_ref()
            .map_or(1, |animation| animation.phases.len().max(1) as u32);
        info.sprite_ids = sprite_info.sprite_ids.clone();
    }
    let (shift_x, shift_y) = object.draw_shift();
    info.shift = (shift_x as i32, shift_y as i32);
}

/// Where satellite rendering gets sprite pixels and sheet sprite
/// sizes (`g_spriteAppearances`).
pub trait SatelliteSprites {
    /// Full sprite image by sprite id, BGRA like [`SpriteImage`];
    /// `None` for an unknown id (the original's invalid `wxImage`).
    fn sprite_image(&mut self, sprite_id: u32) -> Option<SpriteImage>;
    /// Sprite size of the sheet holding `sprite_id`
    /// (`getSheetBySpriteId(..)->getSpriteSize()`).
    fn sheet_sprite_size(&mut self, sprite_id: u32) -> Option<(i32, i32)>;
}

impl SatelliteSprites for SpriteStore {
    fn sprite_image(&mut self, sprite_id: u32) -> Option<SpriteImage> {
        self.get_sprite(sprite_id).ok().flatten()
    }

    fn sheet_sprite_size(&mut self, sprite_id: u32) -> Option<(i32, i32)> {
        let (width, height) = self.catalog.sheet_for(sprite_id)?.layout.sprite_size();
        Some((width as i32, height as i32))
    }
}

/// `CyclopediaSatelliteRenderCache`: tiny and resampled sprites by
/// `(sprite id, footprint origin[, output resolution])`. Failed
/// lookups are not cached, as in the original.
#[derive(Debug, Default)]
pub struct SatelliteRenderCache {
    tiny: HashMap<(u32, i32, i32), Box<[SatellitePixel; 1024]>>,
    sampled: HashMap<(u32, i32, i32, i32), Vec<SatellitePixel>>,
}

impl SatelliteRenderCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tiny_len(&self) -> usize {
        self.tiny.len()
    }

    pub fn sampled_len(&self) -> usize {
        self.sampled.len()
    }
}

/// `resolveStackableCyclopediaSubtype`.
fn stackable_cyclopedia_subtype(subtype: i32) -> i32 {
    match subtype {
        i32::MIN..=0 => 0,
        1..=4 => subtype - 1,
        5..=9 => 4,
        10..=24 => 5,
        25..=49 => 6,
        _ => 7,
    }
}

/// The subtype `Item::getSubtype` reports: the stored count /
/// liquid id, or the creation default (fluid container: none,
/// splash: water, everything else 1).
fn item_subtype(info: &SatelliteItemInfo, item: &Item) -> i32 {
    if let Some(count) = item.count().or(item.legacy_subtype) {
        return i32::from(count);
    }
    if info.fluid_container {
        0
    } else {
        1
    }
}

/// `resolveCyclopediaItemSpriteSample` (+ patterns): the sprite id
/// and footprint origin for one item, or `None` when the type has
/// no client id / sprite or the resolved id is 0. Pattern indices
/// are C++ `%` (sign of the dividend), hangable items take their
/// pattern from the tile's hook items, splash/fluid and stackable
/// items index sprites by subtype bucket. Frame is 0 (see module
/// docs).
fn resolve_item_sprite(
    database: &SatelliteDatabase,
    sprites: &mut dyn SatelliteSprites,
    position: Position,
    tile: &Tile,
    item: &Item,
) -> Option<(u32, i32, i32)> {
    let info = database.info(item.id)?;
    if info.client_id == 0 || info.sprite_ids.is_empty() {
        return None;
    }
    // GameSprite dimensions are uint8_t (truncation first).
    let pattern_width = i32::from(info.pattern_width as u8).max(1);
    let pattern_height = i32::from(info.pattern_height as u8).max(1);
    let pattern_depth = i32::from(info.pattern_depth as u8).max(1);
    let mut pattern_x = position.x % pattern_width;
    let mut pattern_y = position.y % pattern_height;
    let mut pattern_z = position.z % pattern_depth;
    let mut subtype = -1i32;
    if info.splash || info.fluid_container {
        subtype = liquid_subtype(item_subtype(info, item) as u8) as i32;
    } else if info.hangable {
        pattern_y = 0;
        pattern_z = 0;
        pattern_x = if tile_has_hook(database, tile, true) {
            i32::from(pattern_width >= 2)
        } else if tile_has_hook(database, tile, false) {
            if pattern_width >= 3 {
                2
            } else {
                0
            }
        } else {
            0
        };
    } else if info.stackable {
        subtype = stackable_cyclopedia_subtype(item_subtype(info, item));
    }

    // GameSprite::getSpriteID(0, subtype, px, py, pz, frame=0).
    let index = if subtype >= 0 {
        subtype as i64
    } else {
        let phases = i64::from(info.phases.max(1));
        let frame = 0i64 % phases;
        (((frame * i64::from(pattern_depth) + i64::from(pattern_z)) * i64::from(pattern_height)
            + i64::from(pattern_y))
            * i64::from(pattern_width)
            + i64::from(pattern_x))
            * i64::from(info.layers as u8).max(1)
    };
    // The wrap bound is numsprites (layers x patterns x phases,
    // uint8_t dimensions), not the id list length; the original
    // pads the list to it with 0 and ids past it are unreachable.
    let count = (i64::from(info.layers as u8)
        * i64::from(info.pattern_width as u8)
        * i64::from(info.pattern_height as u8)
        * i64::from(info.pattern_depth as u8)
        * i64::from(info.phases.max(1) as u8))
    .max(1);
    // C++ casts the (possibly negative) index to uint32_t, then
    // wraps modulo the sprite count (1 sprite: index 0).
    let mut index = index as i32 as u32 as i64;
    if index >= count {
        index = if count == 1 { 0 } else { index % count };
    }
    let sprite_id = info.sprite_ids.get(index as usize).copied().unwrap_or(0);
    if sprite_id == 0 {
        return None;
    }
    // GameSprite::getDrawOffset: shift + sheet sprite size - 32,
    // (0, 0) when the first sprite's sheet is unknown.
    let origin = match sprites.sheet_sprite_size(info.sprite_ids[0]) {
        Some((width, height)) => (
            info.shift.0 + width - BASE_PIXELS_PER_SQUARE,
            info.shift.1 + height - BASE_PIXELS_PER_SQUARE,
        ),
        None => (0, 0),
    };
    Some((sprite_id, origin.0, origin.1))
}

/// `Tile::hasProperty(HOOK_SOUTH/HOOK_EAST)`: any item on the tile
/// (ground included) whose type hooks that way.
fn tile_has_hook(database: &SatelliteDatabase, tile: &Tile, south: bool) -> bool {
    tile.ground.iter().chain(tile.items.iter()).any(|item| {
        database.info(item.id).is_some_and(|info| {
            if south {
                info.hook_south
            } else {
                info.hook_east
            }
        })
    })
}

/// `sampleSpriteToTiny`: the 32x32 footprint at the origin inside
/// the sprite image. Magenta pixels first become the
/// `icon_background` grey (`getWxImageBySpriteId(id, true)`), then
/// edge-connected opaque black is forced transparent; interior
/// black detail survives. `None` for an empty image.
pub fn sample_sprite_to_tiny(
    image: &SpriteImage,
    footprint_origin_x: i32,
    footprint_origin_y: i32,
    icon_background: u8,
) -> Option<Box<[SatellitePixel; 1024]>> {
    let (width, height) = (image.width as i32, image.height as i32);
    if width <= 0 || height <= 0 || image.pixels.len() < (width * height * 4) as usize {
        return None;
    }
    // RGBA view with the magenta replacement applied.
    let pixel = |x: i32, y: i32| -> SatellitePixel {
        let index = ((y * width + x) * 4) as usize;
        let (b, g, r, a) = (
            image.pixels[index],
            image.pixels[index + 1],
            image.pixels[index + 2],
            image.pixels[index + 3],
        );
        let color = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
        if color == 0xFF00FF || color == 0xD000CF {
            SatellitePixel {
                r: icon_background,
                g: icon_background,
                b: icon_background,
                a,
            }
        } else {
            SatellitePixel { r, g, b, a }
        }
    };
    let is_opaque_black = |x: i32, y: i32| -> bool {
        if x < 0 || y < 0 || x >= width || y >= height {
            return false;
        }
        let pixel = pixel(x, y);
        pixel.a != 0 && pixel.r == 0 && pixel.g == 0 && pixel.b == 0
    };

    let mut edge_black = vec![false; (width * height) as usize];
    let mut queue: Vec<i32> = Vec::new();
    let enqueue = |x: i32, y: i32, edge_black: &mut Vec<bool>, queue: &mut Vec<i32>| {
        if !is_opaque_black(x, y) {
            return;
        }
        let index = (y * width + x) as usize;
        if edge_black[index] {
            return;
        }
        edge_black[index] = true;
        queue.push(index as i32);
    };
    for x in 0..width {
        enqueue(x, 0, &mut edge_black, &mut queue);
        enqueue(x, height - 1, &mut edge_black, &mut queue);
    }
    for y in 1..height - 1 {
        enqueue(0, y, &mut edge_black, &mut queue);
        enqueue(width - 1, y, &mut edge_black, &mut queue);
    }
    let mut head = 0;
    while head < queue.len() {
        let index = queue[head];
        head += 1;
        let (x, y) = (index % width, index / width);
        for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
            if nx < 0 || ny < 0 || nx >= width || ny >= height || !is_opaque_black(nx, ny) {
                continue;
            }
            let neighbour = (ny * width + nx) as usize;
            if edge_black[neighbour] {
                continue;
            }
            edge_black[neighbour] = true;
            queue.push(neighbour as i32);
        }
    }

    let mut tiny = Box::new([SatellitePixel::default(); 1024]);
    for row in 0..BASE_PIXELS_PER_SQUARE {
        for col in 0..BASE_PIXELS_PER_SQUARE {
            let (source_x, source_y) = (footprint_origin_x + col, footprint_origin_y + row);
            if source_x < 0 || source_y < 0 || source_x >= width || source_y >= height {
                continue;
            }
            let mut sampled = pixel(source_x, source_y);
            if edge_black[(source_y * width + source_x) as usize] {
                sampled.a = 0;
            }
            if sampled.a == 0 {
                sampled.r = 0;
                sampled.g = 0;
                sampled.b = 0;
            }
            tiny[(row * BASE_PIXELS_PER_SQUARE + col) as usize] = sampled;
        }
    }
    Some(tiny)
}

/// `resampleTinySprite`: area-weighted downsample of the 32x32
/// footprint to `output_pixels_per_square` (1..=32), alpha-weighted
/// colour, nearest-centre fallback colour when fully transparent.
pub fn resample_tiny_sprite(
    tiny: &[SatellitePixel; 1024],
    output_pixels_per_square: i32,
) -> Option<Vec<SatellitePixel>> {
    if !(1..=BASE_PIXELS_PER_SQUARE).contains(&output_pixels_per_square) {
        return None;
    }
    let clamp_channel = |value: f64| -> u8 { (value.round() as i32).clamp(0, 255) as u8 };
    let base = f64::from(BASE_PIXELS_PER_SQUARE);
    let output = f64::from(output_pixels_per_square);
    let mut sampled = vec![
        SatellitePixel::default();
        (output_pixels_per_square * output_pixels_per_square) as usize
    ];
    for row in 0..output_pixels_per_square {
        let sy0 = f64::from(row) * base / output;
        let sy1 = f64::from(row + 1) * base / output;
        let sy_begin = (sy0.floor() as i32).clamp(0, BASE_PIXELS_PER_SQUARE - 1);
        let sy_end = (sy1.ceil() as i32).clamp(sy_begin + 1, BASE_PIXELS_PER_SQUARE);
        for col in 0..output_pixels_per_square {
            let sx0 = f64::from(col) * base / output;
            let sx1 = f64::from(col + 1) * base / output;
            let sx_begin = (sx0.floor() as i32).clamp(0, BASE_PIXELS_PER_SQUARE - 1);
            let sx_end = (sx1.ceil() as i32).clamp(sx_begin + 1, BASE_PIXELS_PER_SQUARE);
            let cell_area = ((sx1 - sx0) * (sy1 - sy0)).max(0.000001);
            let (mut weighted_r, mut weighted_g, mut weighted_b) = (0.0, 0.0, 0.0);
            let (mut weighted_alpha, mut weighted_color_alpha) = (0.0, 0.0);
            for sy in sy_begin..sy_end {
                let y_overlap = (sy1.min(f64::from(sy + 1)) - sy0.max(f64::from(sy))).max(0.0);
                if y_overlap <= 0.0 {
                    continue;
                }
                for sx in sx_begin..sx_end {
                    let x_overlap = (sx1.min(f64::from(sx + 1)) - sx0.max(f64::from(sx))).max(0.0);
                    if x_overlap <= 0.0 {
                        continue;
                    }
                    let area_weight = x_overlap * y_overlap;
                    let source = &tiny[(sy * BASE_PIXELS_PER_SQUARE + sx) as usize];
                    weighted_alpha += area_weight * f64::from(source.a);
                    if source.a == 0 {
                        continue;
                    }
                    let alpha_weight = area_weight * (f64::from(source.a) / 255.0);
                    weighted_color_alpha += alpha_weight;
                    weighted_r += f64::from(source.r) * alpha_weight;
                    weighted_g += f64::from(source.g) * alpha_weight;
                    weighted_b += f64::from(source.b) * alpha_weight;
                }
            }
            let out = &mut sampled[(row * output_pixels_per_square + col) as usize];
            out.a = clamp_channel(weighted_alpha / cell_area);
            if weighted_color_alpha > 0.0 {
                out.r = clamp_channel(weighted_r / weighted_color_alpha);
                out.g = clamp_channel(weighted_g / weighted_color_alpha);
                out.b = clamp_channel(weighted_b / weighted_color_alpha);
            } else {
                let fallback_x =
                    (((sx0 + sx1) * 0.5 - 0.5).round() as i32).clamp(0, BASE_PIXELS_PER_SQUARE - 1);
                let fallback_y =
                    (((sy0 + sy1) * 0.5 - 0.5).round() as i32).clamp(0, BASE_PIXELS_PER_SQUARE - 1);
                let fallback = &tiny[(fallback_y * BASE_PIXELS_PER_SQUARE + fallback_x) as usize];
                out.r = fallback.r;
                out.g = fallback.g;
                out.b = fallback.b;
            }
        }
    }
    Some(sampled)
}

/// `blendTinyPixel`: source-over with the original's integer
/// rounding.
fn blend_pixel(dst: &mut SatellitePixel, src: &SatellitePixel) {
    let src_alpha = i32::from(src.a);
    if src_alpha <= 0 {
        return;
    }
    if src_alpha >= 255 {
        *dst = SatellitePixel { a: 255, ..*src };
        return;
    }
    let dst_alpha = i32::from(dst.a);
    let inv_src_alpha = 255 - src_alpha;
    let out_alpha = src_alpha + (dst_alpha * inv_src_alpha + 127) / 255;
    if out_alpha <= 0 {
        *dst = SatellitePixel::default();
        return;
    }
    let dst_scaled_alpha = (dst_alpha * inv_src_alpha + 127) / 255;
    let channel = |src_channel: u8, dst_channel: u8| -> u8 {
        let out = i32::from(src_channel) * src_alpha + i32::from(dst_channel) * dst_scaled_alpha;
        ((out + out_alpha / 2) / out_alpha) as u8
    };
    dst.r = channel(src.r, dst.r);
    dst.g = channel(src.g, dst.g);
    dst.b = channel(src.b, dst.b);
    dst.a = out_alpha as u8;
}

/// `resolveCyclopediaSatelliteBasePixel`: reclassify a minimap
/// colour into the satellite palette. Always succeeds, alpha 255.
pub fn satellite_base_pixel(red: u8, green: u8, blue: u8) -> SatellitePixel {
    let (r, g, b) = (i32::from(red), i32::from(green), i32::from(blue));
    let pixel = |r: u8, g: u8, b: u8| SatellitePixel { r, g, b, a: 255 };
    // isCyclopediaRedDominantColor
    if red >= 180 && r * 5 >= g * 8 && r * 5 >= b * 8 {
        return pixel(113, 110, 110);
    }
    if blue >= 120 && b >= r + 35 && green >= 70 {
        return pixel(
            SATELLITE_SEA_COLOR[0],
            SATELLITE_SEA_COLOR[1],
            SATELLITE_SEA_COLOR[2],
        );
    }
    let min_channel = r.min(g).min(b);
    let max_channel = r.max(g).max(b);
    if min_channel >= 200 {
        return pixel(231, 240, 242);
    }
    if max_channel - min_channel <= 24 && max_channel >= 80 {
        return if max_channel >= 135 {
            pixel(130, 131, 131)
        } else {
            pixel(113, 110, 110)
        };
    }
    if red >= 190 && green >= 150 && blue >= 95 && r >= g && g >= b {
        return pixel(227, 204, 141);
    }
    if g >= r + 35 && g >= b + 25 {
        return if green >= 185 {
            pixel(76, 109, 30)
        } else if green >= 135 {
            pixel(78, 112, 34)
        } else {
            pixel(75, 101, 34)
        };
    }
    if r >= g && g >= b && red >= 90 {
        return pixel(90, 50, 22);
    }
    let luminance = (r * 30 + g * 59 + b * 11 + 50) / 100;
    pixel(
        ((r + luminance) / 4).clamp(0, 255) as u8,
        ((g + luminance * 2) / 4).clamp(0, 255) as u8,
        ((b + luminance) / 4).clamp(0, 255) as u8,
    )
}

/// `finalizeCyclopediaSatellitePixels`: any alpha > 0 becomes 255;
/// fully transparent pixels optionally become opaque sea.
fn finalize_pixels(raster: &mut Raster, fill_empty_with_sea: bool) {
    let Some(alpha) = &mut raster.alpha else {
        return;
    };
    for (index, alpha) in alpha.iter_mut().enumerate() {
        if *alpha > 0 {
            *alpha = 255;
        } else if fill_empty_with_sea {
            raster.rgb[index * 3..index * 3 + 3].copy_from_slice(&SATELLITE_SEA_COLOR);
            *alpha = 255;
        }
    }
}

/// `collectCyclopediaDrawItems`: ground first, then border items,
/// then the rest, each in tile order.
fn draw_items<'a>(database: &SatelliteDatabase, tile: &'a Tile) -> Vec<&'a Item> {
    let mut items = Vec::with_capacity(tile.items.len() + 1);
    if let Some(ground) = &tile.ground {
        items.push(ground);
    }
    for pass_border in [true, false] {
        for item in &tile.items {
            let is_border = database.info(item.id).is_some_and(|info| info.is_border);
            if is_border == pass_border {
                items.push(item);
            }
        }
    }
    items
}

/// `buildCyclopediaSatelliteChunk`: render one satellite chunk at
/// `pixels_per_square` (clamped to 0.5..=32, rendered at its ceil,
/// then resampled to the exact request) over the 1px-per-tile
/// `minimap_chunk`. Ground-floor chunks fill empty pixels with
/// opaque sea; other floors keep them transparent. `None` for a
/// non-positive area or a failed final resample — the caller falls
/// back to the resampled minimap chunk, as in the original.
#[allow(clippy::too_many_arguments)]
pub fn build_satellite_chunk(
    map: &Map,
    database: &SatelliteDatabase,
    sprites: &mut dyn SatelliteSprites,
    cache: &mut SatelliteRenderCache,
    area: &ChunkArea,
    pixels_per_square: f64,
    minimap_chunk: &Raster,
    icon_background: u8,
) -> Option<Raster> {
    if area.width <= 0 || area.height <= 0 {
        return None;
    }
    let requested =
        pixels_per_square.clamp(MIN_PIXELS_PER_SQUARE, f64::from(BASE_PIXELS_PER_SQUARE));
    let output_pps = (requested.ceil() as i32).clamp(1, BASE_PIXELS_PER_SQUARE);
    let out_width = area.width * output_pps;
    let out_height = area.height * output_pps;
    let mut raster = Raster {
        width: out_width,
        height: out_height,
        rgb: vec![0; (out_width * out_height * 3) as usize],
        alpha: Some(vec![0; (out_width * out_height) as usize]),
    };

    // Tiles in the chunk plus the south/east neighbour ring whose
    // sprites spill in, indexed for the per-pixel walk.
    let mut tiles: HashMap<Position, &Tile> = HashMap::new();
    let start = Position::new(area.start_x, area.start_y, area.floor);
    let end = Position::new(
        area.start_x.saturating_add(area.width),
        area.start_y.saturating_add(area.height),
        area.floor,
    );
    for (position, tile) in map.tiles.range(start..=end) {
        if position.x >= area.start_x
            && position.x <= end.x
            && position.y >= area.start_y
            && position.y <= end.y
            && is_valid_tile_position(*position)
        {
            tiles.insert(*position, tile);
        }
    }

    for y in 0..area.height {
        for x in 0..area.width {
            let position = Position::new(area.start_x + x, area.start_y + y, area.floor);
            let Some(tile) = tiles.get(&position) else {
                continue;
            };
            if !has_tile_data(tile) {
                continue;
            }
            // Base colour from the minimap pixel (alpha 0 = none).
            if x < minimap_chunk.width && y < minimap_chunk.height {
                let index = (y * minimap_chunk.width + x) as usize;
                let alpha_ok = minimap_chunk
                    .alpha
                    .as_ref()
                    .map_or(true, |alpha| alpha.get(index).copied().unwrap_or(0) != 0);
                if alpha_ok && minimap_chunk.rgb.len() >= (index + 1) * 3 {
                    let base = satellite_base_pixel(
                        minimap_chunk.rgb[index * 3],
                        minimap_chunk.rgb[index * 3 + 1],
                        minimap_chunk.rgb[index * 3 + 2],
                    );
                    for py in 0..output_pps {
                        for px in 0..output_pps {
                            let out_index =
                                ((y * output_pps + py) * out_width + x * output_pps + px) as usize;
                            raster.rgb[out_index * 3] = base.r;
                            raster.rgb[out_index * 3 + 1] = base.g;
                            raster.rgb[out_index * 3 + 2] = base.b;
                            if let Some(alpha) = &mut raster.alpha {
                                alpha[out_index] = base.a;
                            }
                        }
                    }
                }
            }

            for source_dy in 0..=1 {
                for source_dx in 0..=1 {
                    let source_position =
                        Position::new(position.x + source_dx, position.y + source_dy, area.floor);
                    let Some(source_tile) = tiles.get(&source_position) else {
                        continue;
                    };
                    if !has_tile_data(source_tile) {
                        continue;
                    }
                    for item in draw_items(database, source_tile) {
                        let Some((sprite_id, origin_x, origin_y)) = resolve_item_sprite(
                            database,
                            sprites,
                            source_position,
                            source_tile,
                            item,
                        ) else {
                            continue;
                        };
                        let key = (
                            sprite_id,
                            origin_x - source_dx * BASE_PIXELS_PER_SQUARE,
                            origin_y - source_dy * BASE_PIXELS_PER_SQUARE,
                        );
                        let sampled_key = (key.0, key.1, key.2, output_pps);
                        if !cache.sampled.contains_key(&sampled_key) {
                            if let Entry::Vacant(entry) = cache.tiny.entry(key) {
                                let Some(image) = sprites.sprite_image(sprite_id) else {
                                    continue;
                                };
                                let Some(tiny) =
                                    sample_sprite_to_tiny(&image, key.1, key.2, icon_background)
                                else {
                                    continue;
                                };
                                entry.insert(tiny);
                            }
                            let Some(sampled) = resample_tiny_sprite(&cache.tiny[&key], output_pps)
                            else {
                                continue;
                            };
                            cache.sampled.insert(sampled_key, sampled);
                        }
                        let sampled = &cache.sampled[&sampled_key];
                        for py in 0..output_pps {
                            for px in 0..output_pps {
                                let src = &sampled[(py * output_pps + px) as usize];
                                if src.a == 0 {
                                    continue;
                                }
                                let out_index = ((y * output_pps + py) * out_width
                                    + x * output_pps
                                    + px) as usize;
                                let mut dst = SatellitePixel {
                                    r: raster.rgb[out_index * 3],
                                    g: raster.rgb[out_index * 3 + 1],
                                    b: raster.rgb[out_index * 3 + 2],
                                    a: raster.alpha.as_ref().map_or(0, |alpha| alpha[out_index]),
                                };
                                blend_pixel(&mut dst, src);
                                raster.rgb[out_index * 3] = dst.r;
                                raster.rgb[out_index * 3 + 1] = dst.g;
                                raster.rgb[out_index * 3 + 2] = dst.b;
                                if let Some(alpha) = &mut raster.alpha {
                                    alpha[out_index] = dst.a;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    finalize_pixels(&mut raster, area.floor == GROUND_FLOOR);
    let mut resampled = resample_chunk(&raster, area.width, area.height, requested)?;
    finalize_pixels(&mut resampled, false);
    Some(resampled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::ItemAttribute;

    fn solid_image(width: u32, height: u32, rgba: [u8; 4]) -> SpriteImage {
        let mut pixels = Vec::new();
        for _ in 0..width * height {
            // BGRA storage.
            pixels.extend_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        }
        SpriteImage {
            width,
            height,
            pixels,
        }
    }

    #[derive(Default)]
    struct FakeSprites {
        images: HashMap<u32, SpriteImage>,
        sizes: HashMap<u32, (i32, i32)>,
    }

    impl SatelliteSprites for FakeSprites {
        fn sprite_image(&mut self, sprite_id: u32) -> Option<SpriteImage> {
            self.images.get(&sprite_id).cloned()
        }
        fn sheet_sprite_size(&mut self, sprite_id: u32) -> Option<(i32, i32)> {
            self.sizes.get(&sprite_id).copied()
        }
    }

    fn info(sprite_ids: Vec<u32>) -> SatelliteItemInfo {
        SatelliteItemInfo {
            client_id: 100,
            pattern_width: 1,
            pattern_height: 1,
            pattern_depth: 1,
            layers: 1,
            phases: 1,
            sprite_ids,
            ..SatelliteItemInfo::default()
        }
    }

    #[test]
    fn base_pixel_palette() {
        // Red-dominant -> stone grey.
        assert_eq!(satellite_base_pixel(200, 50, 50).r, 113);
        // Blue-dominant -> sea.
        assert_eq!(
            satellite_base_pixel(51, 102, 153),
            SatellitePixel {
                r: 39,
                g: 77,
                b: 166,
                a: 255
            }
        );
        // Near-white -> snow.
        assert_eq!(satellite_base_pixel(220, 220, 220).r, 231);
        // Grey bands.
        assert_eq!(satellite_base_pixel(140, 140, 140).r, 130);
        assert_eq!(satellite_base_pixel(100, 100, 100).r, 113);
        // Sand.
        assert_eq!(satellite_base_pixel(210, 180, 120).r, 227);
        // Grass bands.
        assert_eq!(satellite_base_pixel(50, 200, 50).g, 109);
        assert_eq!(satellite_base_pixel(50, 150, 50).g, 112);
        assert_eq!(satellite_base_pixel(50, 100, 50).g, 101);
        // Brown.
        assert_eq!(satellite_base_pixel(120, 80, 40).r, 90);
        // Fallback luminance mix: (10+..) computed by hand.
        let fallback = satellite_base_pixel(10, 20, 30);
        let luminance = (10 * 30 + 20 * 59 + 30 * 11 + 50) / 100;
        assert_eq!(fallback.r, ((10 + luminance) / 4) as u8);
        assert_eq!(fallback.g, ((20 + luminance * 2) / 4) as u8);
        assert_eq!(fallback.a, 255);
    }

    #[test]
    fn tiny_sampling_edge_black_and_magenta() {
        // 32x32: black border, red interior with one interior black
        // pixel, one magenta pixel.
        let mut image = solid_image(32, 32, [255, 0, 0, 255]);
        let set = |image: &mut SpriteImage, x: u32, y: u32, rgba: [u8; 4]| {
            let index = ((y * 32 + x) * 4) as usize;
            image.pixels[index..index + 4].copy_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        };
        for i in 0..32 {
            set(&mut image, i, 0, [0, 0, 0, 255]);
            set(&mut image, i, 31, [0, 0, 0, 255]);
            set(&mut image, 0, i, [0, 0, 0, 255]);
            set(&mut image, 31, i, [0, 0, 0, 255]);
        }
        set(&mut image, 16, 16, [0, 0, 0, 255]);
        set(&mut image, 10, 10, [255, 0, 255, 255]);
        let tiny = sample_sprite_to_tiny(&image, 0, 0, 0).expect("tiny");
        assert_eq!(tiny[0].a, 0, "edge black transparent");
        assert_eq!(tiny[16 * 32 + 16].a, 255, "interior black kept");
        assert_eq!(tiny[16 * 32 + 16].r, 0);
        // Magenta -> icon background 0 = black, but interior, so kept.
        assert_eq!(tiny[10 * 32 + 10].a, 255);
        assert_eq!(tiny[10 * 32 + 10].r, 0);
        // With a grey background the magenta pixel is grey.
        let tiny = sample_sprite_to_tiny(&image, 0, 0, 88).expect("tiny");
        assert_eq!(tiny[10 * 32 + 10].r, 88);
        // Footprint origin shifts the window; outside is transparent.
        let tiny = sample_sprite_to_tiny(&image, 16, 16, 0).expect("tiny");
        assert_eq!(tiny[0].r, 0); // the interior black pixel
        assert_eq!(tiny[31 * 32 + 31].a, 0);
    }

    #[test]
    fn resample_tiny_weighted() {
        let mut tiny = Box::new([SatellitePixel::default(); 1024]);
        for pixel in tiny.iter_mut() {
            *pixel = SatellitePixel {
                r: 100,
                g: 50,
                b: 0,
                a: 255,
            };
        }
        let sampled = resample_tiny_sprite(&tiny, 2).expect("sampled");
        assert_eq!(sampled.len(), 4);
        assert!(sampled.iter().all(|p| p.r == 100 && p.a == 255));
        // Half transparent: alpha halves, colour stays.
        for pixel in tiny.iter_mut().take(512) {
            pixel.a = 0;
            pixel.r = 0;
        }
        let sampled = resample_tiny_sprite(&tiny, 1).expect("sampled");
        assert_eq!(sampled[0].a, 128); // 127.5 rounds away from zero
        assert_eq!(sampled[0].r, 100);
        assert!(resample_tiny_sprite(&tiny, 0).is_none());
        assert!(resample_tiny_sprite(&tiny, 33).is_none());
    }

    #[test]
    fn blend_rounding() {
        let mut dst = SatellitePixel {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        };
        blend_pixel(
            &mut dst,
            &SatellitePixel {
                r: 255,
                g: 255,
                b: 255,
                a: 128,
            },
        );
        assert_eq!(dst.a, 255);
        assert_eq!(dst.r, 128);
        let mut dst = SatellitePixel::default();
        blend_pixel(
            &mut dst,
            &SatellitePixel {
                r: 10,
                g: 20,
                b: 30,
                a: 0,
            },
        );
        assert_eq!(dst, SatellitePixel::default());
    }

    #[test]
    fn sprite_selection_patterns_and_subtypes() {
        let mut database = SatelliteDatabase::new();
        let mut patterned = info(vec![10, 11, 12, 13]);
        patterned.pattern_width = 2;
        patterned.pattern_height = 2;
        database.insert(1, patterned);
        // pattern_width carries the subtype buckets, so
        // numsprites covers every subtype index.
        let mut stackable = info((20..28).collect());
        stackable.stackable = true;
        stackable.pattern_width = 8;
        database.insert(2, stackable);
        let mut splash = info((30..41).collect());
        splash.splash = true;
        splash.pattern_width = 11;
        database.insert(3, splash);
        let mut hangable = info(vec![40, 41, 42]);
        hangable.hangable = true;
        hangable.pattern_width = 3;
        database.insert(4, hangable);
        let mut hook = info(vec![50]);
        hook.hook_south = true;
        database.insert(5, hook);
        let mut sprites = FakeSprites::default();
        sprites.sizes.insert(10, (64, 32));
        let tile = Tile::default();
        // Pattern (x%2, y%2): index = py*2+px.
        let resolved = resolve_item_sprite(
            &database,
            &mut sprites,
            Position::new(3, 4, 7),
            &tile,
            &Item::new(1),
        )
        .expect("resolved");
        assert_eq!(resolved.0, 11);
        // Draw offset: shift 0 + (64-32, 32-32).
        assert_eq!((resolved.1, resolved.2), (32, 0));
        // Stackable count 30 -> bucket 6.
        let mut item = Item::new(2);
        item.attributes.push(ItemAttribute::Count(30));
        assert_eq!(
            resolve_item_sprite(
                &database,
                &mut sprites,
                Position::new(0, 0, 7),
                &tile,
                &item
            )
            .expect("resolved")
            .0,
            26
        );
        // Splash default subtype water -> sprite subtype 1.
        assert_eq!(
            resolve_item_sprite(
                &database,
                &mut sprites,
                Position::new(0, 0, 7),
                &tile,
                &Item::new(3)
            )
            .expect("resolved")
            .0,
            31
        );
        // Hangable with a south-hook item on the tile -> pattern 1.
        let tile = Tile {
            items: vec![Item::new(5)],
            ..Tile::default()
        };
        assert_eq!(
            resolve_item_sprite(
                &database,
                &mut sprites,
                Position::new(9, 9, 7),
                &tile,
                &Item::new(4)
            )
            .expect("resolved")
            .0,
            41
        );
        // Unknown type / zero client id -> None.
        assert!(resolve_item_sprite(
            &database,
            &mut sprites,
            Position::new(0, 0, 7),
            &tile,
            &Item::new(99)
        )
        .is_none());
    }

    #[test]
    fn build_chunk_ground_sea_and_neighbour_spill() {
        let mut database = SatelliteDatabase::new();
        database.insert(1, info(vec![10]));
        let mut sprites = FakeSprites::default();
        // 64x32 sprite: left half green, right half transparent.
        let mut image = solid_image(64, 32, [0, 200, 0, 255]);
        for y in 0..32u32 {
            for x in 32..64u32 {
                let index = ((y * 64 + x) * 4) as usize;
                image.pixels[index + 3] = 0;
            }
        }
        sprites.images.insert(10, image);
        sprites.sizes.insert(10, (64, 32));

        let mut map = Map::default();
        let tile = Tile {
            ground: Some(Item::new(1)),
            ..Tile::default()
        };
        map.tiles.insert(Position::new(100, 100, 7), tile);
        let neighbour = Tile {
            ground: Some(Item::new(1)),
            ..Tile::default()
        };
        map.tiles.insert(Position::new(101, 100, 7), neighbour);

        let area = ChunkArea {
            floor: 7,
            start_x: 100,
            start_y: 100,
            width: 1,
            height: 1,
        };
        let minimap = Raster {
            width: 1,
            height: 1,
            rgb: vec![51, 102, 153],
            alpha: None,
        };
        let mut cache = SatelliteRenderCache::new();
        let chunk = build_satellite_chunk(
            &map,
            &database,
            &mut sprites,
            &mut cache,
            &area,
            2.0,
            &minimap,
            0,
        )
        .expect("chunk");
        assert_eq!((chunk.width, chunk.height), (2, 2));
        // Own item footprint origin (32,0) samples the transparent
        // right half; the east neighbour shifted by -32 samples
        // x=0..32, the green half, so the tile ends green.
        assert_eq!(chunk.pixel(0, 0), [0, 200, 0]);
        assert_eq!(chunk.alpha.as_ref().map(|a| a[0]), Some(255));

        // Empty ground-floor chunk: opaque sea. Empty upper floor:
        // transparent.
        let empty = Map::default();
        let chunk = build_satellite_chunk(
            &empty,
            &database,
            &mut sprites,
            &mut cache,
            &area,
            1.0,
            &minimap,
            0,
        )
        .expect("chunk");
        assert_eq!(chunk.pixel(0, 0), SATELLITE_SEA_COLOR);
        let upper = ChunkArea { floor: 6, ..area };
        let chunk = build_satellite_chunk(
            &empty,
            &database,
            &mut sprites,
            &mut cache,
            &upper,
            1.0,
            &minimap,
            0,
        )
        .expect("chunk");
        assert_eq!(chunk.alpha.as_ref().map(|a| a[0]), Some(0));
    }
}
