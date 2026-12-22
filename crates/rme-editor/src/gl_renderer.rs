//! Port of `gl_renderer.{h,cpp}`: the batched immediate-mode renderer
//! `MapDrawer` and `LightDrawer` draw through.
//!
//! The original queues every primitive as a `DrawCommand` (vertices +
//! texture/blend state), merges adjacent commands with equal state,
//! slices the merged stream into a streaming VBO/EBO (64K vertices /
//! 96K indices, orphaned on wrap) and issues `glDrawElementsBaseVertex`
//! per flush. Text comes from a 96-glyph font atlas (stb_truetype over
//! a bundled/system TTF, wxBitmap fallback), and an FBO backs the
//! offscreen map pass that `blitFBO` composites.
//!
//! Our GUI draws with egui, not raw GL, so this is a headless model of
//! everything except the GL submission itself: command generation for
//! every primitive, command merging, batch slicing with the original
//! capacities and VBO/EBO offset wrap, blend-state tracking (including
//! the `glBlendFunc` calls `flushCommands` would make), the ortho
//! projection, font-atlas metrics and TTF glyph packing, FBO state and
//! the instance registry behind `invalidateTexture`. `flush` returns
//! the draw calls the original would submit instead of submitting
//! them. Shader sources are kept verbatim; note the fragment shader's
//! `uStipple` uniform is located but never written in the original, so
//! its discard branch is dead — stippling is done on the CPU by
//! `drawStippledLines`.
//!
//! Deliberate differences: texture/FBO ids are synthetic (monotonic
//! per renderer, font atlas before white pixel as in `init`), `init`
//! installs the fallback font metrics (callers with the font file
//! bytes use [`resolve_font_atlas`] + `init_with`, which ports
//! stb_truetype's metrics — cmap/hmtx/glyf boxes at 14 px — but not
//! its rasterisation, which is egui's job), a non-positive stipple
//! factor returns instead of looping forever as the original does,
//! and dropping a renderer unregisters it instead of leaving the
//! dangling pointer the original's missing destructor leaves.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// `GL_SRC_ALPHA`.
pub const GL_SRC_ALPHA: u32 = 0x0302;
/// `GL_ONE_MINUS_SRC_ALPHA`.
pub const GL_ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
/// `GL_DST_COLOR` (the light drawer's blend source).
pub const GL_DST_COLOR: u32 = 0x0306;
/// `GL_NEAREST` (white pixel, fallback font and FBO texture filter).
pub const GL_NEAREST: u32 = 0x2600;
/// `GL_LINEAR` (TTF font atlas texture filter).
pub const GL_LINEAR: u32 = 0x2601;

/// `GLRenderer::STREAM_VBO_CAPACITY` (vertices).
pub const STREAM_VBO_CAPACITY: usize = 64 * 1024;
/// `GLRenderer::STREAM_EBO_CAPACITY` (indices).
pub const STREAM_EBO_CAPACITY: usize = 96 * 1024;

/// Vertex shader source, verbatim (`vertSrc`).
pub const VERTEX_SHADER: &str = "\n#version 330\nlayout(location=0) in vec2 aPos;\nlayout(location=1) in vec2 aUV;\nlayout(location=2) in vec4 aColor;\nuniform mat4 uProjection;\nout vec2 vUV;\nout vec4 vColor;\nvoid main(){\n\tgl_Position = uProjection * vec4(aPos, 0.0, 1.0);\n\tvUV = aUV;\n\tvColor = aColor;\n}\n";

/// Fragment shader source, verbatim (`fragSrc`, trailing spaces and
/// all). The `uStipple` branch never fires: `loc_stipple` is fetched
/// in `init` and never written afterwards.
pub const FRAGMENT_SHADER: &str = "  \n#version 330  \nin vec2 vUV;  \nin vec4 vColor;  \nuniform sampler2D uTexture;  \nuniform int uStipple;  \nout vec4 FragColor;  \nvoid main() {  \n    if (uStipple != 0) {  \n        float p = gl_FragCoord.x + gl_FragCoord.y;  \n        if (mod(p, 4.0) < 2.0) discard;  \n    }  \n    FragColor = texture(uTexture, vUV) * vColor;  \n}  \n";

/// The fragment shader's stipple discard, for completeness: with
/// `u_stipple != 0` (never set by the original) fragments where
/// `mod(x + y, 4) < 2` are discarded.
pub fn stipple_discards(u_stipple: i32, frag_x: f32, frag_y: f32) -> bool {
    u_stipple != 0 && (frag_x + frag_y).rem_euclid(4.0) < 2.0
}

/// `GLColor`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct GlColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl GlColor {
    pub const WHITE: Self = Self::new(255, 255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// `GLRenderer::Vertex`: position, UV, RGBA8 colour. The GL layout is
/// three attributes (vec2, vec2, normalised vec4) at offsets 0/8/16
/// with a 20-byte stride.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub u: f32,
    pub v: f32,
    pub color: GlColor,
}

impl Vertex {
    /// `sizeof(Vertex)`.
    pub const STRIDE: usize = 20;
    /// Attribute offsets (`offsetof(Vertex, x/u/r)`).
    pub const OFFSET_POS: usize = 0;
    pub const OFFSET_UV: usize = 8;
    pub const OFFSET_COLOR: usize = 16;

    fn new(x: f32, y: f32, u: f32, v: f32, color: GlColor) -> Self {
        Self { x, y, u, v, color }
    }

    fn colored(x: f32, y: f32, color: GlColor) -> Self {
        Self::new(x, y, 0.0, 0.0, color)
    }
}

/// `GLRenderer::DrawState`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawState {
    pub texture_id: u32,
    pub blend_src: u32,
    pub blend_dst: u32,
}

/// `GLRenderer::DrawCommand`: quad batches index 0,1,2/0,2,3 per four
/// vertices; non-quad batches are plain triangle soup.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawCommand {
    pub state: DrawState,
    pub vertices: Vec<Vertex>,
    pub is_quad_batch: bool,
}

/// One `glDrawElementsBaseVertex` the original would submit from
/// `flushBatch`, with the texture and blend function in effect.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawCall {
    pub texture_id: u32,
    pub blend_src: u32,
    pub blend_dst: u32,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// `vboOffset` at draw time (the base vertex).
    pub base_vertex: usize,
    /// `eboOffset` at draw time (index offset, not bytes).
    pub index_offset: usize,
}

/// What one `flush` (or `blitFBO`) would submit: the draw calls in
/// order plus every `glBlendFunc` call made along the way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlushOutcome {
    pub draw_calls: Vec<DrawCall>,
    pub blend_calls: Vec<(u32, u32)>,
    /// `blitFBO` only: `glClearColor(0,0,0,0)` + clear of the
    /// colour and depth buffers before the quad.
    pub cleared: bool,
    /// `blitFBO` only: `glEnable(GL_BLEND)` (never disabled again).
    pub blend_enabled: bool,
}

/// Which streaming buffer's `glMapBufferRange` fails in
/// `flushBatch`; see [`GlRenderer::fail_next_flush_map`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapFailure {
    VertexBuffer,
    IndexBuffer,
}

/// Where `init` stopped, mirroring its early returns. The log line is
/// the original's `wxLogError` text (without the shader log tail).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitOutcome {
    Ready,
    /// Already initialised; `init` returns before doing anything
    /// (but after registering the instance).
    AlreadyInitialized,
    LoaderFailed,
    VertexShaderFailed,
    FragmentShaderFailed,
    LinkFailed,
}

impl InitOutcome {
    pub fn log_message(self) -> Option<&'static str> {
        match self {
            Self::Ready | Self::AlreadyInitialized => None,
            Self::LoaderFailed => Some("GLRenderer::init — gladLoadGLLoader failed"),
            Self::VertexShaderFailed => Some("GLRenderer::init — vertex shader compile error: "),
            Self::FragmentShaderFailed => {
                Some("GLRenderer::init — fragment shader compile error: ")
            }
            Self::LinkFailed => Some("GLRenderer::init — program link error: "),
        }
    }
}

/// `GLRenderer::GlyphInfo`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GlyphInfo {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    pub xoff: f32,
    pub yoff: f32,
    pub w: f32,
    pub h: f32,
    pub advance: f32,
}

/// `GLRenderer::FontData`. `font_size` and `descent` are never written
/// by the original and stay 0.
#[derive(Debug, Clone, PartialEq)]
pub struct FontData {
    pub texture: u32,
    pub tex_w: i32,
    pub tex_h: i32,
    pub font_size: f32,
    pub ascent: f32,
    pub descent: f32,
    pub line_height: f32,
    pub loaded: bool,
    /// Texture min/mag filter `initFontAtlas` sets: `GL_LINEAR` for
    /// the TTF atlas, `GL_NEAREST` for the fallback, 0 before load.
    pub texture_filter: u32,
    /// Glyphs the atlas packing wrote before stopping (96 unless a
    /// TTF atlas filled up); the rest keep their previous values on
    /// re-init, as in the original.
    pub glyphs_packed: usize,
    pub glyphs: [GlyphInfo; 96],
    pub advances: [f32; 96],
    pub cursor_x: f32,
    pub cursor_y: f32,
    pub text_color: GlColor,
}

