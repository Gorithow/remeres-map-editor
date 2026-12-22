//! Bitmap-to-map conversion, ported headlessly from
//! `bitmap_to_map_converter.cpp` and the non-widget logic of
//! `bitmap_to_map_window.cpp`: colour detection by tolerance buckets,
//! brush auto-suggestion from minimap colours, RGB/hue matching,
//! ground placement plus a borderize pass as one undoable action,
//! image rotate/flip/crop/scale, and the preset XML format.
//!
//! The window itself (preview, colour list, crop drag) is GUI work
//! in `rme-app`; everything it computes lives here, including image
//! file decoding ([`decode_image`], PNG/BMP/JPEG like the window's
//! browse filter). [`RgbaImage`] is the decoded form (the
//! original's `wxImage`, RGB plus optional alpha; alpha 255
//! everywhere when the source has none).
//!
//! Deviations, all where the original is internally inconsistent:
//! - `ColorMapping::matchMode` is per-mapping in the struct but the
//!   converter only ever reads the global mode; same here.
//! - Colour detection sorts by pixel count with a stable sort; the
//!   original's `std::sort` leaves equal counts unspecified.
//! - Preset load clamps scale/match-mode indices and the spin
//!   values (tolerance, offsets) the way the window clamps them
//!   against its choice/spin controls.
//! - The converter's two actions (place, then borderize) in one
//!   `ACTION_DRAW` batch are a single action here; undo, grouping
//!   (stacking delay 0) and the placed/skipped counts are the same,
//!   but unchanged borderize targets produce no change entry where
//!   the original records a deep-copied tile, and there is no load
//!   bar (the GUI conversion is synchronous).

use std::collections::{BTreeMap, BTreeSet};

use rme_core::{Map, Position};
use rme_data::{color_to_rgb, ItemDatabase, MaterialsDatabase};

use crate::{Action, ActionBuilder, GroundBrushes};

/// `kAchromaticDelta`: below this RGB spread a colour has no hue.
const ACHROMATIC_DELTA: f32 = 0.05;
/// `BitmapToMapWindow::MAX_COLORS`.
pub const MAX_DETECTED_COLORS: usize = 256;
/// The window's scale choices, in order.
pub const SCALE_FACTORS: [f64; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];

/// A decoded image: row-major RGBA, alpha 255 when opaque.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 4]>,
}

impl RgbaImage {
    /// `None` when the pixel count does not match the dimensions
    /// (the original's invalid `wxImage`).
    pub fn new(width: u32, height: u32, pixels: Vec<[u8; 4]>) -> Option<Self> {
        (u64::from(width) * u64::from(height) == pixels.len() as u64).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.pixels.get((y * self.width + x) as usize).copied()
    }

