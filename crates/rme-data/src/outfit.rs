//! Creature outfit rendering: which sprites make up a look
//! (`MapDrawer::BlitCreature`) and how the template layer recolours
//! them (`GameSprite::OutfitImage::getRGBAData` / `colorizePixel` in
//! `graphics.cpp`).
//!
//! An outfit appearance's first frame group is the idle group the
//! original loads (`loadOutfitSpriteMetadata`); pattern_x is the
//! direction (north/east/south/west = 0..3), pattern_y the addon
//! rows (row 0 = base, row n+1 drawn when addon bit n is set) and
//! layers 2 means base + colour template. The template sprite is
//! always the next sprite in the list, falling back to the base
//! itself at the end of the list — for single-layer monster looks
//! that is the next direction's sprite, which in practice carries
//! no pure template colours, so the recolour is a no-op there,
//! exactly as in the original.

use crate::appearances::Appearance;
use crate::creatures::Outfit;
use crate::sprites::SpriteImage;

/// Direction a palette/canvas creature faces when the map does not
/// say (`SOUTH` in `enums.h`; spawn creatures default to it too).
pub const DIRECTION_SOUTH: i32 = 2;
/// Look type drawn for a creature with look type 0
/// (`BlitCreature` / `MonsterListBox::DrawMonsterSprite`).
pub const FALLBACK_LOOK_TYPE: i32 = 197;

/// All 133 template colours (`TemplateOutfitLookupTable`), RGB.
pub const TEMPLATE_COLORS: [u32; 133] = [
    0xFFFFFF, 0xFFD4BF, 0xFFE9BF, 0xFFFFBF, 0xE9FFBF, 0xD4FFBF, 0xBFFFBF, 0xBFFFD4, 0xBFFFE9,
    0xBFFFFF, 0xBFE9FF, 0xBFD4FF, 0xBFBFFF, 0xD4BFFF, 0xE9BFFF, 0xFFBFFF, 0xFFBFE9, 0xFFBFD4,
    0xFFBFBF, 0xDADADA, 0xBF9F8F, 0xBFAF8F, 0xBFBF8F, 0xAFBF8F, 0x9FBF8F, 0x8FBF8F, 0x8FBF9F,
    0x8FBFAF, 0x8FBFBF, 0x8FAFBF, 0x8F9FBF, 0x8F8FBF, 0x9F8FBF, 0xAF8FBF, 0xBF8FBF, 0xBF8FAF,
    0xBF8F9F, 0xBF8F8F, 0xB6B6B6, 0xBF7F5F, 0xBFAF8F, 0xBFBF5F, 0x9FBF5F, 0x7FBF5F, 0x5FBF5F,
    0x5FBF7F, 0x5FBF9F, 0x5FBFBF, 0x5F9FBF, 0x5F7FBF, 0x5F5FBF, 0x7F5FBF, 0x9F5FBF, 0xBF5FBF,
    0xBF5F9F, 0xBF5F7F, 0xBF5F5F, 0x919191, 0xBF6A3F, 0xBF943F, 0xBFBF3F, 0x94BF3F, 0x6ABF3F,
    0x3FBF3F, 0x3FBF6A, 0x3FBF94, 0x3FBFBF, 0x3F94BF, 0x3F6ABF, 0x3F3FBF, 0x6A3FBF, 0x943FBF,
    0xBF3FBF, 0xBF3F94, 0xBF3F6A, 0xBF3F3F, 0x6D6D6D, 0xFF5500, 0xFFAA00, 0xFFFF00, 0xAAFF00,
    0x54FF00, 0x00FF00, 0x00FF54, 0x00FFAA, 0x00FFFF, 0x00A9FF, 0x0055FF, 0x0000FF, 0x5500FF,
    0xA900FF, 0xFE00FF, 0xFF00AA, 0xFF0055, 0xFF0000, 0x484848, 0xBF3F00, 0xBF7F00, 0xBFBF00,
    0x7FBF00, 0x3FBF00, 0x00BF00, 0x00BF3F, 0x00BF7F, 0x00BFBF, 0x007FBF, 0x003FBF, 0x0000BF,
    0x3F00BF, 0x7F00BF, 0xBF00BF, 0xBF007F, 0xBF003F, 0xBF0000, 0x242424, 0x7F2A00, 0x7F5500,
    0x7F7F00, 0x557F00, 0x2A7F00, 0x007F00, 0x007F2A, 0x007F55, 0x007F7F, 0x00547F, 0x002A7F,
    0x00007F, 0x2A007F, 0x54007F, 0x7F007F, 0x7F0055, 0x7F002A, 0x7F0000,
];