impl Default for FontData {
    fn default() -> Self {
        Self {
            texture: 0,
            tex_w: 0,
            tex_h: 0,
            font_size: 0.0,
            ascent: 0.0,
            descent: 0.0,
            line_height: 0.0,
            loaded: false,
            texture_filter: 0,
            glyphs_packed: 0,
            glyphs: [GlyphInfo::default(); 96],
            advances: [0.0; 96],
            cursor_x: 0.0,
            cursor_y: 0.0,
            text_color: GlColor::WHITE,
        }
    }
}

/// The platform font `initFontAtlas` falls back to when no bundled
/// `data/fonts/DejaVuSans.ttf` exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontPlatform {
    Windows,
    MacOs,
    Linux,
}

/// `initFontAtlas` font path choice: the bundled font wins when it
/// exists, otherwise the per-platform system font.
pub fn font_path(bundled_exists: bool, platform: FontPlatform) -> &'static str {
    if bundled_exists {
        "data/fonts/DejaVuSans.ttf"
    } else {
        match platform {
            FontPlatform::Windows => "C:\\Windows\\Fonts\\segoeui.ttf",
            FontPlatform::MacOs => "/System/Library/Fonts/Helvetica.ttc",
            FontPlatform::Linux => "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        }
    }
}

/// `initFontAtlasFallback` metrics: a 16x6 grid of 10x16 cells
/// (160x96 atlas), ascent 12, line height 16, every advance 10.
/// Texture id is left 0 for the caller to assign.
pub fn fallback_font() -> FontData {
    let (glyph_w, glyph_h, cols) = (10, 16, 16);
    let (tex_w, tex_h) = (cols * glyph_w, 6 * glyph_h);
    let mut font = FontData {
        tex_w,
        tex_h,
        ascent: 12.0,
        line_height: 16.0,
        loaded: true,
        texture_filter: GL_NEAREST,
        glyphs_packed: 96,
        ..FontData::default()
    };
    for i in 0..96usize {
        let (col, row) = ((i as i32 % cols) as f32, (i as i32 / cols) as f32);
        font.glyphs[i] = GlyphInfo {
            u0: col * glyph_w as f32 / tex_w as f32,
            v0: row * glyph_h as f32 / tex_h as f32,
            u1: (col + 1.0) * glyph_w as f32 / tex_w as f32,
            v1: (row + 1.0) * glyph_h as f32 / tex_h as f32,
            xoff: 0.0,
            yoff: -12.0,
            w: glyph_w as f32,
            h: glyph_h as f32,
            advance: glyph_w as f32,
        };
        font.advances[i] = glyph_w as f32;
    }
    font
}

/// One glyph's stb_truetype inputs for [`pack_ttf_glyphs`]: the
/// bitmap box (`stbtt_GetCodepointBitmapBox`) and the scaled advance
/// (`advW * scale`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TtfGlyphInput {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub advance: f32,
}

/// `initFontAtlas` metrics: `(ascent, lineHeight)` from
/// `stbtt_GetFontVMetrics` scaled by `stbtt_ScaleForPixelHeight`
/// (font size 14). Descent is not stored by the original.
pub fn ttf_font_metrics(ascent: i32, descent: i32, line_gap: i32, scale: f32) -> (f32, f32) {
    (
        ascent as f32 * scale,
        (ascent - descent + line_gap) as f32 * scale,
    )
}

/// The `initFontAtlas` shelf packing into a 512x512 atlas: pen starts
/// at (1,1), wraps when `penX + gw + 1 >= 512`, stops entirely when
/// `penY + gh + 1 >= 512` (later glyphs keep zero metrics, advances
/// included). Texture id is left 0 for the caller to assign.
pub fn pack_ttf_glyphs(inputs: &[TtfGlyphInput; 96], ascent: f32, line_height: f32) -> FontData {
    let (tex_w, tex_h) = (512, 512);
    let mut font = FontData {
        tex_w,
        tex_h,
        ascent,
        line_height,
        loaded: true,
        texture_filter: GL_LINEAR,
        ..FontData::default()
    };
    let (mut pen_x, mut pen_y, mut row_h) = (1, 1, 0);
    for (i, input) in inputs.iter().enumerate() {
        let gw = input.x1 - input.x0;
        let gh = input.y1 - input.y0;
        if pen_x + gw + 1 >= tex_w {
            pen_x = 1;
            pen_y += row_h + 1;
            row_h = 0;
        }
        if pen_y + gh + 1 >= tex_h {
            break;
        }
        font.glyphs[i] = GlyphInfo {
            u0: pen_x as f32 / tex_w as f32,
            v0: pen_y as f32 / tex_h as f32,
            u1: (pen_x + gw) as f32 / tex_w as f32,
            v1: (pen_y + gh) as f32 / tex_h as f32,
            xoff: input.x0 as f32,
            yoff: input.y0 as f32,
            w: gw as f32,
            h: gh as f32,
            advance: input.advance,
        };
        font.advances[i] = input.advance;
        font.glyphs_packed = i + 1;
        pen_x += gw + 1;
        if gh + 1 > row_h {
            row_h = gh + 1;
        }
    }
    font
}

/// Grayscale atlas expansion shared by both font paths: white RGB,
/// coverage in alpha. The fallback path feeds it the red channel of
/// the wxBitmap image only.
pub fn expand_atlas_alpha(coverage: &[u8]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(coverage.len() * 4);
    for &alpha in coverage {
        pixels.extend_from_slice(&[255, 255, 255, alpha]);
    }
    pixels
}

/// Big-endian readers over a TTF byte slice; every read is bounds
/// checked (stb_truetype trusts the file, we fall back instead).
struct Ttf<'a> {
    data: &'a [u8],
}