    /// `wxImage::Rotate90(clockwise)`.
    pub fn rotate90(&self, clockwise: bool) -> Self {
        let (width, height) = (self.height, self.width);
        let mut pixels = vec![[0; 4]; self.pixels.len()];
        for y in 0..self.height {
            for x in 0..self.width {
                let (nx, ny) = if clockwise {
                    (self.height - 1 - y, x)
                } else {
                    (y, self.width - 1 - x)
                };
                pixels[(ny * width + nx) as usize] = self.pixels[(y * self.width + x) as usize];
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// `wxImage::Mirror(true)`: horizontal flip.
    pub fn flip_horizontal(&self) -> Self {
        let mut pixels = vec![[0; 4]; self.pixels.len()];
        for y in 0..self.height {
            for x in 0..self.width {
                pixels[(y * self.width + (self.width - 1 - x)) as usize] =
                    self.pixels[(y * self.width + x) as usize];
            }
        }
        Self {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// `wxImage::GetSubImage`; `None` when the rectangle leaves the
    /// image (the window clamps its crop selection before calling).
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Option<Self> {
        if x.checked_add(width)? > self.width || y.checked_add(height)? > self.height {
            return None;
        }
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for row in y..y + height {
            let start = (row * self.width + x) as usize;
            pixels.extend_from_slice(&self.pixels[start..start + width as usize]);
        }
        Self::new(width, height, pixels)
    }

    /// `wxImage::Rescale(..., wxIMAGE_QUALITY_NEAREST)`.
    pub fn scale_nearest(&self, width: u32, height: u32) -> Self {
        if width == 0 || height == 0 || self.width == 0 || self.height == 0 {
            return Self {
                width: 0,
                height: 0,
                pixels: Vec::new(),
            };
        }
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            let source_y = y * self.height / height;
            for x in 0..width {
                let source_x = x * self.width / width;
                pixels.push(self.pixels[(source_y * self.width + source_x) as usize]);
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// The window's generate-time scaling: one of [`SCALE_FACTORS`]
    /// by choice index, dimensions rounded and at least 1.
    pub fn scaled_by_choice(&self, scale_index: usize) -> Self {
        let Some(&factor) = SCALE_FACTORS.get(scale_index) else {
            return self.clone();
        };
        if factor == 1.0 {
            return self.clone();
        }
        let width = ((f64::from(self.width) * factor).round() as u32).max(1);
        let height = ((f64::from(self.height) * factor).round() as u32).max(1);
        self.scale_nearest(width, height)
    }
}

/// Decode PNG/BMP/JPEG bytes (the original's `wxImage::LoadFile`
/// behind the window's browse filter) into RGBA.
pub fn decode_image(bytes: &[u8]) -> Result<RgbaImage, String> {
    let decoded = image::load_from_memory(bytes).map_err(|error| error.to_string())?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    let pixels: Vec<[u8; 4]> = rgba.pixels().map(|pixel| pixel.0).collect();
    RgbaImage::new(width, height, pixels).ok_or_else(|| "Invalid image.".to_owned())
}

/// `MatchMode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MatchMode {
    #[default]
    PixelRgb,
    HueHsl,
}

/// `ColorMapping`: one detected colour assigned to a ground brush.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColorMapping {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub brush_name: String,
    pub ignore: bool,
}

/// `DetectedColor` from the window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetectedColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub pixel_count: usize,
    pub suggested_brush: String,
    pub ignore: bool,
}

impl DetectedColor {
    pub fn to_hex(&self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// `DetectedColor::matches`: Manhattan RGB distance within
    /// tolerance (used by the preview readout and preset recount,
    /// regardless of match mode).
    pub fn matches(&self, r: u8, g: u8, b: u8, tolerance: i32) -> bool {
        rgb_distance([self.r, self.g, self.b], [r, g, b]) <= tolerance
    }

    pub fn mapping(&self) -> ColorMapping {
        ColorMapping {
            r: self.r,
            g: self.g,
            b: self.b,
            brush_name: self.suggested_brush.clone(),
            ignore: self.ignore,
        }
    }
}

fn rgb_distance(a: [u8; 3], b: [u8; 3]) -> i32 {
    (i32::from(a[0]) - i32::from(b[0])).abs()
        + (i32::from(a[1]) - i32::from(b[1])).abs()
        + (i32::from(a[2]) - i32::from(b[2])).abs()
}

/// `rgbToHue`: hue in degrees, -1 for achromatic colours.
fn rgb_to_hue(r: u8, g: u8, b: u8) -> f32 {
    let (rf, gf, bf) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    if delta < ACHROMATIC_DELTA {
        return -1.0;
    }
    let mut hue = if max == rf {
        60.0 * ((gf - bf) / delta % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    hue
}

/// `computeBucketKey`: the detection bucket a pixel falls into.
/// RGB mode quantizes each channel down to a multiple of the
/// tolerance; hue mode buckets by hue, with achromatic pixels in
/// three brightness buckets (1000/1001/1002).
fn bucket_key(r: u8, g: u8, b: u8, mode: MatchMode, tolerance: i32) -> i32 {
    if mode == MatchMode::HueHsl {
        let hue = rgb_to_hue(r, g, b);
        if hue < 0.0 {
            let brightness = (i32::from(r) + i32::from(g) + i32::from(b)) / 3;
            return if brightness < 64 {
                1000
            } else if brightness < 192 {
                1001
            } else {
                1002
            };
        }
        let bucket_size = tolerance.max(1);
        return (hue / bucket_size as f32) as i32;
    }
    let q = tolerance.max(1);
    let quantize = |channel: u8| (i32::from(channel) / q) * q;
    (quantize(r) << 16) | (quantize(g) << 8) | quantize(b)
}

/// `BitmapToMapWindow::detectColors` without the auto-suggestion:
/// bucket every opaque-enough pixel (alpha >= 128), average each
/// bucket, sort by pixel count descending, keep the top
/// [`MAX_DETECTED_COLORS`].
pub fn detect_colors(image: &RgbaImage, tolerance: i32, mode: MatchMode) -> Vec<DetectedColor> {
    let mut buckets: BTreeMap<i32, (i64, i64, i64, usize)> = BTreeMap::new();
    for pixel in &image.pixels {
        if pixel[3] < 128 {
            continue;
        }
        let key = bucket_key(pixel[0], pixel[1], pixel[2], mode, tolerance);
        let bucket = buckets.entry(key).or_default();
        bucket.0 += i64::from(pixel[0]);
        bucket.1 += i64::from(pixel[1]);
        bucket.2 += i64::from(pixel[2]);
        bucket.3 += 1;
    }
    let mut colors: Vec<DetectedColor> = buckets
        .into_values()
        .map(|(sum_r, sum_g, sum_b, count)| DetectedColor {
            r: (sum_r / count as i64) as u8,
            g: (sum_g / count as i64) as u8,
            b: (sum_b / count as i64) as u8,
            pixel_count: count,
            suggested_brush: String::new(),
            ignore: false,
        })
        .collect();
    colors.sort_by_key(|color| std::cmp::Reverse(color.pixel_count));
    colors.truncate(MAX_DETECTED_COLORS);
    colors
}

/// The ground brushes' minimap colours for auto-suggestion
/// (`autoSuggestBrushes`' brush-colour table): each ground brush's
/// look item type's minimap colour through the 6x6x6 cube. Brushes
/// without a look id, a known type, or a minimap colour are skipped.
pub fn ground_brush_colors(
    materials: &MaterialsDatabase,
    items: &ItemDatabase,
) -> Vec<(String, [u8; 3])> {
    materials
        .brushes
        .iter()
        .filter(|brush| brush.is_ground())
        .filter_map(|brush| {
            let look_id = items.brush_look_id(brush)?;
            let item = items.get(u16::try_from(look_id).ok()?)?;
            if item.minimap_color == 0 {
                return None;
            }
            // colorFromEightBit takes the raw uint16; >= 216 is black.
            let rgb = if item.minimap_color >= 216 {
                [0, 0, 0]
            } else {
                color_to_rgb(item.minimap_color as u8)
            };
            Some((brush.name.clone(), rgb))
        })
        .collect()
}

/// `BitmapToMapWindow::autoSuggestBrushes`: pure black is ignored;
/// every other colour takes the brush whose minimap colour is
/// closest in Manhattan RGB. The original iterates `g_brushes`'
/// name-keyed multimap, so ties go to the first brush name in
/// byte order, whatever order `brush_colors` arrives in.
pub fn auto_suggest_brushes(colors: &mut [DetectedColor], brush_colors: &[(String, [u8; 3])]) {
    let mut brush_colors: Vec<&(String, [u8; 3])> = brush_colors.iter().collect();
    brush_colors.sort_by(|a, b| a.0.cmp(&b.0));
    for color in colors {
        if color.r == 0 && color.g == 0 && color.b == 0 {
            color.ignore = true;
            continue;
        }
        let mut best_distance = 766;
        let mut best_brush = "";
        for (name, rgb) in &brush_colors {
            let distance = rgb_distance([color.r, color.g, color.b], *rgb);
            if distance < best_distance {
                best_distance = distance;
                best_brush = name;
            }
        }
        if !best_brush.is_empty() {
            color.suggested_brush = best_brush.to_owned();
        }
    }
}

/// `BitmapToMapWindow::recalculatePixelCounts`: each opaque pixel
/// counts towards the first detected colour within tolerance.
pub fn recalculate_pixel_counts(image: &RgbaImage, colors: &mut [DetectedColor], tolerance: i32) {
    for color in colors.iter_mut() {
        color.pixel_count = 0;
    }
    for pixel in &image.pixels {
        if pixel[3] < 128 {
            continue;
        }
        for color in colors.iter_mut() {
            if color.matches(pixel[0], pixel[1], pixel[2], tolerance) {
                color.pixel_count += 1;
                break;
            }
        }
    }
}

/// `BitmapToMapConverter::findMatchingColor`: the closest mapping
/// within tolerance (first wins ties); ignored and brush-less
/// mappings never match. Hue mode compares hue distance, falling
/// back to RGB distance when either side is achromatic.
pub fn find_matching_color(
    r: u8,
    g: u8,
    b: u8,
    mappings: &[ColorMapping],
    tolerance: i32,
    mode: MatchMode,
) -> Option<&ColorMapping> {
    let mut best: Option<&ColorMapping> = None;
    let mut best_distance = tolerance.saturating_add(1);
    for mapping in mappings {
        if mapping.ignore || mapping.brush_name.is_empty() {
            continue;
        }
        let distance = if mode == MatchMode::HueHsl {
            let pixel_hue = rgb_to_hue(r, g, b);
            let mapping_hue = rgb_to_hue(mapping.r, mapping.g, mapping.b);
            if pixel_hue < 0.0 || mapping_hue < 0.0 {
                rgb_distance([r, g, b], [mapping.r, mapping.g, mapping.b])
            } else {
                let diff = (pixel_hue - mapping_hue).abs();
                let diff = if diff > 180.0 { 360.0 - diff } else { diff };
                diff as i32
            }
        } else {
            rgb_distance([r, g, b], [mapping.r, mapping.g, mapping.b])
        };
        if distance <= tolerance && distance < best_distance {
            best_distance = distance;
            best = Some(mapping);
        }
    }
    best
}

/// `isValidMapPosition`: the converter's own bounds (note x/y may
/// equal the maxima, and 0,0 is valid here unlike `Position`).
fn is_valid_map_position(x: i32, y: i32, z: i32) -> bool {
    (0..=65000).contains(&x) && (0..=65000).contains(&y) && (0..=15).contains(&z)
}

/// The converter's settings (the window's tolerance/match-mode/
/// offset controls).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitmapConvertSettings {
    pub tolerance: i32,
    pub mode: MatchMode,
    pub offset: Position,
}

/// `ConvertResult`, with the undoable action on success.
#[derive(Debug)]
pub struct ConvertOutcome {
    pub tiles_placed: usize,
    pub tiles_skipped: usize,
    pub action: Action,
}

/// `BitmapToMapConverter::convert`: place ground for every matched
/// pixel at `offset + pixel`, then borderize the placed tiles and
/// their neighbours. The original commits two actions in one batch;
/// here it is a single action. `roll` supplies the ground brushes'
/// weighted item choice, in pixel order.
///
/// Errors mirror the original's messages: an empty image or no
/// mappings at all.
pub fn convert_bitmap(
    grounds: &GroundBrushes,
    map: &mut Map,
    image: &RgbaImage,
    mappings: &[ColorMapping],
    settings: BitmapConvertSettings,
    roll: &mut dyn FnMut() -> u32,
) -> Result<ConvertOutcome, String> {
    let BitmapConvertSettings {
        tolerance,
        mode,
        offset,
    } = settings;
    if image.width == 0
        || image.height == 0
        || u64::from(image.width) * u64::from(image.height) != image.pixels.len() as u64
    {
        return Err("Invalid image.".to_owned());
    }
    if mappings.is_empty() {
        return Err("No color mappings defined.".to_owned());
    }
    let mut builder = ActionBuilder::new("Generate map from bitmap");
    let mut border_positions: BTreeSet<Position> = BTreeSet::new();
    let mut tiles_placed = 0usize;
    let mut tiles_skipped = 0usize;

    for py in 0..image.height {
        for px in 0..image.width {
            let pixel = image.pixels[py as usize * image.width as usize + px as usize];
            if pixel[3] < 128 {
                tiles_skipped += 1;
                continue;
            }
            let Some(mapping) =
                find_matching_color(pixel[0], pixel[1], pixel[2], mappings, tolerance, mode)
            else {
                tiles_skipped += 1;
                continue;
            };
            if !grounds.has_brush_exact(&mapping.brush_name) {
                tiles_skipped += 1;
                continue;
            }
            let (map_x, map_y, map_z) = (
                (px as i32).saturating_add(offset.x),
                (py as i32).saturating_add(offset.y),
                offset.z,
            );
            if !is_valid_map_position(map_x, map_y, map_z) {
                tiles_skipped += 1;
                continue;
            }
            grounds.draw_ground(
                &mut builder,
                map,
                Position::new(map_x, map_y, map_z),
                &mapping.brush_name,
                roll,
            );
            tiles_placed += 1;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (bx, by) = (map_x.saturating_add(dx), map_y.saturating_add(dy));
                    if is_valid_map_position(bx, by, map_z) {
                        border_positions.insert(Position::new(bx, by, map_z));
                    }
                }
            }
        }
    }

    let border_positions: Vec<Position> = border_positions.into_iter().collect();
    grounds.borderize_into(&mut builder, map, &border_positions);

    Ok(ConvertOutcome {
        tiles_placed,
        tiles_skipped,
        action: builder.finish(map),
    })
}

/// The preset file (`OnClickSavePreset`/`OnClickLoadPreset`):
/// settings plus the detected colours with their brush assignments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitmapPreset {
    pub tolerance: i32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub offset_z: i32,
    /// Index into [`SCALE_FACTORS`].
    pub scale_index: usize,
    pub match_mode: MatchMode,
    pub colors: Vec<DetectedColor>,
}

impl Default for BitmapPreset {
    fn default() -> Self {
        Self {
            tolerance: 30,
            offset_x: 0,
            offset_y: 0,
            offset_z: 7,
            scale_index: 2,
            match_mode: MatchMode::PixelRgb,
            colors: Vec::new(),
        }
    }
}

fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl BitmapPreset {
    /// pugixml's output shape: declaration, tab indentation,
    /// `ignore` as `true`/`false`.
    pub fn to_xml(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\"?>\n");
        out.push_str(&format!(
            "<bitmap_to_map_preset tolerance=\"{}\" offset_x=\"{}\" offset_y=\"{}\" \
             offset_z=\"{}\" scale=\"{}\" match_mode=\"{}\">\n",
            self.tolerance,
            self.offset_x,
            self.offset_y,
            self.offset_z,
            self.scale_index,
            match self.match_mode {
                MatchMode::PixelRgb => 0,
                MatchMode::HueHsl => 1,
            },
        ));
        for color in &self.colors {
            out.push_str(&format!(
                "\t<color r=\"{}\" g=\"{}\" b=\"{}\" brush=\"{}\" ignore=\"{}\" />\n",
                color.r,
                color.g,
                color.b,
                escape_attribute(&color.suggested_brush),
                color.ignore,
            ));
        }
        out.push_str("</bitmap_to_map_preset>\n");
        out
    }

    /// Defaults match the window's `as_int` fallbacks; scale and
    /// match-mode indices clamp to the choice ranges and the spin
    /// values to their spin ranges (tolerance 0..=765, offsets
    /// 0..=65000, z 0..=15), as `wxSpinCtrl::SetValue` does when
    /// the window loads a preset. Pixel counts come back zero
    /// (the window recounts against the image).
    pub fn from_xml(bytes: &[u8]) -> Result<Self, String> {
        let root = rme_data::parse_xml(bytes)
            .map_err(|_| "Failed to load preset: Invalid XML format.".to_owned())?;
        if !root.name.eq_ignore_ascii_case("bitmap_to_map_preset") {
            return Err("Invalid preset file: missing <bitmap_to_map_preset> root.".to_owned());
        }
        let int_attr = |name: &str, fallback: i32| {
            root.attr(name)
                .and_then(|value| value.trim().parse::<i32>().ok())
                .unwrap_or(fallback)
        };
        let colors = root
            .children_named("color")
            .map(|node| DetectedColor {
                r: node.attr_u32("r").unwrap_or(0) as u8,
                g: node.attr_u32("g").unwrap_or(0) as u8,
                b: node.attr_u32("b").unwrap_or(0) as u8,
                pixel_count: 0,
                suggested_brush: node.attr("brush").unwrap_or("").to_owned(),
                ignore: node.attr_bool("ignore"),
            })
            .collect();
        Ok(Self {
            tolerance: int_attr("tolerance", 30).clamp(0, 765),
            offset_x: int_attr("offset_x", 0).clamp(0, 65000),
            offset_y: int_attr("offset_y", 0).clamp(0, 65000),
            offset_z: int_attr("offset_z", 7).clamp(0, 15),
            scale_index: int_attr("scale", 2).clamp(0, SCALE_FACTORS.len() as i32 - 1) as usize,
            match_mode: if int_attr("match_mode", 0).clamp(0, 1) == 1 {
                MatchMode::HueHsl
            } else {
                MatchMode::PixelRgb
            },
            colors,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::Item;

    fn image(rows: &[&[[u8; 4]]]) -> RgbaImage {
        let height = rows.len() as u32;
        let width = rows.first().map_or(0, |row| row.len()) as u32;
        RgbaImage::new(
            width,
            height,
            rows.iter().flat_map(|row| row.iter().copied()).collect(),
        )
        .unwrap()
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 200, 0, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const CLEAR: [u8; 4] = [255, 255, 255, 0];

    #[test]
    fn detect_colors_buckets_averages_and_sorts() {
        // Tolerance 30: reds 250/240 quantize to the same bucket
        // (240), green is its own, transparent pixels are skipped.
        let img = image(&[
            &[[250, 10, 10, 255], [240, 20, 0, 255], GREEN],
            &[GREEN, CLEAR, GREEN],
        ]);
        let colors = detect_colors(&img, 30, MatchMode::PixelRgb);
        assert_eq!(colors.len(), 2);
        assert_eq!(
            (colors[0].r, colors[0].g, colors[0].b, colors[0].pixel_count),
            (0, 200, 0, 3)
        );
        assert_eq!(
            (colors[1].r, colors[1].g, colors[1].b, colors[1].pixel_count),
            (245, 15, 5, 2)
        );
        assert_eq!(colors[0].to_hex(), "#00C800");
        assert!(colors[0].matches(10, 190, 0, 30));
        assert!(!colors[0].matches(10, 190, 0, 19));
    }

    #[test]
    fn detect_colors_hue_buckets() {
        // Two reds of different lightness share a hue bucket at
        // tolerance 30; greys split by brightness.
        let img = image(&[&[
            [255, 0, 0, 255],
            [128, 0, 0, 255],
            [30, 30, 30, 255],
            [128, 128, 128, 255],
            [240, 240, 240, 255],
        ]]);
        let colors = detect_colors(&img, 30, MatchMode::HueHsl);
        assert_eq!(colors.len(), 4);
        assert_eq!(colors[0].pixel_count, 2);
        assert_eq!((colors[0].r, colors[0].g, colors[0].b), (191, 0, 0));
    }

    #[test]
    fn auto_suggest_ignores_black_and_picks_closest() {
        let mut colors = vec![
            DetectedColor {
                r: 0,
                g: 0,
                b: 0,
                pixel_count: 5,
                ..DetectedColor::default()
            },
            DetectedColor {
                r: 10,
                g: 190,
                b: 10,
                pixel_count: 3,
                ..DetectedColor::default()
            },
        ];
        let brushes = vec![
            ("grass".to_owned(), [0, 204, 0]),
            ("earth".to_owned(), [102, 51, 0]),
        ];
        auto_suggest_brushes(&mut colors, &brushes);
        assert!(colors[0].ignore);
        assert_eq!(colors[1].suggested_brush, "grass");

        // Ties go to the first name in byte order (the original's
        // name-keyed brush multimap), not to input order.
        let mut colors = vec![DetectedColor {
            r: 10,
            g: 190,
            b: 10,
            pixel_count: 1,
            ..DetectedColor::default()
        }];
        auto_suggest_brushes(
            &mut colors,
            &[
                ("zeta".to_owned(), [0, 204, 0]),
                ("alpha".to_owned(), [0, 204, 0]),
            ],
        );
        assert_eq!(colors[0].suggested_brush, "alpha");
    }

    #[test]
    fn matching_rgb_hue_and_achromatic_fallback() {
        let mappings = vec![
            ColorMapping {
                r: 255,
                g: 0,
                b: 0,
                brush_name: "red brush".into(),
                ignore: false,
            },
            ColorMapping {
                r: 0,
                g: 255,
                b: 0,
                brush_name: "green brush".into(),
                ignore: false,
            },
            ColorMapping {
                r: 128,
                g: 128,
                b: 128,
                brush_name: "grey brush".into(),
                ignore: false,
            },
            ColorMapping {
                r: 250,
                g: 10,
                b: 10,
                brush_name: "ignored".into(),
                ignore: true,
            },
        ];
        // RGB: closest within tolerance.
        let found = find_matching_color(240, 20, 0, &mappings, 60, MatchMode::PixelRgb).unwrap();
        assert_eq!(found.brush_name, "red brush");
        assert!(find_matching_color(0, 0, 255, &mappings, 60, MatchMode::PixelRgb).is_none());
        // Hue: dark red matches bright red by hue alone.
        let found = find_matching_color(100, 0, 0, &mappings, 10, MatchMode::HueHsl).unwrap();
        assert_eq!(found.brush_name, "red brush");
        // Hue with an achromatic pixel falls back to RGB distance.
        let found = find_matching_color(120, 120, 120, &mappings, 30, MatchMode::HueHsl).unwrap();
        assert_eq!(found.brush_name, "grey brush");
        // Hue wraparound: 350 degrees is 10 from red.
        let found = find_matching_color(255, 0, 43, &mappings, 15, MatchMode::HueHsl).unwrap();
        assert_eq!(found.brush_name, "red brush");
    }

    #[test]
    fn image_transforms() {
        let img = image(&[&[RED, GREEN], &[BLACK, CLEAR]]);
        let clockwise = img.rotate90(true);
        assert_eq!((clockwise.width, clockwise.height), (2, 2));
        assert_eq!(clockwise.pixel(0, 0), Some(BLACK));
        assert_eq!(clockwise.pixel(1, 0), Some(RED));
        assert_eq!(clockwise.pixel(0, 1), Some(CLEAR));
        assert_eq!(img.rotate90(false).pixel(0, 0), Some(GREEN));
        assert_eq!(img.flip_horizontal().pixel(0, 0), Some(GREEN));
        let cropped = img.crop(1, 0, 1, 2).unwrap();
        assert_eq!(cropped.pixels, vec![GREEN, CLEAR]);
        assert!(img.crop(1, 1, 2, 1).is_none());
        let doubled = img.scaled_by_choice(3);
        assert_eq!((doubled.width, doubled.height), (4, 4));
        assert_eq!(doubled.pixel(0, 0), Some(RED));
        assert_eq!(doubled.pixel(3, 3), Some(CLEAR));
        assert_eq!(img.scaled_by_choice(2), img);
        assert_eq!(img.scaled_by_choice(9), img);
    }

    fn grounds() -> GroundBrushes {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "rme-bitmap-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let border = |id: u32, base: u32| {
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
            format!("<border id=\"{id}\">{items}</border>")
        };
        let xml = format!(
            r#"<materials>{}{}
            <brush name="grass" type="ground" lookid="4515" z-order="3200">
                <item id="4515" chance="1"/><border align="outer" id="2"/>
            </brush>
            <brush name="earth" type="ground" lookid="103" z-order="2100">
                <item id="103" chance="1"/><border align="outer" id="16"/>
            </brush>
            <brush name="empty" type="ground" lookid="103" z-order="100">
            </brush>
            <brush name="wrapped" type="ground" lookid="4515" z-order="100">
                <item id="70051" chance="1"/>
            </brush></materials>"#,
            border(2, 4531),
            border(16, 4600),
        );
        std::fs::write(dir.join("materials.xml"), xml).unwrap();
        let database = MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        GroundBrushes::from_materials(&database)
    }

    #[test]
    fn convert_places_borderizes_and_undoes_as_one_action() {
        let grounds = grounds();
        // 3x3: grass centre, earth around, one transparent corner
        // and one unmapped blue pixel.
        let earth_px = [120, 80, 40, 255];
        let grass_px = [0, 200, 0, 255];
        let img = image(&[
            &[CLEAR, earth_px, earth_px],
            &[earth_px, grass_px, earth_px],
            &[earth_px, earth_px, [0, 0, 255, 255]],
        ]);
        let mappings = vec![
            ColorMapping {
                r: 0,
                g: 200,
                b: 0,
                brush_name: "grass".into(),
                ignore: false,
            },
            ColorMapping {
                r: 120,
                g: 80,
                b: 40,
                brush_name: "earth".into(),
                ignore: false,
            },
            ColorMapping {
                r: 0,
                g: 0,
                b: 255,
                brush_name: "no such brush".into(),
                ignore: false,
            },
        ];
        let mut map = Map::default();
        // A pre-existing item on the centre tile survives; a stale
        // leading border piece is cleaned before painting.
        let centre = Position::new(101, 101, 7);
        map.tile_mut(centre).items = vec![Item::new(4531), Item::new(9999)];
        let mut roll = || 0;
        let outcome = convert_bitmap(
            &grounds,
            &mut map,
            &img,
            &mappings,
            BitmapConvertSettings {
                tolerance: 30,

                mode: MatchMode::PixelRgb,

                offset: Position::new(100, 100, 7),
            },
            &mut roll,
        )
        .unwrap();
        assert_eq!(outcome.tiles_placed, 7);
        assert_eq!(outcome.tiles_skipped, 2);
        let tile = map.get_tile(centre).unwrap();
        assert_eq!(tile.ground.as_ref().unwrap().id, 4515);
        assert_eq!(
            tile.items.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![9999]
        );
        // Earth north of the grass carries the grass border's south
        // piece; the transparent corner got no ground.
        let north = map.get_tile(Position::new(101, 100, 7)).unwrap();
        assert_eq!(north.ground.as_ref().unwrap().id, 103);
        assert!(north.items.iter().any(|item| item.id == 4533));
        assert!(map
            .get_tile(Position::new(100, 100, 7))
            .map_or(true, |tile| tile.ground.is_none()));

        let mut history = crate::History::new();
        history.push(outcome.action);
        history.undo(&mut map);
        assert!(map.get_tile(Position::new(101, 100, 7)).is_none());
        let tile = map.get_tile(centre).unwrap();
        assert!(tile.ground.is_none());
        assert_eq!(tile.items.len(), 2);
        history.redo(&mut map);
        assert_eq!(
            map.get_tile(centre).unwrap().ground.as_ref().unwrap().id,
            4515
        );
    }

    #[test]
    fn convert_rejects_empty_image_and_mappings_and_skips_out_of_bounds() {
        let grounds = grounds();
        let mut map = Map::default();
        let mut roll = || 0;
        let empty = RgbaImage::new(0, 0, Vec::new()).unwrap();
        let mapping = ColorMapping {
            r: 0,
            g: 200,
            b: 0,
            brush_name: "grass".into(),
            ignore: false,
        };
        assert_eq!(
            convert_bitmap(
                &grounds,
                &mut map,
                &empty,
                std::slice::from_ref(&mapping),
                BitmapConvertSettings {
                    tolerance: 30,

                    mode: MatchMode::PixelRgb,

                    offset: Position::new(100, 100, 7),
                },
                &mut roll,
            )
            .unwrap_err(),
            "Invalid image."
        );
        let img = image(&[&[GREEN, GREEN]]);
        assert_eq!(
            convert_bitmap(
                &grounds,
                &mut map,
                &img,
                &[],
                BitmapConvertSettings {
                    tolerance: 30,

                    mode: MatchMode::PixelRgb,

                    offset: Position::new(100, 100, 7),
                },
                &mut roll,
            )
            .unwrap_err(),
            "No color mappings defined."
        );
        // Second pixel lands past MapMaxWidth.
        let outcome = convert_bitmap(
            &grounds,
            &mut map,
            &img,
            &[mapping],
            BitmapConvertSettings {
                tolerance: 30,

                mode: MatchMode::PixelRgb,

                offset: Position::new(65000, 100, 7),
            },
            &mut roll,
        )
        .unwrap();
        assert_eq!((outcome.tiles_placed, outcome.tiles_skipped), (1, 1));
    }

    #[test]
    fn convert_exact_brush_names_empty_brush_and_id_truncation() {
        let grounds = grounds();
        let mut roll = || 0;
        let settings = BitmapConvertSettings {
            tolerance: 30,
            mode: MatchMode::PixelRgb,
            offset: Position::new(100, 100, 7),
        };
        let mapping = |brush_name: &str| ColorMapping {
            r: 0,
            g: 200,
            b: 0,
            brush_name: brush_name.into(),
            ignore: false,
        };
        let img = image(&[&[GREEN]]);

        // `Brushes::getBrush` is case-sensitive: "Grass" misses.
        let mut map = Map::default();
        let outcome = convert_bitmap(
            &grounds,
            &mut map,
            &img,
            &[mapping("Grass")],
            settings,
            &mut roll,
        )
        .unwrap();
        assert_eq!((outcome.tiles_placed, outcome.tiles_skipped), (0, 1));
        assert!(map.tiles.is_empty());

        // A brush with no ground items still creates the tile,
        // cleans its stale leading borders and counts as placed.
        let mut map = Map::default();
        map.tile_mut(Position::new(100, 100, 7)).items = vec![Item::new(4531), Item::new(9999)];
        let outcome = convert_bitmap(
            &grounds,
            &mut map,
            &img,
            &[mapping("empty")],
            settings,
            &mut roll,
        )
        .unwrap();
        assert_eq!((outcome.tiles_placed, outcome.tiles_skipped), (1, 0));
        let tile = map.get_tile(Position::new(100, 100, 7)).unwrap();
        assert!(tile.ground.is_none());
        assert_eq!(
            tile.items.iter().map(|item| item.id).collect::<Vec<_>>(),
            vec![9999]
        );
        // On fresh ground the empty tile itself is the change.
        let mut map = Map::default();
        let outcome = convert_bitmap(
            &grounds,
            &mut map,
            &img,
            &[mapping("empty")],
            settings,
            &mut roll,
        )
        .unwrap();
        assert!(map.get_tile(Position::new(100, 100, 7)).is_some());
        let mut history = crate::History::new();
        history.push(outcome.action);
        history.undo(&mut map);
        assert!(map.tiles.is_empty());

        // Item ids truncate to uint16 at load: 70051 -> 4515.
        let mut map = Map::default();
        convert_bitmap(
            &grounds,
            &mut map,
            &img,
            &[mapping("wrapped")],
            settings,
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

        // A pixel buffer that does not match the dimensions is the
        // original's invalid image, not a panic.
        let broken = RgbaImage {
            width: 2,
            height: 2,
            pixels: vec![GREEN],
        };
        assert_eq!(
            convert_bitmap(
                &grounds,
                &mut map,
                &broken,
                &[mapping("grass")],
                settings,
                &mut roll
            )
            .unwrap_err(),
            "Invalid image."
        );
    }

    #[test]
    fn preset_xml_roundtrip_and_defaults() {
        let preset = BitmapPreset {
            tolerance: 45,
            offset_x: 100,
            offset_y: 200,
            offset_z: 7,
            scale_index: 3,
            match_mode: MatchMode::HueHsl,
            colors: vec![
                DetectedColor {
                    r: 0,
                    g: 200,
                    b: 0,
                    pixel_count: 42,
                    suggested_brush: "grass & \"co\"".into(),
                    ignore: false,
                },
                DetectedColor {
                    r: 0,
                    g: 0,
                    b: 0,
                    pixel_count: 7,
                    suggested_brush: String::new(),
                    ignore: true,
                },
            ],
        };
        let loaded = BitmapPreset::from_xml(preset.to_xml().as_bytes()).unwrap();
        assert_eq!(loaded.tolerance, 45);
        assert_eq!(loaded.scale_index, 3);
        assert_eq!(loaded.match_mode, MatchMode::HueHsl);
        assert_eq!(loaded.colors.len(), 2);
        assert_eq!(loaded.colors[0].suggested_brush, "grass & \"co\"");
        assert_eq!(loaded.colors[0].pixel_count, 0);
        assert!(loaded.colors[1].ignore);

        // Missing attributes take the window defaults; indices clamp.
        let loaded =
            BitmapPreset::from_xml(br#"<bitmap_to_map_preset scale="99" match_mode="-3"/>"#)
                .unwrap();
        assert_eq!(loaded.tolerance, 30);
        assert_eq!(loaded.offset_z, 7);
        assert_eq!(loaded.scale_index, 4);
        assert_eq!(loaded.match_mode, MatchMode::PixelRgb);

        // Spin values clamp to their control ranges on load.
        let loaded = BitmapPreset::from_xml(
            br#"<bitmap_to_map_preset tolerance="9999" offset_x="-5" offset_y="70000" offset_z="99"/>"#,
        )
        .unwrap();
        assert_eq!(loaded.tolerance, 765);
        assert_eq!(loaded.offset_x, 0);
        assert_eq!(loaded.offset_y, 65000);
        assert_eq!(loaded.offset_z, 15);
        assert!(BitmapPreset::from_xml(b"<other/>").is_err());
        assert!(BitmapPreset::from_xml(b"not xml at all <<<").is_err());
    }

    #[test]
    fn recalculate_counts_first_match_only() {
        let img = image(&[&[GREEN, GREEN, CLEAR, RED]]);
        let mut colors = vec![
            DetectedColor {
                r: 0,
                g: 200,
                b: 0,
                ..DetectedColor::default()
            },
            DetectedColor {
                r: 10,
                g: 190,
                b: 0,
                ..DetectedColor::default()
            },
        ];
        recalculate_pixel_counts(&img, &mut colors, 30);
        assert_eq!(colors[0].pixel_count, 2);
        assert_eq!(colors[1].pixel_count, 0);
    }
}