/// Template colour for a look colour index. The original resets an
/// index past the table to 0 (its `>` check lets exactly 133 read
/// out of bounds; negative indices are unchecked too) — both are
/// clamped to 0 here.
pub fn template_color(index: i32) -> u32 {
    usize::try_from(index)
        .ok()
        .and_then(|index| TEMPLATE_COLORS.get(index).copied())
        .unwrap_or(TEMPLATE_COLORS[0])
}

/// One sprite of a drawn outfit: the base sprite and the template
/// sprite that recolours it (`OutfitImage`'s sprite + next entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutfitSprite {
    /// Index into the appearance's sprite id list.
    pub index: usize,
    pub sprite_id: u32,
    pub template_sprite_id: u32,
}

impl Appearance {
    /// Sprite count the original allocates for an outfit
    /// (`loadOutfitSpriteMetadata`): layers × patterns × phases of
    /// the first frame group.
    pub fn outfit_sprite_count(&self) -> usize {
        let Some(info) = self.outfit_sprite_info() else {
            return 0;
        };
        let phases = info.animation.as_ref().map_or(1, |animation| {
            usize::from(animation.phases.len() as u8).max(1)
        });
        // Raw dimensions, as in the original: only the phase count
        // is clamped to at least 1, a zero layer/pattern dimension
        // allocates no sprites at all. GameSprite dimensions are
        // uint8_t, so values past 255 truncate first.
        usize::from(info.layers as u8)
            * usize::from(info.pattern_width as u8)
            * usize::from(info.pattern_height as u8)
            * usize::from(info.pattern_depth as u8)
            * phases
    }

    /// Sprite info of the first frame group (the idle group outfits
    /// are drawn from), unlike [`Appearance::sprite_info`] where the
    /// last group wins for objects. Strictly the first group: when
    /// it carries no sprite info the original loads the protobuf
    /// defaults (zero dimensions, no sprites) and never looks at
    /// later groups.
    pub fn outfit_sprite_info(&self) -> Option<&crate::appearances::SpriteInfo> {
        self.frame_groups
            .first()
            .and_then(|group| group.sprite_info.as_ref())
    }

    /// Sprites `BlitCreature` draws for this outfit appearance at
    /// `direction` (0..3) with `addon` bits: the base sprite, then
    /// one per set addon row, in draw order. Empty when the base
    /// index falls outside the sprite list, as in the original.
    pub fn outfit_sprites(&self, direction: i32, addon: i32) -> Vec<OutfitSprite> {
        let Some(info) = self.outfit_sprite_info() else {
            return Vec::new();
        };
        let layers = usize::from(info.layers as u8);
        let pattern_x = usize::from(info.pattern_width as u8);
        let pattern_y = usize::from(info.pattern_height as u8);
        let count = self.outfit_sprite_count();
        let sprite_at = |index: usize| -> Option<OutfitSprite> {
            if index >= count {
                return None;
            }
            // spriteList is padded to `count` with protobuf defaults
            // (0) when the file lists fewer ids.
            let sprite_id = info.sprite_ids.get(index).copied().unwrap_or(0);
            let template_index = if index + 1 < count { index + 1 } else { index };
            let template_sprite_id = info.sprite_ids.get(template_index).copied().unwrap_or(0);
            Some(OutfitSprite {
                index,
                sprite_id,
                template_sprite_id,
            })
        };
        let direction = usize::try_from(direction).unwrap_or(usize::MAX);
        let Some(base) = direction.checked_mul(layers).and_then(sprite_at) else {
            return Vec::new();
        };
        let mut sprites = vec![base];
        for row in 1..pattern_y {
            // Addon bits live in an i32; rows past 31 have no bit
            // (the original shifts into UB there).
            if row > 31 || addon & (1 << (row - 1)) == 0 {
                continue;
            }
            let index = (row * pattern_x + direction) * layers;
            if let Some(sprite) = sprite_at(index) {
                sprites.push(sprite);
            }
        }
        sprites
    }
}