impl Ttf<'_> {
    fn u16(&self, offset: usize) -> Option<u16> {
        let bytes = self.data.get(offset..offset + 2)?;
        Some(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn i16(&self, offset: usize) -> Option<i16> {
        self.u16(offset).map(|value| value as i16)
    }

    fn u32(&self, offset: usize) -> Option<u32> {
        let bytes = self.data.get(offset..offset + 4)?;
        Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn table(&self, tag: &[u8; 4]) -> Option<usize> {
        let count = self.u16(4)? as usize;
        for i in 0..count {
            let record = 12 + i * 16;
            if self.data.get(record..record + 4)? == tag {
                return self.u32(record + 8).map(|offset| offset as usize);
            }
        }
        None
    }

    /// The cmap subtable `stbtt_InitFont` picks: the first record
    /// with platform 3 / encoding 1 or 10, or any platform 0.
    /// `None` leaves glyph lookup returning 0, as in stb.
    fn cmap(&self, cmap: usize) -> Option<usize> {
        let count = self.u16(cmap + 2)? as usize;
        for i in 0..count {
            let record = cmap + 4 + i * 8;
            let platform = self.u16(record)?;
            let encoding = self.u16(record + 2)?;
            if (platform == 3 && (encoding == 1 || encoding == 10)) || platform == 0 {
                return self.u32(record + 4).map(|offset| cmap + offset as usize);
            }
        }
        None
    }

    /// `stbtt_FindGlyphIndex` for cmap formats 4, 6 and 12.
    fn glyph_index(&self, cmap: Option<usize>, codepoint: u32) -> u32 {
        let Some(cmap) = cmap else { return 0 };
        match self.u16(cmap) {
            Some(4) => self.glyph_index_format4(cmap, codepoint).unwrap_or(0),
            Some(6) => {
                let first = self.u16(cmap + 6).unwrap_or(0) as u32;
                let count = self.u16(cmap + 8).unwrap_or(0) as u32;
                if codepoint >= first && codepoint < first + count {
                    self.u16(cmap + 10 + (codepoint - first) as usize * 2)
                        .unwrap_or(0) as u32
                } else {
                    0
                }
            }
            Some(12) => {
                let groups = self.u32(cmap + 12).unwrap_or(0) as usize;
                for i in 0..groups {
                    let group = cmap + 16 + i * 12;
                    let (Some(start), Some(end), Some(glyph)) =
                        (self.u32(group), self.u32(group + 4), self.u32(group + 8))
                    else {
                        return 0;
                    };
                    if (start..=end).contains(&codepoint) {
                        return glyph + (codepoint - start);
                    }
                }
                0
            }
            _ => 0,
        }
    }

    fn glyph_index_format4(&self, cmap: usize, codepoint: u32) -> Option<u32> {
        if codepoint > 0xFFFF {
            return Some(0);
        }
        let seg_count = (self.u16(cmap + 6)? / 2) as usize;
        let end_codes = cmap + 14;
        let start_codes = end_codes + seg_count * 2 + 2;
        let id_deltas = start_codes + seg_count * 2;
        let id_range_offsets = id_deltas + seg_count * 2;
        for seg in 0..seg_count {
            let end = self.u16(end_codes + seg * 2)? as u32;
            if codepoint > end {
                continue;
            }
            let start = self.u16(start_codes + seg * 2)? as u32;
            if codepoint < start {
                return Some(0);
            }
            let delta = self.i16(id_deltas + seg * 2)? as i32;
            let range_offset = self.u16(id_range_offsets + seg * 2)? as usize;
            if range_offset == 0 {
                return Some(((codepoint as i32 + delta) & 0xFFFF) as u32);
            }
            let glyph_at =
                id_range_offsets + seg * 2 + range_offset + (codepoint - start) as usize * 2;
            let glyph = self.u16(glyph_at)? as i32;
            if glyph == 0 {
                return Some(0);
            }
            return Some(((glyph + delta) & 0xFFFF) as u32);
        }
        Some(0)
    }
}

/// `initFontAtlas` metrics from raw TTF bytes: stb_truetype at
/// 14 px (`stbtt_ScaleForPixelHeight` over the hhea ascent/descent,
/// `stbtt_GetCodepointBitmapBox` floor/ceil of the glyf header box,
/// hmtx advances), shelf-packed by [`pack_ttf_glyphs`]. Rasterised
/// coverage is not produced — egui draws the glyphs. `None` is the
/// original's fallback trigger: not a glyf TTF (`OTTO`/TTC included,
/// so the macOS Helvetica.ttc path falls back as it does in the
/// original), a missing table, or a degenerate vertical metric.
/// A cmap glyph index past `maxp.numGlyphs` reads as glyph 0
/// instead of stb's out-of-bounds read.
pub fn font_atlas_from_ttf(data: &[u8]) -> Option<FontData> {
    let ttf = Ttf { data };
    // sfnt version: TrueType outlines only.
    if !matches!(ttf.u32(0)?, 0x0001_0000 | 0x7472_7565) {
        return None;
    }
    let cmap_table = ttf.table(b"cmap")?;
    let head = ttf.table(b"head")?;
    let hhea = ttf.table(b"hhea")?;
    let hmtx = ttf.table(b"hmtx")?;
    let loca = ttf.table(b"loca")?;
    let glyf = ttf.table(b"glyf")?;
    let maxp = ttf.table(b"maxp")?;
    let num_glyphs = ttf.u16(maxp + 4)? as u32;
    let long_loca = ttf.i16(head + 50)? != 0;
    let ascent = ttf.i16(hhea + 4)? as i32;
    let descent = ttf.i16(hhea + 6)? as i32;
    let line_gap = ttf.i16(hhea + 8)? as i32;
    let num_h_metrics = ttf.u16(hhea + 34)? as u32;
    if num_h_metrics == 0 || ascent - descent <= 0 {
        return None;
    }
    let scale = 14.0f32 / (ascent - descent) as f32;
    let cmap = ttf.cmap(cmap_table);

    let loca_offset = |glyph: u32| -> Option<usize> {
        if long_loca {
            ttf.u32(loca + glyph as usize * 4).map(|v| v as usize)
        } else {
            ttf.u16(loca + glyph as usize * 2).map(|v| v as usize * 2)
        }
    };

    let mut inputs = [TtfGlyphInput::default(); 96];
    for (i, input) in inputs.iter_mut().enumerate() {
        let mut glyph = ttf.glyph_index(cmap, 32 + i as u32);
        if glyph >= num_glyphs {
            glyph = 0;
        }
        let advance_units = if glyph < num_h_metrics {
            ttf.u16(hmtx + glyph as usize * 4)?
        } else {
            ttf.u16(hmtx + (num_h_metrics as usize - 1) * 4)?
        };
        // Empty glyphs (loca start == end, e.g. space) box to zero.
        let (x_min, y_min, x_max, y_max) = match (loca_offset(glyph)?, loca_offset(glyph + 1)?) {
            (start, end) if start != end => {
                let header = glyf + start;
                (
                    ttf.i16(header + 2)? as f32,
                    ttf.i16(header + 4)? as f32,
                    ttf.i16(header + 6)? as f32,
                    ttf.i16(header + 8)? as f32,
                )
            }
            _ => (0.0, 0.0, 0.0, 0.0),
        };
        *input = TtfGlyphInput {
            x0: (x_min * scale).floor() as i32,
            y0: (-y_max * scale).floor() as i32,
            x1: (x_max * scale).ceil() as i32,
            y1: (-y_min * scale).ceil() as i32,
            advance: advance_units as f32 * scale,
        };
    }
    let (ascent_px, line_height) = ttf_font_metrics(ascent, descent, line_gap, scale);
    Some(pack_ttf_glyphs(&inputs, ascent_px, line_height))
}

/// `initFontAtlas` source choice over file contents the caller read:
/// a readable bundled font wins and its failure falls back without
/// trying the system font (the original only checks existence
/// before committing to it); otherwise the system font, then the
/// wxBitmap fallback metrics.
pub fn resolve_font_atlas(bundled: Option<&[u8]>, system: Option<&[u8]>) -> FontData {
    match bundled {
        Some(bytes) => font_atlas_from_ttf(bytes).unwrap_or_else(fallback_font),
        None => system
            .and_then(font_atlas_from_ttf)
            .unwrap_or_else(fallback_font),
    }
}

/// `GLRenderer::FBOData`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FboData {
    pub fbo: u32,
    pub texture: u32,
    pub width: i32,
    pub height: i32,
}

type InstanceRegistry = Vec<(u64, Arc<Mutex<u32>>)>;

fn instances() -> &'static Mutex<InstanceRegistry> {
    static INSTANCES: OnceLock<Mutex<InstanceRegistry>> = OnceLock::new();
    INSTANCES.get_or_init(|| Mutex::new(Vec::new()))
}

fn next_instance_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Headless `GLRenderer`. See the module docs for what is modelled
/// and what egui replaces.
#[derive(Debug)]
pub struct GlRenderer {
    instance_id: u64,
    initialized: bool,
    vbo_offset: usize,
    ebo_offset: usize,
    white_pixel_texture: u32,
    next_texture_id: u32,
    projection: [f32; 16],
    batch: Vec<Vertex>,
    index_batch: Vec<u32>,
    current_texture: Arc<Mutex<u32>>,
    command_list: Vec<DrawCommand>,
    active_blend_src: u32,
    active_blend_dst: u32,
    /// The blend function last passed to `glBlendFunc` by this
    /// renderer; starts at the ambient default the callers set.
    applied_blend: (u32, u32),
    fbo_data: FboData,
    fbo_bound: bool,
    font: FontData,
    next_map_failure: Option<MapFailure>,
}

