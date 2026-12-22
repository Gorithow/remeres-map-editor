//! Cyclopedia static house data (`staticdata` / `staticmapdata`
//! protobufs), ported from `IOMapOTBM::serializeStaticDataHouses` /
//! `serializeStaticMapDataHouses` and the dynamic (template-less)
//! branch of `buildStaticMapHousePreviewData` in `iomap_otbm.cpp`.
//!
//! Wire format is proto2 (`source/protobuf/staticdata.proto`,
//! `staticmapdata.proto`): optional fields the original sets are
//! serialized even when zero/empty/false, in field-number order.
//! Decoding keeps unknown fields verbatim at every message level
//! for the template merge below, with proto2 parser semantics: a
//! known field arriving with the wrong wire type lands in the
//! unknown fields, duplicate singular submessages merge field by
//! field, and varints truncate to the field width. Hash-named
//! files, backups and `catalog-content.json` live in
//! `crate::cyclopedia`. String fields are [`ProtoString`] byte
//! strings: proto2 does not validate UTF-8, so a template string
//! re-encodes byte-identically even when it is not valid UTF-8.
//!
//! Preview items whose type has no sprite are dropped
//! (`resolveCyclopediaItemPatterns`: `clientID == 0 || !sprite`),
//! using the type's `has_sprite` flag.
//! `size_sqm` is `House::size()` recomputed from the house tiles,
//! as in the original; without an item database every type
//! classifies as a default `ItemType`, so all house tiles count.

use std::collections::{HashMap, HashSet};

use rme_core::{HouseItemClassification, Map, Position, Tile};

use crate::items::ItemDatabase;
use crate::{Error, Result};

/// CIP staticmapdata houses can carry up to 8 items per preview tile
/// (`HousePreviewMaxItemsPerTile`).
pub const HOUSE_PREVIEW_MAX_ITEMS_PER_TILE: usize = 8;

// ---- protobuf wire helpers -------------------------------------------

pub(crate) fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

pub(crate) fn write_tag(out: &mut Vec<u8>, field: u32, wire: u32) {
    write_varint(out, u64::from((field << 3) | wire));
}

pub(crate) fn write_u32_field(out: &mut Vec<u8>, field: u32, value: u32) {
    write_tag(out, field, 0);
    write_varint(out, u64::from(value));
}

pub(crate) fn write_bool_field(out: &mut Vec<u8>, field: u32, value: bool) {
    write_u32_field(out, field, u32::from(value));
}

pub(crate) fn write_bytes_field(out: &mut Vec<u8>, field: u32, value: &[u8]) {
    write_tag(out, field, 2);
    write_varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

#[allow(dead_code)] // fixed-width payloads kept for unknown fields
pub(crate) enum WireValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed64(&'a [u8]),
    Fixed32(&'a [u8]),
    /// A proto2 group (wire types 3/4), kept verbatim as an
    /// unknown field; no schema here declares one.
    Group,
}

pub(crate) struct Field<'a> {
    pub(crate) number: u32,
    pub(crate) value: WireValue<'a>,
    /// The field exactly as it appeared, for unknown-field keeping.
    pub(crate) raw: &'a [u8],
}

pub(crate) fn read_varint(bytes: &[u8], pos: &mut usize) -> Result<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes
            .get(*pos)
            .ok_or(Error::Invalid("truncated protobuf varint"))?;
        *pos += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Error::Invalid("protobuf varint too long"))
}

pub(crate) fn read_fields(bytes: &[u8]) -> Result<Vec<Field<'_>>> {
    let mut pos = 0;
    read_fields_until(bytes, &mut pos, None)
}

/// Read fields until the input ends or the matching end-group tag
/// (`end_group`) closes the group. A stray or mismatched end-group
/// tag and an unterminated group are parse errors, as in protobuf.
fn read_fields_until<'a>(
    bytes: &'a [u8],
    pos: &mut usize,
    end_group: Option<u32>,
) -> Result<Vec<Field<'a>>> {
    let mut fields = Vec::new();
    while *pos < bytes.len() {
        let start = *pos;
        let tag = read_varint(bytes, pos)?;
        let number = u32::try_from(tag >> 3)
            .map_err(|_| Error::Invalid("protobuf field number too large"))?;
        // `WireFormat::kMaxValidFieldNumber` is 2^29 - 1.
        if number == 0 || number > 536_870_911 {
            return Err(Error::Invalid("protobuf field number out of range"));
        }
        let value = match tag & 7 {
            0 => WireValue::Varint(read_varint(bytes, pos)?),
            1 => {
                let end = *pos + 8;
                let slice = bytes
                    .get(*pos..end)
                    .ok_or(Error::Invalid("truncated protobuf fixed64"))?;
                *pos = end;
                WireValue::Fixed64(slice)
            }
            2 => {
                let len = usize::try_from(read_varint(bytes, pos)?)
                    .map_err(|_| Error::Invalid("protobuf length too large"))?;
                let end = pos
                    .checked_add(len)
                    .ok_or(Error::Invalid("protobuf length overflow"))?;
                let slice = bytes
                    .get(*pos..end)
                    .ok_or(Error::Invalid("truncated protobuf bytes"))?;
                *pos = end;
                WireValue::Bytes(slice)
            }
            3 => {
                // Unknown group: consume through its end-group tag.
                read_fields_until(bytes, pos, Some(number))?;
                WireValue::Group
            }
            4 => {
                if end_group == Some(number) {
                    return Ok(fields);
                }
                return Err(Error::Invalid("protobuf end-group tag mismatch"));
            }
            5 => {
                let end = *pos + 4;
                let slice = bytes
                    .get(*pos..end)
                    .ok_or(Error::Invalid("truncated protobuf fixed32"))?;
                *pos = end;
                WireValue::Fixed32(slice)
            }
            _ => return Err(Error::Invalid("unsupported protobuf wire type")),
        };
        fields.push(Field {
            number,
            value,
            raw: &bytes[start..*pos],
        });
    }
    if end_group.is_some() {
        return Err(Error::Invalid("unterminated protobuf group"));
    }
    Ok(fields)
}

impl Field<'_> {
    /// The varint truncated to `uint32`, as the generated parser
    /// casts; `None` when the wire type is not varint (the field
    /// then belongs in the unknown fields).
    pub(crate) fn varint_u32(&self) -> Option<u32> {
        match self.value {
            WireValue::Varint(value) => Some(value as u32),
            _ => None,
        }
    }

    pub(crate) fn varint_bool(&self) -> Option<bool> {
        match self.value {
            WireValue::Varint(value) => Some(value != 0),
            _ => None,
        }
    }

    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        match self.value {
            WireValue::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub(crate) fn proto_string(&self) -> Option<ProtoString> {
        Some(ProtoString(self.bytes()?.to_vec()))
    }
}

/// Assign a decoded singular field, or keep the raw field as
/// unknown when its wire type did not match the schema.
pub(crate) fn take_field<T>(
    slot: &mut Option<T>,
    value: Option<T>,
    unknown_fields: &mut Vec<Vec<u8>>,
    raw: &[u8],
) {
    match value {
        Some(value) => *slot = Some(value),
        None => unknown_fields.push(raw.to_vec()),
    }
}

/// A proto2 `string` field as raw bytes. The generated C++ parser
/// does not validate UTF-8 for proto2 strings and re-serializes
/// them verbatim; name matching in the original is byte-wise too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProtoString(Vec<u8>);

