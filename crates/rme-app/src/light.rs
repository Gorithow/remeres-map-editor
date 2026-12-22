//! In-game light overlay (`LightDrawer` in `light_drawer.cpp`,
//! fed by `MapDrawer::AddLight`): every ground/item whose sprite
//! type carries a light flag contributes a coloured light; the
//! drawer rasterises one pixel per tile — the global light colour
//! (50, 50, 50 by default; `setGlobalLightColor` is never called
//! by the original, so it never changes) raised per channel to
//! the strongest light reaching that tile — and the original
//! blends that texture over the map with
//! `GL_DST_COLOR, GL_ONE_MINUS_SRC_ALPHA` at alpha 255, i.e. a
//! per-channel multiply that darkens everything away from lights
//! to about a fifth of its brightness.
//!
//! egui meshes have no multiply blending, so the overlay is drawn
//! through a glow paint callback ([`LightOverlay`]) running the
//! original's exact `glBlendFunc(GL_DST_COLOR,
//! GL_ONE_MINUS_SRC_ALPHA)` over a linear-filtered,
//! clamp-to-edge texture, like `LightDrawer::draw`. eframe's
//! default renderer is glow, so the callback always runs; if
//! shader setup ever fails, [`overlay_pixel`] folds the
//! multiplier into a single normal-alpha pixel as a fallback
//! (grey multipliers exact, coloured ones tinted).

/// `rme::MaxLightIntensity`: intensities are capped to this, and
/// no light reaches further than this many tiles.
pub const MAX_LIGHT_INTENSITY: u8 = 8;
/// `rme::MapGroundLayer`.
const MAP_GROUND_LAYER: i32 = 7;
/// `rme::MapMaxWidth` / `MapMaxHeight`.
const MAP_MAX: i32 = 65_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Light {
    x: i32,
    y: i32,
    color: u8,
    intensity: u8,
}

/// Port of `LightDrawer`: lights are collected for one frame
/// (`AddLight` per drawn tile, `clear` in `Release` after the
/// paint) and rasterised over the visible tile window.
#[derive(Debug, Clone)]
pub struct LightDrawer {
    lights: Vec<Light>,
    global: [u8; 3],
}

impl Default for LightDrawer {
    fn default() -> Self {
        Self::new()
    }
}

impl LightDrawer {
    pub fn new() -> Self {
        Self {
            lights: Vec::new(),
            // `global_color = wxColor(50, 50, 50, 255)`.
            global: [50, 50, 50],
        }
    }

    // The canvas builds a fresh drawer per frame, which is the
    // original's `clear` in `Release`; kept for API parity.
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.lights.clear();
    }

    #[allow(dead_code)]
    pub fn light_count(&self) -> usize {
        self.lights.len()
    }

    /// `setGlobalLightColor`: an 8-bit colour-cube index. Never
    /// called, exactly as in the original.
    #[allow(dead_code)]
    pub fn set_global_light_color(&mut self, color: u8) {
        self.global = rme_data::color_to_rgb(color);
    }

    /// `addLight`: lights above ground level shift north-west one
    /// tile per floor so they line up with the ground-floor view;
    /// positions on or outside the map edge are dropped; the
    /// intensity is capped. A light identical in position and
    /// colour to the immediately previous one merges into it,
    /// keeping the stronger intensity (the original only ever
    /// compares against `lights.back()`, so non-consecutive
    /// duplicates stay separate — harmless, as the rasteriser
    /// takes a per-channel maximum).
    pub fn add_light(&mut self, mut x: i32, mut y: i32, z: i32, intensity: u8, color: u8) {
        if z <= MAP_GROUND_LAYER {
            x -= MAP_GROUND_LAYER - z;
            y -= MAP_GROUND_LAYER - z;
        }
        if x <= 0 || x >= MAP_MAX || y <= 0 || y >= MAP_MAX {
            return;
        }
        let intensity = intensity.min(MAX_LIGHT_INTENSITY);
        if let Some(previous) = self.lights.last_mut() {
            if previous.x == x && previous.y == y && previous.color == color {
                previous.intensity = previous.intensity.max(intensity);
                return;
            }
        }
        self.lights.push(Light {
            x,
            y,
            color,
            intensity,
        });
    }

    /// `calculateIntensity`: linear falloff, full at distance
    /// `intensity - 5` or closer, zero at `intensity` and beyond
    /// (and always zero past `MaxLightIntensity`).
    fn calculate_intensity(x: i32, y: i32, light: &Light) -> f32 {
        let dx = (x - light.x) as f32;
        let dy = (y - light.y) as f32;
        let distance = (dx * dx + dy * dy).sqrt();
        if distance > f32::from(MAX_LIGHT_INTENSITY) {
            return 0.0;
        }
        let intensity = (-distance + f32::from(light.intensity)) * 0.2;
        if intensity < 0.01 {
            return 0.0;
        }
        intensity.min(1.0)
    }

    /// The multiplier texture for the tile window starting at
    /// (`origin_x`, `origin_y`), row-major, one RGBA pixel per
    /// tile (alpha always 255, as the original writes the global
    /// colour's alpha and never touches it again). The original
    /// loops pixels × lights; stamping each light's bounding box
    /// instead gives identical pixels, since the per-channel
    /// maximum does not depend on visit order.
    pub fn buffer(
        &self,
        origin_x: i32,
        origin_y: i32,
        width: usize,
        height: usize,
    ) -> Vec<[u8; 4]> {
        let mut buffer =
            vec![[self.global[0], self.global[1], self.global[2], 255]; width * height];
        for light in &self.lights {
            let radius = i32::from(light.intensity);
            let rgb = rme_data::color_to_rgb(light.color);
            for y in (light.y - radius)..=(light.y + radius) {
                let row = y - origin_y;
                if row < 0 || row as usize >= height {
                    continue;
                }
                for x in (light.x - radius)..=(light.x + radius) {
                    let column = x - origin_x;
                    if column < 0 || column as usize >= width {
                        continue;
                    }
                    let intensity = Self::calculate_intensity(x, y, light);
                    if intensity == 0.0 {
                        continue;
                    }
                    let pixel = &mut buffer[row as usize * width + column as usize];
                    for channel in 0..3 {
                        // `static_cast<uint8_t>(channel * intensity)`:
                        // truncation, then per-channel maximum.
                        let value = (f32::from(rgb[channel]) * intensity) as u8;
                        pixel[channel] = pixel[channel].max(value);
                    }
                }
            }
        }
        buffer
    }
}

