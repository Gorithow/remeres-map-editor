//! Tibia 11+ client sprite sheets: `catalog-content.json`, the CipSoft
//! LZMA-wrapped BMP sheets it lists, and sprite extraction.
//!
//! Mirrors `source/sprite_appearances.cpp` and the directory resolution in
//! `source/client_assets.cpp`. GL texture upload is the renderer's job;
//! this module stops at decoded BGRA pixels, sprite images and UVs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::{Appearances, Error, Result};

pub const SHEET_WIDTH: u32 = 384;
pub const SHEET_HEIGHT: u32 = 384;
pub const SHEET_BYTES: usize = (SHEET_WIDTH * SHEET_HEIGHT * 4) as usize;
/// BMP header size in CipSoft sheets (`LZMA_UNCOMPRESSED_SIZE` in the
/// original is the pixel data plus these 122 bytes).
pub const BMP_HEADER_BYTES: usize = 122;
const CIP_HEADER_BYTES: usize = 32;
const CIP_MAGIC: [u8; 5] = [0x70, 0x0A, 0xFA, 0x80, 0x24];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpriteLayout {
    OneByOne,
    OneByTwo,
    TwoByOne,
    TwoByTwo,
    /// A `spritetype` outside 0..=3: the original casts it to the
    /// enum unchecked and `getSpriteSize`'s default arm gives
    /// 32x32, so unknown layouts behave as one-by-one.
    Unknown(i32),
}

impl SpriteLayout {
    pub fn from_code(code: i32) -> Self {
        match code {
            0 => Self::OneByOne,
            1 => Self::OneByTwo,
            2 => Self::TwoByOne,
            3 => Self::TwoByTwo,
            other => Self::Unknown(other),
        }
    }

    pub fn code(self) -> i32 {
        match self {
            Self::OneByOne => 0,
            Self::OneByTwo => 1,
            Self::TwoByOne => 2,
            Self::TwoByTwo => 3,
            Self::Unknown(code) => code,
        }
    }

    /// `(width, height)` of one sprite in pixels.
    pub fn sprite_size(self) -> (u32, u32) {
        match self {
            Self::OneByOne | Self::Unknown(_) => (32, 32),
            Self::OneByTwo => (32, 64),
            Self::TwoByOne => (64, 32),
            Self::TwoByTwo => (64, 64),
        }
    }

    pub fn columns(self) -> u32 {
        SHEET_WIDTH / self.sprite_size().0
    }