/// Recolour `base` by its template sprite (`getRGBAData`): template
/// yellow marks head pixels, red body, green legs, blue feet; each
/// marked pixel is multiplied channel-wise by the outfit's template
/// colour for that part. Both images are BGRA; a missing or
/// differently sized template leaves the base unchanged (the
/// original reads the template at the base's size unchecked).
pub fn colorize_outfit_sprite(
    base: &SpriteImage,
    template: Option<&SpriteImage>,
    outfit: &Outfit,
) -> SpriteImage {
    let mut out = base.clone();
    let Some(template) =
        template.filter(|template| template.width == base.width && template.height == base.height)
    else {
        return out;
    };
    let colors = [
        template_color(outfit.look_head),
        template_color(outfit.look_body),
        template_color(outfit.look_legs),
        template_color(outfit.look_feet),
    ];
    for (pixel, mark) in out
        .pixels
        .chunks_exact_mut(4)
        .zip(template.pixels.chunks_exact(4))
    {
        // BGRA in both images.
        let (t_blue, t_green, t_red) = (mark[0] != 0, mark[1] != 0, mark[2] != 0);
        let part = match (t_red, t_green, t_blue) {
            (true, true, false) => 0,  // yellow => head
            (true, false, false) => 1, // red => body
            (false, true, false) => 2, // green => legs
            (false, false, true) => 3, // blue => feet
            _ => continue,
        };
        let color = colors[part];
        let (red, green, blue) = ((color >> 16) as u8, (color >> 8) as u8, color as u8);
        // colorizePixel: truncating float multiply per channel.
        pixel[2] = (f32::from(pixel[2]) * (f32::from(red) / 255.0)) as u8;
        pixel[1] = (f32::from(pixel[1]) * (f32::from(green) / 255.0)) as u8;
        pixel[0] = (f32::from(pixel[0]) * (f32::from(blue) / 255.0)) as u8;
    }
    out
}

