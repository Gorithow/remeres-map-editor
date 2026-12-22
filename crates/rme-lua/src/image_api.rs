//! Port of `lua_api_image.cpp`: the `Image` usertype
//! (constructors `Image()`/`Image(path)`/`Image{path=|itemid=|
//! spriteid=}`, `fromFile`/`fromItemSprite`/`fromSprite`,
//! width/height/valid/path/spriteId/isFromSprite, resize/scale,
//! equality, tostring) over the `image` crate (the original's
//! wxImage) and the context's sprite store.
//!
//! Original quirks kept: any path containing `..` is blocked
//! (with the original's stdout security line), absolute paths
//! must string-prefix-match the scripts or data directory,
//! `fromItemSprite` reports the *item* id as `spriteId`, sprite
//! images come out 32x32 composited on white (the original's
//! DC-render fallback over `getWxImageBySpriteId`'s magenta ->
//! `ICON_BACKGROUND` grey replacement and 64x32/32x64 crop to
//! the right/bottom half; its multi-tile branch is unreachable),
//! and a failed resize/scale returns a default image with
//! path/sprite identity dropped. File decoding follows the
//! handlers the original registers (PNG/JPEG/TGA only — the BMP
//! handler is commented out in `application.cpp`) chosen by
//! extension, as `wxImage::LoadFile` does. Deviations: smooth
//! scaling is Lanczos3 instead of wx's high-quality filter,
//! resize targets beyond 65535 px a side / 256 Mpx fail instead
//! of attempting the allocation, and editor sprites (which the
//! original null-dereferences) read as invalid.

use std::path::{Path, PathBuf};

use mlua::{
    AnyUserData, FromLua, Lua, MetaMethod, MultiValue, Result, UserData, UserDataFields,
    UserDataMethods, Value,
};

use crate::editor_api::SharedLuaEditorContext;

/// RGBA pixels, row-major, top row first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LuaImage {
    pixels: Option<(u32, u32, Vec<u8>)>,
    path: String,
    sprite_id: i32,
    sprite_source: bool,
}

impl LuaImage {
    pub fn width(&self) -> i32 {
        self.pixels
            .as_ref()
            .map_or(0, |(width, _, _)| *width as i32)
    }

    pub fn height(&self) -> i32 {
        self.pixels
            .as_ref()
            .map_or(0, |(_, height, _)| *height as i32)
    }

    pub fn is_valid(&self) -> bool {
        self.pixels.is_some()
    }

    /// Sprite id when this image came from a sprite
    /// (`LuaImage::isSpriteSource`/`getSpriteId`), for overlay
    /// `ctx.image` commands.
    pub(crate) fn sprite_source_id(&self) -> Option<i32> {
        self.sprite_source.then_some(self.sprite_id)
    }

    /// RGBA pixels for the dialog GUI texture upload.
    pub fn rgba(&self) -> Option<(u32, u32, &[u8])> {
        self.pixels
            .as_ref()
            .map(|(width, height, rgba)| (*width, *height, rgba.as_slice()))
    }

    fn resize(&self, width: i32, height: i32, smooth: bool) -> LuaImage {
        let Some((source_width, source_height, rgba)) = &self.pixels else {
            return LuaImage::default();
        };
        // The original hands the size to wxImage::Scale, whose
        // allocation failure leaves an invalid image; cap the
        // target instead of attempting multi-gigabyte buffers
        // (scale(inf) saturates to i32::MAX here, where the C++
        // cast is UB and in practice yields a negative size).
        if width <= 0
            || height <= 0
            || width > 65_535
            || height > 65_535
            || i64::from(width) * i64::from(height) > 1 << 28
        {
            return LuaImage::default();
        }
        let Some(buffer) = image::RgbaImage::from_raw(*source_width, *source_height, rgba.clone())
        else {
            return LuaImage::default();
        };
        let filter = if smooth {
            image::imageops::FilterType::Lanczos3
        } else {
            image::imageops::FilterType::Nearest
        };
        let scaled = image::imageops::resize(&buffer, width as u32, height as u32, filter);
        LuaImage {
            pixels: Some((width as u32, height as u32, scaled.into_raw())),
            path: self.path.clone(),
            sprite_id: self.sprite_id,
            sprite_source: self.sprite_source,
        }
    }