    pub fn capacity(self) -> u32 {
        self.columns() * (SHEET_HEIGHT / self.sprite_size().1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteSheetMeta {
    pub first_id: i32,
    pub last_id: i32,
    pub layout: SpriteLayout,
    pub file: PathBuf,
}

impl SpriteSheetMeta {
    /// `lastId - firstId + 1`, unchecked like the original (an
    /// inverted range gives zero or a negative count).
    pub fn total_sprites(&self) -> i32 {
        self.last_id.wrapping_sub(self.first_id).wrapping_add(1)
    }

    /// `getTotalRows`: ceiling division by the sprites per row,
    /// with C++ truncation for negative totals.
    pub fn total_rows(&self) -> i32 {
        let per_row = (SHEET_WIDTH / self.layout.sprite_size().0) as i32;
        (self.total_sprites() + per_row - 1) / per_row
    }

    pub fn contains(&self, sprite_id: u32) -> bool {
        sprite_id != 0
            && i64::from(self.first_id) <= i64::from(sprite_id)
            && i64::from(sprite_id) <= i64::from(self.last_id)
    }

    /// `(column, row)` of a sprite inside the sheet, if it belongs
    /// here. The row can run past the sheet when the catalog range
    /// exceeds the layout capacity; extraction zero-fills those.
    pub fn position(&self, sprite_id: u32) -> Option<(u32, u32)> {
        if !self.contains(sprite_id) {
            return None;
        }
        let offset = (i64::from(sprite_id) - i64::from(self.first_id)) as u32;
        Some((
            offset % self.layout.columns(),
            offset / self.layout.columns(),
        ))
    }

    /// `getSpriteUVs` verbatim: no range check, C++ truncating
    /// division/remainder for ids before `first_id`.
    pub fn raw_uvs(&self, sprite_id: i32) -> (f32, f32, f32, f32) {
        let (width, height) = self.layout.sprite_size();
        let offset = sprite_id.wrapping_sub(self.first_id);
        let columns = if width == 32 { 12 } else { 6 };
        let row = offset / columns;
        let col = offset % columns;
        let half_u = 0.5 / SHEET_WIDTH as f32;
        let half_v = 0.5 / SHEET_HEIGHT as f32;
        (
            col as f32 * width as f32 / SHEET_WIDTH as f32 + half_u,
            row as f32 * height as f32 / SHEET_HEIGHT as f32 + half_v,
            (col + 1) as f32 * width as f32 / SHEET_WIDTH as f32 - half_u,
            (row + 1) as f32 * height as f32 / SHEET_HEIGHT as f32 - half_v,
        )
    }

    /// UV rectangle `(u0, v0, u1, v1)` with the original's
    /// half-texel inset, for a sprite in this sheet.
    pub fn sprite_uvs(&self, sprite_id: u32) -> Option<(f32, f32, f32, f32)> {
        if !self.contains(sprite_id) {
            return None;
        }
        i32::try_from(sprite_id).ok().map(|id| self.raw_uvs(id))
    }

    /// Decode this sheet's file to top-down BGRA pixels
    /// (`SHEET_WIDTH * SHEET_HEIGHT * 4` bytes), as uploaded to GL by the
    /// original.
    pub fn load_pixels(&self) -> Result<Vec<u8>> {
        decode_sheet(&std::fs::read(&self.file)?)
    }
}

/// One decoded sprite, BGRA, row-major, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl SpriteImage {
    /// RGBA copy, channels swapped from the sheet's BGRA.
    pub fn rgba(&self) -> Vec<u8> {
        bgra_to_rgba(&self.pixels)
    }

    /// The palette-icon form from `getWxImageBySpriteId`:
    /// magenta (and the light-magenta variant) becomes `bg_shade`
    /// grey, and 64x32 / 32x64 sprites are cropped to their
    /// right / bottom 32x32 half. 64x64 is left whole (the
    /// original rescales it when drawing).
    pub fn icon_rgba(&self, bg_shade: u8) -> (u32, u32, Vec<u8>) {
        self.wx_image_rgba(i32::from(bg_shade), false)
    }

    /// `getWxImageBySpriteId(id, toSavePng)`: magenta becomes the
    /// `ICON_BACKGROUND` grey (the setting int truncated to a
    /// byte, alpha kept), pixels past the buffer read as magenta
    /// with alpha 255, and the 32x32 crop applies only when
    /// `to_save_png` is false.
    pub fn wx_image_rgba(&self, bg_shade: i32, to_save_png: bool) -> (u32, u32, Vec<u8>) {
        let bg = bg_shade as u8;
        let (x0, y0, width, height) = if to_save_png {
            (0, 0, self.width, self.height)
        } else if self.width > 32 && self.height <= 32 {
            // TWO_BY_ONE: keep the right 32 pixels.
            (self.width - 32, 0, 32, 32)
        } else if self.height > 32 && self.width <= 32 {
            // ONE_BY_TWO: keep the bottom 32 pixels.
            (0, self.height - 32, 32, 32)
        } else {
            (0, 0, self.width, self.height)
        };
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for y in y0..y0 + height {
            for x in x0..x0 + width {
                if x >= self.width || y >= self.height {
                    out.extend_from_slice(&[bg, bg, bg, 255]);
                    continue;
                }
                let index = ((y * self.width + x) * 4) as usize;
                let channel = |offset: usize| self.pixels.get(index + offset).copied();
                let (b, g, r, a) = match (channel(0), channel(1), channel(2), channel(3)) {
                    (Some(b), Some(g), Some(r), Some(a)) => (b, g, r, a),
                    // Past the buffer the original starts from
                    // magenta with alpha 255 (then greys it).
                    _ if index >= self.pixels.len() => (255, 0, 255, 255),
                    (b, g, r, a) => (
                        b.unwrap_or(0),
                        g.unwrap_or(0),
                        r.unwrap_or(0),
                        a.unwrap_or(0),
                    ),
                };
                let color = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                if color == 0xFF00FF || color == 0xD000CF {
                    out.extend_from_slice(&[bg, bg, bg, a]);
                } else {
                    out.extend_from_slice(&[r, g, b, a]);
                }
            }
        }
        (width, height, out)
    }

    /// `Sprites::save`: a PNG of the RGB channels only (alpha
    /// dropped, magenta kept; the `fixMagenta` parameter is
    /// ignored by the original).
    pub fn save_png_bytes(&self) -> Vec<u8> {
        let mut rgb = Vec::with_capacity((self.width * self.height * 3) as usize);
        for index in (0..(self.width * self.height * 4) as usize).step_by(4) {
            let channel = |offset: usize| self.pixels.get(index + offset).copied().unwrap_or(0);
            rgb.extend_from_slice(&[channel(2), channel(1), channel(0)]);
        }
        crate::minimap::rgb_png(self.width, self.height, &rgb)
    }

    pub fn save_png(&self, file: &Path) -> bool {
        std::fs::write(file, self.save_png_bytes()).is_ok()
    }

    pub fn non_magenta_pixels(&self) -> usize {
        self.pixels
            .chunks_exact(4)
            .filter(|p| !(p[0] == 0xFF && p[1] == 0x00 && p[2] == 0xFF))
            .count()
    }

    pub fn opaque_pixels(&self) -> usize {
        self.pixels.chunks_exact(4).filter(|p| p[3] == 0xFF).count()
    }
}

fn bgra_to_rgba(pixels: &[u8]) -> Vec<u8> {
    let mut out = pixels.to_vec();
    for pixel in out.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    out
}

/// Cut one sprite out of decoded sheet pixels.
pub fn extract_sprite(
    sheet: &SpriteSheetMeta,
    pixels: &[u8],
    sprite_id: u32,
) -> Result<SpriteImage> {
    let (col, row) = sheet
        .position(sprite_id)
        .ok_or(Error::Invalid("sprite id not in sheet"))?;
    if pixels.len() < SHEET_BYTES {
        return Err(Error::Invalid("sheet pixel buffer too small"));
    }
    let (width, height) = sheet.layout.sprite_size();
    let row_bytes = (SHEET_WIDTH * 4) as usize;
    let sprite_row_bytes = (width * 4) as usize;
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        // Rows past the sheet stay zero: the original clamps the
        // copy at the sheet height (`maxHeight`) over a
        // zero-initialised sprite, so an over-capacity catalog
        // range yields blank sprites instead of failing.
        let sheet_y = row * height + y;
        if sheet_y >= SHEET_HEIGHT {
            out.resize(out.len() + sprite_row_bytes, 0);
            continue;
        }
        let start = (sheet_y as usize) * row_bytes + (col as usize) * sprite_row_bytes;
        out.extend_from_slice(&pixels[start..start + sprite_row_bytes]);
    }
    Ok(SpriteImage {
        width,
        height,
        pixels: out,
    })
}

/// Decode a CipSoft sprite sheet file: 32-byte Cip header, then an
/// LZMA-Alone stream holding a bottom-up 384x384 32bpp BMP. Returns
/// top-down BGRA pixels.
pub fn decode_sheet(bytes: &[u8]) -> Result<Vec<u8>> {
    let lzma = cip_lzma_payload(bytes)?;
    let bmp = decompress_lzma_alone(lzma, SHEET_BYTES + BMP_HEADER_BYTES)?;
    bmp_sheet_pixels(&bmp)
}

/// Validate the Cip header and return the LZMA-Alone stream after it.
///
/// Header layout (from the original): zero padding, the constant
/// `70 0A FA 80 24`, then the LZMA stream size as a 7-bit integer,
/// padded to 32 bytes total. The original trusts this blindly; we check.
fn cip_lzma_payload(bytes: &[u8]) -> Result<&[u8]> {
    if bytes.len() <= CIP_HEADER_BYTES {
        return Err(Error::Invalid("sprite sheet shorter than Cip header"));
    }
    let mut pos = 0;
    while bytes.get(pos) == Some(&0) {
        pos += 1;
    }
    if bytes.get(pos..pos + CIP_MAGIC.len()) != Some(&CIP_MAGIC[..]) {
        return Err(Error::Invalid("sprite sheet missing Cip magic"));
    }
    pos += CIP_MAGIC.len();
    // 7-bit encoded LZMA size; value itself is not needed, the stream
    // knows its own uncompressed size.
    loop {
        let byte = *bytes
            .get(pos)
            .ok_or(Error::Invalid("truncated Cip header"))?;
        pos += 1;
        if byte & 0x80 == 0 {
            break;
        }
        if pos > CIP_HEADER_BYTES {
            return Err(Error::Invalid("Cip header size field too long"));
        }
    }
    if pos > CIP_HEADER_BYTES {
        return Err(Error::Invalid("Cip header overruns 32 bytes"));
    }
    Ok(&bytes[CIP_HEADER_BYTES..])
}

fn decompress_lzma_alone(bytes: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut reader = std::io::BufReader::new(bytes);
    let mut out = Vec::with_capacity(expected);
    // Cap output at expected+1 so a hostile/corrupt stream cannot expand
    // without bound; the size check below rejects anything but exact.
    let mut limited = LimitedWriter {
        inner: &mut out,
        remaining: expected + 1,
    };
    lzma_rs::lzma_decompress(&mut reader, &mut limited)
        .map_err(|error| Error::Message(format!("LZMA decode failed: {error}")))?;
    if out.len() != expected {
        return Err(Error::Message(format!(
            "sprite sheet decompressed to {} bytes, expected {expected}",
            out.len()
        )));
    }
    Ok(out)
}

/// Writer that stops accepting bytes past a cap, so a corrupt LZMA stream
/// cannot expand without bound.
struct LimitedWriter<'a> {
    inner: &'a mut Vec<u8>,
    remaining: usize,
}

