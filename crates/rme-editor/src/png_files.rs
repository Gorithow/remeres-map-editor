//! `pngfiles`: the 54 PNG images compiled into the original as
//! byte arrays (`pngfiles.cpp`, declared in `pngfiles.h`), embedded
//! here verbatim under `assets/png/` (extracted byte-for-byte from
//! the C arrays; sizes match the header declarations).
//!
//! `GraphicManager::loadEditorSprites` decodes them through
//! `_wxGetBitmapFromMemory` (a `wxImage` forced to the PNG handler,
//! `nullptr` when it fails) into the small (16x16) and large
//! (32x32) bitmaps of each `EditorSprite`; `main_toolbar` decodes
//! the small door/window/optional-border/eraser ones again for its
//! buttons. The two gems only have a 16x16 image — their large
//! bitmap is `nullptr`, so `EditorSprite::DrawTo` at 32x32 draws
//! nothing. Quirks preserved: the four `door_*_small` arrays are
//! byte-identical, as are the two `window_*_small` ones, so the
//! small door/window tools all look the same in the original too.

use crate::art_provider::{selection_marker_bitmap, ArtBitmap, EditorSprite};

/// Every `pngfiles` array, in `pngfiles.h` declaration order:
/// original array name to the embedded PNG bytes.
const PNG_TABLE: &[(&str, &[u8])] = &[
    (
        "circular_1_png",
        include_bytes!("../assets/png/circular_1.png"),
    ),
    (
        "circular_1_small_png",
        include_bytes!("../assets/png/circular_1_small.png"),
    ),
    (
        "circular_2_png",
        include_bytes!("../assets/png/circular_2.png"),
    ),
    (
        "circular_2_small_png",
        include_bytes!("../assets/png/circular_2_small.png"),
    ),
    (
        "circular_3_png",
        include_bytes!("../assets/png/circular_3.png"),
    ),
    (
        "circular_3_small_png",
        include_bytes!("../assets/png/circular_3_small.png"),
    ),
    (
        "circular_4_png",
        include_bytes!("../assets/png/circular_4.png"),
    ),
    (
        "circular_4_small_png",
        include_bytes!("../assets/png/circular_4_small.png"),
    ),
    (
        "circular_5_png",
        include_bytes!("../assets/png/circular_5.png"),
    ),
    (
        "circular_5_small_png",
        include_bytes!("../assets/png/circular_5_small.png"),
    ),
    (
        "circular_6_png",
        include_bytes!("../assets/png/circular_6.png"),
    ),
    (
        "circular_6_small_png",
        include_bytes!("../assets/png/circular_6_small.png"),
    ),
    (
        "circular_7_png",
        include_bytes!("../assets/png/circular_7.png"),
    ),
    (
        "circular_7_small_png",
        include_bytes!("../assets/png/circular_7_small.png"),
    ),
    (
        "door_locked_png",
        include_bytes!("../assets/png/door_locked.png"),
    ),
    (
        "door_locked_small_png",
        include_bytes!("../assets/png/door_locked_small.png"),
    ),
    (
        "door_magic_png",
        include_bytes!("../assets/png/door_magic.png"),
    ),
    (
        "door_magic_small_png",
        include_bytes!("../assets/png/door_magic_small.png"),
    ),
    (
        "door_normal_png",
        include_bytes!("../assets/png/door_normal.png"),
    ),
    (
        "door_normal_small_png",
        include_bytes!("../assets/png/door_normal_small.png"),
    ),
    (
        "door_quest_png",
        include_bytes!("../assets/png/door_quest.png"),
    ),
    (
        "door_quest_small_png",
        include_bytes!("../assets/png/door_quest_small.png"),
    ),
    ("eraser_png", include_bytes!("../assets/png/eraser.png")),
    (
        "eraser_small_png",
        include_bytes!("../assets/png/eraser_small.png"),
    ),
    ("gem_edit_png", include_bytes!("../assets/png/gem_edit.png")),
    ("gem_move_png", include_bytes!("../assets/png/gem_move.png")),
    (
        "no_logout_png",
        include_bytes!("../assets/png/no_logout.png"),
    ),
    (
        "no_logout_small_png",
        include_bytes!("../assets/png/no_logout_small.png"),
    ),
    ("no_pvp_png", include_bytes!("../assets/png/no_pvp.png")),
    (
        "no_pvp_small_png",
        include_bytes!("../assets/png/no_pvp_small.png"),
    ),
    (
        "optional_border_png",
        include_bytes!("../assets/png/optional_border.png"),
    ),
    (
        "optional_border_small_png",
        include_bytes!("../assets/png/optional_border_small.png"),
    ),
    (
        "protection_zone_png",
        include_bytes!("../assets/png/protection_zone.png"),
    ),
    (
        "protection_zone_small_png",
        include_bytes!("../assets/png/protection_zone_small.png"),
    ),
    ("pvp_zone_png", include_bytes!("../assets/png/pvp_zone.png")),
    (
        "pvp_zone_small_png",
        include_bytes!("../assets/png/pvp_zone_small.png"),
    ),
    (
        "rectangular_1_png",
        include_bytes!("../assets/png/rectangular_1.png"),
    ),
    (
        "rectangular_1_small_png",
        include_bytes!("../assets/png/rectangular_1_small.png"),
    ),
    (
        "rectangular_2_png",
        include_bytes!("../assets/png/rectangular_2.png"),
    ),
    (
        "rectangular_2_small_png",
        include_bytes!("../assets/png/rectangular_2_small.png"),
    ),
    (
        "rectangular_3_png",
        include_bytes!("../assets/png/rectangular_3.png"),
    ),
    (
        "rectangular_3_small_png",
        include_bytes!("../assets/png/rectangular_3_small.png"),
    ),
    (
        "rectangular_4_png",
        include_bytes!("../assets/png/rectangular_4.png"),
    ),
    (
        "rectangular_4_small_png",
        include_bytes!("../assets/png/rectangular_4_small.png"),
    ),
    (
        "rectangular_5_png",
        include_bytes!("../assets/png/rectangular_5.png"),
    ),
    (
        "rectangular_5_small_png",
        include_bytes!("../assets/png/rectangular_5_small.png"),
    ),
    (
        "rectangular_6_png",
        include_bytes!("../assets/png/rectangular_6.png"),
    ),
    (
        "rectangular_6_small_png",
        include_bytes!("../assets/png/rectangular_6_small.png"),
    ),
    (
        "rectangular_7_png",
        include_bytes!("../assets/png/rectangular_7.png"),
    ),
    (
        "rectangular_7_small_png",
        include_bytes!("../assets/png/rectangular_7_small.png"),
    ),
    (
        "window_hatch_png",
        include_bytes!("../assets/png/window_hatch.png"),
    ),
    (
        "window_hatch_small_png",
        include_bytes!("../assets/png/window_hatch_small.png"),
    ),
    (
        "window_normal_png",
        include_bytes!("../assets/png/window_normal.png"),
    ),
    (
        "window_normal_small_png",
        include_bytes!("../assets/png/window_normal_small.png"),
    ),
];