impl Default for GlRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl GlRenderer {
    pub fn new() -> Self {
        Self {
            instance_id: next_instance_id(),
            initialized: false,
            vbo_offset: 0,
            ebo_offset: 0,
            white_pixel_texture: 0,
            next_texture_id: 1,
            projection: [0.0; 16],
            batch: Vec::new(),
            index_batch: Vec::new(),
            current_texture: Arc::new(Mutex::new(0)),
            command_list: Vec::new(),
            active_blend_src: 0,
            active_blend_dst: 0,
            applied_blend: (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA),
            fbo_data: FboData::default(),
            fbo_bound: false,
            font: FontData::default(),
            next_map_failure: None,
        }
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn white_pixel_texture(&self) -> u32 {
        self.white_pixel_texture
    }

    pub fn font(&self) -> &FontData {
        &self.font
    }

    pub fn projection(&self) -> [f32; 16] {
        self.projection
    }

    pub fn current_texture(&self) -> u32 {
        *self.current_texture.lock().expect("texture lock")
    }

    fn set_current_texture(&self, texture: u32) {
        *self.current_texture.lock().expect("texture lock") = texture;
    }

    pub fn command_list(&self) -> &[DrawCommand] {
        &self.command_list
    }

    fn register(&self) {
        let mut registry = instances().lock().expect("registry lock");
        if !registry.iter().any(|(id, _)| *id == self.instance_id) {
            registry.push((self.instance_id, Arc::clone(&self.current_texture)));
        }
    }

    fn unregister(&self) {
        instances()
            .lock()
            .expect("registry lock")
            .retain(|(id, _)| *id != self.instance_id);
    }

    /// `init` with the fallback font metrics.
    pub fn init(&mut self) -> InitOutcome {
        self.init_with(InitOutcome::Ready, fallback_font())
    }

    /// `init`: registers the instance first (even on failure or when
    /// already initialised), then stops at the given stage. On
    /// success the font texture id is allocated before the white
    /// pixel, as in the original. `initFontAtlas` only overwrites
    /// the atlas fields: the raster cursor, text colour and the
    /// never-written `fontSize`/`descent` survive a re-init, and
    /// glyphs past a full TTF atlas keep their previous metrics.
    /// The new program's projection uniform starts zeroed.
    pub fn init_with(&mut self, outcome: InitOutcome, mut font: FontData) -> InitOutcome {
        self.register();
        if self.initialized {
            return InitOutcome::AlreadyInitialized;
        }
        if outcome != InitOutcome::Ready {
            return outcome;
        }
        font.texture = self.alloc_texture_id();
        let old = std::mem::replace(&mut self.font, font);
        self.font.cursor_x = old.cursor_x;
        self.font.cursor_y = old.cursor_y;
        self.font.text_color = old.text_color;
        self.font.font_size = old.font_size;
        self.font.descent = old.descent;
        for i in self.font.glyphs_packed..96 {
            self.font.glyphs[i] = old.glyphs[i];
            self.font.advances[i] = old.advances[i];
        }
        self.white_pixel_texture = self.alloc_texture_id();
        self.projection = [0.0; 16];
        self.initialized = true;
        InitOutcome::Ready
    }

    fn alloc_texture_id(&mut self) -> u32 {
        let id = self.next_texture_id;
        self.next_texture_id += 1;
        id
    }

    /// `shutdown`: clears the current texture and unregisters even
    /// when never initialised; otherwise destroys the FBO and zeroes
    /// the program/buffer/texture ids. Queued commands, the batch,
    /// font glyphs and blend state survive, as in the original.
    pub fn shutdown(&mut self) {
        self.set_current_texture(0);
        self.unregister();
        if !self.initialized {
            return;
        }
        self.destroy_fbo();
        self.white_pixel_texture = 0;
        self.font.texture = 0;
        self.projection = [0.0; 16];
        self.initialized = false;
    }

    /// `invalidateTexture`: every registered instance whose current
    /// texture is `id` forgets it, so the next flush rebinds.
    pub fn invalidate_texture(id: u32) {
        let registry = instances().lock().expect("registry lock");
        for (_, current) in registry.iter() {
            let mut current = current.lock().expect("texture lock");
            if *current == id {
                *current = 0;
            }
        }
    }

    /// `setOrtho`: column-major ortho matrix uploaded as
    /// `uProjection`. Degenerate ranges divide by zero, as in C++.
    /// Before `init` (or after `shutdown`) there is no program to
    /// upload to and the call is lost, as in the original.
    pub fn set_ortho(&mut self, left: f32, right: f32, bottom: f32, top: f32) {
        if !self.initialized {
            return;
        }
        let mut m = [0.0f32; 16];
        m[0] = 2.0 / (right - left);
        m[5] = 2.0 / (top - bottom);
        m[10] = -1.0;
        m[12] = -(right + left) / (right - left);
        m[13] = -(top + bottom) / (top - bottom);
        m[15] = 1.0;
        self.projection = m;
    }

    fn push_command(&mut self, texture_id: u32, is_quad_batch: bool, vertices: Vec<Vertex>) {
        self.command_list.push(DrawCommand {
            state: DrawState {
                texture_id,
                blend_src: self.active_blend_src,
                blend_dst: self.active_blend_dst,
            },
            vertices,
            is_quad_batch,
        });
    }

    fn quad(&mut self, texture_id: u32, corners: [Vertex; 4]) {
        self.push_command(texture_id, true, corners.to_vec());
    }

    /// `drawTexturedQuad` (full-texture UVs by default in C++).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_textured_quad(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        texture_id: u32,
        color: GlColor,
        u0: f32,
        v0: f32,
        u1: f32,
        v1: f32,
    ) {
        self.quad(
            texture_id,
            [
                Vertex::new(x, y, u0, v0, color),
                Vertex::new(x + w, y, u1, v0, color),
                Vertex::new(x + w, y + h, u1, v1, color),
                Vertex::new(x, y + h, u0, v1, color),
            ],
        );
    }

    /// `drawColoredQuad`: a quad over the white pixel texture (id 0
    /// before `init`, as in the original).
    pub fn draw_colored_quad(&mut self, x: f32, y: f32, w: f32, h: f32, color: GlColor) {
        let texture = self.white_pixel_texture;
        self.quad(
            texture,
            [
                Vertex::colored(x, y, color),
                Vertex::colored(x + w, y, color),
                Vertex::colored(x + w, y + h, color),
                Vertex::colored(x, y + h, color),
            ],
        );
    }

    /// `drawThickLineSegment`: a quad widened along the segment
    /// normal; segments shorter than 1e-6 draw nothing.
    fn draw_thick_line_segment(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: GlColor,
    ) {
        let dx = x2 - x1;
        let dy = y2 - y1;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-6 {
            return;
        }
        let nx = (-dy / len) * (width * 0.5);
        let ny = (dx / len) * (width * 0.5);
        let texture = self.white_pixel_texture;
        self.quad(
            texture,
            [
                Vertex::colored(x1 + nx, y1 + ny, color),
                Vertex::colored(x1 - nx, y1 - ny, color),
                Vertex::colored(x2 - nx, y2 - ny, color),
                Vertex::colored(x2 + nx, y2 + ny, color),
            ],
        );
    }