impl std::io::Write for LimitedWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let accepted = buf.len().min(self.remaining);
        self.inner.extend_from_slice(&buf[..accepted]);
        self.remaining -= accepted;
        Ok(accepted)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn bmp_sheet_pixels(bmp: &[u8]) -> Result<Vec<u8>> {
    if bmp.len() < BMP_HEADER_BYTES || &bmp[0..2] != b"BM" {
        return Err(Error::Invalid("decompressed sheet is not a BMP"));
    }
    let pixel_offset = u32::from_le_bytes(bmp[10..14].try_into().unwrap()) as usize;
    let width = i32::from_le_bytes(bmp[18..22].try_into().unwrap());
    let height = i32::from_le_bytes(bmp[22..26].try_into().unwrap());
    let bpp = u16::from_le_bytes(bmp[28..30].try_into().unwrap());
    if width != SHEET_WIDTH as i32 || height.unsigned_abs() != SHEET_HEIGHT || bpp != 32 {
        return Err(Error::Message(format!(
            "sheet BMP is {width}x{height} {bpp}bpp, expected {SHEET_WIDTH}x{SHEET_HEIGHT} 32bpp"
        )));
    }
    let pixels = bmp
        .get(pixel_offset..pixel_offset + SHEET_BYTES)
        .ok_or(Error::Invalid("sheet BMP pixel data truncated"))?;
    let mut out = pixels.to_vec();
    // The original flips vertically unconditionally (it never
    // reads the BMP height sign), so a top-down BMP comes out
    // upside down there too.
    let row = (SHEET_WIDTH * 4) as usize;
    for y in 0..SHEET_HEIGHT as usize / 2 {
        let (top, bottom) = out.split_at_mut((SHEET_HEIGHT as usize - y - 1) * row);
        top[y * row..(y + 1) * row].swap_with_slice(&mut bottom[..row]);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// catalog-content.json

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpriteCatalog {
    /// File name of the appearances protobuf, relative to the assets dir.
    pub appearances_file: Option<String>,
    /// Sheets sorted by last sprite id, as in the original.
    pub sheets: Vec<SpriteSheetMeta>,
    /// Highest `lastspriteid` seen (`spritesCount`, never lowered
    /// by a later catalog load; `unload` resets it).
    pub sprites_count: i32,
    /// Catalog entry types we do not model (staticdata, ...), in order.
    pub other_types: Vec<String>,
}

enum CatalogEntry {
    Appearances(String),
    Sprite(SpriteSheetMeta),
    Other(Option<String>),
}

/// nlohmann `obj[key].get<int>()`: numbers convert (floats
/// truncate), anything else — including a missing key, which
/// `operator[]` turns into null — throws in the original.
fn catalog_int(entry: &serde_json::Value, key: &str) -> Result<i32> {
    let value = entry
        .get(key)
        .ok_or_else(|| Error::Message(format!("catalog sprite entry missing {key}")))?;
    if let Some(int) = value.as_i64() {
        return Ok(int as i32);
    }
    if let Some(uint) = value.as_u64() {
        return Ok(uint as i32);
    }
    if let Some(float) = value.as_f64() {
        return Ok(float as i32);
    }
    Err(Error::Message(format!(
        "catalog sprite entry {key} is not a number"
    )))
}

fn catalog_entry(entry: &serde_json::Value, assets_dir: &Path) -> Result<CatalogEntry> {
    // A missing/non-string `type` matches neither branch in the
    // original and the entry is ignored.
    match entry.get("type").and_then(|v| v.as_str()) {
        Some("appearances") => {
            // Assigning a non-string to `appearanceFile` throws.
            let file = entry
                .get("file")
                .and_then(|v| v.as_str())
                .ok_or(Error::Invalid("catalog appearances entry missing file"))?;
            Ok(CatalogEntry::Appearances(file.to_owned()))
        }
        Some("sprite") => {
            let file = entry
                .get("file")
                .and_then(|v| v.as_str())
                .ok_or(Error::Invalid("catalog sprite entry missing file"))?;
            Ok(CatalogEntry::Sprite(SpriteSheetMeta {
                first_id: catalog_int(entry, "firstspriteid")?,
                last_id: catalog_int(entry, "lastspriteid")?,
                layout: SpriteLayout::from_code(catalog_int(entry, "spritetype")?),
                file: assets_dir.join(file),
            }))
        }
        other => Ok(CatalogEntry::Other(other.map(str::to_owned))),
    }
}

fn catalog_entries(json: &[u8]) -> Result<Vec<serde_json::Value>> {
    let document: serde_json::Value = serde_json::from_slice(json)
        .map_err(|error| Error::Message(format!("catalog-content.json: {error}")))?;
    match document {
        serde_json::Value::Array(entries) => Ok(entries),
        _ => Err(Error::Invalid("catalog-content.json is not an array")),
    }
}

impl SpriteCatalog {
    pub fn parse(json: &[u8], assets_dir: &Path) -> Result<Self> {
        let mut catalog = SpriteCatalog::default();
        for entry in catalog_entries(json)? {
            match catalog_entry(&entry, assets_dir)? {
                CatalogEntry::Appearances(file) => catalog.appearances_file = Some(file),
                CatalogEntry::Sprite(sheet) => {
                    catalog.sprites_count = catalog.sprites_count.max(sheet.last_id);
                    catalog.sheets.push(sheet);
                }
                CatalogEntry::Other(Some(kind)) => catalog.other_types.push(kind),
                CatalogEntry::Other(None) => {}
            }
        }
        catalog.sheets.sort_by_key(|sheet| sheet.last_id);
        Ok(catalog)
    }

    pub fn load(assets_dir: &Path) -> Result<Self> {
        let path = assets_dir.join("catalog-content.json");
        Self::parse(&std::fs::read(&path)?, assets_dir)
    }

    /// Index of the sheet `getSheetBySpriteId` picks: binary
    /// search for the first sheet whose last id reaches
    /// `sprite_id` (so with overlapping sheets the one ending
    /// first wins, not the first containing it), then a
    /// first-id check. Id 0 and gaps have no sheet.
    pub fn sheet_index_for(&self, sprite_id: u32) -> Option<usize> {
        if sprite_id == 0 {
            return None;
        }
        let index = self
            .sheets
            .partition_point(|sheet| i64::from(sheet.last_id) < i64::from(sprite_id));
        self.sheets
            .get(index)
            .filter(|sheet| i64::from(sheet.first_id) <= i64::from(sprite_id))
            .map(|_| index)
    }

    pub fn sheet_for(&self, sprite_id: u32) -> Option<&SpriteSheetMeta> {
        self.sheet_index_for(sprite_id)
            .map(|index| &self.sheets[index])
    }
}

/// Per-sheet runtime state, mirroring the original's separate
/// `loaded` flag, pixel `data` and GL texture: uploading frees
/// the pixels but keeps `loaded`, releasing clears `loaded`
/// (and the texture) but keeps any pixels still around.
#[derive(Debug, Default)]
struct SheetState {
    loaded: bool,
    data: Option<Vec<u8>>,
    uploaded: bool,
}

/// Catalog plus lazily decoded sheets and extracted sprites,
/// cached like `g_spriteAppearances`.
#[derive(Debug, Default)]
pub struct SpriteStore {
    pub catalog: SpriteCatalog,
    sheet_state: Vec<SheetState>,
    sprites: HashMap<u32, SpriteImage>,
}

impl SpriteStore {
    pub fn new(catalog: SpriteCatalog) -> Self {
        let sheet_state = catalog
            .sheets
            .iter()
            .map(|_| SheetState::default())
            .collect();
        Self {
            catalog,
            sheet_state,
            sprites: HashMap::new(),
        }
    }

    fn sync_state(&mut self) {
        // The catalog is public; keep the parallel state aligned
        // if sheets were pushed into it directly.
        self.sheet_state
            .resize_with(self.catalog.sheets.len(), SheetState::default);
    }

    pub fn sprites_count(&self) -> i32 {
        self.catalog.sprites_count
    }

    pub fn set_sprites_count(&mut self, count: i32) {
        self.catalog.sprites_count = count;
    }

    pub fn appearance_file(&self) -> Option<&str> {
        self.catalog.appearances_file.as_deref()
    }

    /// `addSpriteSheet`: appended unsorted, count untouched.
    pub fn add_sprite_sheet(&mut self, sheet: SpriteSheetMeta) {
        self.catalog.sheets.push(sheet);
        self.sync_state();
    }

    /// `loadCatalogContent(dir, loadData)`: appends to whatever
    /// is already loaded (no clearing), `spritesCount` only
    /// grows, and sheets are sorted by last id only on success.
    /// A missing/unreadable catalog is `Ok(false)`; with
    /// `load_data` each sheet is decoded eagerly and the first
    /// failure stops with `Ok(false)`, leaving the sheets pushed
    /// so far unsorted. Malformed entries are an error (the
    /// original throws out of nlohmann).
    pub fn load_catalog_content(&mut self, dir: &Path, load_data: bool) -> Result<bool> {
        let path = dir.join("catalog-content.json");
        let Ok(json) = std::fs::read(&path) else {
            return Ok(false);
        };
        for entry in catalog_entries(&json)? {
            match catalog_entry(&entry, dir)? {
                CatalogEntry::Appearances(file) => {
                    self.catalog.appearances_file = Some(file);
                }
                CatalogEntry::Sprite(sheet) => {
                    self.catalog.sprites_count = self.catalog.sprites_count.max(sheet.last_id);
                    self.catalog.sheets.push(sheet);
                    self.sync_state();
                    if load_data && !self.load_sprite_sheet(self.catalog.sheets.len() - 1) {
                        return Ok(false);
                    }
                }
                CatalogEntry::Other(Some(kind)) => self.catalog.other_types.push(kind),
                CatalogEntry::Other(None) => {}
            }
        }
        // Sort sheets and their state together by last id.
        let mut order: Vec<usize> = (0..self.catalog.sheets.len()).collect();
        order.sort_by_key(|&index| self.catalog.sheets[index].last_id);
        let sheets = std::mem::take(&mut self.catalog.sheets);
        let mut state = std::mem::take(&mut self.sheet_state);
        state.resize_with(sheets.len(), SheetState::default);
        let mut sheets: Vec<Option<SpriteSheetMeta>> = sheets.into_iter().map(Some).collect();
        let mut state: Vec<Option<SheetState>> = state.into_iter().map(Some).collect();
        self.catalog.sheets = order
            .iter()
            .map(|&index| sheets[index].take().unwrap())
            .collect();
        self.sheet_state = order
            .iter()
            .map(|&index| state[index].take().unwrap())
            .collect();
        Ok(true)
    }

    /// `loadSpriteSheet`: already loaded with pixels is `false`
    /// (not a success), a missing/corrupt file is `false` with
    /// `loaded` unchanged; success stores pixels and sets
    /// `loaded`. A loaded sheet whose pixels were freed by a GL
    /// upload reloads.
    pub fn load_sprite_sheet(&mut self, index: usize) -> bool {
        self.sync_state();
        let Some(state) = self.sheet_state.get(index) else {
            return false;
        };
        if state.loaded && state.data.is_some() {
            return false;
        }
        let Ok(pixels) = self.catalog.sheets[index].load_pixels() else {
            return false;
        };
        let state = &mut self.sheet_state[index];
        state.data = Some(pixels);
        state.loaded = true;
        true
    }

    pub fn sheet_loaded(&mut self, index: usize) -> bool {
        self.sync_state();
        self.sheet_state
            .get(index)
            .is_some_and(|state| state.loaded)
    }

    pub fn sheet_has_data(&mut self, index: usize) -> bool {
        self.sync_state();
        self.sheet_state
            .get(index)
            .is_some_and(|state| state.data.is_some())
    }

    pub fn sheet_uploaded(&mut self, index: usize) -> bool {
        self.sync_state();
        self.sheet_state
            .get(index)
            .is_some_and(|state| state.uploaded)
    }

    /// `getSheetBySpriteId(id, load)`: the lower-bound sheet,
    /// decoding it first when `load` and it is not loaded (a
    /// failed decode still returns the sheet).
    pub fn sheet_index_for(&mut self, sprite_id: u32, load: bool) -> Option<usize> {
        let index = self.catalog.sheet_index_for(sprite_id)?;
        self.sync_state();
        if load && !self.sheet_state[index].loaded {
            self.load_sprite_sheet(index);
        }
        Some(index)
    }

    /// `SpriteSheet::getOrUploadGLTexture`, headless: an existing
    /// texture wins, an unloaded sheet uploads nothing, a loaded
    /// sheet without pixels reloads through the sheet found by
    /// its first id (which may be a different sheet, leaving
    /// this one pixel-less and failing), and a successful upload
    /// frees the pixels while keeping `loaded`.
    pub fn upload_sheet(&mut self, index: usize) -> bool {
        self.sync_state();
        let Some(state) = self.sheet_state.get(index) else {
            return false;
        };
        if state.uploaded {
            return true;
        }
        if !state.loaded {
            return false;
        }
        if state.data.is_none() {
            let first_id = self.catalog.sheets[index].first_id;
            // The original dereferences a null sheet when the
            // first id resolves nowhere; we just fail.
            let Some(other) = u32::try_from(first_id)
                .ok()
                .and_then(|id| self.catalog.sheet_index_for(id))
            else {
                return false;
            };
            self.load_sprite_sheet(other);
            if self.sheet_state[index].data.is_none() {
                return false;
            }
        }
        let state = &mut self.sheet_state[index];
        state.uploaded = true;
        state.data = None;
        true
    }

    /// `releaseGLTexture`: texture dropped and `loaded` cleared,
    /// pixels (if any) kept — so `get_sprite` then refuses the
    /// sheet until something loads it again.
    pub fn release_sheet(&mut self, index: usize) {
        self.sync_state();
        if let Some(state) = self.sheet_state.get_mut(index) {
            state.uploaded = false;
            state.loaded = false;
        }
    }

    /// `getAtlasInfo`: `(texture ready, UVs)`; no sheet gives
    /// `(false, (0, 0, 1, 1))`, a sheet that fails to load or
    /// upload still gives its UVs.
    pub fn atlas_info(&mut self, sprite_id: u32) -> (bool, (f32, f32, f32, f32)) {
        let Some(index) = self.sheet_index_for(sprite_id, true) else {
            return (false, (0.0, 0.0, 1.0, 1.0));
        };
        let uvs = i32::try_from(sprite_id)
            .map(|id| self.catalog.sheets[index].raw_uvs(id))
            .unwrap_or((0.0, 0.0, 1.0, 1.0));
        (self.upload_sheet(index), uvs)
    }

    /// `getSprite`: cached by id (only successes are cached); a
    /// sheet that is missing, unloaded or undecodable is `None`,
    /// as in the original, which only logs it.
    pub fn get_sprite(&mut self, sprite_id: u32) -> Result<Option<SpriteImage>> {
        if let Some(sprite) = self.sprites.get(&sprite_id) {
            return Ok(Some(sprite.clone()));
        }
        let Some(index) = self.sheet_index_for(sprite_id, true) else {
            return Ok(None);
        };
        if !self.sheet_state[index].loaded {
            return Ok(None);
        }
        if self.sheet_state[index].data.is_none() {
            // Pixels freed after GL upload: reload.
            self.sheet_state[index].loaded = false;
            self.load_sprite_sheet(index);
            if self.sheet_state[index].data.is_none() {
                return Ok(None);
            }
        }
        let sprite = extract_sprite(
            &self.catalog.sheets[index],
            self.sheet_state[index].data.as_deref().unwrap(),
            sprite_id,
        )?;
        self.sprites.insert(sprite_id, sprite.clone());
        Ok(Some(sprite))
    }

    /// `exportSheetImage`: a PNG of the sheet pixels as stored,
    /// with the BGRA bytes read as RGB (the original hands the
    /// buffer to `wxImage` as-is, so red/blue swap) and alpha
    /// dropped. `None` without pixels (never loaded, or freed
    /// by an upload).
    pub fn export_sheet_png(&mut self, index: usize) -> Option<Vec<u8>> {
        self.sync_state();
        let data = self.sheet_state.get(index)?.data.as_deref()?;
        let mut rgb = Vec::with_capacity((SHEET_WIDTH * SHEET_HEIGHT * 3) as usize);
        for pixel in data.chunks_exact(4) {
            rgb.extend_from_slice(&pixel[..3]);
        }
        Some(crate::minimap::rgb_png(SHEET_WIDTH, SHEET_HEIGHT, &rgb))
    }

    pub fn save_sheet_png(&mut self, index: usize, file: &Path) -> bool {
        self.export_sheet_png(index)
            .is_some_and(|png| std::fs::write(file, png).is_ok())
    }

    /// Save one sprite as PNG (`Sprites::save` semantics). The
    /// original declares `saveSpriteToFile`/`exportSpriteImage`
    /// without defining them; this is the obvious composition.
    pub fn save_sprite_png(&mut self, sprite_id: u32, file: &Path) -> bool {
        matches!(self.get_sprite(sprite_id), Ok(Some(sprite)) if sprite.save_png(file))
    }

    /// `unload`/`terminate`: textures released, count reset,
    /// sheets and sprite cache cleared; the appearances file
    /// name survives.
    pub fn unload(&mut self) {
        self.catalog.sprites_count = 0;
        self.catalog.sheets.clear();
        self.catalog.other_types.clear();
        self.sheet_state.clear();
        self.sprites.clear();
    }

    pub fn loaded_sheets(&self) -> usize {
        self.sheet_state.iter().filter(|state| state.loaded).count()
    }
}

// ---------------------------------------------------------------------------
// Client directory resolution (client_assets.cpp)

/// `ClientAssets::load`: the client path out of the
/// `ASSETS_DATA_DIRS` setting, a JSON array whose first element's
/// `path` wins. Empty setting leaves the path alone; any JSON
/// shape error is swallowed (the original only logs it), so every
/// failure here is `None`. The stored `id` is *not* read back —
/// `version_name` only ever comes from `package.json`.
pub fn parse_assets_data_dirs(setting: &str) -> Option<PathBuf> {
    if setting.is_empty() {
        return None;
    }
    let document: serde_json::Value = serde_json::from_str(setting).ok()?;
    let first = document.as_array()?.first()?;
    let path = first.as_object()?.get("path")?.as_str()?;
    Some(PathBuf::from(path))
}

/// `ClientAssets::save`: the `ASSETS_DATA_DIRS` setting value for
/// a version name and client path, `[{"id":…,"path":…}]` compact
/// (nlohmann's object order is alphabetical, hence id first).
pub fn assets_data_dirs_setting(version: &str, path: &Path) -> String {
    format!(
        "[{{\"id\":{},\"path\":{}}}]",
        serde_json::to_string(version).unwrap_or_else(|_| "\"\"".to_owned()),
        serde_json::to_string(&path.to_string_lossy()).unwrap_or_else(|_| "\"\"".to_owned()),
    )
}

/// `std::filesystem::is_directory` with the original's error
/// split: a plain not-found is `Ok(false)`, anything else is the
/// "Could not inspect …" error naming the path.
fn is_directory_inspected(path: &Path, what: &str) -> Result<bool> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(Error::Message(format!(
            "Could not inspect {what} path {}: {error}",
            path.display()
        ))),
    }
}

