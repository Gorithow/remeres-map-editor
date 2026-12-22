//! `appearances.dat` — the protobuf appearance database of Tibia 11+
//! clients, mirroring `source/protobuf/appearances.proto` from the
//! original editor. Hand-rolled wire-format decoding: no protoc needed,
//! unknown fields are counted instead of failing the load.

use std::collections::HashMap;

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WireValue<'a> {
    Varint(u64),
    Fixed64(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
}

struct Fields<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Fields<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    fn varint(&mut self) -> Result<u64> {
        let mut value: u64 = 0;
        for shift in (0..64).step_by(7) {
            let byte = *self
                .data
                .get(self.offset)
                .ok_or(Error::Invalid("truncated protobuf varint"))?;
            self.offset += 1;
            value |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(Error::Invalid("protobuf varint too long"))
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self
            .offset
            .checked_add(count)
            .ok_or(Error::Invalid("protobuf length overflow"))?;
        let slice = self
            .data
            .get(self.offset..end)
            .ok_or(Error::Invalid("truncated protobuf field"))?;
        self.offset = end;
        Ok(slice)
    }

    fn next(&mut self) -> Result<Option<(u32, WireValue<'a>)>> {
        if self.offset >= self.data.len() {
            return Ok(None);
        }
        let tag = self.varint()?;
        let field = (tag >> 3) as u32;
        let value = match tag & 0x7 {
            0 => WireValue::Varint(self.varint()?),
            1 => WireValue::Fixed64(u64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            2 => {
                let len = usize::try_from(self.varint()?)
                    .map_err(|_| Error::Invalid("protobuf length overflow"))?;
                WireValue::Bytes(self.take(len)?)
            }
            5 => WireValue::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            _ => return Err(Error::Invalid("unsupported protobuf wire type")),
        };
        Ok(Some((field, value)))
    }
}

fn as_u32(value: WireValue<'_>) -> Option<u32> {
    match value {
        WireValue::Varint(v) => Some(v as u32),
        _ => None,
    }
}

fn as_bool(value: WireValue<'_>) -> Option<bool> {
    match value {
        WireValue::Varint(v) => Some(v != 0),
        _ => None,
    }
}

fn as_bytes<'a>(value: WireValue<'a>) -> Option<&'a [u8]> {
    match value {
        WireValue::Bytes(bytes) => Some(bytes),
        _ => None,
    }
}

fn as_string(value: WireValue<'_>) -> Option<String> {
    as_bytes(value).map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}