    fn scale(&self, factor: f64, smooth: bool) -> LuaImage {
        if factor <= 0.0 || !self.is_valid() {
            return LuaImage::default();
        }
        let width = (f64::from(self.width()) * factor) as i32;
        let height = (f64::from(self.height()) * factor) as i32;
        self.resize(width, height, smooth)
    }
}

impl UserData for LuaImage {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("width", |_, this| Ok(this.width()));
        fields.add_field_method_get("height", |_, this| Ok(this.height()));
        fields.add_field_method_get("valid", |_, this| Ok(this.is_valid()));
        fields.add_field_method_get("path", |_, this| Ok(this.path.clone()));
        fields.add_field_method_get("spriteId", |_, this| Ok(this.sprite_id));
        fields.add_field_method_get("isFromSprite", |_, this| Ok(this.sprite_source));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        // sol2 `optional<bool>`: a non-bool argument (0, "x")
        // reads as absent, i.e. the smooth default, not an error.
        methods.add_method(
            "resize",
            |_, this, (width, height, smooth): (i32, i32, Value)| {
                Ok(this.resize(width, height, !matches!(smooth, Value::Boolean(false))))
            },
        );
        methods.add_method("scale", |_, this, (factor, smooth): (f64, Value)| {
            Ok(this.scale(factor, !matches!(smooth, Value::Boolean(false))))
        });
        methods.add_meta_method(MetaMethod::Eq, |_, this, other: AnyUserData| {
            Ok(other.borrow::<LuaImage>().is_ok_and(|other| {
                if this.sprite_source && other.sprite_source {
                    this.sprite_id == other.sprite_id
                } else if !this.sprite_source && !other.sprite_source {
                    this.path == other.path
                } else {
                    false
                }
            }))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(if !this.is_valid() {
                "Image(invalid)".to_owned()
            } else if this.sprite_source {
                format!(
                    "Image(sprite={}, {}x{})",
                    this.sprite_id,
                    this.width(),
                    this.height()
                )
            } else {
                format!(
                    "Image(\"{}\", {}x{})",
                    this.path,
                    this.width(),
                    this.height()
                )
            })
        });
    }
}

/// `LuaImage(path)` with its security checks; a blocked or
/// undecodable path still records `path`, as in the original.
pub(crate) fn load_from_file(ctx: &SharedLuaEditorContext, path: &str) -> LuaImage {
    let mut image = LuaImage {
        path: path.to_owned(),
        ..LuaImage::default()
    };
    if path.is_empty() {
        return image;
    }
    if path.contains("..") {
        println!("[Lua Security] Blocked image path with traversal: {path}");
        return image;
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        let (scripts_directory, data_directory) = {
            let ctx = ctx.borrow();
            (ctx.scripts_directory.clone(), ctx.data_directory.clone())
        };
        let absolute = absolute_string(candidate);
        let allowed = [&scripts_directory, &data_directory]
            .iter()
            .any(|directory| {
                !directory.is_empty()
                    && absolute.starts_with(&absolute_string(Path::new(directory)))
            });
        if !allowed {
            println!(
                "[Lua Security] Blocked absolute image path outside allowed directories: {path}"
            );
            return image;
        }
    }
    // Only the handlers the original registers, picked by
    // extension like wxImage::LoadFile: PNG/JPEG/TGA (the BMP
    // handler registration is commented out, so .bmp fails).
    let extension = candidate
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
    if !matches!(extension.as_deref(), Some("png" | "jpg" | "jpeg" | "tga")) {
        return image;
    }
    if let Ok(decoded) = image::open(candidate) {
        let rgba = decoded.to_rgba8();
        image.pixels = Some((rgba.width(), rgba.height(), rgba.into_raw()));
    }
    image
}

/// `std::filesystem::absolute` without canonicalization: join with
/// the current directory when relative, keep `.`/`..` as written.
fn absolute_string(path: &Path) -> String {
    let absolute: PathBuf = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    absolute.to_string_lossy().into_owned()
}