/// Alpha-composite `over` onto `base` (same size; addon sprites over
/// the base outfit sprite, as successive GL blits would). Magenta
/// sheet background counts as transparent whatever its alpha says.
pub fn composite_over(base: &mut SpriteImage, over: &SpriteImage) {
    if base.width != over.width || base.height != over.height {
        return;
    }
    for (dst, src) in base
        .pixels
        .chunks_exact_mut(4)
        .zip(over.pixels.chunks_exact(4))
    {
        if src[0] == 0xFF && src[1] == 0x00 && src[2] == 0xFF {
            continue;
        }
        let alpha = u32::from(src[3]);
        if alpha == 0 {
            continue;
        }
        if alpha == 255 {
            dst.copy_from_slice(src);
            continue;
        }
        let inverse = 255 - alpha;
        for channel in 0..3 {
            dst[channel] =
                ((u32::from(src[channel]) * alpha + u32::from(dst[channel]) * inverse) / 255) as u8;
        }
        dst[3] = (alpha + u32::from(dst[3]) * inverse / 255) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearances::{FrameGroup, SpriteAnimation, SpriteInfo, SpritePhase};

    fn outfit_appearance(layers: u32, pattern_y: u32, sprite_ids: Vec<u32>) -> Appearance {
        Appearance {
            id: 128,
            frame_groups: vec![
                FrameGroup {
                    fixed_frame_group: 0,
                    id: 0,
                    sprite_info: Some(SpriteInfo {
                        pattern_width: 4,
                        pattern_height: pattern_y,
                        pattern_depth: 1,
                        layers,
                        sprite_ids,
                        ..SpriteInfo::default()
                    }),
                },
                // Moving group must not win for outfits.
                FrameGroup {
                    fixed_frame_group: 1,
                    id: 1,
                    sprite_info: Some(SpriteInfo {
                        pattern_width: 4,
                        pattern_height: 1,
                        pattern_depth: 1,
                        layers: 1,
                        sprite_ids: vec![900],
                        ..SpriteInfo::default()
                    }),
                },
            ],
            ..Appearance::default()
        }
    }

    #[test]
    fn outfit_sprites_follow_blit_creature_indices() {
        // 2 layers (base+template), 4 directions, 3 addon rows.
        let ids: Vec<u32> = (100..100 + 2 * 4 * 3).collect();
        let appearance = outfit_appearance(2, 3, ids);
        assert_eq!(appearance.outfit_sprite_count(), 24);
        // South, no addons: base index 2*2, template next.
        assert_eq!(
            appearance.outfit_sprites(DIRECTION_SOUTH, 0),
            vec![OutfitSprite {
                index: 4,
                sprite_id: 104,
                template_sprite_id: 105,
            }]
        );
        // Both addons: rows 1 and 2 at (row*4+2)*2.
        let sprites = appearance.outfit_sprites(DIRECTION_SOUTH, 0b11);
        assert_eq!(
            sprites
                .iter()
                .map(|sprite| sprite.index)
                .collect::<Vec<_>>(),
            vec![4, 12, 20]
        );
        assert_eq!(sprites[2].template_sprite_id, 121);
        // Addon bit beyond the rows is ignored; bad direction is empty.
        assert_eq!(appearance.outfit_sprites(0, 0b100).len(), 1);
        // Direction past the list is empty (direction 4 would land on
        // the first addon row, as in the original's unchecked index).
        assert!(appearance.outfit_sprites(12, 0).is_empty());
        assert!(appearance.outfit_sprites(-1, 0).is_empty());
    }

    #[test]
    fn single_layer_look_template_is_next_sprite() {
        let appearance = outfit_appearance(1, 1, vec![10, 11, 12, 13]);
        assert_eq!(
            appearance.outfit_sprites(3, 0),
            vec![OutfitSprite {
                index: 3,
                sprite_id: 13,
                // Last entry: template falls back to itself.
                template_sprite_id: 13,
            }]
        );
        // Fewer ids than the count pads with 0 like protobuf defaults.
        let short = outfit_appearance(1, 1, vec![10]);
        assert_eq!(short.outfit_sprites(2, 0)[0].sprite_id, 0);
    }

    #[test]
    fn phases_count_toward_sprite_count() {
        let mut appearance = outfit_appearance(1, 1, vec![10, 11, 12, 13]);
        appearance.frame_groups[0]
            .sprite_info
            .as_mut()
            .unwrap()
            .animation = Some(SpriteAnimation {
            phases: vec![SpritePhase::default(); 3],
            ..SpriteAnimation::default()
        });
        assert_eq!(appearance.outfit_sprite_count(), 12);
    }

    #[test]
    fn first_frame_group_and_zero_dimensions_are_strict() {
        // First group without sprite info: later groups are never
        // consulted (loadOutfitSpriteMetadata reads group 0 only).
        let mut appearance = outfit_appearance(2, 3, (100..124).collect());
        appearance.frame_groups[0].sprite_info = None;
        assert!(appearance.outfit_sprite_info().is_none());
        assert_eq!(appearance.outfit_sprite_count(), 0);
        assert!(appearance.outfit_sprites(DIRECTION_SOUTH, 0b11).is_empty());
        // Zero layers/patterns allocate nothing (only the phase
        // count is clamped to 1 in the original).
        let zero = outfit_appearance(0, 3, vec![10, 11, 12]);
        assert_eq!(zero.outfit_sprite_count(), 0);
        assert!(zero.outfit_sprites(DIRECTION_SOUTH, 0).is_empty());
    }

    fn image(pixels: &[[u8; 4]]) -> SpriteImage {
        SpriteImage {
            width: pixels.len() as u32,
            height: 1,
            pixels: pixels.concat(),
        }
    }

    #[test]
    fn colorize_marks_head_body_legs_feet() {
        // Base grey 0xBF everywhere; template marks in BGRA:
        // yellow, red, green, blue, magenta (unmarked), white.
        let base = image(&[[0xBF, 0xBF, 0xBF, 255]; 6]);
        let template = image(&[
            [0, 255, 255, 255],
            [0, 0, 255, 255],
            [0, 255, 0, 255],
            [255, 0, 0, 255],
            [255, 0, 255, 0],
            [255, 255, 255, 255],
        ]);
        let outfit = Outfit {
            look_head: 94, // 0xFF0000
            look_body: 82, // 0x00FF00
            look_legs: 88, // 0x0000FF
            look_feet: 0,  // 0xFFFFFF, unchanged
            ..Outfit::default()
        };
        let out = colorize_outfit_sprite(&base, Some(&template), &outfit);
        let pixel = |at: usize| &out.pixels[at * 4..at * 4 + 4];
        assert_eq!(pixel(0), [0, 0, 0xBF, 255], "head tinted red");
        assert_eq!(pixel(1), [0, 0xBF, 0, 255], "body tinted green");
        assert_eq!(pixel(2), [0xBF, 0, 0, 255], "legs tinted blue");
        assert_eq!(pixel(3), [0xBF, 0xBF, 0xBF, 255], "feet white");
        assert_eq!(pixel(4), [0xBF, 0xBF, 0xBF, 255], "magenta unmarked");
        assert_eq!(pixel(5), [0xBF, 0xBF, 0xBF, 255], "white unmarked");
        // Out-of-range colour index clamps to white (index 0).
        assert_eq!(template_color(133), 0xFFFFFF);
        assert_eq!(template_color(-1), 0xFFFFFF);
        assert_eq!(template_color(132), 0x7F0000);
        // No template / wrong size: unchanged.
        assert_eq!(colorize_outfit_sprite(&base, None, &outfit), base);
        let small = image(&[[0, 0, 255, 255]]);
        assert_eq!(colorize_outfit_sprite(&base, Some(&small), &outfit), base);
    }

    #[test]
    fn composite_over_blends_addons() {
        let mut base = image(&[[10, 20, 30, 255], [10, 20, 30, 255], [0, 0, 0, 0]]);
        let over = image(&[
            [255, 0, 255, 255], // magenta background: skipped
            [110, 120, 130, 128],
            [50, 60, 70, 255],
        ]);
        composite_over(&mut base, &over);
        assert_eq!(&base.pixels[0..4], &[10, 20, 30, 255]);
        assert_eq!(&base.pixels[4..8], &[60, 70, 80, 255]);
        assert_eq!(&base.pixels[8..12], &[50, 60, 70, 255]);
    }
}