/// Fallback fold of a multiplier pixel into one normal-alpha
/// overlay pixel (see the module docs), used only when the GL
/// multiply callback failed to initialise: black at alpha
/// `255 - max` composed
/// under the multiplier colour itself at alpha `(max - min) / 2`.
/// Grey multipliers reduce to the exact black pass.
pub fn overlay_pixel(multiplier: [u8; 3]) -> [u8; 4] {
    let max = f32::from(*multiplier.iter().max().unwrap_or(&0));
    let min = f32::from(*multiplier.iter().min().unwrap_or(&0));
    let black_alpha = 255.0 - max;
    let tint_alpha = (max - min) / 2.0;
    // Compose tint over black: out = tint + black * (1 - tint_a).
    let alpha = tint_alpha + black_alpha * (1.0 - tint_alpha / 255.0);
    if alpha <= 0.0 {
        return [0, 0, 0, 0];
    }
    let mut pixel = [0u8; 4];
    for channel in 0..3 {
        let value = f32::from(multiplier[channel]) * tint_alpha / alpha;
        pixel[channel] = value.round().clamp(0.0, 255.0) as u8;
    }
    pixel[3] = alpha.round().clamp(0.0, 255.0) as u8;
    pixel
}

/// Exact multiply compositing through egui's glow paint
/// callback. This is the one place in the workspace that needs
/// `unsafe` (the `glow` bindings); it is confined to this module
/// and every call is on the painter's live context during the
/// callback, with handles created and owned by [`GlState`].
#[allow(unsafe_code)]
mod gl {
    use glow::HasContext as _;
    use std::sync::{Arc, Mutex};