/// First varint subfield of a small wrapper message (bank, light, ...).
fn sub_u32(data: &[u8], wanted: u32) -> Option<u32> {
    let mut fields = Fields::new(data);
    while let Ok(Some((field, value))) = fields.next() {
        if field == wanted {
            return as_u32(value);
        }
    }
    None
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpritePhase {
    pub duration_min: u32,
    pub duration_max: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpriteAnimation {
    pub default_start_phase: u32,
    pub synchronized: bool,
    pub random_start_phase: bool,
    pub loop_type: i32,
    pub loop_count: u32,
    pub phases: Vec<SpritePhase>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpriteInfo {
    pub pattern_width: u32,
    pub pattern_height: u32,
    pub pattern_depth: u32,
    pub layers: u32,
    pub sprite_ids: Vec<u32>,
    pub bounding_square: u32,
    pub animation: Option<SpriteAnimation>,
    pub is_opaque: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrameGroup {
    /// 0 = outfit idle, 1 = outfit moving, 2 = object initial.
    pub fixed_frame_group: u32,
    pub id: u32,
    pub sprite_info: Option<SpriteInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppearanceFlags {
    pub bank_waypoints: Option<u32>,
    pub clip: bool,
    pub bottom: bool,
    pub top: bool,
    /// Presence of the clip/bottom/top fields: the original
    /// stamps `alwaysOnBottom` from `has_clip()` etc., even
    /// when the value itself is false.
    pub clip_present: bool,
    pub bottom_present: bool,
    pub top_present: bool,
    pub container: bool,
    pub cumulative: bool,
    pub usable: bool,
    pub forceuse: bool,
    pub multiuse: bool,
    pub write_max_text_length: Option<u32>,
    pub write_once_max_text_length: Option<u32>,
    pub liquidpool: bool,
    pub unpass: bool,
    pub unmove: bool,
    pub unsight: bool,
    pub avoid: bool,
    pub no_movement_animation: bool,
    pub take: bool,
    pub liquidcontainer: bool,
    pub hang: bool,
    /// 1 = south, 2 = east.
    pub hook_direction: Option<u32>,
    pub rotate: bool,
    pub light: Option<(u32, u32)>, // (brightness, color)
    pub dont_hide: bool,
    pub translucent: bool,
    pub shift: Option<(u32, u32)>,
    pub height_elevation: Option<u32>,
    pub lying_object: bool,
    pub animate_always: bool,
    pub automap_color: Option<u32>,
    pub lenshelp_id: Option<u32>,
    pub fullbank: bool,
    pub ignore_look: bool,
    pub clothes_slot: Option<u32>,
    pub default_action: Option<u32>,
    pub wrap: bool,
    pub unwrap: bool,
    pub topeffect: bool,
    pub corpse: bool,
    pub player_corpse: bool,
    pub ammo: bool,
    pub show_off_socket: bool,
    pub reportable: bool,
    /// Fields present in the file but not modelled above (market, npc sale
    /// data, cyclopedia, ...), kept as `(field number, raw bytes/varint)`.
    pub unmodelled_fields: usize,
}

impl AppearanceFlags {
    pub fn is_ground(&self) -> bool {
        self.bank_waypoints.is_some()
    }

    pub fn is_container(&self) -> bool {
        self.container
    }

    pub fn always_on_top_order(&self) -> u32 {
        // `loadFromProtobuf` order: clip 1, top 3, bottom 2.
        if self.clip {
            1
        } else if self.top {
            3
        } else if self.bottom {
            2
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Appearance {
    pub id: u32,
    pub frame_groups: Vec<FrameGroup>,
    pub flags: Option<AppearanceFlags>,
    pub name: String,
    pub description: String,
}

/// Which wall a hangable item hangs on (`HOOK_SOUTH` / `HOOK_EAST` tile
/// properties in the original); selects the hangable pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HangHook {
    South,
    East,
}

/// Sprite subtype bucket for a stackable count (`MapDrawer::BlitItem`).
pub fn stackable_subtype(count: u8) -> usize {
    match count {
        0..=1 => 0,
        2 => 1,
        3 => 2,
        4 => 3,
        5..=9 => 4,
        10..=24 => 5,
        25..=49 => 6,
        _ => 7,
    }
}

/// Sprite subtype for a liquid id (`Item::liquidSubTypeToSpriteSubType`).
pub fn liquid_subtype(liquid: u8) -> usize {
    match liquid {
        1 => 1,                        // water
        5 | 11 => 2,                   // blood, life fluid
        3 | 4 | 7 | 13 | 16 | 17 => 3, // beer, mud, oil, rum, mead, tea
        6 => 4,                        // slime
        8 | 12 | 14 => 5,              // urine, lemonade, fruit juice
        9 | 15 => 6,                   // milk, coconut milk
        10 | 2 => 7,                   // mana fluid, wine
        18 => 8,                       // ink
        20 => 9,                       // chocolate
        19 => 10,                      // candy
        _ => 0,
    }
}

impl Appearance {
    /// `spriteList[0]`: the first sprite of the last frame group
    /// (see [`Appearance::sprite_info`]).
    pub fn first_sprite_id(&self) -> Option<u32> {
        self.sprite_info()
            .and_then(|info| info.sprite_ids.first().copied())
    }

    /// Sprite info the original ends up with: `loadFromProtobuf`
    /// walks the frame groups overwriting pattern/layers/sprite
    /// ids, so the last group wins for objects — strictly the last
    /// group, even when it carries no sprite info (then the
    /// protobuf defaults, zero dimensions, win).
    pub fn sprite_info(&self) -> Option<&SpriteInfo> {
        self.frame_groups
            .last()
            .and_then(|group| group.sprite_info.as_ref())
    }

    /// Animation the original ends up with: phases append across
    /// frame groups, and only a group with phases stamps the
    /// start/loop/sync settings (`loadFromProtobuf`).
    pub fn merged_animation(&self) -> Option<SpriteAnimation> {
        let mut merged: Option<SpriteAnimation> = None;
        for group in &self.frame_groups {
            let Some(animation) = group
                .sprite_info
                .as_ref()
                .and_then(|info| info.animation.as_ref())
            else {
                continue;
            };
            if animation.phases.is_empty() {
                continue;
            }
            match &mut merged {
                None => merged = Some(animation.clone()),
                Some(merged) => {
                    merged.default_start_phase = animation.default_start_phase;
                    merged.synchronized = animation.synchronized;
                    merged.random_start_phase = animation.random_start_phase;
                    merged.loop_type = animation.loop_type;
                    merged.loop_count = animation.loop_count;
                    merged.phases.extend(animation.phases.iter().cloned());
                }
            }
        }
        merged
    }

    /// Elevation (`flags.height.elevation`) added to the draw position of
    /// whatever is drawn after this item on the same tile.
    pub fn draw_elevation(&self) -> u32 {
        // `draw_height` is a uint16_t in the original (truncation,
        // not clamping).
        self.flags
            .as_ref()
            .and_then(|flags| flags.height_elevation)
            .map_or(0, |elevation| u32::from(elevation as u16))
    }

    /// `flags.shift` draw offset in sprite pixels.
    pub fn draw_shift(&self) -> (u32, u32) {
        self.flags
            .as_ref()
            .and_then(|flags| flags.shift)
            .unwrap_or((0, 0))
    }

    /// Sprite id for this appearance at a map position, mirroring
    /// `MapDrawer::BlitItem` + `GameSprite::getIndex`/`getSpriteID`:
    /// pattern from position modulo pattern size, subtype override for
    /// stackable (count buckets) and splash/fluid (liquid) items,
    /// hangable pattern from the hook, index wrapped by the
    /// allocated sprite count (`getSpriteID`). `subtype` is the
    /// item count / liquid id when known.
    pub fn sprite_id_for(
        &self,
        x: i32,
        y: i32,
        z: i32,
        subtype: Option<u8>,
        hook: Option<HangHook>,
    ) -> Option<u32> {
        self.sprite_id_for_frame(x, y, z, subtype, hook, 0)
    }

    /// Like [`Appearance::sprite_id_for`] at animation phase `frame`
    /// (`Item::getFrame` feeding `GameSprite::getIndex`, whose phase
    /// is taken modulo the phase count). The subtype override ignores
    /// the frame, as in the original: a stackable/splash index is the
    /// whole sprite index.
    pub fn sprite_id_for_frame(
        &self,
        x: i32,
        y: i32,
        z: i32,
        subtype: Option<u8>,
        hook: Option<HangHook>,
        frame: usize,
    ) -> Option<u32> {
        let info = self.sprite_info()?;
        if info.sprite_ids.is_empty() {
            return None;
        }
        let flags = self.flags.as_ref();
        // BlitItem priority: splash/fluid, then hangable, then
        // stackable — a hangable stackable takes the hook pattern,
        // not the count bucket.
        let subtype_index = match flags {
            Some(flags) if flags.liquidpool || flags.liquidcontainer => {
                Some(liquid_subtype(subtype.unwrap_or(0)))
            }
            Some(flags) if flags.cumulative && !flags.hang => {
                Some(stackable_subtype(subtype.unwrap_or(1)))
            }
            _ => None,
        };
        // GameSprite dimensions are uint8_t: values past 255
        // truncate, and a dimension truncating to 0 allocates no
        // sprites (the original divides by it / by numsprites).
        let pattern_width = info.pattern_width as u8;
        let pattern_height = info.pattern_height as u8;
        let pattern_depth = info.pattern_depth as u8;
        let layers_u8 = info.layers as u8;
        if pattern_width == 0 || pattern_height == 0 || pattern_depth == 0 || layers_u8 == 0 {
            return None;
        }
        let layers = i64::from(layers_u8);
        // sprite_phase_size is a uint8_t over the merged phases.
        let phases = self.merged_animation().map_or(1, |animation| {
            usize::from(animation.phases.len() as u8).max(1)
        });
        // `numsprites` (`loadItemSpriteMetadata`): the wrap bound in
        // `getSpriteID` is this count, not the id list length — the
        // original pads the list to it with protobuf defaults (0),
        // and ids past it are unreachable.
        let numsprites = (layers as usize)
            * usize::from(pattern_width)
            * usize::from(pattern_height)
            * usize::from(pattern_depth)
            * phases;
        let index: i64 = match subtype_index {
            Some(index) => index as i64,
            None => {
                let pattern_x = if flags.is_some_and(|flags| flags.hang) {
                    match hook {
                        Some(HangHook::South) => 1,
                        Some(HangHook::East) => 2,
                        None => 0,
                    }
                } else {
                    pattern(x, u32::from(pattern_width))
                };
                let pattern_y = pattern(y, u32::from(pattern_height));
                let pattern_z = pattern(z, u32::from(pattern_depth));
                // Layer 0, as in BlitItem.
                // getIndex: (((frame*pz + z)*py + y)*px + x)*layers + layer
                let frame_z = (frame % phases) as i64 * i64::from(pattern_depth) + pattern_z;
                let frame_zy = frame_z * i64::from(pattern_height) + pattern_y;
                (frame_zy * i64::from(pattern_width) + pattern_x) * layers
            }
        };
        // `getSpriteID` casts the signed index to uint32 first, so a
        // negative pattern (position left of/above the origin) wraps
        // from the top of the uint32 range, not euclidean-style.
        let mut index = index as i32 as u32 as usize;
        if index >= numsprites {
            index = if numsprites == 1 {
                0
            } else {
                index % numsprites
            };
        }
        info.sprite_ids.get(index).copied().filter(|id| *id != 0)
    }
}

fn pattern(position: i32, size: u32) -> i64 {
    // C++ `%`: negative positions give negative patterns.
    i64::from(position % size.max(1) as i32)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpecialMeaningIds {
    pub gold_coin_id: u32,
    pub platinum_coin_id: u32,
    pub crystal_coin_id: u32,
    pub tibia_coin_id: u32,
    pub stamped_letter_id: u32,
    pub supply_stash_id: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Appearances {
    pub objects: Vec<Appearance>,
    pub outfits: Vec<Appearance>,
    pub effects: Vec<Appearance>,
    pub missiles: Vec<Appearance>,
    pub special_meaning_ids: Option<SpecialMeaningIds>,
    /// id -> index into `objects` (last duplicate wins, as in the
    /// original's item database). Built by `parse`; a linear scan per
    /// tile would not survive a real map.
    object_index: HashMap<u32, usize>,
    outfit_index: HashMap<u32, usize>,
}

impl Appearances {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut appearances = Appearances::default();
        let mut fields = Fields::new(data);
        while let Some((field, value)) = fields.next()? {
            let Some(bytes) = as_bytes(value) else {
                continue;
            };
            match field {
                1 => appearances.objects.push(parse_appearance(bytes)?),
                2 => appearances.outfits.push(parse_appearance(bytes)?),
                3 => appearances.effects.push(parse_appearance(bytes)?),
                4 => appearances.missiles.push(parse_appearance(bytes)?),
                5 => {
                    appearances.special_meaning_ids = Some(SpecialMeaningIds {
                        gold_coin_id: sub_u32(bytes, 1).unwrap_or_default(),
                        platinum_coin_id: sub_u32(bytes, 2).unwrap_or_default(),
                        crystal_coin_id: sub_u32(bytes, 3).unwrap_or_default(),
                        tibia_coin_id: sub_u32(bytes, 4).unwrap_or_default(),
                        stamped_letter_id: sub_u32(bytes, 5).unwrap_or_default(),
                        supply_stash_id: sub_u32(bytes, 6).unwrap_or_default(),
                    });
                }
                _ => {}
            }
        }
        appearances.object_index = appearances
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id, index))
            .collect();
        appearances.outfit_index = appearances
            .outfits
            .iter()
            .enumerate()
            .map(|(index, outfit)| (outfit.id, index))
            .collect();
        Ok(appearances)
    }

    pub fn object(&self, id: u32) -> Option<&Appearance> {
        match self.object_index.get(&id) {
            Some(index) => self.objects.get(*index),
            // Hand-built values have no index; fall back to a scan.
            None if self.object_index.is_empty() => {
                self.objects.iter().find(|object| object.id == id)
            }
            None => None,
        }
    }

    pub fn outfit(&self, id: u32) -> Option<&Appearance> {
        match self.outfit_index.get(&id) {
            Some(index) => self.outfits.get(*index),
            None if self.outfit_index.is_empty() => {
                self.outfits.iter().find(|outfit| outfit.id == id)
            }
            None => None,
        }
    }

    pub fn max_object_id(&self) -> u32 {
        self.objects
            .iter()
            .map(|object| object.id)
            .max()
            .unwrap_or(0)
    }
}

fn parse_appearance(data: &[u8]) -> Result<Appearance> {
    let mut appearance = Appearance::default();
    let mut fields = Fields::new(data);
    while let Some((field, value)) = fields.next()? {
        match field {
            1 => appearance.id = as_u32(value).unwrap_or_default(),
            2 => {
                if let Some(bytes) = as_bytes(value) {
                    appearance.frame_groups.push(parse_frame_group(bytes)?);
                }
            }
            3 => {
                if let Some(bytes) = as_bytes(value) {
                    appearance.flags = Some(parse_flags(bytes)?);
                }
            }
            4 => appearance.name = as_string(value).unwrap_or_default(),
            5 => appearance.description = as_string(value).unwrap_or_default(),
            _ => {}
        }
    }
    Ok(appearance)
}

fn parse_frame_group(data: &[u8]) -> Result<FrameGroup> {
    let mut group = FrameGroup::default();
    let mut fields = Fields::new(data);
    while let Some((field, value)) = fields.next()? {
        match field {
            1 => group.fixed_frame_group = as_u32(value).unwrap_or_default(),
            2 => group.id = as_u32(value).unwrap_or_default(),
            3 => {
                if let Some(bytes) = as_bytes(value) {
                    group.sprite_info = Some(parse_sprite_info(bytes)?);
                }
            }
            _ => {}
        }
    }
    Ok(group)
}

fn parse_sprite_info(data: &[u8]) -> Result<SpriteInfo> {
    let mut info = SpriteInfo::default();
    let mut fields = Fields::new(data);
    while let Some((field, value)) = fields.next()? {
        match field {
            1 => info.pattern_width = as_u32(value).unwrap_or_default(),
            2 => info.pattern_height = as_u32(value).unwrap_or_default(),
            3 => info.pattern_depth = as_u32(value).unwrap_or_default(),
            4 => info.layers = as_u32(value).unwrap_or_default(),
            5 => match value {
                WireValue::Varint(v) => info.sprite_ids.push(v as u32),
                WireValue::Bytes(bytes) => {
                    let mut packed = Fields::new(bytes);
                    while packed.offset < bytes.len() {
                        info.sprite_ids.push(packed.varint()? as u32);
                    }
                }
                _ => {}
            },
            6 => {
                if let Some(bytes) = as_bytes(value) {
                    info.animation = Some(parse_animation(bytes)?);
                }
            }
            7 => info.bounding_square = as_u32(value).unwrap_or_default(),
            8 => info.is_opaque = as_bool(value).unwrap_or_default(),
            _ => {}
        }
    }
    Ok(info)
}

fn parse_animation(data: &[u8]) -> Result<SpriteAnimation> {
    let mut animation = SpriteAnimation::default();
    let mut fields = Fields::new(data);
    while let Some((field, value)) = fields.next()? {
        match field {
            1 => animation.default_start_phase = as_u32(value).unwrap_or_default(),
            2 => animation.synchronized = as_bool(value).unwrap_or_default(),
            3 => animation.random_start_phase = as_bool(value).unwrap_or_default(),
            4 => animation.loop_type = as_u32(value).unwrap_or_default() as i32,
            5 => animation.loop_count = as_u32(value).unwrap_or_default(),
            6 => {
                if let Some(bytes) = as_bytes(value) {
                    animation.phases.push(SpritePhase {
                        duration_min: sub_u32(bytes, 1).unwrap_or_default(),
                        duration_max: sub_u32(bytes, 2).unwrap_or_default(),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(animation)
}

fn parse_flags(data: &[u8]) -> Result<AppearanceFlags> {
    let mut flags = AppearanceFlags::default();
    let mut fields = Fields::new(data);
    while let Some((field, value)) = fields.next()? {
        match field {
            1 => flags.bank_waypoints = as_bytes(value).map(|b| sub_u32(b, 1).unwrap_or_default()),
            2 => {
                flags.clip_present = true;
                flags.clip = as_bool(value).unwrap_or_default();
            }
            3 => {
                flags.bottom_present = true;
                flags.bottom = as_bool(value).unwrap_or_default();
            }
            4 => {
                flags.top_present = true;
                flags.top = as_bool(value).unwrap_or_default();
            }
            5 => flags.container = as_bool(value).unwrap_or_default(),
            6 => flags.cumulative = as_bool(value).unwrap_or_default(),
            7 => flags.usable = as_bool(value).unwrap_or_default(),
            8 => flags.forceuse = as_bool(value).unwrap_or_default(),
            9 => flags.multiuse = as_bool(value).unwrap_or_default(),
            10 => {
                flags.write_max_text_length =
                    as_bytes(value).map(|b| sub_u32(b, 1).unwrap_or_default())
            }
            11 => {
                flags.write_once_max_text_length =
                    as_bytes(value).map(|b| sub_u32(b, 1).unwrap_or_default())
            }
            12 => flags.liquidpool = as_bool(value).unwrap_or_default(),
            13 => flags.unpass = as_bool(value).unwrap_or_default(),
            14 => flags.unmove = as_bool(value).unwrap_or_default(),
            15 => flags.unsight = as_bool(value).unwrap_or_default(),
            16 => flags.avoid = as_bool(value).unwrap_or_default(),
            17 => flags.no_movement_animation = as_bool(value).unwrap_or_default(),
            18 => flags.take = as_bool(value).unwrap_or_default(),
            19 => flags.liquidcontainer = as_bool(value).unwrap_or_default(),
            20 => flags.hang = as_bool(value).unwrap_or_default(),
            21 => flags.hook_direction = as_bytes(value).map(|b| sub_u32(b, 1).unwrap_or_default()),
            22 => flags.rotate = as_bool(value).unwrap_or_default(),
            23 => {
                flags.light = as_bytes(value).map(|b| {
                    (
                        sub_u32(b, 1).unwrap_or_default(),
                        sub_u32(b, 2).unwrap_or_default(),
                    )
                })
            }
            24 => flags.dont_hide = as_bool(value).unwrap_or_default(),
            25 => flags.translucent = as_bool(value).unwrap_or_default(),
            26 => {
                flags.shift = as_bytes(value).map(|b| {
                    (
                        sub_u32(b, 1).unwrap_or_default(),
                        sub_u32(b, 2).unwrap_or_default(),
                    )
                })
            }
            27 => {
                flags.height_elevation = as_bytes(value).map(|b| sub_u32(b, 1).unwrap_or_default())
            }
            28 => flags.lying_object = as_bool(value).unwrap_or_default(),
            29 => flags.animate_always = as_bool(value).unwrap_or_default(),
            30 => flags.automap_color = as_bytes(value).and_then(|b| sub_u32(b, 1)),
            31 => flags.lenshelp_id = as_bytes(value).and_then(|b| sub_u32(b, 1)),
            32 => flags.fullbank = as_bool(value).unwrap_or_default(),
            33 => flags.ignore_look = as_bool(value).unwrap_or_default(),
            34 => flags.clothes_slot = as_bytes(value).and_then(|b| sub_u32(b, 1)),
            35 => flags.default_action = as_bytes(value).and_then(|b| sub_u32(b, 1)),
            37 => flags.wrap = as_bool(value).unwrap_or_default(),
            38 => flags.unwrap = as_bool(value).unwrap_or_default(),
            39 => flags.topeffect = as_bool(value).unwrap_or_default(),
            42 => flags.corpse = as_bool(value).unwrap_or_default(),
            43 => flags.player_corpse = as_bool(value).unwrap_or_default(),
            45 => flags.ammo = as_bool(value).unwrap_or_default(),
            46 => flags.show_off_socket = as_bool(value).unwrap_or_default(),
            47 => flags.reportable = as_bool(value).unwrap_or_default(),
            _ => flags.unmodelled_fields += 1,
        }
    }
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(mut value: u64, out: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
    }

    fn field_varint(field: u32, value: u64, out: &mut Vec<u8>) {
        varint(u64::from(field) << 3, out);
        varint(value, out);
    }

    fn field_bytes(field: u32, bytes: &[u8], out: &mut Vec<u8>) {
        varint((u64::from(field) << 3) | 2, out);
        varint(bytes.len() as u64, out);
        out.extend_from_slice(bytes);
    }

    #[test]
    fn parses_synthetic_appearances() {
        // flags: bank{waypoints:220}, clip, automap{color:42}
        let mut bank = Vec::new();
        field_varint(1, 220, &mut bank);
        let mut automap = Vec::new();
        field_varint(1, 42, &mut automap);
        let mut flags = Vec::new();
        field_bytes(1, &bank, &mut flags);
        field_varint(2, 1, &mut flags);
        field_bytes(30, &automap, &mut flags);

        // sprite_info: pattern 1x1x1, layers 1, packed sprite ids
        let mut packed = Vec::new();
        varint(12345, &mut packed);
        varint(12346, &mut packed);
        let mut sprite_info = Vec::new();
        field_varint(1, 1, &mut sprite_info);
        field_varint(2, 1, &mut sprite_info);
        field_varint(3, 1, &mut sprite_info);
        field_varint(4, 1, &mut sprite_info);
        field_bytes(5, &packed, &mut sprite_info);

        let mut frame_group = Vec::new();
        field_varint(1, 2, &mut frame_group);
        field_bytes(3, &sprite_info, &mut frame_group);

        let mut object = Vec::new();
        field_varint(1, 4526, &mut object);
        field_bytes(2, &frame_group, &mut object);
        field_bytes(3, &flags, &mut object);
        field_bytes(4, b"grass", &mut object);

        let mut root = Vec::new();
        field_bytes(1, &object, &mut root);

        let appearances = Appearances::parse(&root).unwrap();
        assert_eq!(appearances.objects.len(), 1);
        let grass = appearances.object(4526).unwrap();
        assert_eq!(grass.name, "grass");
        assert_eq!(grass.first_sprite_id(), Some(12345));
        let flags = grass.flags.as_ref().unwrap();
        assert!(flags.is_ground());
        assert_eq!(flags.bank_waypoints, Some(220));
        assert_eq!(flags.automap_color, Some(42));
        assert_eq!(flags.always_on_top_order(), 1);
    }

    fn appearance_with(flags: AppearanceFlags, info: SpriteInfo) -> Appearance {
        Appearance {
            id: 100,
            frame_groups: vec![FrameGroup {
                sprite_info: Some(info),
                ..FrameGroup::default()
            }],
            flags: Some(flags),
            ..Appearance::default()
        }
    }

    #[test]
    fn sprite_selection_patterns_and_wrap() {
        // pattern 2x3x1, layers 2: index = ((z*3 + y)*2 + x)*2
        let info = SpriteInfo {
            pattern_width: 2,
            pattern_height: 3,
            pattern_depth: 1,
            layers: 2,
            sprite_ids: (1000..1012).collect(),
            ..SpriteInfo::default()
        };
        let appearance = appearance_with(AppearanceFlags::default(), info);
        assert_eq!(appearance.sprite_id_for(0, 0, 7, None, None), Some(1000));
        assert_eq!(appearance.sprite_id_for(1, 0, 7, None, None), Some(1002));
        assert_eq!(appearance.sprite_id_for(0, 1, 7, None, None), Some(1004));
        assert_eq!(appearance.sprite_id_for(3, 4, 7, None, None), Some(1006));
        // Negative positions keep the C++ signed pattern; the
        // uint32 cast in getSpriteID wraps the index from the top
        // (here -6 as u32, modulo 12 sprites, lands on index 10).
        assert_eq!(appearance.sprite_id_for(-1, -1, 7, None, None), Some(1010));

        // The wrap bound is numsprites (12 here), not the id list:
        // a short list pads with 0 (no sprite), ids past numsprites
        // are unreachable, and only numsprites == 1 clamps to 0.
        let mut short = appearance.clone();
        short.frame_groups[0]
            .sprite_info
            .as_mut()
            .unwrap()
            .sprite_ids = vec![10, 20, 30];
        assert_eq!(short.sprite_id_for(0, 1, 7, None, None), None);
        assert_eq!(short.sprite_id_for(1, 0, 7, None, None), Some(30));
        let mut single = appearance_with(
            AppearanceFlags::default(),
            SpriteInfo {
                pattern_width: 1,
                pattern_height: 1,
                pattern_depth: 1,
                layers: 1,
                sprite_ids: vec![10, 20],
                ..SpriteInfo::default()
            },
        );
        // Subtype-less index 0; the second id is past numsprites.
        assert_eq!(single.sprite_id_for(0, 0, 7, None, None), Some(10));
        single.frame_groups[0]
            .sprite_info
            .as_mut()
            .unwrap()
            .sprite_ids = vec![0];
        assert_eq!(single.sprite_id_for(0, 0, 7, None, None), None);
    }

    #[test]
    fn sprite_selection_subtypes() {
        // pattern_width carries the subtype buckets, so numsprites
        // covers every subtype index (as in real appearances).
        let info = SpriteInfo {
            pattern_width: 11,
            pattern_height: 1,
            pattern_depth: 1,
            layers: 1,
            sprite_ids: (2000..2011).collect(),
            ..SpriteInfo::default()
        };
        let stackable = appearance_with(
            AppearanceFlags {
                cumulative: true,
                ..AppearanceFlags::default()
            },
            info.clone(),
        );
        for (count, sprite) in [
            (1, 2000),
            (2, 2001),
            (3, 2002),
            (4, 2003),
            (9, 2004),
            (10, 2005),
            (24, 2005),
            (25, 2006),
            (49, 2006),
            (50, 2007),
            (100, 2007),
        ] {
            assert_eq!(
                stackable.sprite_id_for(5, 5, 7, Some(count), None),
                Some(sprite),
                "count {count}"
            );
        }
        assert_eq!(stackable.sprite_id_for(5, 5, 7, None, None), Some(2000));

        let splash = appearance_with(
            AppearanceFlags {
                liquidpool: true,
                ..AppearanceFlags::default()
            },
            info.clone(),
        );
        assert_eq!(splash.sprite_id_for(0, 0, 7, Some(1), None), Some(2001));
        assert_eq!(splash.sprite_id_for(0, 0, 7, Some(5), None), Some(2002));
        assert_eq!(splash.sprite_id_for(0, 0, 7, Some(20), None), Some(2009));
        assert_eq!(splash.sprite_id_for(0, 0, 7, Some(99), None), Some(2000));

        let hangable = appearance_with(
            AppearanceFlags {
                hang: true,
                ..AppearanceFlags::default()
            },
            SpriteInfo {
                pattern_width: 3,
                sprite_ids: vec![3000, 3001, 3002],
                ..info
            },
        );
        assert_eq!(
            hangable.sprite_id_for(9, 0, 7, None, Some(HangHook::South)),
            Some(3001)
        );
        assert_eq!(
            hangable.sprite_id_for(9, 0, 7, None, Some(HangHook::East)),
            Some(3002)
        );
        assert_eq!(hangable.sprite_id_for(9, 0, 7, None, None), Some(3000));
    }

    #[test]
    fn sprite_selection_animation_frame() {
        // pattern 2x1x1, layers 1, 3 phases: index = (frame*1 + 0)*1*2 + x
        let info = SpriteInfo {
            pattern_width: 2,
            pattern_height: 1,
            pattern_depth: 1,
            layers: 1,
            sprite_ids: (4000..4006).collect(),
            animation: Some(SpriteAnimation {
                phases: vec![SpritePhase::default(); 3],
                ..SpriteAnimation::default()
            }),
            ..SpriteInfo::default()
        };
        let appearance = appearance_with(AppearanceFlags::default(), info);
        assert_eq!(
            appearance.sprite_id_for_frame(0, 0, 7, None, None, 0),
            Some(4000)
        );
        assert_eq!(
            appearance.sprite_id_for_frame(1, 0, 7, None, None, 1),
            Some(4003)
        );
        assert_eq!(
            appearance.sprite_id_for_frame(0, 0, 7, None, None, 2),
            Some(4004)
        );
        // Frame is taken modulo the phase count (getIndex).
        assert_eq!(
            appearance.sprite_id_for_frame(0, 0, 7, None, None, 3),
            Some(4000)
        );
        // Without an animation the frame is ignored (phase count 1).
        let mut still = appearance.clone();
        still.frame_groups[0]
            .sprite_info
            .as_mut()
            .unwrap()
            .animation = None;
        assert_eq!(
            still.sprite_id_for_frame(1, 0, 7, None, None, 2),
            Some(4001)
        );
    }

    #[test]
    fn frame_groups_last_wins_and_phases_append() {
        let phase = |min: u32| SpritePhase {
            duration_min: min,
            duration_max: min,
        };
        let mut appearance = appearance_with(
            AppearanceFlags::default(),
            SpriteInfo {
                pattern_width: 1,
                pattern_height: 1,
                pattern_depth: 1,
                layers: 1,
                sprite_ids: vec![111],
                animation: Some(SpriteAnimation {
                    synchronized: true,
                    phases: vec![phase(100)],
                    ..SpriteAnimation::default()
                }),
                ..SpriteInfo::default()
            },
        );
        appearance.frame_groups.push(FrameGroup {
            sprite_info: Some(SpriteInfo {
                pattern_width: 1,
                pattern_height: 1,
                pattern_depth: 1,
                layers: 1,
                sprite_ids: vec![222],
                animation: Some(SpriteAnimation {
                    synchronized: false,
                    loop_count: 3,
                    phases: vec![phase(200), phase(300)],
                    ..SpriteAnimation::default()
                }),
                ..SpriteInfo::default()
            }),
            ..FrameGroup::default()
        });
        // spriteList[0] comes from the last group.
        assert_eq!(appearance.first_sprite_id(), Some(222));
        // Phases append; settings stamp from the last phased group.
        let merged = appearance.merged_animation().unwrap();
        assert_eq!(merged.phases.len(), 3);
        assert!(!merged.synchronized);
        assert_eq!(merged.loop_count, 3);
        // A last group without sprite info wins with defaults.
        appearance.frame_groups.push(FrameGroup::default());
        assert!(appearance.sprite_info().is_none());
        assert_eq!(appearance.first_sprite_id(), None);
        assert_eq!(appearance.sprite_id_for(0, 0, 7, None, None), None);
    }

    #[test]
    fn hangable_beats_stackable_and_dimensions_truncate() {
        // Hangable + cumulative: hook pattern, not the count bucket.
        let hangable = appearance_with(
            AppearanceFlags {
                hang: true,
                cumulative: true,
                ..AppearanceFlags::default()
            },
            SpriteInfo {
                pattern_width: 3,
                pattern_height: 1,
                pattern_depth: 1,
                layers: 1,
                sprite_ids: vec![3000, 3001, 3002],
                ..SpriteInfo::default()
            },
        );
        assert_eq!(
            hangable.sprite_id_for(9, 0, 7, Some(50), Some(HangHook::South)),
            Some(3001)
        );
        // pattern_width 257 truncates to 1 (uint8_t dimension).
        let wide = appearance_with(
            AppearanceFlags::default(),
            SpriteInfo {
                pattern_width: 257,
                pattern_height: 1,
                pattern_depth: 1,
                layers: 1,
                sprite_ids: vec![4000, 4001],
                ..SpriteInfo::default()
            },
        );
        assert_eq!(wide.sprite_id_for(5, 0, 7, None, None), Some(4000));
        // pattern_width 256 truncates to 0: no sprites.
        let zero = appearance_with(
            AppearanceFlags::default(),
            SpriteInfo {
                pattern_width: 256,
                pattern_height: 1,
                pattern_depth: 1,
                layers: 1,
                sprite_ids: vec![4000],
                ..SpriteInfo::default()
            },
        );
        assert_eq!(zero.sprite_id_for(0, 0, 7, None, None), None);
    }

    #[test]
    fn rejects_truncated_input() {
        assert!(Appearances::parse(&[0x0A, 0x05, 0x01]).is_err());
    }
}