#[derive(Debug, Clone)]
pub struct ClientAssets {
    pub client_dir: PathBuf,
    pub assets_dir: PathBuf,
    /// `version` from the client's `package.json`
    /// (`ClientAssets::getVersionName` once loaded).
    pub version: String,
    pub catalog: SpriteCatalog,
}

impl ClientAssets {
    /// `ClientAssets::loadAppearanceProtobuf` up to the catalog and
    /// version: resolve a Tibia client directory — `assets/` (or
    /// the macOS `Contents/Resources/assets/`), the sprite
    /// catalog, then `package.json` in the places the original
    /// looks. Error wording is the original's.
    pub fn open(client_dir: &Path) -> Result<Self> {
        if !is_directory_inspected(client_dir, "client")? {
            return Err(Error::Message(format!(
                "Client directory is not a valid path: {}",
                client_dir.display()
            )));
        }
        let plain_assets = client_dir.join("assets");
        let assets_dir = if is_directory_inspected(&plain_assets, "assets")? {
            plain_assets
        } else {
            let bundled = client_dir.join("Contents/Resources/assets");
            if !is_directory_inspected(&bundled, "assets")? {
                return Err(Error::Message(format!(
                    "Assets directory not found for client path: {}",
                    client_dir.display()
                )));
            }
            bundled
        };

        let catalog = SpriteCatalog::load(&assets_dir).map_err(|_| {
            Error::Message(format!(
                "Failed to load catalog content from directory: {}/",
                assets_dir.display()
            ))
        })?;

        let parent = assets_dir.parent().unwrap_or(client_dir);
        let package_candidates = [
            client_dir.join("package.json"),
            parent.join("package.json"),
            parent.join("app/package.json"),
            parent
                .parent()
                .and_then(|p| p.parent())
                .map(|p| p.join("package.json"))
                .unwrap_or_default(),
        ];
        let mut package_path = None;
        for candidate in &package_candidates {
            match std::fs::metadata(candidate) {
                Ok(_) => {
                    package_path = Some(candidate.clone());
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(Error::Message(format!(
                        "Could not inspect package path {}: {error}",
                        candidate.display()
                    )));
                }
            }
        }
        let package_path = package_path.ok_or_else(|| {
            Error::Message(format!(
                "The file package.json is not present for client path: {}",
                client_dir.display()
            ))
        })?;
        // The original parses with exceptions off, then
        // `document.at("version")` throws uncaught on a bad file;
        // we report instead of crashing.
        let package_bytes = std::fs::read(&package_path)
            .map_err(|_| Error::Message("Failed to open packages.json".to_owned()))?;
        let package: serde_json::Value = serde_json::from_slice(&package_bytes)
            .map_err(|error| Error::Message(format!("package.json: {error}")))?;
        let version = package
            .get("version")
            .and_then(|v| v.as_str())
            .ok_or(Error::Invalid("package.json has no version string"))?
            .to_owned();

        Ok(Self {
            client_dir: client_dir.to_owned(),
            assets_dir,
            version,
            catalog,
        })
    }