/// The embedded PNG bytes for one original array name
/// (e.g. `"circular_1_png"`), `None` for an unknown name.
pub fn png_file(name: &str) -> Option<&'static [u8]> {
    PNG_TABLE
        .iter()
        .find(|(entry, _)| *entry == name)
        .map(|(_, bytes)| *bytes)
}

/// Every (array name, PNG bytes) pair, in declaration order.
pub fn png_files() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    PNG_TABLE.iter().copied()
}

/// `_wxGetBitmapFromMemory`: decode PNG bytes to RGBA, `None`
/// when the data is not a readable PNG (the original forces the
/// `"image/png"` handler, so other formats fail too).
pub fn bitmap_from_png_memory(bytes: &[u8]) -> Option<ArtBitmap> {
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = decoded.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    Some(ArtBitmap {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

/// Decode one embedded `pngfiles` image by array name.
pub fn png_bitmap(name: &str) -> Option<ArtBitmap> {
    bitmap_from_png_memory(png_file(name)?)
}

/// `SpriteSize` (`graphics.h`): the bitmap slots an editor sprite
/// can be drawn at. `Size64` exists in the enum
/// (`SPRITE_SIZE_64x64`) but `EditorSprite`'s constructor only
/// fills the 16/32 slots, so drawing an editor sprite at 64x64
/// reads an uninitialised slot in the original; here it is
/// `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpriteSize {
    Size16,
    Size32,
    Size64,
}

impl SpriteSize {
    pub fn px(self) -> u32 {
        match self {
            Self::Size16 => 16,
            Self::Size32 => 32,
            Self::Size64 => 64,
        }
    }
}

impl EditorSprite {
    /// The `pngfiles` arrays `loadEditorSprites` builds this
    /// sprite from: `(small, large)`, where `large` is `None`
    /// for the gems (their 32x32 bitmap is `nullptr`). `None`
    /// overall for the selection marker (XPM) and the seven
    /// indicator sprites (art provider).
    pub fn png_names(self) -> Option<(&'static str, Option<&'static str>)> {
        use EditorSprite::*;
        let pair = match self {
            BrushCd1x1 => ("circular_1_small_png", Some("circular_1_png")),
            BrushCd3x3 => ("circular_2_small_png", Some("circular_2_png")),
            BrushCd5x5 => ("circular_3_small_png", Some("circular_3_png")),
            BrushCd7x7 => ("circular_4_small_png", Some("circular_4_png")),
            BrushCd9x9 => ("circular_5_small_png", Some("circular_5_png")),
            BrushCd15x15 => ("circular_6_small_png", Some("circular_6_png")),
            BrushCd19x19 => ("circular_7_small_png", Some("circular_7_png")),
            BrushSd1x1 => ("rectangular_1_small_png", Some("rectangular_1_png")),
            BrushSd3x3 => ("rectangular_2_small_png", Some("rectangular_2_png")),
            BrushSd5x5 => ("rectangular_3_small_png", Some("rectangular_3_png")),
            BrushSd7x7 => ("rectangular_4_small_png", Some("rectangular_4_png")),
            BrushSd9x9 => ("rectangular_5_small_png", Some("rectangular_5_png")),
            BrushSd15x15 => ("rectangular_6_small_png", Some("rectangular_6_png")),
            BrushSd19x19 => ("rectangular_7_small_png", Some("rectangular_7_png")),
            OptionalBorderTool => ("optional_border_small_png", Some("optional_border_png")),
            Eraser => ("eraser_small_png", Some("eraser_png")),
            PzTool => ("protection_zone_small_png", Some("protection_zone_png")),
            PvpzTool => ("pvp_zone_small_png", Some("pvp_zone_png")),
            NologTool => ("no_logout_small_png", Some("no_logout_png")),
            NopvpTool => ("no_pvp_small_png", Some("no_pvp_png")),
            DoorNormal => ("door_normal_small_png", Some("door_normal_png")),
            DoorLocked => ("door_locked_small_png", Some("door_locked_png")),
            DoorMagic => ("door_magic_small_png", Some("door_magic_png")),
            DoorQuest => ("door_quest_small_png", Some("door_quest_png")),
            WindowNormal => ("window_normal_small_png", Some("window_normal_png")),
            WindowHatch => ("window_hatch_small_png", Some("window_hatch_png")),
            // Gems: 16x16 only, large bitmap is nullptr.
            SelectionGem => ("gem_edit_png", None),
            DrawingGem => ("gem_move_png", None),
            SelectionMarker
            | Monsters
            | Npcs
            | HouseExit
            | PickupableItem
            | MoveableItem
            | PickupableMoveableItem
            | AvoidableItem => return None,
        };
        Some(pair)
    }

    /// The bitmap `EditorSprite::DrawTo` would draw at `size`:
    /// the `pngfiles` image for brush/tool/door/window/gem
    /// sprites, the checkerboard for the selection marker, and
    /// the art-provider bitmap for the indicators (a
    /// `GameSprite` there, drawn from its single 32x32 image at
    /// any size). `None` draws nothing: gems at 32x32, and
    /// every editor sprite at 64x64.
    pub fn bitmap(self, size: SpriteSize) -> Option<ArtBitmap> {
        if let Some((small, large)) = self.png_names() {
            return match size {
                SpriteSize::Size16 => png_bitmap(small),
                SpriteSize::Size32 => png_bitmap(large?),
                SpriteSize::Size64 => None,
            };
        }
        if self == Self::SelectionMarker {
            return selection_marker_bitmap(size.px());
        }
        self.art_bitmap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_png_decodes_at_its_declared_size() {
        let mut small = 0;
        let mut large = 0;
        for (name, bytes) in png_files() {
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "{name}");
            let bitmap = bitmap_from_png_memory(bytes).expect(name);
            // `_small` and the gems are 16x16, the rest 32x32.
            let expected = if name.contains("_small_") || name.starts_with("gem_") {
                small += 1;
                16
            } else {
                large += 1;
                32
            };
            assert_eq!(
                (bitmap.width, bitmap.height),
                (expected, expected),
                "{name}"
            );
            assert_eq!(bitmap.rgba.len(), (expected * expected * 4) as usize);
            assert!(
                bitmap.rgba.chunks(4).any(|pixel| pixel[3] > 0),
                "{name} is fully transparent"
            );
            assert_eq!(png_file(name), Some(bytes));
            assert_eq!(png_bitmap(name), Some(bitmap));
        }
        assert_eq!((small, large), (28, 26));
        assert!(png_file("circular_8_png").is_none());
        assert!(png_bitmap("nope").is_none());
    }

    #[test]
    fn non_png_memory_is_null_bitmap() {
        assert!(bitmap_from_png_memory(b"").is_none());
        assert!(bitmap_from_png_memory(b"not a png at all").is_none());
        // A valid BMP still fails: the PNG handler is forced.
        let bmp: &[u8] = b"BM\x3a\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00\x28\x00\x00\x00\x01\x00\x00\x00\x01\x00\x00\x00\x01\x00\x18\x00\x00\x00\x00\x00\x04\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xff\x00\x00\x00";
        assert!(bitmap_from_png_memory(bmp).is_none());
        // Truncated PNG fails too.
        let full = png_file("eraser_png").unwrap();
        assert!(bitmap_from_png_memory(&full[..full.len() / 2]).is_none());
    }

    #[test]
    fn small_door_and_window_pngs_are_identical() {
        // Original quirk: one shared small door/window artwork.
        let door = png_file("door_normal_small_png").unwrap();
        for name in [
            "door_locked_small_png",
            "door_magic_small_png",
            "door_quest_small_png",
        ] {
            assert_eq!(png_file(name), Some(door), "{name}");
        }
        assert_eq!(
            png_file("window_normal_small_png"),
            png_file("window_hatch_small_png")
        );
        // The large variants do differ.
        assert_ne!(png_file("door_normal_png"), png_file("door_locked_png"));
        assert_ne!(png_file("window_normal_png"), png_file("window_hatch_png"));
    }

    #[test]
    fn editor_sprites_draw_their_pngs() {
        for sprite in EditorSprite::ALL {
            match sprite.png_names() {
                Some((small, large)) => {
                    let small_bitmap = sprite
                        .bitmap(SpriteSize::Size16)
                        .unwrap_or_else(|| panic!("{}", sprite.name()));
                    assert_eq!((small_bitmap.width, small_bitmap.height), (16, 16));
                    assert_eq!(Some(small_bitmap), png_bitmap(small));
                    match large {
                        Some(large) => {
                            let large_bitmap = sprite
                                .bitmap(SpriteSize::Size32)
                                .unwrap_or_else(|| panic!("{}", sprite.name()));
                            assert_eq!((large_bitmap.width, large_bitmap.height), (32, 32));
                            assert_eq!(Some(large_bitmap), png_bitmap(large));
                        }
                        // Gems draw nothing at 32x32.
                        None => assert!(sprite.bitmap(SpriteSize::Size32).is_none()),
                    }
                    assert!(sprite.bitmap(SpriteSize::Size64).is_none());
                }
                None => {
                    // Marker checkerboard / indicator art bitmap.
                    assert!(
                        sprite.bitmap(SpriteSize::Size16).is_some(),
                        "{}",
                        sprite.name()
                    );
                    assert!(
                        sprite.bitmap(SpriteSize::Size32).is_some(),
                        "{}",
                        sprite.name()
                    );
                }
            }
        }
        assert_eq!(
            EditorSprite::SelectionGem.png_names(),
            Some(("gem_edit_png", None))
        );
        assert_eq!(
            EditorSprite::DrawingGem.png_names(),
            Some(("gem_move_png", None))
        );
        assert_eq!(
            EditorSprite::BrushCd9x9.bitmap(SpriteSize::Size32),
            png_bitmap("circular_5_png")
        );
        assert_eq!(
            EditorSprite::Eraser.bitmap(SpriteSize::Size16),
            png_bitmap("eraser_small_png")
        );
        assert_eq!(SpriteSize::Size16.px(), 16);
        assert_eq!(SpriteSize::Size64.px(), 64);
    }
}