impl ProtoString {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Lossy view for display and path joining where the original
    /// would hand the bytes to the OS.
    pub fn lossy(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

impl From<&str> for ProtoString {
    fn from(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }
}

impl From<String> for ProtoString {
    fn from(value: String) -> Self {
        Self(value.into_bytes())
    }
}

impl From<Vec<u8>> for ProtoString {
    fn from(value: Vec<u8>) -> Self {
        Self(value)
    }
}

impl PartialEq<str> for ProtoString {
    fn eq(&self, other: &str) -> bool {
        self.0 == other.as_bytes()
    }
}

impl PartialEq<&str> for ProtoString {
    fn eq(&self, other: &&str) -> bool {
        self.0 == other.as_bytes()
    }
}

impl std::fmt::Display for ProtoString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.lossy())
    }
}

#[cfg(unix)]
impl AsRef<std::ffi::OsStr> for ProtoString {
    fn as_ref(&self) -> &std::ffi::OsStr {
        std::os::unix::ffi::OsStrExt::from_bytes(&self.0)
    }
}

// ---- staticdata -------------------------------------------------------

/// A proto2 position submessage (`staticdata.HousePosition` /
/// `staticmapdata.Position`): per-coordinate presence plus unknown
/// fields, so a template position re-encodes exactly as parsed.
/// Generated data always sets all three coordinates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProtoPosition {
    pub x: Option<u32>,
    pub y: Option<u32>,
    pub z: Option<u32>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl ProtoPosition {
    pub fn new(x: u32, y: u32, z: u32) -> Self {
        Self {
            x: Some(x),
            y: Some(y),
            z: Some(z),
            unknown_fields: Vec::new(),
        }
    }

    /// The generated getters' view: absent coordinates read as 0.
    pub fn tuple(&self) -> (u32, u32, u32) {
        (
            self.x.unwrap_or(0),
            self.y.unwrap_or(0),
            self.z.unwrap_or(0),
        )
    }

    fn encode(&self) -> Vec<u8> {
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

/// One `staticdata.House`. `None` means the optional field was
/// absent (generated data always sets every field).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticHouse {
    pub house_id: Option<u32>,
    pub name: Option<ProtoString>,
    pub unknown_string: Option<ProtoString>,
    pub price: Option<u32>,
    pub beds: Option<u32>,
    pub position: Option<ProtoPosition>,
    pub size_sqm: Option<u32>,
    pub guildhall: Option<bool>,
    pub city: Option<ProtoString>,
    pub shop: Option<bool>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl StaticHouse {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(value) = self.house_id {
            write_u32_field(&mut out, 1, value);
        }
        if let Some(value) = &self.name {
            write_bytes_field(&mut out, 2, value.as_bytes());
        }
        if let Some(value) = &self.unknown_string {
            write_bytes_field(&mut out, 3, value.as_bytes());
        }
        if let Some(value) = self.price {
            write_u32_field(&mut out, 4, value);
        }
        if let Some(value) = self.beds {
            write_u32_field(&mut out, 5, value);
        }
        if let Some(position) = &self.position {
            write_bytes_field(&mut out, 6, &position.encode());
        }
        if let Some(value) = self.size_sqm {
            write_u32_field(&mut out, 7, value);
        }
        if let Some(value) = self.guildhall {
            write_bool_field(&mut out, 8, value);
        }
        if let Some(value) = &self.city {
            write_bytes_field(&mut out, 9, value.as_bytes());
        }
        if let Some(value) = self.shop {
            write_bool_field(&mut out, 10, value);
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let mut house = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => take_field(
                    &mut house.house_id,
                    field.varint_u32(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                2 => take_field(
                    &mut house.name,
                    field.proto_string(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                3 => take_field(
                    &mut house.unknown_string,
                    field.proto_string(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                4 => take_field(
                    &mut house.price,
                    field.varint_u32(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                5 => take_field(
                    &mut house.beds,
                    field.varint_u32(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                6 => match field.bytes() {
                    Some(bytes) => house
                        .position
                        .get_or_insert_with(ProtoPosition::default)
                        .decode_into(bytes)?,
                    None => house.unknown_fields.push(field.raw.to_vec()),
                },
                7 => take_field(
                    &mut house.size_sqm,
                    field.varint_u32(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                8 => take_field(
                    &mut house.guildhall,
                    field.varint_bool(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                9 => take_field(
                    &mut house.city,
                    field.proto_string(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                10 => take_field(
                    &mut house.shop,
                    field.varint_bool(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                _ => house.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(house)
    }
}

/// `staticdata.StaticData`: houses plus verbatim monster /
/// achievement / boss / quest fields (not modelled yet).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticData {
    pub houses: Vec<StaticHouse>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl StaticData {
    pub fn encode(&self) -> Vec<u8> {
        // Protobuf serializes in field-number order: the template's
        // monster (1) / achievement (2) entries precede houses (3),
        // boss (4) / quest (5) follow. Unknown fields keep their
        // relative order within that interleave.
        fn raw_field_number(raw: &[u8]) -> u32 {
            let mut value = 0u64;
            let mut shift = 0;
            for byte in raw {
                value |= u64::from(byte & 0x7F) << shift;
                if byte & 0x80 == 0 {
                    break;
                }
                shift += 7;
                if shift >= 64 {
                    break;
                }
            }
            (value >> 3) as u32
        }
        let mut out = Vec::new();
        for raw in self
            .unknown_fields
            .iter()
            .filter(|raw| raw_field_number(raw) < 3)
        {
            out.extend_from_slice(raw);
        }
        for house in &self.houses {
            write_bytes_field(&mut out, 3, &house.encode());
        }
        for raw in self
            .unknown_fields
            .iter()
            .filter(|raw| raw_field_number(raw) >= 3)
        {
            out.extend_from_slice(raw);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut data = Self::default();
        for field in read_fields(bytes)? {
            match (field.number, field.bytes()) {
                (3, Some(bytes)) => data.houses.push(StaticHouse::decode(bytes)?),
                _ => data.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(data)
    }
}

// ---- staticmapdata ----------------------------------------------------

/// One `staticmapdata.HousePreviewItem`: the optional client id
/// (absent reads as 0 but re-encodes absent) plus unknown fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticMapItem {
    pub value: Option<u32>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl StaticMapItem {
    pub fn new(value: u32) -> Self {
        Self {
            value: Some(value),
            unknown_fields: Vec::new(),
        }
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(value) = self.value {
            write_u32_field(&mut out, 1, value);
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let mut item = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => take_field(
                    &mut item.value,
                    field.varint_u32(),
                    &mut item.unknown_fields,
                    field.raw,
                ),
                _ => item.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(item)
    }
}

/// One preview tile: preview items, cells to skip after it, and
/// the optional house-tile flag (never set by the exporter).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticMapTile {
    pub items: Vec<StaticMapItem>,
    pub skip: Option<u32>,
    pub is_house_tile: Option<bool>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl StaticMapTile {
    /// Item client ids with absent values reading as 0, as the
    /// generated getters present them.
    pub fn item_values(&self) -> Vec<u32> {
        self.items
            .iter()
            .map(|item| item.value.unwrap_or(0))
            .collect()
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for item in &self.items {
            write_bytes_field(&mut out, 1, &item.encode());
        }
        if let Some(skip) = self.skip {
            write_u32_field(&mut out, 2, skip);
        }
        if let Some(flag) = self.is_house_tile {
            write_bool_field(&mut out, 3, flag);
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let mut tile = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => match field.bytes() {
                    Some(bytes) => tile.items.push(StaticMapItem::decode(bytes)?),
                    None => tile.unknown_fields.push(field.raw.to_vec()),
                },
                2 => take_field(
                    &mut tile.skip,
                    field.varint_u32(),
                    &mut tile.unknown_fields,
                    field.raw,
                ),
                3 => take_field(
                    &mut tile.is_house_tile,
                    field.varint_bool(),
                    &mut tile.unknown_fields,
                    field.raw,
                ),
                _ => tile.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(tile)
    }
}

/// One `staticmapdata.HouseEntry` with its preview volume.
/// Unknown fields are kept per nesting level (`data` =
/// `HousePreviewData`, `preview` = `HousePreviewTiles`, `layer` =
/// `HousePreviewLayer`) so they re-encode inside the submessage
/// they arrived in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticMapHouse {
    pub house_id: Option<u32>,
    pub origin: Option<ProtoPosition>,
    /// (width, height, floors) when fully set.
    pub dimensions: Option<ProtoPosition>,
    pub tiles: Vec<StaticMapTile>,
    /// Presence of the `data` / `data.preview` /
    /// `data.preview.layer` submessages, which template validity
    /// (`buildStaticMapHouseTemplate`) requires and verbatim
    /// re-encode preserves.
    pub has_data: bool,
    pub has_preview: bool,
    pub has_layer: bool,
    pub unknown_fields: Vec<Vec<u8>>,
    pub data_unknown_fields: Vec<Vec<u8>>,
    pub preview_unknown_fields: Vec<Vec<u8>>,
    pub layer_unknown_fields: Vec<Vec<u8>>,
}

impl StaticMapHouse {
    /// Total cells the tile/skip sequence walks (`sum(skip + 1)`).
    pub fn covered_cells(&self) -> u64 {
        self.tiles
            .iter()
            .map(|tile| u64::from(tile.skip.unwrap_or(0)) + 1)
            .sum()
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(id) = self.house_id {
            write_u32_field(&mut out, 1, id);
        }
        let mut data = Vec::new();
        if let Some(origin) = &self.origin {
            write_bytes_field(&mut data, 1, &origin.encode());
        }
        if let Some(dimensions) = &self.dimensions {
            write_bytes_field(&mut data, 2, &dimensions.encode());
        }
        if self.has_preview || !self.tiles.is_empty() || !self.preview_unknown_fields.is_empty() {
            let mut preview = Vec::new();
            if self.has_layer || !self.tiles.is_empty() || !self.layer_unknown_fields.is_empty() {
                let mut layer = Vec::new();
                for tile in &self.tiles {
                    write_bytes_field(&mut layer, 3, &tile.encode());
                }
                for raw in &self.layer_unknown_fields {
                    layer.extend_from_slice(raw);
                }
                write_bytes_field(&mut preview, 2, &layer);
            }
            for raw in &self.preview_unknown_fields {
                preview.extend_from_slice(raw);
            }
            write_bytes_field(&mut data, 3, &preview);
        }
        for raw in &self.data_unknown_fields {
            data.extend_from_slice(raw);
        }
        if self.has_data || !data.is_empty() {
            write_bytes_field(&mut out, 2, &data);
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let mut house = Self::default();
        for field in read_fields(bytes)? {
            match field.number {
                1 => take_field(
                    &mut house.house_id,
                    field.varint_u32(),
                    &mut house.unknown_fields,
                    field.raw,
                ),
                2 => match field.bytes() {
                    // Duplicate `data` occurrences merge, as in
                    // the generated parser.
                    Some(bytes) => {
                        house.has_data = true;
                        house.decode_data(bytes)?;
                    }
                    None => house.unknown_fields.push(field.raw.to_vec()),
                },
                _ => house.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(house)
    }

    fn decode_data(&mut self, bytes: &[u8]) -> Result<()> {
        for field in read_fields(bytes)? {
            match field.number {
                1 => match field.bytes() {
                    Some(bytes) => self
                        .origin
                        .get_or_insert_with(ProtoPosition::default)
                        .decode_into(bytes)?,
                    None => self.data_unknown_fields.push(field.raw.to_vec()),
                },
                2 => match field.bytes() {
                    Some(bytes) => self
                        .dimensions
                        .get_or_insert_with(ProtoPosition::default)
                        .decode_into(bytes)?,
                    None => self.data_unknown_fields.push(field.raw.to_vec()),
                },
                3 => match field.bytes() {
                    Some(bytes) => {
                        self.has_preview = true;
                        self.decode_preview(bytes)?;
                    }
                    None => self.data_unknown_fields.push(field.raw.to_vec()),
                },
                _ => self.data_unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(())
    }

    fn decode_preview(&mut self, bytes: &[u8]) -> Result<()> {
        for field in read_fields(bytes)? {
            match (field.number, field.bytes()) {
                (2, Some(bytes)) => {
                    self.has_layer = true;
                    self.decode_layer(bytes)?;
                }
                _ => self.preview_unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(())
    }

    fn decode_layer(&mut self, bytes: &[u8]) -> Result<()> {
        for field in read_fields(bytes)? {
            match (field.number, field.bytes()) {
                (3, Some(bytes)) => self.tiles.push(StaticMapTile::decode(bytes)?),
                _ => self.layer_unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(())
    }
}

/// `staticmapdata.StaticMapData`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticMapData {
    pub houses: Vec<StaticMapHouse>,
    pub unknown_fields: Vec<Vec<u8>>,
}

impl StaticMapData {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for house in &self.houses {
            write_bytes_field(&mut out, 1, &house.encode());
        }
        for raw in &self.unknown_fields {
            out.extend_from_slice(raw);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut data = Self::default();
        for field in read_fields(bytes)? {
            match (field.number, field.bytes()) {
                (1, Some(bytes)) => data.houses.push(StaticMapHouse::decode(bytes)?),
                _ => data.unknown_fields.push(field.raw.to_vec()),
            }
        }
        Ok(data)
    }
}

// ---- generation from a map -------------------------------------------

/// `normalizeHouseName`: ASCII-lowercase, collapse whitespace runs
/// to one space, trim. Byte-wise like the original (`isspace` /
/// `tolower` per unsigned char), so non-UTF-8 template names
/// normalize the same way.
pub fn normalize_house_name_bytes(name: &[u8]) -> Vec<u8> {
    let mut normalized = Vec::with_capacity(name.len());
    let mut previous_was_space = true;
    for &byte in name {
        // Locale `isspace`: space plus \t \n \v \f \r.
        if byte == b' ' || (0x09..=0x0d).contains(&byte) {
            if !previous_was_space {
                normalized.push(b' ');
            }
            previous_was_space = true;
            continue;
        }
        normalized.push(byte.to_ascii_lowercase());
        previous_was_space = false;
    }
    if normalized.last() == Some(&b' ') {
        normalized.pop();
    }
    normalized
}

pub fn normalize_house_name(name: &str) -> String {
    // ASCII-only transforms keep valid UTF-8 valid.
    String::from_utf8(normalize_house_name_bytes(name.as_bytes()))
        .expect("ascii normalization preserves utf-8")
}

/// `map.houses` is a `std::map<uint32_t, House*>` in the
/// original: generation iterates ascending house id.
fn houses_by_id(map: &Map) -> Vec<&rme_core::House> {
    let mut houses: Vec<_> = map.houses.iter().collect();
    houses.sort_by_key(|house| house.id);
    houses
}

fn included(name: &str, filter: Option<&HashSet<String>>) -> bool {
    match filter {
        None => true,
        Some(filter) if filter.is_empty() => true,
        Some(filter) => filter.contains(&normalize_house_name(name)),
    }
}

fn is_shop_house_name(name: &str) -> bool {
    name.contains("(Shop)") || name.contains("(shop)")
}

fn proto_coordinate(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

fn house_tiles(map: &Map, house_id: u32) -> Vec<Position> {
    map.tiles
        .iter()
        .filter(|(_, tile)| tile.house_id == Some(house_id))
        .map(|(position, _)| *position)
        .collect()
}

/// `serializeStaticDataHouses`: one entry per house (id 0 skipped,
/// name filter applied), in ascending house-id order.
pub fn generate_static_data(map: &Map, filter: Option<&HashSet<String>>) -> StaticData {
    generate_static_data_with(map, filter, None)
}

/// [`generate_static_data`] with the classification `House::size()`
/// needs for `size_sqm`.
pub fn generate_static_data_with(
    map: &Map,
    filter: Option<&HashSet<String>>,
    classification: Option<&HouseItemClassification>,
) -> StaticData {
    let mut data = StaticData::default();
    for house in houses_by_id(map) {
        if house.id == 0 || !included(&house.name, filter) {
            continue;
        }
        let size_sqm = u32::try_from(map.house_size(house.id, classification)).unwrap_or(u32::MAX);
        data.houses.push(StaticHouse {
            house_id: Some(house.id),
            name: Some(house.name.clone().into()),
            unknown_string: Some(ProtoString::default()),
            price: Some(u32::try_from(house.rent).unwrap_or(0)),
            beds: Some(house.beds),
            position: Some(ProtoPosition::new(
                proto_coordinate(house.exit.x),
                proto_coordinate(house.exit.y),
                proto_coordinate(house.exit.z),
            )),
            size_sqm: Some(size_sqm),
            guildhall: Some(house.guildhall),
            city: Some(
                map.towns
                    .iter()
                    .find(|town| town.id == house.town_id)
                    .map_or_else(ProtoString::default, |town| town.name_lossy().into()),
            ),
            shop: Some(is_shop_house_name(&house.name)),
            unknown_fields: Vec::new(),
        });
    }
    data
}

fn is_top_item(database: &ItemDatabase, id: u16) -> bool {
    database
        .get(id)
        .is_some_and(|item| item.always_on_bottom && item.always_on_top_order >= 3)
}

fn is_bottom_item(database: &ItemDatabase, id: u16) -> bool {
    database.get(id).is_some_and(|item| {
        item.is_border || (item.always_on_bottom && item.always_on_top_order < 3)
    })
}

/// `collectHousePreviewClientIds`: ground, bottom, common, top —
/// capped at 8; unknown types and types with no client id or no
/// sprite dropped (`resolveCyclopediaItemPatterns`).
fn preview_client_ids(tile: &Tile, database: &ItemDatabase) -> Vec<u32> {
    let mut ids = Vec::new();
    let mut push = |id: u16| {
        if ids.len() >= HOUSE_PREVIEW_MAX_ITEMS_PER_TILE {
            return;
        }
        if let Some(item) = database.get(id) {
            if item.client_id != 0 && item.has_sprite {
                ids.push(u32::from(item.client_id));
            }
        }
    };
    if let Some(ground) = &tile.ground {
        push(ground.id);
    }
    for item in &tile.items {
        if is_bottom_item(database, item.id) {
            push(item.id);
        }
    }
    for item in &tile.items {
        if !is_bottom_item(database, item.id) && !is_top_item(database, item.id) {
            push(item.id);
        }
    }
    for item in &tile.items {
        if is_top_item(database, item.id) {
            push(item.id);
        }
    }
    ids
}

fn valid_map_position(position: Position) -> bool {
    (0..=rme_core::MAP_MAX_WIDTH).contains(&position.x)
        && (0..=rme_core::MAP_MAX_HEIGHT).contains(&position.y)
        && (rme_core::MAP_MIN_LAYER..=rme_core::MAP_MAX_LAYER).contains(&position.z)
}

/// Dynamic-framing branch of `buildStaticMapHousePreviewData`:
/// bounds are the house tiles themselves (context margin and radius
/// are both 0 in the original), cells walked floor → x → y, empty
/// runs folded into `skip`.
fn build_static_map_house(
    map: &Map,
    house_id: u32,
    database: &ItemDatabase,
) -> Option<StaticMapHouse> {
    let tiles = house_tiles(map, house_id);
    if tiles.is_empty() {
        return None;
    }
    let min_x = tiles.iter().map(|pos| pos.x).min()?;
    let max_x = tiles.iter().map(|pos| pos.x).max()?;
    let min_y = tiles.iter().map(|pos| pos.y).min()?;
    let max_y = tiles.iter().map(|pos| pos.y).max()?;
    let min_z = tiles.iter().map(|pos| pos.z).min()?;
    let max_z = tiles.iter().map(|pos| pos.z).max()?;
    let width = max_x - min_x + 1;
    let height = max_y - min_y + 1;
    let floor_count = max_z - min_z + 1;
    let total_cells = u64::try_from(width).ok()?
        * u64::try_from(height).ok()?
        * u64::try_from(floor_count).ok()?;
    if total_cells == 0 || total_cells > u64::from(u32::MAX) {
        return None;
    }
    let house_tile_set: HashSet<Position> = tiles.into_iter().collect();

    let mut serialized: Vec<StaticMapTile> = Vec::new();
    let mut pending_skip: u32 = 0;
    for floor in min_z..=max_z {
        for x in min_x..=max_x {
            for y in min_y..=max_y {
                let position = Position::new(x, y, floor);
                let client_ids =
                    if house_tile_set.contains(&position) && valid_map_position(position) {
                        map.get_tile(position)
                            .map_or_else(Vec::new, |tile| preview_client_ids(tile, database))
                    } else {
                        Vec::new()
                    };
                if client_ids.is_empty() {
                    pending_skip = pending_skip.saturating_add(1);
                    continue;
                }
                if serialized.is_empty() {
                    if pending_skip > 0 {
                        serialized.push(StaticMapTile {
                            items: Vec::new(),
                            skip: Some(pending_skip - 1),
                            ..StaticMapTile::default()
                        });
                        pending_skip = 0;
                    }
                } else if let Some(last) = serialized.last_mut() {
                    last.skip = Some(pending_skip);
                    pending_skip = 0;
                }
                serialized.push(StaticMapTile {
                    items: client_ids.into_iter().map(StaticMapItem::new).collect(),
                    skip: Some(0),
                    ..StaticMapTile::default()
                });
            }
        }
    }
    if serialized.is_empty() {
        serialized.push(StaticMapTile {
            items: Vec::new(),
            skip: Some(u32::try_from(total_cells - 1).unwrap_or(u32::MAX)),
            ..StaticMapTile::default()
        });
    } else if let Some(last) = serialized.last_mut() {
        last.skip = Some(pending_skip);
    }

    Some(StaticMapHouse {
        house_id: Some(house_id),
        origin: Some(ProtoPosition::new(
            proto_coordinate(min_x),
            proto_coordinate(min_y),
            proto_coordinate(min_z),
        )),
        dimensions: Some(ProtoPosition::new(
            u32::try_from(width).unwrap_or(0),
            u32::try_from(height).unwrap_or(0),
            u32::try_from(floor_count).unwrap_or(0),
        )),
        tiles: serialized,
        has_data: true,
        has_preview: true,
        has_layer: true,
        ..StaticMapHouse::default()
    })
}

/// Outcome counts mirroring `serializeStaticMapDataHouses`'s
/// out-parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticMapReport {
    pub attempted: usize,
    pub exported: usize,
    pub failed_house_names: Vec<String>,
}

/// `serializeStaticMapDataHouses` without template framing.
pub fn generate_static_map_data(
    map: &Map,
    database: &ItemDatabase,
    filter: Option<&HashSet<String>>,
) -> (StaticMapData, StaticMapReport) {
    let mut data = StaticMapData::default();
    let mut report = StaticMapReport::default();
    for house in houses_by_id(map) {
        if house.id == 0 || !included(&house.name, filter) {
            continue;
        }
        report.attempted += 1;
        match build_static_map_house(map, house.id, database) {
            Some(entry) => {
                data.houses.push(entry);
                report.exported += 1;
            }
            None => report.failed_house_names.push(house.name.clone()),
        }
    }
    (data, report)
}

// ---- template merge ---------------------------------------------------

/// `normalizeHouseNameAlias`: normalized name with street-type stop
/// words removed (the normalized name itself when nothing remains).
pub fn normalize_house_name_alias_bytes(name: &[u8]) -> Vec<u8> {
    const STOP_WORDS: [&[u8]; 9] = [
        b"street",
        b"place",
        b"lane",
        b"avenue",
        b"road",
        b"boulevard",
        b"blvd",
        b"square",
        b"way",
    ];
    let normalized = normalize_house_name_bytes(name);
    let alias = normalized
        .split(|byte| *byte == b' ')
        .filter(|token| !token.is_empty() && !STOP_WORDS.contains(token))
        .collect::<Vec<_>>()
        .join(&b' ');
    if alias.is_empty() {
        normalized
    } else {
        alias
    }
}

pub fn normalize_house_name_alias(name: &str) -> String {
    String::from_utf8(normalize_house_name_alias_bytes(name.as_bytes()))
        .expect("ascii normalization preserves utf-8")
}

/// Generated-id → template-id position difference
/// (`HousePositionDelta`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HousePositionDelta {
    pub dx: i32,
    pub dy: i32,
    pub dz: i32,
}

/// `StaticDataTemplateMergeStats`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StaticDataMergeStats {
    pub generated_houses: usize,
    pub matched_template_houses: usize,
    pub missing_template_houses: usize,
    pub appended_generated_houses: usize,
    pub remapped_ids: usize,
    pub final_houses: usize,
}

/// Outcome of `mergeStaticDataTemplate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticDataMerge {
    pub data: StaticData,
    /// Generated house id → final (template or reassigned) id.
    pub house_id_remap: HashMap<u32, u32>,
    pub house_position_delta_remap: HashMap<u32, HousePositionDelta>,
    pub stats: StaticDataMergeStats,
}

/// `mergeStaticDataTemplate`: template houses keep their order and
/// fields (position included), taking only beds/price from a matched
/// generated house when those are positive; unmatched template houses
/// stay, unmatched generated houses are appended with a fresh id
/// above the maximum when theirs collides. Matching tries exact
/// name, normalized name, alias name, then anchor position, each
/// generated house at most once.
pub fn merge_static_data_template(
    template: &StaticData,
    generated: &StaticData,
) -> StaticDataMerge {
    let mut by_name: HashMap<&[u8], Vec<usize>> = HashMap::new();
    let mut by_normalized: HashMap<Vec<u8>, Vec<usize>> = HashMap::new();
    let mut by_alias: HashMap<Vec<u8>, Vec<usize>> = HashMap::new();
    let mut by_position: HashMap<(u32, u32, u32), Vec<usize>> = HashMap::new();
    for (index, house) in generated.houses.iter().enumerate() {
        let name = house.name.as_ref().map_or(&[][..], |name| name.as_bytes());
        by_name.entry(name).or_default().push(index);
        let normalized = normalize_house_name_bytes(name);
        by_alias
            .entry(normalize_house_name_alias_bytes(&normalized))
            .or_default()
            .push(index);
        by_normalized.entry(normalized).or_default().push(index);
        if let Some(position) = &house.position {
            by_position.entry(position.tuple()).or_default().push(index);
        }
    }
    let mut used = vec![false; generated.houses.len()];
    let pick = |candidates: Option<&Vec<usize>>, used: &[bool]| -> Option<usize> {
        candidates?
            .iter()
            .copied()
            .find(|index| !used.get(*index).copied().unwrap_or(true))
    };

    let mut merged = StaticData {
        houses: Vec::new(),
        unknown_fields: template.unknown_fields.clone(),
    };
    let mut house_id_remap = HashMap::new();
    let mut house_position_delta_remap = HashMap::new();
    let mut stats = StaticDataMergeStats {
        generated_houses: generated.houses.len(),
        ..StaticDataMergeStats::default()
    };

    for template_house in &template.houses {
        let name = template_house
            .name
            .as_ref()
            .map_or(&[][..], |name| name.as_bytes());
        let matched = pick(by_name.get(name), &used)
            .or_else(|| pick(by_normalized.get(&normalize_house_name_bytes(name)), &used))
            .or_else(|| pick(by_alias.get(&normalize_house_name_alias_bytes(name)), &used))
            .or_else(|| {
                template_house
                    .position
                    .as_ref()
                    .and_then(|position| pick(by_position.get(&position.tuple()), &used))
            });
        let Some(index) = matched else {
            merged.houses.push(template_house.clone());
            stats.missing_template_houses += 1;
            continue;
        };
        used[index] = true;
        stats.matched_template_houses += 1;
        let generated_house = &generated.houses[index];
        let mut house = template_house.clone();
        if house.position.is_none() {
            house.position = generated_house.position.clone();
        }
        if generated_house.beds.is_some_and(|beds| beds > 0) {
            house.beds = generated_house.beds;
        }
        if generated_house.price.is_some_and(|price| price > 0) {
            house.price = generated_house.price;
        }
        merged.houses.push(house);

        let generated_id = generated_house.house_id.unwrap_or(0);
        let template_id = template_house.house_id.unwrap_or(0);
        house_id_remap.insert(generated_id, template_id);
        if generated_id != template_id {
            stats.remapped_ids += 1;
        }
        let delta = match (&generated_house.position, &template_house.position) {
            (Some(generated_pos), Some(template_pos)) => {
                let (generated_pos, template_pos) = (generated_pos.tuple(), template_pos.tuple());
                HousePositionDelta {
                    dx: generated_pos.0 as i32 - template_pos.0 as i32,
                    dy: generated_pos.1 as i32 - template_pos.1 as i32,
                    dz: generated_pos.2 as i32 - template_pos.2 as i32,
                }
            }
            _ => HousePositionDelta::default(),
        };
        house_position_delta_remap.insert(generated_id, delta);
    }

    let mut used_ids: HashSet<u32> = merged
        .houses
        .iter()
        .map(|house| house.house_id.unwrap_or(0))
        .collect();
    let mut next_id = used_ids.iter().max().map_or(1, |max| max + 1);
    for (index, generated_house) in generated.houses.iter().enumerate() {
        if used[index] {
            continue;
        }
        stats.appended_generated_houses += 1;
        let mut house = generated_house.clone();
        let generated_id = generated_house.house_id.unwrap_or(0);
        let mut target_id = generated_id;
        if used_ids.contains(&target_id) {
            while used_ids.contains(&next_id) {
                next_id += 1;
            }
            target_id = next_id;
            next_id += 1;
            house.house_id = Some(target_id);
        }
        used_ids.insert(target_id);
        merged.houses.push(house);
        house_id_remap.insert(generated_id, target_id);
        if generated_id != target_id {
            stats.remapped_ids += 1;
        }
        house_position_delta_remap.insert(generated_id, HousePositionDelta::default());
    }
    stats.final_houses = merged.houses.len();
    StaticDataMerge {
        data: merged,
        house_id_remap,
        house_position_delta_remap,
        stats,
    }
}

/// `remapStaticMapDataHouseIds`: rewrite generated preview ids
/// through the merge remap, dropping entries whose target id was
/// already emitted.
pub fn remap_static_map_house_ids(
    data: &StaticMapData,
    house_id_remap: &HashMap<u32, u32>,
) -> StaticMapData {
    if house_id_remap.is_empty() {
        return data.clone();
    }
    let mut used_ids = HashSet::new();
    let mut houses = Vec::new();
    for house in &data.houses {
        let source_id = house.house_id.unwrap_or(0);
        let target_id = house_id_remap.get(&source_id).copied().unwrap_or(source_id);
        if !used_ids.insert(target_id) {
            continue;
        }
        let mut house = house.clone();
        house.house_id = Some(target_id);
        houses.push(house);
    }
    StaticMapData {
        houses,
        unknown_fields: Vec::new(),
    }
}

/// `mergeStaticMapDataTemplate` (house-filter exports): generated
/// entries replace template entries with the same id in place, the
/// rest append; template order and unknown fields survive.
pub fn merge_static_map_data_template(
    template: &StaticMapData,
    generated: &StaticMapData,
) -> StaticMapData {
    let mut merged = template.clone();
    let mut index_by_id: HashMap<u32, usize> = HashMap::new();
    for (index, house) in merged.houses.iter().enumerate() {
        index_by_id
            .entry(house.house_id.unwrap_or(0))
            .or_insert(index);
    }
    for house in &generated.houses {
        match index_by_id.get(&house.house_id.unwrap_or(0)) {
            Some(index) => merged.houses[*index] = house.clone(),
            None => merged.houses.push(house.clone()),
        }
    }
    merged
}

/// `reorderStaticMapDataHouseEntries`: entries named by the
/// staticdata house order first (in that order), the rest after in
/// their original order.
pub fn reorder_static_map_houses(data: &StaticMapData, house_order: &[u32]) -> StaticMapData {
    if house_order.is_empty() {
        return data.clone();
    }
    let mut used = vec![false; data.houses.len()];
    let mut houses = Vec::with_capacity(data.houses.len());
    for id in house_order {
        for (index, house) in data.houses.iter().enumerate() {
            if !used[index] && house.house_id.unwrap_or(0) == *id {
                used[index] = true;
                houses.push(house.clone());
            }
        }
    }
    for (index, house) in data.houses.iter().enumerate() {
        if !used[index] {
            houses.push(house.clone());
        }
    }
    StaticMapData {
        houses,
        unknown_fields: Vec::new(),
    }
}

/// `buildStaticMapHouseTemplates`: valid template previews keyed by
/// generated house id (through the merge remap; without a remap, by
/// their own id). Framing is kept exactly as the template's.
pub fn build_static_map_house_templates(
    template: &StaticMapData,
    house_id_remap: &HashMap<u32, u32>,
) -> HashMap<u32, StaticMapHouse> {
    let valid = |house: &StaticMapHouse| -> Option<StaticMapHouse> {
        let (width, height, floors) = house.dimensions.as_ref()?.tuple();
        let origin = house.origin.as_ref()?.tuple();
        // `buildStaticMapHouseTemplate` rejects entries without
        // data/origin/dimensions/preview/layer, and casts the
        // dimensions/origin to `int` (oversized wraps invalid).
        if !house.has_data || !house.has_preview || !house.has_layer {
            return None;
        }
        let fits_int = |value: u32| value <= i32::MAX as u32;
        if ![width, height, floors, origin.0, origin.1, origin.2]
            .iter()
            .all(|value| fits_int(*value))
        {
            return None;
        }
        if width == 0 || height == 0 || floors == 0 {
            return None;
        }
        let total_cells = u64::from(width) * u64::from(height) * u64::from(floors);
        if total_cells == 0 || total_cells > u64::from(u32::MAX) {
            return None;
        }
        // The original walks the template tiles by skip, truncating
        // past the volume, and re-serializes them verbatim
        // (`PreserveTemplateStaticMapHouseItems`), skip always set.
        let mut tiles = Vec::new();
        let mut linear_index = 0u64;
        for tile in &house.tiles {
            if linear_index >= total_cells {
                break;
            }
            let skip = tile.skip.unwrap_or(0);
            tiles.push(StaticMapTile {
                // Item values pass through the getter: an absent
                // value re-serializes as an explicit 0.
                items: tile
                    .item_values()
                    .into_iter()
                    .map(StaticMapItem::new)
                    .collect(),
                skip: Some(skip),
                is_house_tile: None,
                unknown_fields: Vec::new(),
            });
            linear_index += u64::from(skip) + 1;
        }
        if tiles.is_empty() {
            // An empty serialized tile list becomes one tile
            // skipping the whole volume.
            tiles.push(StaticMapTile {
                items: Vec::new(),
                skip: Some(u32::try_from(total_cells - 1).unwrap_or(u32::MAX)),
                is_house_tile: None,
                unknown_fields: Vec::new(),
            });
        }
        Some(StaticMapHouse {
            house_id: house.house_id,
            // Framing passes through the getters, so every
            // coordinate is set and nested unknown fields drop.
            origin: Some(ProtoPosition::new(origin.0, origin.1, origin.2)),
            dimensions: Some(ProtoPosition::new(width, height, floors)),
            tiles,
            has_data: true,
            has_preview: true,
            has_layer: true,
            ..StaticMapHouse::default()
        })
    };
    let mut templates = HashMap::new();
    if house_id_remap.is_empty() {
        for house in &template.houses {
            if let Some(entry) = valid(house) {
                templates.insert(house.house_id.unwrap_or(0), entry);
            }
        }
        return templates;
    }
    let by_id: HashMap<u32, &StaticMapHouse> = template
        .houses
        .iter()
        .map(|house| (house.house_id.unwrap_or(0), house))
        .collect();
    for (source_id, target_id) in house_id_remap {
        if let Some(house) = by_id.get(target_id) {
            if let Some(entry) = valid(house) {
                templates.insert(*source_id, entry);
            }
        }
    }
    templates
}

/// `serializeStaticMapDataHouses` with template framing: a house
/// with a valid template preview reuses it verbatim (only the id is
/// the map house's, remapped later); the rest use dynamic framing.
pub fn generate_static_map_data_with_templates(
    map: &Map,
    database: &ItemDatabase,
    filter: Option<&HashSet<String>>,
    templates: &HashMap<u32, StaticMapHouse>,
) -> (StaticMapData, StaticMapReport) {
    let mut data = StaticMapData::default();
    let mut report = StaticMapReport::default();
    for house in houses_by_id(map) {
        if house.id == 0 || !included(&house.name, filter) {
            continue;
        }
        report.attempted += 1;
        if let Some(template) = templates.get(&house.id) {
            let mut entry = template.clone();
            entry.house_id = Some(house.id);
            data.houses.push(entry);
            report.exported += 1;
            continue;
        }
        match build_static_map_house(map, house.id, database) {
            Some(entry) => {
                data.houses.push(entry);
                report.exported += 1;
            }
            None => report.failed_house_names.push(house.name.clone()),
        }
    }
    (data, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::ItemType;
    use rme_core::{House, Item, Tile, Town};

    fn database() -> ItemDatabase {
        let mut database = ItemDatabase::new();
        for (id, client_id, bottom, order, border) in [
            (100, 1000, true, 2, false),  // ground-ish bottom
            (101, 1001, true, 1, true),   // border
            (102, 1002, false, 0, false), // common
            (103, 1003, true, 3, false),  // top
            (104, 0, false, 0, false),    // no client id: dropped
            (105, 1005, false, 0, false), // client id but no sprite: dropped
        ] {
            database.insert(ItemType {
                id,
                client_id,
                has_sprite: id != 105,
                always_on_bottom: bottom,
                always_on_top_order: order,
                is_border: border,
                ..ItemType::default()
            });
        }
        database
    }

    fn map_with_houses() -> Map {
        let mut map = Map::default();
        map.towns.push(Town {
            id: 1,
            name: b"Thais".to_vec(),
            temple: Position::new(100, 100, 7),
            unknown_tail: Vec::new(),
        });
        map.houses.push(House {
            id: 1,
            name: "Beach (Shop)".to_owned(),
            exit: Position::new(101, 102, 7),
            rent: 500,
            guildhall: false,
            town_id: 1,
            client_id: 0,
            beds: 2,
        });
        map.houses.push(House {
            id: 2,
            name: "No Tiles".to_owned(),
            exit: Position::new(0, 0, 7),
            rent: -5,
            guildhall: true,
            town_id: 99,
            client_id: 0,
            beds: 0,
        });
        // House 1: 2x2 on floor 7, one empty corner.
        for (x, y, ground, items) in [
            (100, 100, Some(100), vec![102, 101, 103, 104, 105]),
            (100, 101, Some(100), vec![]),
            (101, 101, Some(100), vec![102]),
        ] {
            let mut tile = Tile {
                house_id: Some(1),
                ground: ground.map(Item::new),
                ..Tile::default()
            };
            tile.items = items.into_iter().map(Item::new).collect();
            map.tiles.insert(Position::new(x, y, 7), tile);
        }
        map
    }

    #[test]
    fn static_data_generation_and_roundtrip() {
        let map = map_with_houses();
        let data = generate_static_data(&map, None);
        assert_eq!(data.houses.len(), 2);
        let first = &data.houses[0];
        assert_eq!(first.house_id, Some(1));
        assert_eq!(first.shop, Some(true));
        assert_eq!(
            first.city.as_ref().map(|city| city.as_bytes()),
            Some(&b"Thais"[..])
        );
        assert_eq!(first.price, Some(500));
        assert_eq!(first.size_sqm, Some(3)); // House::size() over its 3 tiles
        assert_eq!(first.position, Some(ProtoPosition::new(101, 102, 7)));
        let second = &data.houses[1];
        assert_eq!(second.price, Some(0)); // negative rent clamped
        assert_eq!(
            second.city.as_ref().map(|city| city.as_bytes()),
            Some(&b""[..])
        );
        assert_eq!(second.size_sqm, Some(0)); // no tiles, no stored size to fall back on

        let bytes = data.encode();
        let decoded = StaticData::decode(&bytes).unwrap();
        assert_eq!(decoded, data);
        assert_eq!(decoded.encode(), bytes);

        // Name filter is normalized on both sides.
        let filter: HashSet<String> = ["  beach   (shop) ".to_owned()]
            .into_iter()
            .map(|name| normalize_house_name(&name))
            .collect();
        assert_eq!(generate_static_data(&map, Some(&filter)).houses.len(), 1);
    }

    #[test]
    fn static_map_data_skip_walk_and_draw_order() {
        let map = map_with_houses();
        let (data, report) = generate_static_map_data(&map, &database(), None);
        assert_eq!(report.attempted, 2);
        assert_eq!(report.exported, 1);
        assert_eq!(report.failed_house_names, ["No Tiles"]);

        let house = &data.houses[0];
        assert_eq!(house.origin, Some(ProtoPosition::new(100, 100, 7)));
        assert_eq!(house.dimensions, Some(ProtoPosition::new(2, 2, 1)));
        // Walk is x-major: (100,100) items, (100,101) ground,
        // (101,100) empty, (101,101) ground+common.
        assert_eq!(house.tiles.len(), 3);
        // ground, border, common, top; client-id 0 dropped.
        assert_eq!(house.tiles[0].item_values(), [1000, 1001, 1002, 1003]);
        assert_eq!(house.tiles[0].skip, Some(0));
        assert_eq!(house.tiles[1].item_values(), [1000]);
        assert_eq!(house.tiles[1].skip, Some(1)); // empty (101,100)
        assert_eq!(house.tiles[2].item_values(), [1000, 1002]);
        assert_eq!(house.tiles[2].skip, Some(0));
        assert_eq!(house.covered_cells(), 4);

        let bytes = data.encode();
        let decoded = StaticMapData::decode(&bytes).unwrap();
        assert_eq!(decoded, data);
        assert_eq!(decoded.encode(), bytes);
    }

    #[test]
    fn unknown_fields_survive_decode_encode() {
        // Field 1 (monster) at top level, field 99 inside a house.
        let mut bytes = Vec::new();
        write_bytes_field(&mut bytes, 1, &[0x08, 0x07]);
        let mut house = Vec::new();
        write_u32_field(&mut house, 1, 42);
        write_u32_field(&mut house, 99, 7);
        write_bytes_field(&mut bytes, 3, &house);
        let decoded = StaticData::decode(&bytes).unwrap();
        assert_eq!(decoded.houses[0].house_id, Some(42));
        assert_eq!(decoded.unknown_fields.len(), 1);
        assert_eq!(decoded.houses[0].unknown_fields.len(), 1);
        // Houses re-encode first; content is preserved either way.
        let again = StaticData::decode(&decoded.encode()).unwrap();
        assert_eq!(again, decoded);
    }

    #[test]
    fn proto2_presence_nested_unknown_and_wire_semantics() {
        // House: wrong-wire house_id, oversized price varint,
        // bool varint 2, partial position with a nested unknown,
        // a second position occurrence merging in, unknown group.
        let mut house = Vec::new();
        write_bytes_field(&mut house, 1, b"nope"); // house_id, wire 2
        write_tag(&mut house, 4, 0);
        write_varint(&mut house, u64::from(u32::MAX) + 5); // price
        write_u32_field(&mut house, 8, 2); // guildhall
        let mut position = Vec::new();
        write_u32_field(&mut position, 1, 100);
        write_u32_field(&mut position, 9, 7); // nested unknown
        write_bytes_field(&mut house, 6, &position);
        let mut position = Vec::new();
        write_u32_field(&mut position, 2, 200);
        write_bytes_field(&mut house, 6, &position);
        // Unknown group field 50 holding field 1 varint 1.
        write_tag(&mut house, 50, 3);
        write_u32_field(&mut house, 1, 1);
        write_tag(&mut house, 50, 4);
        let mut bytes = Vec::new();
        write_bytes_field(&mut bytes, 3, &house);

        let decoded = StaticData::decode(&bytes).unwrap();
        let house = &decoded.houses[0];
        assert_eq!(house.house_id, None); // wrong wire -> unknown
        assert_eq!(house.price, Some(4)); // varint truncates
        assert_eq!(house.guildhall, Some(true));
        let position = house.position.as_ref().unwrap();
        assert_eq!(position.x, Some(100));
        assert_eq!(position.y, Some(200)); // merged occurrence
        assert_eq!(position.z, None); // presence kept
        assert_eq!(position.tuple(), (100, 200, 0));
        assert_eq!(position.unknown_fields.len(), 1);
        assert_eq!(house.unknown_fields.len(), 2); // id + group
        let again = StaticData::decode(&decoded.encode()).unwrap();
        assert_eq!(again, decoded);
        assert_eq!(again.encode(), decoded.encode());

        // StaticMapData: unknown at data/preview/layer/item
        // levels, absent item value, duplicate `data` merging.
        let mut item = Vec::new();
        write_u32_field(&mut item, 9, 3); // item unknown, no value
        let mut tile = Vec::new();
        write_bytes_field(&mut tile, 1, &item);
        write_u32_field(&mut tile, 2, 0); // skip
        let mut layer = Vec::new();
        write_bytes_field(&mut layer, 3, &tile);
        write_u32_field(&mut layer, 9, 4); // layer unknown
        let mut preview = Vec::new();
        write_bytes_field(&mut preview, 2, &layer);
        write_u32_field(&mut preview, 9, 5); // preview unknown
        let mut origin = Vec::new();
        write_u32_field(&mut origin, 1, 10);
        let mut data = Vec::new();
        write_bytes_field(&mut data, 1, &origin);
        write_bytes_field(&mut data, 3, &preview);
        write_u32_field(&mut data, 9, 6); // data unknown
        let mut dimensions = Vec::new();
        write_u32_field(&mut dimensions, 1, 1);
        write_u32_field(&mut dimensions, 2, 1);
        write_u32_field(&mut dimensions, 3, 1);
        let mut data2 = Vec::new();
        write_bytes_field(&mut data2, 2, &dimensions);
        let mut entry = Vec::new();
        write_u32_field(&mut entry, 1, 42);
        write_bytes_field(&mut entry, 2, &data);
        write_bytes_field(&mut entry, 2, &data2);
        let mut bytes = Vec::new();
        write_bytes_field(&mut bytes, 1, &entry);

        let decoded = StaticMapData::decode(&bytes).unwrap();
        let house = &decoded.houses[0];
        assert_eq!(house.origin.as_ref().unwrap().tuple(), (10, 0, 0));
        assert_eq!(house.dimensions.as_ref().unwrap().tuple(), (1, 1, 1));
        assert_eq!(house.data_unknown_fields.len(), 1);
        assert_eq!(house.preview_unknown_fields.len(), 1);
        assert_eq!(house.layer_unknown_fields.len(), 1);
        assert_eq!(house.tiles[0].items[0].value, None);
        assert_eq!(house.tiles[0].item_values(), [0]);
        assert_eq!(house.tiles[0].items[0].unknown_fields.len(), 1);
        // Nested unknowns re-encode inside their own submessage:
        // a second roundtrip is a fixed point.
        let again = StaticMapData::decode(&decoded.encode()).unwrap();
        assert_eq!(again, decoded);
        assert_eq!(again.encode(), decoded.encode());

        // Invalid UTF-8 in a proto2 string field parses and
        // re-encodes byte-identically; name matching is byte-wise.
        let mut house = Vec::new();
        write_bytes_field(&mut house, 2, &[0xff, b'A', 0x80]);
        let mut bytes = Vec::new();
        write_bytes_field(&mut bytes, 3, &house);
        let decoded = StaticData::decode(&bytes).unwrap();
        assert_eq!(
            decoded.houses[0].name.as_ref().unwrap().as_bytes(),
            [0xff, b'A', 0x80]
        );
        assert_eq!(decoded.encode(), bytes);
        assert_eq!(
            normalize_house_name_bytes(&[0xff, b' ', b'A']),
            [0xff, b' ', b'a']
        );

        // Stray/mismatched end-group and oversized field numbers
        // are parse errors, not unknown fields.
        assert!(StaticData::decode(&[0x0c]).is_err()); // field 1, wire 4
        let mut bad = Vec::new();
        write_tag(&mut bad, 50, 3);
        write_tag(&mut bad, 51, 4);
        assert!(StaticData::decode(&bad).is_err());
        let mut bad = Vec::new();
        write_tag(&mut bad, 536_870_912, 0);
        write_varint(&mut bad, 1);
        assert!(StaticData::decode(&bad).is_err());
    }

    #[test]
    fn normalize_house_name_matches_original() {
        assert_eq!(normalize_house_name("  Beach\t House  "), "beach house");
        assert_eq!(normalize_house_name(""), "");
        assert_eq!(normalize_house_name("A  B"), "a b");
    }
    #[test]
    fn template_merge_matching_order_and_id_collision() {
        let house = |id, name: &str, position| StaticHouse {
            house_id: Some(id),
            name: Some(name.into()),
            position,
            ..StaticHouse::default()
        };
        let template = StaticData {
            houses: vec![
                house(10, "Beach Street 1", Some(ProtoPosition::new(1, 1, 7))),
                house(11, "Renamed", Some(ProtoPosition::new(5, 5, 7))),
                house(12, "Gone", None),
            ],
            unknown_fields: vec![vec![0x0a, 0x00]],
        };
        let generated = StaticData {
            houses: vec![
                // Alias match: "beach 1" after dropping "street".
                house(1, "Beach 1", Some(ProtoPosition::new(2, 1, 7))),
                // Position match despite the different name.
                house(2, "Other Name", Some(ProtoPosition::new(5, 5, 7))),
                // Unmatched, id collides with a template id.
                house(12, "Brand New", None),
            ],
            unknown_fields: Vec::new(),
        };
        let merge = merge_static_data_template(&template, &generated);
        assert_eq!(merge.stats.matched_template_houses, 2);
        assert_eq!(merge.stats.missing_template_houses, 1);
        assert_eq!(merge.stats.appended_generated_houses, 1);
        assert_eq!(merge.stats.remapped_ids, 3);
        assert_eq!(merge.data.unknown_fields.len(), 1);
        let ids: Vec<_> = merge
            .data
            .houses
            .iter()
            .map(|house| house.house_id)
            .collect();
        // Appended house reassigned above the maximum (12 -> 13).
        assert_eq!(ids, [Some(10), Some(11), Some(12), Some(13)]);
        assert_eq!(merge.house_id_remap[&1], 10);
        assert_eq!(merge.house_id_remap[&12], 13);
        assert_eq!(merge.house_position_delta_remap[&1].dx, 1);
        assert_eq!(normalize_house_name_alias("Beach Street 1"), "beach 1");
        assert_eq!(normalize_house_name_alias("Street"), "street");
    }
}