/// `loadFromSpriteId`: 32x32, sprite composited on white (the
/// original's DC fallback). No sprite store / unknown id leaves
/// the image invalid but keeps the sprite identity. The id is a
/// look (client) id — `GraphicManager::getSprite` looks it up in
/// `sprite_space`, keyed by appearance id — so with appearances
/// installed it resolves to that appearance's first sprite (the
/// `spriteList[0]` the DC is built from); an unknown appearance
/// is the original's null sprite. Without appearances the id is
/// taken as a sheet sprite id directly.
pub(crate) fn load_from_sprite(
    ctx: &SharedLuaEditorContext,
    id: i32,
    is_item_sprite: bool,
) -> LuaImage {
    let mut image = LuaImage {
        sprite_id: id,
        sprite_source: true,
        ..LuaImage::default()
    };
    let look_id = if is_item_sprite {
        let ctx = ctx.borrow();
        match u16::try_from(id).ok().and_then(|id| ctx.items.get(id)) {
            Some(item_type) if item_type.id != 0 => i32::from(item_type.client_id),
            _ => return image,
        }
    } else {
        id
    };
    let sprite_id = {
        let ctx = ctx.borrow();
        match &ctx.appearances {
            Some(appearances) => match u32::try_from(look_id)
                .ok()
                .and_then(|id| appearances.object(id))
                .and_then(|appearance| appearance.first_sprite_id())
            {
                Some(sprite_id) => sprite_id,
                None => return image,
            },
            None => match u32::try_from(look_id) {
                Ok(sprite_id) => sprite_id,
                Err(_) => return image,
            },
        }
    };
    let (sprite, icon_background) = {
        let mut ctx = ctx.borrow_mut();
        let sprite = ctx
            .sprite_store
            .as_mut()
            .and_then(|store| store.get_sprite(sprite_id).ok().flatten());
        (sprite, ctx.icon_background)
    };
    if let Some(sprite) = sprite {
        // getDC builds the bitmap from getWxImageBySpriteId:
        // magenta -> ICON_BACKGROUND grey, 64x32/32x64 cropped
        // to the right/bottom 32x32 (64x64 rescaled by the
        // resize below), then blitted over the white DC.
        let (width, height, mut rgba) = sprite.icon_rgba(icon_background);
        // Composite over white, like the white-brush DC clear.
        for pixel in rgba.chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * alpha + 255 * (255 - alpha)) / 255) as u8;
            }
            pixel[3] = 255;
        }
        image.pixels = Some((width, height, rgba));
        image = image.resize(32, 32, true);
        // resize keeps identity; it was already this sprite's.
    }
    image
}