    pub fn appearances_path(&self) -> Result<PathBuf> {
        let file = self
            .catalog
            .appearances_file
            .as_deref()
            .ok_or(Error::Invalid("catalog has no appearances entry"))?;
        Ok(self.assets_dir.join(file))
    }

    /// The appearances half of `loadAppearanceProtobuf`, with the
    /// original's error wording (typo included). Item/outfit
    /// ingestion from the parsed protobuf is the caller's
    /// (`ItemDatabase::from_appearances`, outfit rendering).
    pub fn load_appearances(&self) -> Result<Appearances> {
        let file = self
            .catalog
            .appearances_file
            .clone()
            .ok_or(Error::Invalid("catalog has no appearances entry"))?;
        let bytes = std::fs::read(self.assets_dir.join(&file)).map_err(|_| {
            Error::Message(format!(
                "Failed to load {file} from the client folder, file cannot be oppened"
            ))
        })?;
        Appearances::parse(&bytes).map_err(|_| {
            Error::Message(format!(
                "Failed to parse binary file {file}, file is invalid"
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_original() {
        assert_eq!(SpriteLayout::OneByOne.sprite_size(), (32, 32));
        assert_eq!(SpriteLayout::OneByTwo.sprite_size(), (32, 64));
        assert_eq!(SpriteLayout::TwoByOne.sprite_size(), (64, 32));
        assert_eq!(SpriteLayout::TwoByTwo.sprite_size(), (64, 64));
        assert_eq!(SpriteLayout::OneByOne.capacity(), 144);
        assert_eq!(SpriteLayout::TwoByTwo.capacity(), 36);
        // Unknown spritetype: unchecked cast, default 32x32 size.
        assert_eq!(SpriteLayout::from_code(4), SpriteLayout::Unknown(4));
        assert_eq!(SpriteLayout::from_code(-1).sprite_size(), (32, 32));
        assert_eq!(SpriteLayout::from_code(4).code(), 4);
    }

    #[test]
    fn catalog_parse_sort_and_lookup() {
        let json = br#"[
            {"type":"sprite","file":"b.lzma","spritetype":3,"firstspriteid":200,"lastspriteid":235},
            {"type":"appearances","file":"appearances.dat"},
            {"type":"sprite","file":"a.lzma","spritetype":0,"firstspriteid":1,"lastspriteid":144},
            {"type":"staticdata","file":"staticdata.dat"}
        ]"#;
        let catalog = SpriteCatalog::parse(json, Path::new("/assets")).unwrap();
        assert_eq!(catalog.appearances_file.as_deref(), Some("appearances.dat"));
        assert_eq!(catalog.sprites_count, 235);
        assert_eq!(catalog.other_types, vec!["staticdata"]);
        assert_eq!(catalog.sheets[0].file, Path::new("/assets/a.lzma"));
        assert_eq!(catalog.sheet_for(1).unwrap().first_id, 1);
        assert_eq!(catalog.sheet_for(144).unwrap().first_id, 1);
        assert!(catalog.sheet_for(0).is_none());
        assert!(catalog.sheet_for(145).is_none(), "gap between sheets");
        assert_eq!(
            catalog.sheet_for(235).unwrap().layout,
            SpriteLayout::TwoByTwo
        );
        assert!(catalog.sheet_for(236).is_none());
        // Overlapping sheets: the lower-bound sheet (earliest
        // last id) wins even when an earlier sheet also contains
        // the id; inverted/negative ranges and float ids parse
        // like nlohmann get<int>().
        let catalog = SpriteCatalog::parse(
            br#"[
                {"type":"sprite","file":"wide.lzma","spritetype":0,"firstspriteid":1,"lastspriteid":300},
                {"type":"sprite","file":"narrow.lzma","spritetype":9,"firstspriteid":100.9,"lastspriteid":200},
                {"type":"sprite","file":"inv.lzma","spritetype":0,"firstspriteid":50,"lastspriteid":40},
                {"type":42},
                {"file":"no-type.lzma"}
            ]"#,
            Path::new("/assets"),
        )
        .unwrap();
        assert_eq!(catalog.sheet_for(150).unwrap().first_id, 100);
        assert_eq!(
            catalog.sheet_for(150).unwrap().layout,
            SpriteLayout::Unknown(9)
        );
        assert_eq!(catalog.sprites_count, 300);
        let inverted = catalog
            .sheets
            .iter()
            .find(|sheet| sheet.first_id == 50)
            .unwrap();
        assert_eq!(inverted.total_sprites(), -9);
        assert_eq!(inverted.total_rows(), 0);
        assert!(catalog.other_types.is_empty(), "non-string types ignored");
        // Missing spritetype / non-string file throw in the original.
        assert!(SpriteCatalog::parse(
            br#"[{"type":"sprite","file":"a.lzma","firstspriteid":1,"lastspriteid":2}]"#,
            Path::new("/assets"),
        )
        .is_err());
        assert!(SpriteCatalog::parse(
            br#"[{"type":"appearances","file":42}]"#,
            Path::new("/assets"),
        )
        .is_err());
        // Sprite 112 is first in row 1 of the 12-column sheet
        // starting at 100; sprite 1 resolves nowhere because the
        // lower-bound sheet is the inverted 50..40 one.
        assert!(catalog.sheet_for(1).is_none());
        assert_eq!(catalog.sheet_for(150).unwrap().position(112), Some((0, 1)));
        let (u0, v0, u1, v1) = catalog.sheet_for(150).unwrap().sprite_uvs(100).unwrap();
        assert!((u0 - 0.5 / 384.0).abs() < 1e-6);
        assert!((v0 - 0.5 / 384.0).abs() < 1e-6);
        assert!((u1 - (32.0 / 384.0 - 0.5 / 384.0)).abs() < 1e-6);
        assert!((v1 - (32.0 / 384.0 - 0.5 / 384.0)).abs() < 1e-6);
    }

    /// LZMA-Alone stream produced by Python's `lzma` module (FORMAT_ALONE),
    /// so decoding is checked against an independent implementation.
    #[test]
    fn decodes_python_lzma_vector() {
        let hex = "5d00008000ffffffffffffffff00291949a66a605fb0284a178d85a0bf0128d8f39d5943c41913f945b8a195d62c93842e5d94b69f1e487b977fff9d330000";
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let out = decompress_lzma_alone(&bytes, 152).unwrap();
        assert_eq!(out, b"Remere sprite sheet LZMA test vector. ".repeat(4));
    }

    fn synthetic_sheet_file() -> Vec<u8> {
        // Bottom-up BMP, 122-byte header; image row 0 (top) is red in
        // sprite 1, green in sprite 2, magenta elsewhere.
        let mut bmp = vec![0u8; BMP_HEADER_BYTES + SHEET_BYTES];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[10..14].copy_from_slice(&(BMP_HEADER_BYTES as u32).to_le_bytes());
        bmp[18..22].copy_from_slice(&(SHEET_WIDTH as i32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(SHEET_HEIGHT as i32).to_le_bytes());
        bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
        for file_row in 0..SHEET_HEIGHT {
            let image_row = SHEET_HEIGHT - 1 - file_row;
            for x in 0..SHEET_WIDTH {
                let index = BMP_HEADER_BYTES + ((file_row * SHEET_WIDTH + x) * 4) as usize;
                let pixel: [u8; 4] = if image_row < 32 && x < 32 {
                    [0, 0, 255, 255] // BGRA red
                } else if image_row < 32 && x < 64 {
                    [0, 255, 0, 255] // green
                } else {
                    [255, 0, 255, 0] // magenta, transparent
                };
                bmp[index..index + 4].copy_from_slice(&pixel);
            }
        }
        let mut compressed = Vec::new();
        lzma_rs::lzma_compress(&mut std::io::BufReader::new(&bmp[..]), &mut compressed).unwrap();
        // Cip header: pad + magic + 7-bit size = 32 bytes.
        let mut size = compressed.len();
        let mut encoded = Vec::new();
        loop {
            let byte = (size & 0x7F) as u8;
            size >>= 7;
            if size == 0 {
                encoded.push(byte);
                break;
            }
            encoded.push(byte | 0x80);
        }
        let mut file = vec![0u8; CIP_HEADER_BYTES - CIP_MAGIC.len() - encoded.len()];
        file.extend_from_slice(&CIP_MAGIC);
        file.extend_from_slice(&encoded);
        assert_eq!(file.len(), CIP_HEADER_BYTES);
        file.extend_from_slice(&compressed);
        file
    }

    #[test]
    fn decodes_sheet_and_extracts_sprites() {
        let pixels = decode_sheet(&synthetic_sheet_file()).unwrap();
        assert_eq!(pixels.len(), SHEET_BYTES);
        // Top-left pixel is sprite 1's red (BGRA), not flipped magenta.
        assert_eq!(&pixels[0..4], &[0, 0, 255, 255]);
        // Bottom row is magenta.
        assert_eq!(&pixels[SHEET_BYTES - 4..], &[255, 0, 255, 0]);

        let sheet = SpriteSheetMeta {
            first_id: 1,
            last_id: 144,
            layout: SpriteLayout::OneByOne,
            file: PathBuf::from("unused"),
        };
        let sprite1 = extract_sprite(&sheet, &pixels, 1).unwrap();
        assert_eq!((sprite1.width, sprite1.height), (32, 32));
        assert_eq!(sprite1.non_magenta_pixels(), 32 * 32);
        assert_eq!(&sprite1.rgba()[0..4], &[255, 0, 0, 255]);
        let sprite2 = extract_sprite(&sheet, &pixels, 2).unwrap();
        assert_eq!(&sprite2.rgba()[0..4], &[0, 255, 0, 255]);
        let sprite3 = extract_sprite(&sheet, &pixels, 3).unwrap();
        assert_eq!(sprite3.non_magenta_pixels(), 0);
        let (w, h, icon) = sprite3.icon_rgba(0xC0);
        assert_eq!((w, h), (32, 32));
        assert_eq!(&icon[0..4], &[0xC0, 0xC0, 0xC0, 0]);
        assert!(extract_sprite(&sheet, &pixels, 145).is_err());
    }

    #[test]
    fn icon_crops_wide_and_tall_sprites() {
        let wide = SpriteImage {
            width: 64,
            height: 32,
            pixels: [255, 0, 255, 255].repeat(64 * 32),
        };
        // Left half magenta, right half blue (BGRA).
        let mut wide = wide;
        for y in 0..32 {
            for x in 32..64 {
                let index = (y * 64 + x) * 4;
                wide.pixels[index..index + 4].copy_from_slice(&[255, 0, 0, 255]);
            }
        }
        let (w, h, icon) = wide.icon_rgba(0);
        assert_eq!((w, h), (32, 32));
        assert_eq!(&icon[0..4], &[0, 0, 255, 255], "keeps right half");
    }

    #[test]
    fn rejects_bad_sheet_headers() {
        assert!(decode_sheet(&[0u8; 16]).is_err());
        let mut file = synthetic_sheet_file();
        file[20] ^= 0xFF; // corrupt magic area / padding
        assert!(decode_sheet(&file).is_err());
    }

    #[test]
    fn store_sheet_state_matches_original() {
        let root = temp_client_dir("store");
        std::fs::write(root.join("a.lzma"), synthetic_sheet_file()).unwrap();
        std::fs::write(
            root.join("catalog-content.json"),
            br#"[
                {"type":"appearances","file":"appearances.dat"},
                {"type":"sprite","file":"a.lzma","spritetype":0,"firstspriteid":1,"lastspriteid":200},
                {"type":"sprite","file":"missing.lzma","spritetype":0,"firstspriteid":201,"lastspriteid":344}
            ]"#,
        )
        .unwrap();
        let mut store = SpriteStore::default();
        // Missing catalog: false, nothing appended.
        assert!(!store
            .load_catalog_content(&root.join("nope"), true)
            .unwrap());
        // Eager load stops at the missing sheet, leaving both
        // sheets appended (unsorted) and the count raised.
        assert!(!store.load_catalog_content(&root, true).unwrap());
        assert_eq!(store.catalog.sheets.len(), 2);
        assert_eq!(store.sprites_count(), 344);
        assert_eq!(store.appearance_file(), Some("appearances.dat"));
        assert!(store.sheet_loaded(0) && store.sheet_has_data(0));
        assert!(!store.sheet_loaded(1));
        // Already loaded with pixels: loadSpriteSheet is false.
        assert!(!store.load_sprite_sheet(0));
        // Over-capacity range (200 > 144): sprite past the sheet
        // is blank, not an error; undecodable sheet is None.
        let blank = store.get_sprite(200).unwrap().unwrap();
        assert!(blank.pixels.iter().all(|byte| *byte == 0));
        assert!(store.get_sprite(201).unwrap().is_none());
        assert!(store.get_sprite(0).unwrap().is_none());
        // Upload frees pixels, keeps loaded; get_sprite reloads.
        let (ready, uvs) = store.atlas_info(1);
        assert!(ready);
        assert!((uvs.0 - 0.5 / 384.0).abs() < 1e-6);
        assert!(store.sheet_uploaded(0) && !store.sheet_has_data(0));
        assert!(store.export_sheet_png(0).is_none(), "pixels freed");
        assert!(store.get_sprite(2).unwrap().is_some());
        assert!(store.sheet_has_data(0));
        // Sheet PNG reads BGRA as RGB: sprite 1 is red in BGRA
        // ([0,0,255,255]), so the exported first pixel is blue.
        let png = store.export_sheet_png(0).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        // Release clears loaded but keeps pixels; get_sprite
        // refuses until a load (sheet_index_for with load=true
        // reloads, so go through the cache-free path: sprite 3
        // was never fetched).
        store.release_sheet(0);
        assert!(!store.sheet_loaded(0) && store.sheet_has_data(0));
        assert!(!store.sheet_uploaded(0));
        // Unload clears sheets/count/cache, keeps appearance name.
        store.unload();
        assert_eq!(store.sprites_count(), 0);
        assert!(store.catalog.sheets.is_empty());
        assert_eq!(store.appearance_file(), Some("appearances.dat"));
        assert!(store.get_sprite(1).unwrap().is_none());
        // Reloading appends again; count only grows.
        store.set_sprites_count(999);
        assert!(store.load_catalog_content(&root, false).unwrap());
        assert_eq!(store.sprites_count(), 999);
        assert_eq!(store.catalog.sheets.len(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn wx_image_save_png_form_and_short_buffer() {
        // 64x32 sprite: crop only without toSavePng; bg shade
        // truncates to a byte; alpha survives magenta greying.
        let mut wide = SpriteImage {
            width: 64,
            height: 32,
            pixels: [255, 0, 255, 7].repeat(64 * 32),
        };
        let (w, h, full) = wide.wx_image_rgba(0x1_58, true);
        assert_eq!((w, h), (64, 32));
        assert_eq!(&full[..4], &[0x58, 0x58, 0x58, 7]);
        let (w, h, _) = wide.wx_image_rgba(0, false);
        assert_eq!((w, h), (32, 32));
        // Short buffer reads as magenta -> bg grey, alpha 255.
        wide.pixels.truncate(4);
        let (_, _, short) = wide.wx_image_rgba(88, true);
        assert_eq!(&short[4..8], &[88, 88, 88, 255]);
        // Sprites::save drops alpha and keeps magenta (RGB).
        let png = wide.save_png_bytes();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        // Raw UVs before first_id use truncating division.
        let sheet = SpriteSheetMeta {
            first_id: 100,
            last_id: 243,
            layout: SpriteLayout::OneByOne,
            file: PathBuf::from("unused"),
        };
        let (u0, v0, _, _) = sheet.raw_uvs(99);
        assert!((u0 - (-32.0 / 384.0 + 0.5 / 384.0)).abs() < 1e-6);
        assert!((v0 - 0.5 / 384.0).abs() < 1e-6);
    }

    #[test]
    fn assets_data_dirs_roundtrip_and_swallowed_errors() {
        // `ClientAssets::save` then `load`: first element's path.
        let setting = assets_data_dirs_setting("13.40", Path::new("/games/Tibia"));
        assert_eq!(setting, r#"[{"id":"13.40","path":"/games/Tibia"}]"#);
        assert_eq!(
            parse_assets_data_dirs(&setting),
            Some(PathBuf::from("/games/Tibia"))
        );
        // Only the first entry is read; the id is ignored.
        assert_eq!(
            parse_assets_data_dirs(r#"[{"path":"/a"},{"path":"/b"}]"#),
            Some(PathBuf::from("/a"))
        );
        // Empty setting and every JSON shape error leave the path
        // alone (the original catches and only logs).
        for bad in [
            "",
            "not json",
            "[]",
            "{}",
            "[{}]",
            r#"[{"path":42}]"#,
            r#"[{"id":"13.40"}]"#,
        ] {
            assert_eq!(parse_assets_data_dirs(bad), None, "{bad}");
        }
        // Escaping survives the roundtrip.
        let setting = assets_data_dirs_setting("", Path::new(r#"C:\Tibia "x""#));
        assert_eq!(
            parse_assets_data_dirs(&setting),
            Some(PathBuf::from(r#"C:\Tibia "x""#))
        );
    }

    fn temp_client_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rme-client-assets-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn client_open_errors_match_original_wording_and_order() {
        let root = temp_client_dir("errors");
        // Not a directory at all.
        let missing = root.join("missing");
        assert_eq!(
            ClientAssets::open(&missing).unwrap_err().to_string(),
            format!(
                "Client directory is not a valid path: {}",
                missing.display()
            )
        );
        // Directory without assets/ or the macOS bundle layout.
        assert_eq!(
            ClientAssets::open(&root).unwrap_err().to_string(),
            format!(
                "Assets directory not found for client path: {}",
                root.display()
            )
        );
        // Catalog is loaded before package.json is even looked for.
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        assert_eq!(
            ClientAssets::open(&root).unwrap_err().to_string(),
            format!(
                "Failed to load catalog content from directory: {}/",
                assets.display()
            )
        );
        std::fs::write(
            assets.join("catalog-content.json"),
            br#"[{"type":"appearances","file":"appearances.dat"}]"#,
        )
        .unwrap();
        assert_eq!(
            ClientAssets::open(&root).unwrap_err().to_string(),
            format!(
                "The file package.json is not present for client path: {}",
                root.display()
            )
        );
        // A package.json that exists but cannot be read as a file
        // (here: a directory) hits the original's open failure.
        std::fs::create_dir_all(root.join("package.json")).unwrap();
        assert_eq!(
            ClientAssets::open(&root).unwrap_err().to_string(),
            "Failed to open packages.json"
        );
        std::fs::remove_dir_all(root.join("package.json")).unwrap();
        std::fs::write(root.join("package.json"), br#"{"version":"13.40"}"#).unwrap();
        let client = ClientAssets::open(&root).unwrap();
        assert_eq!(client.version, "13.40");
        assert_eq!(client.assets_dir, assets);
        // Appearances file missing / invalid: original wording.
        assert_eq!(
            client.load_appearances().unwrap_err().to_string(),
            "Failed to load appearances.dat from the client folder, file cannot be oppened"
        );
        std::fs::write(assets.join("appearances.dat"), [0xFF, 0xFF, 0xFF]).unwrap();
        assert_eq!(
            client.load_appearances().unwrap_err().to_string(),
            "Failed to parse binary file appearances.dat, file is invalid"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn client_open_macos_bundle_layout_and_package_candidates() {
        let root = temp_client_dir("bundle");
        let assets = root.join("Contents/Resources/assets");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("catalog-content.json"), b"[]").unwrap();
        // package.json three levels above assets/ (the .app root
        // candidate) is found when the nearer ones are absent.
        std::fs::write(root.join("package.json"), br#"{"version":"1.0"}"#).unwrap();
        let client = ClientAssets::open(&root).unwrap();
        assert_eq!(client.assets_dir, assets);
        assert_eq!(client.version, "1.0");
        // Candidate order: selected dir first, then assets/'
        // parent, then parent/app, then the .app root above.
        let app = root.join("Contents/Resources/app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("package.json"), br#"{"version":"2.0"}"#).unwrap();
        assert_eq!(ClientAssets::open(&root).unwrap().version, "1.0");
        std::fs::remove_file(root.join("package.json")).unwrap();
        assert_eq!(ClientAssets::open(&root).unwrap().version, "2.0");
        std::fs::write(
            root.join("Contents/Resources/package.json"),
            br#"{"version":"3.0"}"#,
        )
        .unwrap();
        assert_eq!(ClientAssets::open(&root).unwrap().version, "3.0");
        let _ = std::fs::remove_dir_all(&root);
    }
}