    /// `drawRect`: four thick segments (top, right, bottom, left).
    pub fn draw_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: GlColor, line_width: f32) {
        self.draw_thick_line_segment(x, y, x + w, y, line_width, color);
        self.draw_thick_line_segment(x + w, y, x + w, y + h, line_width, color);
        self.draw_thick_line_segment(x + w, y + h, x, y + h, line_width, color);
        self.draw_thick_line_segment(x, y + h, x, y, line_width, color);
    }

    fn rounded_rect_perimeter(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Vec<[f32; 2]> {
        const SEGMENTS: i32 = 8;
        let corners = [
            [x + radius, y + radius],
            [x + w - radius, y + radius],
            [x + w - radius, y + h - radius],
            [x + radius, y + h - radius],
        ];
        let pi = std::f32::consts::PI;
        let start_angle = [pi, 1.5 * pi, 0.0, 0.5 * pi];
        let mut perimeter = Vec::with_capacity(36);
        for c in 0..4 {
            for s in 0..=SEGMENTS {
                let angle = start_angle[c] + (s as f32 / SEGMENTS as f32) * (pi * 0.5);
                perimeter.push([
                    corners[c][0] + angle.cos() * radius,
                    corners[c][1] + angle.sin() * radius,
                ]);
            }
        }
        perimeter
    }

    /// `drawRoundedRect`: a 36-point perimeter fanned from the centre
    /// as triangle soup (one non-quad command, 108 vertices).
    pub fn draw_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: GlColor,
    ) {
        let center = Vertex::colored(x + w * 0.5, y + h * 0.5, fill);
        let perimeter = Self::rounded_rect_perimeter(x, y, w, h, radius);
        let mut vertices = Vec::with_capacity(perimeter.len() * 3);
        for i in 0..perimeter.len() {
            let next = (i + 1) % perimeter.len();
            vertices.push(center);
            vertices.push(Vertex::colored(perimeter[i][0], perimeter[i][1], fill));
            vertices.push(Vertex::colored(
                perimeter[next][0],
                perimeter[next][1],
                fill,
            ));
        }
        let texture = self.white_pixel_texture;
        self.push_command(texture, false, vertices);
    }

    /// `drawRoundedRectOutline`: thick segments around the same
    /// 36-point perimeter.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_rounded_rect_outline(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: GlColor,
        line_width: f32,
    ) {
        let perimeter = Self::rounded_rect_perimeter(x, y, w, h, radius);
        for i in 0..perimeter.len() {
            let next = (i + 1) % perimeter.len();
            self.draw_thick_line_segment(
                perimeter[i][0],
                perimeter[i][1],
                perimeter[next][0],
                perimeter[next][1],
                line_width,
                color,
            );
        }
    }

    /// `drawLine`.
    pub fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: GlColor, width: f32) {
        self.draw_thick_line_segment(x1, y1, x2, y2, width, color);
    }

    /// `drawLines`: one thick segment per `[x1, y1, x2, y2]` pair.
    pub fn draw_lines(&mut self, pairs: &[[f32; 4]], color: GlColor, width: f32) {
        for &[x1, y1, x2, y2] in pairs {
            self.draw_thick_line_segment(x1, y1, x2, y2, width, color);
        }
    }

    /// `drawStippledLines`: each segment is cut into `factor`-long
    /// pieces, piece `bit` drawn when `pattern` has bit `bit & 15`
    /// set (defaults in C++: factor 2, pattern 0xAAAA). A
    /// non-positive factor hangs the original; here it draws
    /// nothing.
    pub fn draw_stippled_lines(
        &mut self,
        pairs: &[[f32; 4]],
        color: GlColor,
        width: f32,
        factor: i32,
        pattern: u16,
    ) {
        if factor <= 0 {
            return;
        }
        for &[x1, y1, x2, y2] in pairs {
            let dx = x2 - x1;
            let dy = y2 - y1;
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-6 {
                continue;
            }
            let (dir_x, dir_y) = (dx / len, dy / len);
            let step = factor as f32;
            let mut bit = 0usize;
            let mut pos = 0.0f32;
            while pos < len {
                let seg_end = (pos + step).min(len);
                if pattern & (1u16 << (bit & 15)) != 0 {
                    self.draw_thick_line_segment(
                        x1 + dir_x * pos,
                        y1 + dir_y * pos,
                        x1 + dir_x * seg_end,
                        y1 + dir_y * seg_end,
                        width,
                        color,
                    );
                }
                pos = seg_end;
                bit += 1;
            }
        }
    }

    fn draw_fan(&mut self, points: &[[f32; 2]], color: GlColor) {
        if points.len() < 3 {
            return;
        }
        let mut vertices = Vec::with_capacity((points.len() - 2) * 3);
        for i in 1..points.len() - 1 {
            vertices.push(Vertex::colored(points[0][0], points[0][1], color));
            vertices.push(Vertex::colored(points[i][0], points[i][1], color));
            vertices.push(Vertex::colored(points[i + 1][0], points[i + 1][1], color));
        }
        let texture = self.white_pixel_texture;
        self.push_command(texture, false, vertices);
    }

    /// `drawPolygon`: fan triangulation from vertex 0.
    pub fn draw_polygon(&mut self, points: &[[f32; 2]], color: GlColor) {
        self.draw_fan(points, color);
    }

    /// `drawTriangleFan`: identical to `drawPolygon` in the original.
    pub fn draw_triangle_fan(&mut self, points: &[[f32; 2]], color: GlColor) {
        self.draw_fan(points, color);
    }

    /// `drawText`: sets the text colour, moves the raster cursor and
    /// queues one quad per byte in 32..=127 (the original iterates
    /// signed `char`, so non-ASCII bytes are skipped with no advance).
    pub fn draw_text(&mut self, x: f32, y: f32, text: &str, color: GlColor) {
        self.font.text_color = color;
        self.set_raster_pos(x, y);
        for byte in text.bytes() {
            self.draw_bitmap_char(byte);
        }
    }

    /// `getCharWidth`: 0 outside 32..=127.
    pub fn char_width(&self, c: u8) -> f32 {
        if !(32..=127).contains(&c) {
            return 0.0;
        }
        self.font.advances[(c - 32) as usize]
    }

    /// `getLineHeight`.
    pub fn line_height(&self) -> f32 {
        self.font.line_height
    }

    /// `getAscent`.
    pub fn ascent(&self) -> f32 {
        self.font.ascent
    }

    /// `setRasterPos`.
    pub fn set_raster_pos(&mut self, x: f32, y: f32) {
        self.font.cursor_x = x;
        self.font.cursor_y = y;
    }

    /// `drawBitmapChar`: one glyph quad at cursor + offset, then the
    /// cursor advances. Bytes outside 32..=127 draw nothing and do
    /// not advance.
    pub fn draw_bitmap_char(&mut self, c: u8) {
        if !(32..=127).contains(&c) {
            return;
        }
        let glyph = self.font.glyphs[(c - 32) as usize];
        let qx = self.font.cursor_x + glyph.xoff;
        let qy = self.font.cursor_y + glyph.yoff;
        let color = self.font.text_color;
        let texture = self.font.texture;
        self.quad(
            texture,
            [
                Vertex::new(qx, qy, glyph.u0, glyph.v0, color),
                Vertex::new(qx + glyph.w, qy, glyph.u1, glyph.v0, color),
                Vertex::new(qx + glyph.w, qy + glyph.h, glyph.u1, glyph.v1, color),
                Vertex::new(qx, qy + glyph.h, glyph.u0, glyph.v1, color),
            ],
        );
        self.font.cursor_x += glyph.advance;
    }

    /// `setColor` (the text colour).
    pub fn set_color(&mut self, color: GlColor) {
        self.font.text_color = color;
    }

    /// `setBlendMode`: captured into every command queued afterwards.
    pub fn set_blend_mode(&mut self, src: u32, dst: u32) {
        self.active_blend_src = src;
        self.active_blend_dst = dst;
    }

    /// `resetBlendMode`: back to 0/0, which `flushCommands` reads as
    /// the default `GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA`.
    pub fn reset_blend_mode(&mut self) {
        self.active_blend_src = 0;
        self.active_blend_dst = 0;
    }

    /// `mergeCommands`: adjacent commands with equal state and batch
    /// kind fold into the first.
    fn merge_commands(&mut self) {
        if self.command_list.len() <= 1 {
            return;
        }
        let mut write = 0usize;
        for read in 1..self.command_list.len() {
            if self.command_list[write].state == self.command_list[read].state
                && self.command_list[write].is_quad_batch == self.command_list[read].is_quad_batch
            {
                let mut vertices = std::mem::take(&mut self.command_list[read].vertices);
                self.command_list[write].vertices.append(&mut vertices);
            } else {
                write += 1;
                if write != read {
                    self.command_list[write] = self.command_list[read].clone();
                }
            }
        }
        self.command_list.truncate(write + 1);
    }

    /// `flushBatch`: submits the accumulated batch, or drops it when
    /// it exceeds the stream capacities. Uninitialised (or empty)
    /// batches are left in place — the original returns without
    /// clearing, so a later flush draws the stale batch.
    fn flush_batch(&mut self, outcome: &mut FlushOutcome) {
        if self.batch.is_empty() || !self.initialized {
            return;
        }
        let vertex_count = self.batch.len();
        let index_count = self.index_batch.len();
        if vertex_count > STREAM_VBO_CAPACITY || index_count > STREAM_EBO_CAPACITY {
            self.batch.clear();
            self.index_batch.clear();
            return;
        }
        if self.vbo_offset + vertex_count > STREAM_VBO_CAPACITY
            || self.ebo_offset + index_count > STREAM_EBO_CAPACITY
        {
            self.vbo_offset = 0;
            self.ebo_offset = 0;
        }
        if self.next_map_failure.take().is_some() {
            // glMapBufferRange returned null: the batch is dropped
            // and the offsets stay (already wrapped above, if the
            // wrap orphaned the buffers first). An index-buffer
            // failure has already written the vertices, which the
            // next draw overwrites at the same offset.
            self.batch.clear();
            self.index_batch.clear();
            return;
        }
        outcome.draw_calls.push(DrawCall {
            texture_id: self.current_texture(),
            blend_src: self.applied_blend.0,
            blend_dst: self.applied_blend.1,
            vertices: std::mem::take(&mut self.batch),
            indices: std::mem::take(&mut self.index_batch),
            base_vertex: self.vbo_offset,
            index_offset: self.ebo_offset,
        });
        self.vbo_offset += vertex_count;
        self.ebo_offset += index_count;
    }

    /// `flush` / `flushCommands`: merge, then walk the commands,
    /// flushing the batch on texture/blend changes and slicing each
    /// command's vertices into whatever stream capacity remains
    /// (rounded down to whole quads/triangles). Blend state is
    /// tracked from 0/0 each flush, so a first command with the
    /// default blend makes no `glBlendFunc` call; a trailing custom
    /// blend is reset to the default at the end.
    pub fn flush(&mut self) -> FlushOutcome {
        self.merge_commands();
        let mut outcome = FlushOutcome::default();
        let (mut current_blend_src, mut current_blend_dst) = (0u32, 0u32);
        let commands = std::mem::take(&mut self.command_list);
        for command in &commands {
            let texture_changed = self.current_texture() != command.state.texture_id;
            let blend_changed = command.state.blend_src != current_blend_src
                || command.state.blend_dst != current_blend_dst;
            if (texture_changed || blend_changed) && !self.batch.is_empty() {
                self.flush_batch(&mut outcome);
            }
            if blend_changed {
                current_blend_src = command.state.blend_src;
                current_blend_dst = command.state.blend_dst;
                self.applied_blend = if current_blend_src != 0 {
                    (current_blend_src, current_blend_dst)
                } else {
                    (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)
                };
                outcome.blend_calls.push(self.applied_blend);
            }
            self.set_current_texture(command.state.texture_id);

            let vert_step = if command.is_quad_batch { 4 } else { 3 };
            let verts = &command.vertices;
            let mut i = 0usize;
            while i < verts.len() {
                let remaining = verts.len() - i;
                let batch_free = STREAM_VBO_CAPACITY - self.batch.len();
                let mut can_take = (batch_free / vert_step) * vert_step;
                if can_take == 0 {
                    self.flush_batch(&mut outcome);
                    can_take = (STREAM_VBO_CAPACITY / vert_step) * vert_step;
                }
                let take = remaining.min(can_take);
                let base = self.batch.len() as u32;
                self.batch.extend_from_slice(&verts[i..i + take]);
                if command.is_quad_batch {
                    for q in (0..take).step_by(4) {
                        let b = base + q as u32;
                        self.index_batch
                            .extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
                    }
                } else {
                    self.index_batch.extend((0..take as u32).map(|j| base + j));
                }
                i += take;
            }
        }
        self.flush_batch(&mut outcome);
        if current_blend_src != 0 {
            self.applied_blend = (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            outcome.blend_calls.push(self.applied_blend);
        }
        outcome
    }

    /// Make the next `flushBatch` that reaches the buffer mapping
    /// fail as if `glMapBufferRange` returned null for that buffer:
    /// the batch is dropped, no draw is submitted, offsets are not
    /// advanced. Empty, uninitialised and oversize batches never
    /// reach the mapping and do not consume the failure.
    pub fn fail_next_flush_map(&mut self, failure: MapFailure) {
        self.next_map_failure = Some(failure);
    }

    /// `ensureFBO` with a complete framebuffer. Non-positive sizes
    /// make the texture (and so the framebuffer) incomplete in GL,
    /// exactly like an explicit incomplete result.
    pub fn ensure_fbo(&mut self, w: i32, h: i32) {
        self.ensure_fbo_with(w, h, w > 0 && h > 0);
    }

    /// `ensureFBO`: same-size is a no-op; otherwise destroy and
    /// recreate. An incomplete framebuffer zeroes fbo/texture but
    /// still records the size (so the next same-size call retries,
    /// since the fbo is 0).
    pub fn ensure_fbo_with(&mut self, w: i32, h: i32, complete: bool) {
        if self.fbo_data.fbo != 0 && self.fbo_data.width == w && self.fbo_data.height == h {
            return;
        }
        self.destroy_fbo();
        self.fbo_data.fbo = self.alloc_texture_id();
        self.fbo_data.texture = self.alloc_texture_id();
        if !complete {
            self.fbo_data.fbo = 0;
            self.fbo_data.texture = 0;
        }
        self.fbo_data.width = w;
        self.fbo_data.height = h;
    }

    /// `destroyFBO`.
    pub fn destroy_fbo(&mut self) {
        self.fbo_data = FboData::default();
        self.fbo_bound = false;
    }

    /// `beginFBO` / `endFBO`: bind/unbind, only when an FBO exists.
    pub fn begin_fbo(&mut self) {
        if self.fbo_data.fbo != 0 {
            self.fbo_bound = true;
        }
    }

    pub fn end_fbo(&mut self) {
        if self.fbo_data.fbo != 0 {
            self.fbo_bound = false;
        }
    }

    /// `hasFBO`.
    pub fn has_fbo(&self) -> bool {
        self.fbo_data.fbo != 0
    }

    pub fn fbo_data(&self) -> FboData {
        self.fbo_data
    }

    pub fn fbo_bound(&self) -> bool {
        self.fbo_bound
    }

    /// `blitFBO`: clear to transparent black, reset the blend
    /// function, draw the FBO texture flipped vertically (v 1 -> 0)
    /// and flush. `None` without an FBO. The quad still captures the
    /// active blend mode, as in the original.
    pub fn blit_fbo(&mut self, w: f32, h: f32) -> Option<FlushOutcome> {
        if self.fbo_data.fbo == 0 {
            return None;
        }
        self.applied_blend = (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        let texture = self.fbo_data.texture;
        self.draw_textured_quad(0.0, 0.0, w, h, texture, GlColor::WHITE, 0.0, 1.0, 1.0, 0.0);
        let mut outcome = self.flush();
        outcome
            .blend_calls
            .insert(0, (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA));
        outcome.cleared = true;
        outcome.blend_enabled = true;
        Some(outcome)
    }
}

impl Drop for GlRenderer {
    /// The original has no destructor and leaves a dangling pointer
    /// in `s_instances`; unregistering is the safe equivalent.
    fn drop(&mut self) {
        self.unregister();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> GlRenderer {
        let mut renderer = GlRenderer::new();
        assert_eq!(renderer.init(), InitOutcome::Ready);
        renderer
    }

    #[test]
    fn init_shutdown_and_registry() {
        let mut renderer = GlRenderer::new();
        // Coloured quads before init capture texture 0.
        renderer.draw_colored_quad(0.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        assert_eq!(renderer.command_list()[0].state.texture_id, 0);
        assert_eq!(renderer.init(), InitOutcome::Ready);
        assert_eq!(renderer.font().texture, 1);
        assert_eq!(renderer.white_pixel_texture(), 2);
        assert_eq!(renderer.init(), InitOutcome::AlreadyInitialized);

        renderer.draw_textured_quad(0.0, 0.0, 1.0, 1.0, 77, GlColor::WHITE, 0.0, 0.0, 1.0, 1.0);
        let outcome = renderer.flush();
        assert_eq!(outcome.draw_calls.len(), 2);
        assert_eq!(renderer.current_texture(), 77);
        GlRenderer::invalidate_texture(77);
        assert_eq!(renderer.current_texture(), 0);
        GlRenderer::invalidate_texture(1234);
        assert_eq!(renderer.current_texture(), 0);

        // Shutdown keeps queued commands and glyphs, zeroes ids.
        renderer.draw_colored_quad(0.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        renderer.shutdown();
        assert!(!renderer.is_initialized());
        assert_eq!(renderer.white_pixel_texture(), 0);
        assert_eq!(renderer.font().texture, 0);
        assert!(renderer.font().loaded);
        assert_eq!(renderer.command_list().len(), 1);
        // Unregistered: invalidate no longer reaches it.
        renderer.set_current_texture(55);
        GlRenderer::invalidate_texture(55);
        assert_eq!(renderer.current_texture(), 55);

        // Failed init still registers, stays uninitialised.
        let mut failed = GlRenderer::new();
        assert_eq!(
            failed.init_with(InitOutcome::LoaderFailed, fallback_font()),
            InitOutcome::LoaderFailed
        );
        assert!(!failed.is_initialized());
        assert_eq!(
            InitOutcome::LoaderFailed.log_message(),
            Some("GLRenderer::init — gladLoadGLLoader failed")
        );
        failed.shutdown();
    }

    #[test]
    fn primitives_generate_original_vertices() {
        let mut r = ready();
        let red = GlColor::new(255, 0, 0, 128);
        r.draw_colored_quad(10.0, 20.0, 32.0, 16.0, red);
        let cmd = &r.command_list()[0];
        assert!(cmd.is_quad_batch);
        assert_eq!(cmd.state.texture_id, r.white_pixel_texture());
        assert_eq!(
            cmd.vertices.iter().map(|v| [v.x, v.y]).collect::<Vec<_>>(),
            vec![[10.0, 20.0], [42.0, 20.0], [42.0, 36.0], [10.0, 36.0]]
        );
        assert!(cmd.vertices.iter().all(|v| v.color == red && v.u == 0.0));

        // Thick line: normal widening, degenerate segment skipped.
        r.draw_line(0.0, 0.0, 10.0, 0.0, red, 2.0);
        let line = &r.command_list()[1];
        assert_eq!(
            line.vertices.iter().map(|v| [v.x, v.y]).collect::<Vec<_>>(),
            vec![[0.0, 1.0], [0.0, -1.0], [10.0, -1.0], [10.0, 1.0]]
        );
        r.draw_line(5.0, 5.0, 5.0, 5.0, red, 2.0);
        assert_eq!(r.command_list().len(), 2);

        // Rect = 4 segments, rounded rect = 108-vertex fan,
        // outline = 36 segments.
        r.draw_rect(0.0, 0.0, 10.0, 10.0, red, 1.0);
        assert_eq!(r.command_list().len(), 6);
        r.draw_rounded_rect(0.0, 0.0, 20.0, 20.0, 4.0, red);
        let rounded = r.command_list().last().unwrap();
        assert!(!rounded.is_quad_batch);
        assert_eq!(rounded.vertices.len(), 108);
        assert_eq!([rounded.vertices[0].x, rounded.vertices[0].y], [10.0, 10.0]);
        // First perimeter point: corner (4,4) at angle pi.
        assert!(rounded.vertices[1].x.abs() < 1e-5);
        assert!((rounded.vertices[1].y - 4.0).abs() < 1e-5);
        r.draw_rounded_rect_outline(0.0, 0.0, 20.0, 20.0, 4.0, red, 1.0);
        assert_eq!(r.command_list().len(), 6 + 1 + 36);

        // Polygon and triangle fan are the same fan; <3 points skip.
        r.draw_polygon(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]], red);
        r.draw_triangle_fan(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]], red);
        let n = r.command_list().len();
        assert_eq!(
            r.command_list()[n - 1].vertices,
            r.command_list()[n - 2].vertices
        );
        assert_eq!(r.command_list()[n - 1].vertices.len(), 6);
        r.draw_polygon(&[[0.0, 0.0], [1.0, 1.0]], red);
        assert_eq!(r.command_list().len(), n);
    }

    #[test]
    fn stippled_lines_dash_by_pattern_bits() {
        let mut r = ready();
        // Length 10, factor 2, pattern 0xAAAA: pieces 1,3 (bits 1,3
        // set) drawn, 0,2,4 skipped.
        r.draw_stippled_lines(&[[0.0, 0.0, 10.0, 0.0]], GlColor::WHITE, 1.0, 2, 0xAAAA);
        assert_eq!(r.command_list().len(), 2);
        let xs: Vec<f32> = r
            .command_list()
            .iter()
            .map(|cmd| cmd.vertices[0].x)
            .collect();
        assert_eq!(xs, vec![2.0, 6.0]);
        // Pattern wraps at bit 16; factor <= 0 draws nothing here.
        r.draw_stippled_lines(&[[0.0, 0.0, 10.0, 0.0]], GlColor::WHITE, 1.0, 0, 0xFFFF);
        assert_eq!(r.command_list().len(), 2);
    }

    #[test]
    fn text_uses_fallback_atlas_and_skips_non_ascii() {
        let mut r = ready();
        assert_eq!(r.line_height(), 16.0);
        assert_eq!(r.ascent(), 12.0);
        assert_eq!(r.char_width(b'A'), 10.0);
        assert_eq!(r.char_width(127), 10.0);
        assert_eq!(r.char_width(31), 0.0);
        assert_eq!(r.char_width(128), 0.0);

        // 'A' is glyph 33: col 1, row 2 in the 16x6 grid.
        r.draw_text(100.0, 50.0, "AéB", GlColor::new(1, 2, 3, 4));
        assert_eq!(r.command_list().len(), 2);
        let a = &r.command_list()[0];
        assert_eq!(a.state.texture_id, r.font().texture);
        assert_eq!([a.vertices[0].x, a.vertices[0].y], [100.0, 38.0]);
        assert_eq!([a.vertices[2].x, a.vertices[2].y], [110.0, 54.0]);
        assert_eq!(a.vertices[0].u, 10.0 / 160.0);
        assert_eq!(a.vertices[0].v, 32.0 / 96.0);
        assert_eq!(a.vertices[0].color, GlColor::new(1, 2, 3, 4));
        // The é bytes were skipped without advancing: B follows A.
        assert_eq!(r.command_list()[1].vertices[0].x, 110.0);
    }

    #[test]
    fn ttf_packing_wraps_and_stops_like_the_original() {
        let mut inputs = [TtfGlyphInput {
            x0: 0,
            y0: -10,
            x1: 100,
            y1: 2,
            advance: 7.5,
        }; 96];
        inputs[0].advance = 3.25;
        let font = pack_ttf_glyphs(&inputs, 11.0, 15.0);
        assert_eq!((font.tex_w, font.tex_h), (512, 512));
        assert_eq!(font.ascent, 11.0);
        assert_eq!(font.advances[0], 3.25);
        // 100-wide glyphs: pen 1,102,203,304,405 then wrap
        // (506 + 100 + 1 >= 512) to a new row at y = 1 + 13 + 1.
        assert_eq!(font.glyphs[4].u0, 405.0 / 512.0);
        assert_eq!(font.glyphs[5].u0, 1.0 / 512.0);
        assert_eq!(font.glyphs[5].v0, 15.0 / 512.0);
        assert_eq!(font.glyphs[5].yoff, -10.0);
        // Rows of 5: 96 glyphs need 20 rows * 14 = 280 < 512, all fit.
        assert_eq!(font.advances[95], 7.5);

        // Tall glyphs exhaust the atlas: later glyphs stay zero.
        let tall = [TtfGlyphInput {
            x0: 0,
            y0: 0,
            x1: 500,
            y1: 200,
            advance: 9.0,
        }; 96];
        let font = pack_ttf_glyphs(&tall, 0.0, 0.0);
        assert_eq!(font.advances[0], 9.0);
        assert_eq!(font.advances[1], 9.0);
        assert_eq!(font.advances[2], 0.0);
        assert_eq!(font.glyphs[2], GlyphInfo::default());

        assert_eq!(ttf_font_metrics(100, -20, 10, 0.1), (10.0, 13.0));
        assert_eq!(
            font_path(true, FontPlatform::Linux),
            "data/fonts/DejaVuSans.ttf"
        );
        assert_eq!(
            font_path(false, FontPlatform::Windows),
            "C:\\Windows\\Fonts\\segoeui.ttf"
        );
        assert_eq!(
            expand_atlas_alpha(&[0, 128]),
            vec![255, 255, 255, 0, 255, 255, 255, 128]
        );
    }

    #[test]
    fn flush_merges_batches_and_tracks_blend() {
        let mut r = ready();
        // Two coloured quads merge; a textured quad splits; the
        // light-drawer blend splits again and resets afterwards.
        r.draw_colored_quad(0.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        r.draw_colored_quad(2.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        r.draw_textured_quad(0.0, 0.0, 1.0, 1.0, 42, GlColor::WHITE, 0.0, 0.0, 1.0, 1.0);
        r.set_blend_mode(GL_DST_COLOR, GL_ONE_MINUS_SRC_ALPHA);
        r.draw_textured_quad(0.0, 0.0, 1.0, 1.0, 42, GlColor::WHITE, 0.0, 0.0, 1.0, 1.0);
        r.reset_blend_mode();
        let outcome = r.flush();
        assert_eq!(outcome.draw_calls.len(), 3);
        assert_eq!(outcome.draw_calls[0].vertices.len(), 8);
        assert_eq!(
            outcome.draw_calls[0].indices,
            vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]
        );
        assert_eq!(outcome.draw_calls[1].texture_id, 42);
        assert_eq!(outcome.draw_calls[2].blend_src, GL_DST_COLOR);
        assert_eq!(
            outcome.blend_calls,
            vec![
                (GL_DST_COLOR, GL_ONE_MINUS_SRC_ALPHA),
                (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)
            ]
        );
        assert!(r.command_list().is_empty());
        // Offsets advanced across the flush.
        assert_eq!(outcome.draw_calls[1].base_vertex, 8);
        assert_eq!(outcome.draw_calls[2].index_offset, 18);

        // Empty flush: no calls, no blend traffic.
        assert_eq!(r.flush(), FlushOutcome::default());
    }

    #[test]
    fn flush_slices_at_stream_capacity_and_wraps_offsets() {
        let mut r = ready();
        // 20k quads = 80k vertices > 64k capacity: sliced into a
        // full batch (16k quads) and the remainder.
        for i in 0..20_000 {
            r.draw_colored_quad(i as f32, 0.0, 1.0, 1.0, GlColor::WHITE);
        }
        let outcome = r.flush();
        assert_eq!(outcome.draw_calls.len(), 2);
        assert_eq!(outcome.draw_calls[0].vertices.len(), STREAM_VBO_CAPACITY);
        assert_eq!(outcome.draw_calls[0].indices.len(), STREAM_EBO_CAPACITY);
        assert_eq!(
            outcome.draw_calls[1].vertices.len(),
            80_000 - STREAM_VBO_CAPACITY
        );
        // Second slice wrapped the offsets back to 0.
        assert_eq!(outcome.draw_calls[1].base_vertex, 0);
        assert_eq!(outcome.draw_calls[1].index_offset, 0);
    }

    #[test]
    fn uninitialised_flush_keeps_stale_batch() {
        let mut r = GlRenderer::new();
        r.draw_colored_quad(0.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        let outcome = r.flush();
        assert!(outcome.draw_calls.is_empty());
        assert!(r.command_list().is_empty());
        // The batch was built but not cleared; after init the next
        // flush submits it first (texture change flushes it under
        // its original texture 0), then the new command.
        r.init();
        r.draw_colored_quad(2.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        let outcome = r.flush();
        assert_eq!(outcome.draw_calls.len(), 2);
        assert_eq!(outcome.draw_calls[0].texture_id, 0);
        assert_eq!(outcome.draw_calls[0].vertices.len(), 4);
        assert_eq!(outcome.draw_calls[1].texture_id, r.white_pixel_texture());
        assert_eq!(outcome.draw_calls[1].vertices.len(), 4);
    }

    #[test]
    fn ortho_fbo_and_blit() {
        let mut r = ready();
        r.set_ortho(0.0, 800.0, 600.0, 0.0);
        let m = r.projection();
        assert_eq!(m[0], 2.0 / 800.0);
        assert_eq!(m[5], 2.0 / -600.0);
        assert_eq!(m[10], -1.0);
        assert_eq!(m[12], -1.0);
        assert_eq!(m[13], 1.0);
        assert_eq!(m[15], 1.0);

        assert!(!r.has_fbo());
        assert_eq!(r.blit_fbo(800.0, 600.0), None);
        r.ensure_fbo(800, 600);
        assert!(r.has_fbo());
        let fbo = r.fbo_data();
        r.ensure_fbo(800, 600);
        assert_eq!(r.fbo_data(), fbo);
        r.begin_fbo();
        assert!(r.fbo_bound());
        r.end_fbo();
        assert!(!r.fbo_bound());

        let outcome = r.blit_fbo(800.0, 600.0).expect("fbo blit");
        assert_eq!(outcome.draw_calls.len(), 1);
        assert_eq!(outcome.draw_calls[0].texture_id, fbo.texture);
        // Flipped V: first vertex samples v=1, third v=0.
        assert_eq!(outcome.draw_calls[0].vertices[0].v, 1.0);
        assert_eq!(outcome.draw_calls[0].vertices[2].v, 0.0);
        assert_eq!(
            outcome.blend_calls[0],
            (GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)
        );

        // Incomplete FBO: ids zeroed, size kept, retry on same size.
        r.ensure_fbo_with(1024, 768, false);
        assert!(!r.has_fbo());
        assert_eq!((r.fbo_data().width, r.fbo_data().height), (1024, 768));
        r.ensure_fbo(1024, 768);
        assert!(r.has_fbo());
        r.destroy_fbo();
        assert_eq!(r.fbo_data(), FboData::default());
    }

    /// Minimal glyf TTF: ascent 1000, descent -250, lineGap 50
    /// (scale 14/1250), 'A' -> glyph 1 (box 100,-50,600,800,
    /// advance 700), 'B' -> glyph 2 (empty, advance 300),
    /// 'C' -> glyph 3 via idRangeOffset (box -100..100, advance
    /// from the hmtx tail). A platform-1 format-6 cmap mapping
    /// 'A' -> 2 precedes the platform-0 format-4 cmap stb picks.
    fn synthetic_ttf() -> Vec<u8> {
        fn u16s(values: &[u16]) -> Vec<u8> {
            values.iter().flat_map(|v| v.to_be_bytes()).collect()
        }
        fn i16s(values: &[i16]) -> Vec<u8> {
            values.iter().flat_map(|v| v.to_be_bytes()).collect()
        }
        // cmap: header + 2 records, format 6 at 20, format 4 at 32.
        let mut cmap = u16s(&[0, 2, 1, 0]);
        cmap.extend_from_slice(&20u32.to_be_bytes());
        cmap.extend_from_slice(&u16s(&[0, 3]));
        cmap.extend_from_slice(&32u32.to_be_bytes());
        cmap.extend_from_slice(&u16s(&[6, 12, 0, 65, 1, 2]));
        // Format 4, 3 segments: A-B by delta, C by range offset,
        // 0xFFFF terminator.
        let mut format4 = u16s(&[4, 40, 0, 6, 4, 1, 2]);
        format4.extend_from_slice(&u16s(&[66, 67, 0xFFFF, 0]));
        format4.extend_from_slice(&u16s(&[65, 67, 0xFFFF]));
        format4.extend_from_slice(&i16s(&[-64, 0, 1]));
        format4.extend_from_slice(&u16s(&[0, 4, 0, 3]));
        cmap.extend_from_slice(&format4);

        let mut head = vec![0u8; 54];
        head[50..52].copy_from_slice(&0i16.to_be_bytes()); // short loca
        let mut hhea = vec![0u8; 36];
        hhea[4..6].copy_from_slice(&1000i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-250i16).to_be_bytes());
        hhea[8..10].copy_from_slice(&50i16.to_be_bytes());
        hhea[34..36].copy_from_slice(&3u16.to_be_bytes());
        let hmtx = u16s(&[500, 0, 700, 0, 300, 0]);
        let loca = u16s(&[0, 5, 10, 10, 15]);
        let mut glyf = i16s(&[1, 0, 0, 500, 700]);
        glyf.extend_from_slice(&i16s(&[1, 100, -50, 600, 800]));
        glyf.extend_from_slice(&i16s(&[1, -100, -100, 100, 100]));
        let mut maxp = vec![0u8; 6];
        maxp[4..6].copy_from_slice(&4u16.to_be_bytes());

        let tables: [(&[u8; 4], Vec<u8>); 7] = [
            (b"cmap", cmap),
            (b"head", head),
            (b"hhea", hhea),
            (b"hmtx", hmtx),
            (b"loca", loca),
            (b"glyf", glyf),
            (b"maxp", maxp),
        ];
        let mut font = Vec::new();
        font.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        font.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        font.extend_from_slice(&[0; 6]);
        let mut offset = 12 + tables.len() * 16;
        for (tag, bytes) in &tables {
            font.extend_from_slice(*tag);
            font.extend_from_slice(&[0; 4]);
            font.extend_from_slice(&(offset as u32).to_be_bytes());
            font.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            offset += bytes.len();
        }
        for (_, bytes) in &tables {
            font.extend_from_slice(bytes);
        }
        font
    }

    #[test]
    fn ttf_metrics_follow_stb_truetype() {
        let bytes = synthetic_ttf();
        let font = font_atlas_from_ttf(&bytes).expect("synthetic ttf");
        assert_eq!((font.tex_w, font.tex_h), (512, 512));
        assert_eq!(font.texture_filter, GL_LINEAR);
        assert_eq!(font.glyphs_packed, 96);
        let scale = 14.0f32 / 1250.0;
        assert_eq!(font.ascent, 1000.0 * scale);
        assert_eq!(font.line_height, 1300.0 * scale);

        let a = font.glyphs[(b'A' - 32) as usize];
        assert_eq!(a.advance, 700.0 * scale);
        assert_eq!((a.xoff, a.yoff, a.w, a.h), (1.0, -9.0, 6.0, 10.0));
        // Empty glyph: zero box, real advance.
        let b = font.glyphs[(b'B' - 32) as usize];
        assert_eq!(b.advance, 300.0 * scale);
        assert_eq!((b.xoff, b.yoff, b.w, b.h), (0.0, 0.0, 0.0, 0.0));
        // idRangeOffset glyph, advance from the hmtx tail.
        let c = font.glyphs[(b'C' - 32) as usize];
        assert_eq!(c.advance, 300.0 * scale);
        assert_eq!((c.xoff, c.yoff, c.w, c.h), (-2.0, -2.0, 4.0, 4.0));
        // Unmapped codepoint reads glyph 0 (.notdef).
        assert_eq!(font.advances[(b'D' - 32) as usize], 500.0 * scale);

        // Source choice: a readable-but-invalid bundled font falls
        // back without trying the system font.
        let resolved = resolve_font_atlas(Some(b"OTTO...."), Some(&bytes));
        assert_eq!((resolved.tex_w, resolved.texture_filter), (160, GL_NEAREST));
        let resolved = resolve_font_atlas(None, Some(&bytes));
        assert_eq!(resolved.tex_w, 512);
        let resolved = resolve_font_atlas(None, None);
        assert_eq!(resolved.tex_w, 160);
        assert!(font_atlas_from_ttf(&bytes[..40]).is_none());
        assert!(font_atlas_from_ttf(b"ttcf").is_none());
    }

    #[test]
    fn reinit_ortho_map_failure_and_fbo_quirks() {
        // setOrtho before init is lost; the projection starts
        // zeroed and shutdown zeroes it again.
        let mut r = GlRenderer::new();
        r.set_ortho(0.0, 800.0, 600.0, 0.0);
        assert_eq!(r.projection(), [0.0; 16]);
        r.init();
        assert_eq!(r.projection(), [0.0; 16]);
        r.set_ortho(0.0, 800.0, 600.0, 0.0);
        assert_ne!(r.projection(), [0.0; 16]);

        // Re-init keeps cursor/text colour and glyphs past a full
        // TTF atlas (packed 2 of 96 here).
        r.draw_text(10.0, 20.0, "AB", GlColor::new(9, 8, 7, 6));
        let cursor = (r.font().cursor_x, r.font().cursor_y);
        r.shutdown();
        assert_eq!(r.projection(), [0.0; 16]);
        let tall = [TtfGlyphInput {
            x0: 0,
            y0: 0,
            x1: 500,
            y1: 200,
            advance: 9.0,
        }; 96];
        r.init_with(InitOutcome::Ready, pack_ttf_glyphs(&tall, 11.0, 15.0));
        assert_eq!((r.font().cursor_x, r.font().cursor_y), cursor);
        assert_eq!(r.font().text_color, GlColor::new(9, 8, 7, 6));
        assert_eq!(r.font().advances[0], 9.0);
        assert_eq!(r.font().advances[50], 10.0);

        // Map failure drops the batch without advancing offsets;
        // an empty flush does not consume it.
        let mut r = ready();
        r.draw_colored_quad(0.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        assert_eq!(r.flush().draw_calls[0].base_vertex, 0);
        r.fail_next_flush_map(MapFailure::IndexBuffer);
        assert!(r.flush().draw_calls.is_empty());
        r.draw_colored_quad(0.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        assert!(r.flush().draw_calls.is_empty());
        r.draw_colored_quad(0.0, 0.0, 1.0, 1.0, GlColor::WHITE);
        let outcome = r.flush();
        assert_eq!(outcome.draw_calls[0].base_vertex, 4);
        assert_eq!(outcome.draw_calls[0].index_offset, 6);
        assert!(!outcome.cleared && !outcome.blend_enabled);

        // Non-positive FBO sizes are incomplete but keep the size.
        r.ensure_fbo(0, 600);
        assert!(!r.has_fbo());
        assert_eq!((r.fbo_data().width, r.fbo_data().height), (0, 600));
        r.ensure_fbo(-5, 10);
        assert!(!r.has_fbo());
        r.ensure_fbo(800, 600);
        assert!(r.has_fbo());
        let outcome = r.blit_fbo(800.0, 600.0).expect("blit");
        assert!(outcome.cleared && outcome.blend_enabled);

        assert_eq!(std::mem::size_of::<Vertex>(), Vertex::STRIDE);
        assert_eq!(std::mem::size_of::<GlColor>(), 4);
    }

    #[test]
    fn shader_and_layout_constants() {
        assert!(VERTEX_SHADER.contains("layout(location=2) in vec4 aColor;"));
        assert!(FRAGMENT_SHADER.contains("uniform int uStipple;"));
        assert_eq!(Vertex::STRIDE, 20);
        assert!(!stipple_discards(0, 0.0, 0.0));
        assert!(stipple_discards(1, 0.0, 0.0));
        assert!(stipple_discards(1, 1.0, 0.0));
        assert!(!stipple_discards(1, 2.0, 0.0));
        assert!(!stipple_discards(1, 3.0, 0.0));
    }
}