/// `LuaAPI::registerImage`. The constructor table mirrors sol2's
/// usertype shape (`Image(...)` and `Image.new(...)`), with the
/// static factories on the same table.
pub fn register_image(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    fn make_image(lua: &Lua, ctx: &SharedLuaEditorContext, args: MultiValue) -> Result<LuaImage> {
        let mut values = args.into_iter();
        Ok(match values.next() {
            None | Some(Value::Nil) => LuaImage::default(),
            // sol2's string factory also matches numbers
            // (lua_isstring), converting them like lua_tostring.
            Some(value @ (Value::String(_) | Value::Integer(_) | Value::Number(_))) => {
                load_from_file(ctx, &String::from_lua(value, lua)?)
            }
            Some(Value::Table(table)) => {
                // `t["path"].valid()` gates on presence, then
                // `get<T>` throws on a non-convertible value
                // instead of falling through to the next key.
                if !matches!(table.get::<Value>("path")?, Value::Nil) {
                    load_from_file(ctx, &table.get::<String>("path")?)
                } else if !matches!(table.get::<Value>("itemid")?, Value::Nil) {
                    load_from_sprite(ctx, table.get::<i32>("itemid")?, true)
                } else if !matches!(table.get::<Value>("spriteid")?, Value::Nil) {
                    load_from_sprite(ctx, table.get::<i32>("spriteid")?, false)
                } else {
                    LuaImage::default()
                }
            }
            Some(other) => {
                return Err(mlua::Error::FromLuaConversionError {
                    from: other.type_name(),
                    to: "Image".to_owned(),
                    message: None,
                })
            }
        })
    }

    let table = lua.create_table()?;
    {
        let ctx = ctx.clone();
        table.set(
            "new",
            lua.create_function(move |lua, args: MultiValue| make_image(lua, &ctx, args))?,
        )?;
    }
    {
        let ctx = ctx.clone();
        table.set(
            "fromFile",
            lua.create_function(move |_, path: String| Ok(load_from_file(&ctx, &path)))?,
        )?;
    }
    {
        let ctx = ctx.clone();
        table.set(
            "fromItemSprite",
            lua.create_function(move |_, item_id: i32| Ok(load_from_sprite(&ctx, item_id, true)))?,
        )?;
    }
    {
        let ctx = ctx.clone();
        table.set(
            "fromSprite",
            lua.create_function(move |_, sprite_id: i32| {
                Ok(load_from_sprite(&ctx, sprite_id, false))
            })?,
        )?;
    }
    // sol2 usertype members as unbound functions
    // (`Image.width(img)`, `Image.resize(img, w, h)`).
    crate::table_helpers::set_usertype_members(
        lua,
        &table,
        &[
            "width",
            "height",
            "valid",
            "path",
            "spriteId",
            "isFromSprite",
        ],
        &["resize", "scale"],
    )?;
    let metatable = lua.create_table()?;
    {
        let ctx = ctx.clone();
        metatable.set(
            "__call",
            lua.create_function(move |lua, args: MultiValue| {
                make_image(lua, &ctx, args.into_iter().skip(1).collect())
            })?,
        )?;
    }
    table.set_metatable(Some(metatable));
    lua.globals().set("Image", table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_api::LuaEditorContext;

    fn write_png(directory: &Path, name: &str, width: u32, height: u32) -> PathBuf {
        let path = directory.join(name);
        image::RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]))
            .save(&path)
            .unwrap();
        path
    }

    #[test]
    fn file_loading_security_and_geometry() {
        let directory = std::env::temp_dir().join(format!("rme-lua-image-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let png = write_png(&directory, "dot.png", 4, 2);
        // Same pixels under other extensions: only the handlers
        // the original registers (PNG/JPEG/TGA) may load, chosen
        // by extension — BMP's handler is commented out there.
        let bmp = directory.join("dot.bmp");
        image::RgbaImage::from_pixel(4, 2, image::Rgba([10, 20, 30, 255]))
            .save(&bmp)
            .unwrap();
        let misnamed = directory.join("dot.txt");
        std::fs::copy(&png, &misnamed).unwrap();
        let upper = directory.join("dot.PNG");
        std::fs::copy(&png, &upper).unwrap();
        let ctx = LuaEditorContext::empty().shared();
        ctx.borrow_mut().scripts_directory = directory.to_string_lossy().into_owned();
        let lua = Lua::new();
        register_image(&lua, &ctx).unwrap();
        for (name, path) in [
            ("png_path", &png),
            ("bmp_path", &bmp),
            ("txt_path", &misnamed),
            ("upper_path", &upper),
        ] {
            lua.globals()
                .set(name, path.to_string_lossy().into_owned())
                .unwrap();
        }
        lua.load(
            r#"
            local img = Image(png_path)
            assert(img.valid and img.width == 4 and img.height == 2)
            assert(img.path == png_path and img.spriteId == 0)
            assert(img.isFromSprite == false)
            assert(tostring(img) == 'Image("' .. png_path .. '", 4x2)')
            assert(Image{path = png_path} == img)
            assert(Image.fromFile(png_path) == img)
            local big = img:resize(8, 8)
            assert(big.valid and big.width == 8 and big.path == png_path)
            local scaled = img:scale(0.5, false)
            assert(scaled.width == 2 and scaled.height == 1)
            -- Failed resize/scale drop identity, as in the original.
            local bad = img:resize(0, 8)
            assert(not bad.valid and bad.path == "" and bad.width == 0)
            assert(tostring(bad) == "Image(invalid)")
            assert(not img:scale(0).valid)
            assert(not img:scale(-1).valid)
            -- Traversal and absolute paths outside allowed dirs.
            assert(not Image("../dot.png").valid)
            assert(not Image("/etc/hostname.png").valid)
            assert(Image("/etc/hostname.png").path == "/etc/hostname.png")
            local empty = Image()
            assert(not empty.valid and empty == Image.new())
            assert(empty ~= img)
            assert(not Image(bmp_path).valid)
            assert(not Image(txt_path).valid)
            assert(Image(upper_path).valid)
            -- sol2's string factory matches numbers too.
            assert(Image(123).path == "123")
            assert(Image{path = 123}.path == "123")
            -- A present but non-convertible table key throws
            -- instead of falling through to the next key.
            assert(not pcall(Image, {path = true, itemid = 4526}))
            assert(not pcall(Image, {itemid = "x"}))
            assert(Image{itemid = "4526"}.spriteId == 4526)
            -- optional<bool>: non-bool smooth reads as absent.
            assert(img:resize(8, 8, 0).valid)
            assert(img:scale(2, "x").valid)
            -- Huge targets fail instead of allocating.
            assert(not img:resize(100000, 100000).valid)
            assert(not img:scale(1e30).valid)
            assert(not img:scale(0/0).valid)
            "#,
        )
        .exec()
        .unwrap();
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn sprite_identity_without_store() {
        let ctx = LuaEditorContext::empty().shared();
        let lua = Lua::new();
        register_image(&lua, &ctx).unwrap();
        lua.load(
            r#"
            local sprite = Image.fromSprite(1234)
            assert(not sprite.valid and sprite.isFromSprite)
            assert(sprite.spriteId == 1234)
            assert(Image{spriteid = 1234} == sprite)
            -- fromItemSprite reports the item id, not the client id.
            local item = Image.fromItemSprite(4526)
            assert(item.spriteId == 4526 and item.isFromSprite)
            assert(item ~= sprite)
            assert(Image{itemid = 4526} == item)
            "#,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn sprite_look_id_resolves_through_appearances() {
        use rme_data::appearances::{Appearance, FrameGroup, SpriteInfo};
        use rme_data::sprites::SpriteStore;
        use rme_data::SpriteSheetMeta;
        use rme_data::{Appearances, SpriteCatalog, SpriteLayout};

        let directory =
            std::env::temp_dir().join(format!("rme-lua-image-sheet-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let sheet_file = write_sheet(&directory, |_, _| [0, 0, 255, 255]); // BGRA red

        let object = |id: u32, sprite_id: u32| Appearance {
            id,
            frame_groups: vec![FrameGroup {
                sprite_info: Some(SpriteInfo {
                    sprite_ids: vec![sprite_id],
                    ..SpriteInfo::default()
                }),
                ..FrameGroup::default()
            }],
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        // Look 100 -> sheet sprite 2; look 101 -> a sprite the
        // catalog does not hold.
        appearances.objects = vec![object(100, 2), object(101, 9999)];

        let ctx = LuaEditorContext::empty().shared();
        {
            let mut ctx = ctx.borrow_mut();
            ctx.sprite_store = Some(SpriteStore::new(SpriteCatalog {
                sheets: vec![SpriteSheetMeta {
                    first_id: 1,
                    last_id: 144,
                    layout: SpriteLayout::OneByOne,
                    file: sheet_file,
                }],
                sprites_count: 144,
                ..SpriteCatalog::default()
            }));
            ctx.appearances = Some(appearances);
        }
        let lua = Lua::new();
        register_image(&lua, &ctx).unwrap();
        lua.load(
            r#"
            local img = Image.fromSprite(100)
            assert(img.valid and img.width == 32 and img.height == 32)
            assert(img.spriteId == 100 and img.isFromSprite)
            -- The id is a look id, not a sheet sprite id: sheet
            -- sprite 2 exists, but there is no appearance 2.
            assert(not Image.fromSprite(2).valid)
            -- Unknown appearance / sprite outside the catalog.
            assert(not Image.fromSprite(555).valid)
            assert(not Image.fromSprite(101).valid)
            assert(not Image.fromSprite(-1000).valid)
            "#,
        )
        .exec()
        .unwrap();
        std::fs::remove_dir_all(&directory).ok();
    }

    /// One synthetic Cip sheet (384x384 bottom-up BMP) whose
    /// pixel at sheet coordinates (x, y), top row first, is the
    /// BGRA value `pixel` returns.
    fn write_sheet(directory: &Path, pixel: impl Fn(u32, u32) -> [u8; 4]) -> PathBuf {
        use rme_data::encode_cip_lzma_asset;
        let mut bmp = vec![0u8; 122 + 384 * 384 * 4];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[10..14].copy_from_slice(&122u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&384i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&384i32.to_le_bytes());
        bmp[28..30].copy_from_slice(&32u16.to_le_bytes());
        for row in 0..384u32 {
            for x in 0..384u32 {
                // BMP rows are bottom-up.
                let index = 122 + ((383 - row) * 384 + x) as usize * 4;
                bmp[index..index + 4].copy_from_slice(&pixel(x, row));
            }
        }
        let sheet_file = directory.join("sprites.bmp.lzma");
        // The asset encoder writes the mapdata signature
        // (…0x40); sprite sheets carry …0x24.
        let mut sheet = encode_cip_lzma_asset(&bmp).unwrap();
        let magic = sheet[..32]
            .windows(5)
            .position(|window| window == [0x70, 0x0A, 0xFA, 0x80, 0x40])
            .unwrap();
        sheet[magic + 4] = 0x24;
        std::fs::write(&sheet_file, sheet).unwrap();
        sheet_file
    }

    #[test]
    fn sprite_image_crops_wide_sprite_and_replaces_magenta() {
        use rme_data::appearances::{Appearance, FrameGroup, SpriteInfo};
        use rme_data::sprites::SpriteStore;
        use rme_data::{Appearances, SpriteCatalog, SpriteLayout, SpriteSheetMeta};

        // 64x32 sprite 1: left half magenta, right half blue
        // (BGRA). getWxImageBySpriteId crops to the right half
        // and turns magenta into the ICON_BACKGROUND grey, so
        // the Lua image is solid blue; a magenta 32x32 sprite
        // (sprite 2, look 101) comes out grey, not magenta.
        let directory =
            std::env::temp_dir().join(format!("rme-lua-image-crop-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let sheet_file = write_sheet(&directory, |x, y| {
            // Magenta: sprite 1's left half and sprite 2's
            // right half.
            if x < 32 || (y < 32 && (96..128).contains(&x)) {
                [255, 0, 255, 255]
            } else {
                [255, 0, 0, 255] // BGRA blue
            }
        });
        let object = |id: u32, sprite_id: u32| Appearance {
            id,
            frame_groups: vec![FrameGroup {
                sprite_info: Some(SpriteInfo {
                    sprite_ids: vec![sprite_id],
                    ..SpriteInfo::default()
                }),
                ..FrameGroup::default()
            }],
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects = vec![object(100, 1), object(101, 2)];
        let ctx = LuaEditorContext::empty().shared();
        {
            let mut ctx = ctx.borrow_mut();
            ctx.icon_background = 88;
            ctx.sprite_store = Some(SpriteStore::new(SpriteCatalog {
                sheets: vec![SpriteSheetMeta {
                    first_id: 1,
                    last_id: 72,
                    layout: SpriteLayout::TwoByOne,
                    file: sheet_file,
                }],
                sprites_count: 72,
                ..SpriteCatalog::default()
            }));
            ctx.appearances = Some(appearances);
        }
        let wide = load_from_sprite(&ctx, 100, false);
        let (width, height, rgba) = wide.rgba().unwrap();
        assert_eq!((width, height), (32, 32));
        assert!(rgba.chunks_exact(4).all(|pixel| pixel == [0, 0, 255, 255]));
        let magenta = load_from_sprite(&ctx, 101, false);
        let (_, _, rgba) = magenta.rgba().unwrap();
        assert!(rgba.chunks_exact(4).all(|pixel| pixel == [88, 88, 88, 255]));
        std::fs::remove_dir_all(&directory).ok();
    }
}