    /// Shader flavour for the context's GLSL version, mirroring
    /// `egui_glow::ShaderVersion` (which is not public).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum ShaderFlavour {
        /// `#version 120` / ES 1.00: `attribute`/`varying`/
        /// `texture2D`/`gl_FragColor`.
        Legacy { es: bool },
        /// `#version 140` / ES 3.00: `in`/`out`/`texture`.
        Modern { es: bool },
    }

    impl ShaderFlavour {
        pub(super) fn parse(glsl_version: &str) -> Self {
            let start = glsl_version
                .find(|c: char| c.is_ascii_digit())
                .unwrap_or(glsl_version.len());
            let es = glsl_version[..start].contains(" ES ");
            let mut parts = glsl_version[start..]
                .split(['.', ' '])
                .filter(|part| !part.is_empty());
            let major: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
            let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
            let modern = if es {
                major >= 3
            } else {
                major > 1 || (major == 1 && minor >= 40)
            };
            if modern {
                Self::Modern { es }
            } else {
                Self::Legacy { es }
            }
        }

        fn vertex_source(self) -> String {
            // Fullscreen quad in the callback viewport: egui_glow
            // sets the viewport to the callback rect, so clip
            // space -1..1 is exactly the overlay rect. Texture
            // row 0 is the top tile row, hence v = 0 at y = +1.
            match self {
                Self::Legacy { es } => format!(
                    "{}attribute vec2 pos;\nattribute vec2 uv;\nvarying vec2 v_uv;\n\
                     void main() {{ v_uv = uv; gl_Position = vec4(pos, 0.0, 1.0); }}\n",
                    if es {
                        "#version 100\n"
                    } else {
                        "#version 120\n"
                    }
                ),
                Self::Modern { es } => format!(
                    "{}in vec2 pos;\nin vec2 uv;\nout vec2 v_uv;\n\
                     void main() {{ v_uv = uv; gl_Position = vec4(pos, 0.0, 1.0); }}\n",
                    if es {
                        "#version 300 es\n"
                    } else {
                        "#version 140\n"
                    }
                ),
            }
        }

        fn fragment_source(self) -> String {
            match self {
                Self::Legacy { es } => format!(
                    "{}varying vec2 v_uv;\nuniform sampler2D tex;\n\
                     void main() {{ gl_FragColor = texture2D(tex, v_uv); }}\n",
                    if es {
                        "#version 100\nprecision mediump float;\n"
                    } else {
                        "#version 120\n"
                    }
                ),
                Self::Modern { es } => format!(
                    "{}in vec2 v_uv;\nuniform sampler2D tex;\nout vec4 colour;\n\
                     void main() {{ colour = texture(tex, v_uv); }}\n",
                    if es {
                        "#version 300 es\nprecision mediump float;\n"
                    } else {
                        "#version 140\n"
                    }
                ),
            }
        }
    }

    #[derive(Default)]
    struct GlState {
        program: Option<glow::Program>,
        vao: Option<glow::VertexArray>,
        vbo: Option<glow::Buffer>,
        texture: Option<glow::Texture>,
        /// Hash + size of the texture currently uploaded, so a
        /// static light window is not re-uploaded every frame
        /// (the original re-uploads unconditionally; the pixels
        /// on screen are the same).
        uploaded: Option<(u64, [usize; 2])>,
        failed: bool,
    }

    /// Shared handle the canvas keeps between frames; the GL
    /// objects live as long as the window's context (the
    /// original deletes its texture in `~LightDrawer`, which
    /// for us is process/window teardown).
    #[derive(Clone, Default)]
    pub struct LightOverlay {
        state: Arc<Mutex<GlState>>,
    }

    impl LightOverlay {
        pub fn new() -> Self {
            Self::default()
        }

        /// True once GL setup failed; the canvas then falls back
        /// to the normal-alpha overlay texture.
        pub fn failed(&self) -> bool {
            self.state.lock().is_ok_and(|state| state.failed)
        }

        /// Paint callback drawing `pixels` (RGBA, alpha 255) over
        /// its rect with the original multiply blend.
        pub fn callback(
            &self,
            pixels: Vec<u8>,
            size: [usize; 2],
            hash: u64,
        ) -> Arc<egui_glow::CallbackFn> {
            let state = Arc::clone(&self.state);
            Arc::new(egui_glow::CallbackFn::new(
                move |_info, painter: &egui_glow::Painter| {
                    let Ok(mut state) = state.lock() else {
                        return;
                    };
                    if state.failed {
                        return;
                    }
                    // SAFETY: called by egui_glow during painting
                    // with its live context current; all handles
                    // are created here and only used here.
                    let painted = unsafe { paint(painter.gl(), &mut state, &pixels, size, hash) };
                    if !painted {
                        state.failed = true;
                    }
                },
            ))
        }
    }

    /// Returns false on any GL setup failure (caller marks the
    /// overlay failed and the canvas falls back next frame).
    ///
    /// # Safety
    /// `gl` must be the current context, as inside an egui_glow
    /// paint callback.
    unsafe fn paint(
        gl: &glow::Context,
        state: &mut GlState,
        pixels: &[u8],
        size: [usize; 2],
        hash: u64,
    ) -> bool {
        if state.program.is_none() && !init(gl, state) {
            return false;
        }
        let (Some(program), Some(vao), Some(texture)) = (state.program, state.vao, state.texture)
        else {
            return false;
        };
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        if state.uploaded != Some((hash, size)) {
            // `LightDrawer::draw` texture parameters, set on
            // every draw in the original.
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                size[0] as i32,
                size[1] as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(pixels)),
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            state.uploaded = Some((hash, size));
        }
        gl.use_program(Some(program));
        if let Some(sampler) = gl.get_uniform_location(program, "tex") {
            gl.uniform_1_i32(Some(&sampler), 0);
        }
        gl.bind_vertex_array(Some(vao));
        gl.disable(glow::DEPTH_TEST);
        gl.enable(glow::BLEND);
        // The original's exact blend: dst * src colour, alpha
        // untouched (src alpha is 255, so the dst term vanishes
        // and the alpha factor pair keeps dst alpha).
        gl.blend_func(glow::DST_COLOR, glow::ONE_MINUS_SRC_ALPHA);
        gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        gl.bind_vertex_array(None);
        gl.bind_texture(glow::TEXTURE_2D, None);
        gl.use_program(None);
        // egui_glow restores its own blend/program/viewport
        // state after the callback (`prepare_painting`).
        true
    }

    /// # Safety
    /// Same contract as [`paint`].
    unsafe fn init(gl: &glow::Context, state: &mut GlState) -> bool {
        let flavour =
            ShaderFlavour::parse(&gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION));
        let compile = |kind: u32, source: &str| -> Option<glow::Shader> {
            let shader = gl.create_shader(kind).ok()?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if gl.get_shader_compile_status(shader) {
                Some(shader)
            } else {
                gl.delete_shader(shader);
                None
            }
        };
        let (Some(vertex), Some(fragment)) = (
            compile(glow::VERTEX_SHADER, &flavour.vertex_source()),
            compile(glow::FRAGMENT_SHADER, &flavour.fragment_source()),
        ) else {
            return false;
        };
        let Ok(program) = gl.create_program() else {
            gl.delete_shader(vertex);
            gl.delete_shader(fragment);
            return false;
        };
        gl.attach_shader(program, vertex);
        gl.attach_shader(program, fragment);
        gl.bind_attrib_location(program, 0, "pos");
        gl.bind_attrib_location(program, 1, "uv");
        gl.link_program(program);
        gl.delete_shader(vertex);
        gl.delete_shader(fragment);
        if !gl.get_program_link_status(program) {
            gl.delete_program(program);
            return false;
        }
        // Interleaved pos/uv fullscreen strip (see vertex_source).
        let vertices: [f32; 16] = [
            -1.0, -1.0, 0.0, 1.0, //
            1.0, -1.0, 1.0, 1.0, //
            -1.0, 1.0, 0.0, 0.0, //
            1.0, 1.0, 1.0, 0.0,
        ];
        let bytes: Vec<u8> = vertices.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let (Ok(vao), Ok(vbo), Ok(texture)) = (
            gl.create_vertex_array(),
            gl.create_buffer(),
            gl.create_texture(),
        ) else {
            gl.delete_program(program);
            return false;
        };
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 16, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, 16, 8);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        state.program = Some(program);
        state.vao = Some(vao);
        state.vbo = Some(vbo);
        state.texture = Some(texture);
        state.uploaded = None;
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn shader_flavour_matches_egui_glow_versions() {
            assert_eq!(
                ShaderFlavour::parse("4.60 NVIDIA"),
                ShaderFlavour::Modern { es: false }
            );
            assert_eq!(
                ShaderFlavour::parse("1.40"),
                ShaderFlavour::Modern { es: false }
            );
            assert_eq!(
                ShaderFlavour::parse("1.20"),
                ShaderFlavour::Legacy { es: false }
            );
            assert_eq!(
                ShaderFlavour::parse("OpenGL ES GLSL ES 3.20"),
                ShaderFlavour::Modern { es: true }
            );
            assert_eq!(
                ShaderFlavour::parse("OpenGL ES GLSL ES 1.00"),
                ShaderFlavour::Legacy { es: true }
            );
            // Sources carry the matching interface keywords.
            assert!(ShaderFlavour::Modern { es: false }
                .fragment_source()
                .contains("out vec4"));
            assert!(ShaderFlavour::Legacy { es: true }
                .fragment_source()
                .contains("gl_FragColor"));
            assert!(ShaderFlavour::Modern { es: true }
                .vertex_source()
                .starts_with("#version 300 es"));
        }
    }
}

pub use gl::LightOverlay;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_light_shifts_caps_bounds_and_merges_only_previous() {
        let mut drawer = LightDrawer::new();
        // Above ground: shifted north-west by 7 - z.
        drawer.add_light(100, 100, 5, 7, 180);
        assert_eq!(drawer.lights[0].x, 98);
        assert_eq!(drawer.lights[0].y, 98);
        // Underground and ground level: no shift.
        drawer.add_light(100, 100, 9, 20, 180);
        assert_eq!(drawer.lights[1].x, 100);
        // Intensity capped at MaxLightIntensity.
        assert_eq!(drawer.lights[1].intensity, MAX_LIGHT_INTENSITY);
        // Same position and colour as the previous light merges.
        drawer.add_light(100, 100, 9, 3, 180);
        assert_eq!(drawer.light_count(), 2);
        assert_eq!(drawer.lights[1].intensity, MAX_LIGHT_INTENSITY);
        // Different colour does not merge, and then the earlier
        // colour is no longer "previous", so it does not merge
        // either.
        drawer.add_light(100, 100, 9, 3, 36);
        drawer.add_light(100, 100, 9, 3, 180);
        assert_eq!(drawer.light_count(), 4);
        // On or outside the map edge: dropped (after shifting).
        drawer.add_light(0, 100, 7, 7, 180);
        drawer.add_light(65_000, 100, 7, 7, 180);
        drawer.add_light(2, 100, 5, 7, 180); // shifts to x = 0
        assert_eq!(drawer.light_count(), 4);
        drawer.clear();
        assert_eq!(drawer.light_count(), 0);
    }

    #[test]
    fn buffer_is_global_colour_without_lights() {
        let drawer = LightDrawer::new();
        assert_eq!(drawer.buffer(10, 20, 2, 2), vec![[50, 50, 50, 255]; 4]);
        let mut drawer = LightDrawer::new();
        drawer.set_global_light_color(215); // white in the colour cube
        assert_eq!(drawer.buffer(0, 0, 1, 1), vec![[255, 255, 255, 255]]);
        drawer.set_global_light_color(0); // out of cube range: black
        assert_eq!(drawer.buffer(0, 0, 1, 1), vec![[0, 0, 0, 255]]);
    }

    #[test]
    fn buffer_falloff_truncation_and_channel_maximum() {
        // Red light (colour 180 = 255,0,0), intensity 7 at (10,10).
        let mut drawer = LightDrawer::new();
        drawer.add_light(10, 10, 7, 7, 180);
        let buffer = drawer.buffer(3, 3, 15, 15);
        let at = |x: usize, y: usize| buffer[(y - 3) * 15 + (x - 3)];
        // Factor min((7 - d) * 0.2, 1): full up to d = 2.
        assert_eq!(at(10, 10), [255, 50, 50, 255]);
        assert_eq!(at(12, 10), [255, 50, 50, 255]);
        assert_eq!(at(13, 10), [204, 50, 50, 255]); // 255 * 0.8
        assert_eq!(at(16, 10), [51, 50, 50, 255]); // 255 * 0.2
        assert_eq!(at(17, 10), [50, 50, 50, 255]); // d = intensity: zero
                                                   // Diagonal distance is Euclidean.
        assert_eq!(at(13, 14), [102, 50, 50, 255]); // d = 5, 255 * 0.4

        // Dim light never beats the global colour; truncation of
        // channel * factor (51 * 0.8 = 40.8 -> 40 < 50).
        let mut drawer = LightDrawer::new();
        drawer.add_light(10, 10, 7, 7, 36); // colour 36 = 51,0,0
        let buffer = drawer.buffer(10, 10, 4, 1);
        assert_eq!(buffer[0], [51, 50, 50, 255]);
        assert_eq!(buffer[3], [50, 50, 50, 255]);

        // Two lights: per-channel maximum, not addition.
        let mut drawer = LightDrawer::new();
        drawer.add_light(10, 10, 7, 3, 180); // red, factor 0.6 at centre
        drawer.add_light(10, 10, 7, 3, 30); // colour 30 = 0,255,0
        assert_eq!(drawer.buffer(10, 10, 1, 1), vec![[153, 153, 50, 255]]);
    }

    #[test]
    fn overlay_pixel_grey_is_exact_and_colour_tints() {
        // Global colour: black at alpha 205 multiplies by 50/255.
        assert_eq!(overlay_pixel([50, 50, 50]), [0, 0, 0, 205]);
        assert_eq!(overlay_pixel([255, 255, 255]), [0, 0, 0, 0]);
        assert_eq!(overlay_pixel([0, 0, 0]), [0, 0, 0, 255]);
        // Saturated red at full strength: no darkening of the red
        // channel, a red tint at alpha (255 - 0) / 2.
        assert_eq!(overlay_pixel([255, 0, 0]), [255, 0, 0, 128]);
        // Dim orange keeps most of the black pass.
        // alpha = 50 + 155 * (205 / 255) = 174.6; colour scaled
        // by tint_alpha / alpha.
        assert_eq!(overlay_pixel([100, 50, 0]), [29, 14, 0, 175]);
    }
}
