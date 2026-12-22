//! Browse-tile and item-properties editing: the headless core of the
//! original `browse_tile_window` ("Browse Field") and
//! `properties_window` (Simple / Contents / Advanced tabs).
//!
//! In the C++ editor every item attribute lives in one string-keyed map
//! (`ItemAttributes`): setters for the typed fields write the well-known
//! keys `aid`, `uid`, `subtype`, `text`, `desc`, `doorid`, `depotid` and
//! `destination.x/y/z`, and the Advanced grid edits that same map. The
//! Rust model instead keeps typed OTBM attributes and the attribute map
//! apart so files round-trip losslessly, so this module translates
//! between the two views:
//!
//! - [`property_rows`] renders an item as grid rows (typed attributes
//!   under their well-known keys, attribute-map entries as themselves);
//! - [`apply_property_rows`] rebuilds the item from edited rows, routing
//!   well-known keys back to typed attributes and everything else into a
//!   single attribute map (sorted by key, duplicates last-wins, like the
//!   C++ `std::map`). Rows that were not touched keep their exact
//!   original encoding (a `Float` attribute-map value stays `Float`, a
//!   rune-charges subtype stays rune charges, an unknown attribute tail
//!   is preserved verbatim as a read-only row).
//!
//! Which specialised Simple-tab controls an item gets is decided by
//! its item type, as in the original (`getDoor`/`getDepot`/
//! `getTeleport`/`isSplash`/`isFluidContainer`, the Contents tab for
//! containers): see [`property_controls`]. When no item database is
//! loaded (or the type does not claim the kind) a present typed
//! attribute still earns its control, so maps stay editable without
//! client data — the one deliberate deviation from the original
//! windows. Duplicate-door checks likewise treat a door-type item
//! without a door-id attribute as a door with id 0 (unassigned).

use std::collections::{BTreeMap, BTreeSet};

use rme_core::{
    AttributeValue, Item, ItemAttribute, Map, NamedAttribute, Position, Tile, TileFlags,
    MAP_MAX_LAYER,
};
use rme_data::ItemType;

use crate::container_properties::container_add_insert_index;
use crate::controls::{parse_clipboard_position, wx_string_to_int, NumberTextCtrl};
use crate::{Action, ActionBuilder, ActionKind};

/// Where an item sits on its tile, in browse-list terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemSlot {
    Ground,
    Item(usize),
}

/// The Browse Field list order: items top-first (reverse storage order),
/// ground last, as `BrowseTileListBox::UpdateItems` builds it.
pub fn browse_entries(tile: &Tile) -> Vec<(ItemSlot, u16)> {
    let mut entries: Vec<(ItemSlot, u16)> = tile
        .items
        .iter()
        .enumerate()
        .rev()
        .map(|(index, item)| (ItemSlot::Item(index), item.id))
        .collect();
    if let Some(ground) = &tile.ground {
        entries.push((ItemSlot::Ground, ground.id));
    }
    entries
}

/// One Browse Field row's label: `"%d - %s"` with the item id and
/// the type name (`BrowseTileListBox::OnDrawItem`); an unknown type
/// has the default empty name, so the label ends after the dash.
pub fn browse_label(item_id: u16, name: &str) -> String {
    format!("{item_id} - {name}")
}

/// Which Browse Field buttons are enabled for a list selection
/// (`BrowseTileWindow::UpdateButtons`): Delete for any selection,
/// Select RAW and Properties for exactly one, Up/Down only for a
/// single item that can move that way (the ground never moves and
/// no item moves below it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BrowseButtons {
    pub delete: bool,
    pub select_raw: bool,
    pub properties: bool,
    pub up: bool,
    pub down: bool,
}

pub fn browse_buttons(tile: &Tile, selected: &BTreeSet<ItemSlot>) -> BrowseButtons {
    let single = (selected.len() == 1).then(|| *selected.iter().next().expect("one selected"));
    BrowseButtons {
        delete: !selected.is_empty(),
        select_raw: single.is_some(),
        properties: single.is_some(),
        up: single.is_some_and(|slot| can_move_browse_item(tile, slot, true)),
        down: single.is_some_and(|slot| can_move_browse_item(tile, slot, false)),
    }
}

/// The item Browse Field's Select RAW acts on
/// (`BrowseTileListBox::GetSelectedItem` over
/// `Tile::getTopSelectedItem`): the topmost selected item that is
/// not a metaitem, else the selected ground when it is not one.
/// `None` for an empty list or selection, or when only metaitems
/// are selected — the original then selects no brush.
pub fn top_selected_browse_slot(
    tile: &Tile,
    selected: &BTreeSet<ItemSlot>,
    is_metaitem: impl Fn(u16) -> bool,
) -> Option<ItemSlot> {
    if selected.is_empty() {
        return None;
    }
    for (index, item) in tile.items.iter().enumerate().rev() {
        if selected.contains(&ItemSlot::Item(index)) && !is_metaitem(item.id) {
            return Some(ItemSlot::Item(index));
        }
    }
    match &tile.ground {
        Some(ground) if selected.contains(&ItemSlot::Ground) && !is_metaitem(ground.id) => {
            Some(ItemSlot::Ground)
        }
        _ => None,
    }
}

/// The information block under the Browse Field list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileInfo {
    pub position: Position,
    pub item_count: usize,
    pub protection_zone: bool,
    pub no_pvp: bool,
    pub no_logout: bool,
    pub pvp_zone: bool,
    pub house_id: Option<u32>,
}

pub fn tile_info(position: Position, tile: &Tile) -> TileInfo {
    TileInfo {
        position,
        item_count: tile.items.len() + usize::from(tile.ground.is_some()),
        protection_zone: tile.flags.contains(TileFlags::PROTECTION_ZONE),
        no_pvp: tile.flags.contains(TileFlags::NO_PVP),
        no_logout: tile.flags.contains(TileFlags::NO_LOGOUT),
        pvp_zone: tile.flags.contains(TileFlags::PVP_ZONE),
        house_id: tile.house_id,
    }
}

/// Whether the Browse Field Up/Down buttons are enabled for a slot:
/// ground never moves, and an item cannot move past the top or onto
/// (below) the ground, mirroring `BrowseTileWindow::UpdateButtons`.
pub fn can_move_browse_item(tile: &Tile, slot: ItemSlot, up: bool) -> bool {
    match slot {
        ItemSlot::Ground => false,
        ItemSlot::Item(index) => {
            if index >= tile.items.len() {
                false
            } else if up {
                index + 1 < tile.items.len()
            } else {
                index > 0
            }
        }
    }
}

/// Moves an item one step towards the top (`up`) or bottom of its tile,
/// the Browse Field Up/Down buttons (`ChangeItemIndex`). The
/// original edits a deep copy in the modal dialog and commits the
/// whole session as one `ACTION_DELETE_TILES` action on OK (or
/// Select RAW); the side panel applies each edit at once as its
/// own undo step, carrying that commit's kind and label.
pub fn move_browse_item(map: &mut Map, position: Position, slot: ItemSlot, up: bool) -> Action {
    let mut builder =
        ActionBuilder::new(ActionKind::DeleteTiles.label()).with_kind(ActionKind::DeleteTiles);
    let Some(tile) = map.tiles.get(&position) else {
        return builder.finish(map);
    };
    if !can_move_browse_item(tile, slot, up) {
        return builder.finish(map);
    }
    let ItemSlot::Item(index) = slot else {
        return builder.finish(map);
    };
    let other = if up { index + 1 } else { index - 1 };
    builder.tile_mut(map, position).items.swap(index, other);
    builder.finish(map)
}

/// Deletes the selected browse entries (ground included), the Browse
/// Field Delete button (`Tile::popSelectedItems`, which also clears
/// the tile's selected flag — the GUI drops the map selection on
/// the tile to match). Same commit kind/label as
/// [`move_browse_item`].
pub fn delete_browse_items(map: &mut Map, position: Position, slots: &[ItemSlot]) -> Action {
    let mut builder =
        ActionBuilder::new(ActionKind::DeleteTiles.label()).with_kind(ActionKind::DeleteTiles);
    if !map.tiles.contains_key(&position) || slots.is_empty() {
        return builder.finish(map);
    }
    let tile = builder.tile_mut(map, position);
    if slots.contains(&ItemSlot::Ground) {
        tile.ground = None;
    }
    let mut indexes: Vec<usize> = slots
        .iter()
        .filter_map(|slot| match slot {
            ItemSlot::Item(index) => Some(*index),
            ItemSlot::Ground => None,
        })
        .collect();
    indexes.sort_unstable();
    indexes.dedup();
    for index in indexes.into_iter().rev() {
        if index < tile.items.len() {
            tile.items.remove(index);
        }
    }
    builder.finish(map)
}

/// Resolves a browse slot plus a container-child path (indexes into
/// `Item::children`, the Contents tab) to the item itself.
pub fn item_at<'a>(
    map: &'a Map,
    position: Position,
    slot: ItemSlot,
    path: &[usize],
) -> Option<&'a Item> {
    let tile = map.tiles.get(&position)?;
    let mut item = match slot {
        ItemSlot::Ground => tile.ground.as_ref()?,
        ItemSlot::Item(index) => tile.items.get(index)?,
    };
    for &index in path {
        item = item.children.get(index)?;
    }
    Some(item)
}

fn item_at_mut<'a>(tile: &'a mut Tile, slot: ItemSlot, path: &[usize]) -> Option<&'a mut Item> {
    let mut item = match slot {
        ItemSlot::Ground => tile.ground.as_mut()?,
        ItemSlot::Item(index) => tile.items.get_mut(index)?,
    };
    for &index in path {
        item = item.children.get_mut(index)?;
    }
    Some(item)
}

/// Adds `item` to the container at `path` (empty path: the browse
/// slot itself), `ContainerItemButton::OnAddItem`: inserted at
/// `index` when that slot is occupied, appended otherwise. The
/// original gates the add on the container volume (the popup
/// disables Add and a double-click checks
/// `getVolume() > getItemCount()`); `volume` carries that gate
/// here — a full container, or a target that no longer resolves,
/// yields an empty action. Unlike the original, which mutates
/// the live container outside any undo batch, the add is one
/// undoable action, like [`delete_container_child`].
pub fn add_container_child(
    map: &mut Map,
    position: Position,
    slot: ItemSlot,
    path: &[usize],
    index: usize,
    item: Item,
    volume: Option<usize>,
) -> Action {
    let mut builder = ActionBuilder::new("Add container item");
    let Some(container) = item_at(map, position, slot, path) else {
        return builder.finish(map);
    };
    if volume.is_some_and(|volume| container.children.len() >= volume) {
        return builder.finish(map);
    }
    let tile = builder.tile_mut(map, position);
    if let Some(container) = item_at_mut(tile, slot, path) {
        let at = container_add_insert_index(index, container.children.len());
        container.children.insert(at, item);
    }
    builder.finish(map)
}

/// Deletes one container child (the last element of `path`).
pub fn delete_container_child(
    map: &mut Map,
    position: Position,
    slot: ItemSlot,
    path: &[usize],
) -> Action {
    let mut builder =
        ActionBuilder::new("Delete container item").with_kind(ActionKind::DeleteTiles);
    let Some((&index, parent_path)) = path.split_last() else {
        return builder.finish(map);
    };
    if !map.tiles.contains_key(&position) {
        return builder.finish(map);
    }
    let tile = builder.tile_mut(map, position);
    if let Some(parent) = item_at_mut(tile, slot, parent_path) {
        if index < parent.children.len() {
            parent.children.remove(index);
        }
    }
    builder.finish(map)
}

// ---------------------------------------------------------------------------
// Property rows (the Advanced grid)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyKind {
    Number,
    Float,
    Boolean,
    String,
    /// Read-only row for data the grid cannot represent (an unknown
    /// attribute tail, a `None` attribute-map value); the original grid
    /// greys these out and skips them on save, here they are preserved.
    Unknown,
}

impl PropertyKind {
    pub const EDITABLE: [Self; 4] = [Self::Number, Self::Float, Self::Boolean, Self::String];

    pub fn label(self) -> &'static str {
        match self {
            Self::Number => "Number",
            Self::Float => "Float",
            Self::Boolean => "Boolean",
            Self::String => "String",
            Self::Unknown => "Unknown",
        }
    }

    /// The default value the grid resets to when the type changes
    /// (`OnGridValueChanged`).
    pub fn default_value(self) -> &'static str {
        match self {
            Self::Number => "0",
            Self::Float => "0.000000",
            Self::Boolean | Self::String | Self::Unknown => "",
        }
    }
}

/// What a row was decoded from, so an untouched row re-encodes exactly.
#[derive(Debug, Clone, PartialEq)]
enum RowOrigin {
    Typed(ItemAttribute),
    Map(NamedAttribute),
    LegacySubtype(u8),
    UnknownTail(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PropertyRow {
    pub key: String,
    pub kind: PropertyKind,
    pub value: String,
    origin: Option<RowOrigin>,
}

impl PropertyRow {
    /// A fresh row, as the Add Attribute button creates (empty key,
    /// Number 0).
    pub fn new() -> Self {
        Self {
            key: String::new(),
            kind: PropertyKind::Number,
            value: "0".to_owned(),
            origin: None,
        }
    }

    pub fn is_read_only(&self) -> bool {
        self.kind == PropertyKind::Unknown
    }

    fn typed(key: &str, value: String, attribute: &ItemAttribute) -> Self {
        Self {
            key: key.to_owned(),
            kind: PropertyKind::Number,
            value,
            origin: Some(RowOrigin::Typed(attribute.clone())),
        }
    }
}

impl Default for PropertyRow {
    fn default() -> Self {
        Self::new()
    }
}

fn format_float(value: f64) -> String {
    // The grid formats floats with "%f" of `value ? value : 0.0`,
    // so negative zero shows as "0.000000".
    format!("{:.6}", if value == 0.0 { 0.0 } else { value })
}

/// Renders an item's attributes as Advanced-grid rows, sorted by
/// key like the original's `std::map` attribute grid (stable, so
/// duplicate keys keep their relative order).
pub fn property_rows(item: &Item) -> Vec<PropertyRow> {
    let mut rows = Vec::new();
    if let Some(subtype) = item.legacy_subtype {
        rows.push(PropertyRow {
            key: "subtype".to_owned(),
            kind: PropertyKind::Number,
            value: subtype.to_string(),
            origin: Some(RowOrigin::LegacySubtype(subtype)),
        });
    }
    for attribute in &item.attributes {
        match attribute {
            ItemAttribute::Count(value) | ItemAttribute::RuneCharges(value) => {
                rows.push(PropertyRow::typed("subtype", value.to_string(), attribute));
            }
            ItemAttribute::Charges(value) => {
                rows.push(PropertyRow::typed("subtype", value.to_string(), attribute));
            }
            ItemAttribute::ActionId(value) => {
                rows.push(PropertyRow::typed("aid", value.to_string(), attribute));
            }
            ItemAttribute::UniqueId(value) => {
                rows.push(PropertyRow::typed("uid", value.to_string(), attribute));
            }
            ItemAttribute::HouseDoorId(value) => {
                rows.push(PropertyRow::typed("doorid", value.to_string(), attribute));
            }
            ItemAttribute::DepotId(value) => {
                rows.push(PropertyRow::typed("depotid", value.to_string(), attribute));
            }
            ItemAttribute::Text(value) => rows.push(PropertyRow {
                key: "text".to_owned(),
                kind: PropertyKind::String,
                value: String::from_utf8_lossy(value).into_owned(),
                origin: Some(RowOrigin::Typed(attribute.clone())),
            }),
            ItemAttribute::Description(value) => rows.push(PropertyRow {
                key: "desc".to_owned(),
                kind: PropertyKind::String,
                value: String::from_utf8_lossy(value).into_owned(),
                origin: Some(RowOrigin::Typed(attribute.clone())),
            }),
            ItemAttribute::TeleportDestination(destination) => {
                for (key, component) in [
                    ("destination.x", destination.x),
                    ("destination.y", destination.y),
                    ("destination.z", destination.z),
                ] {
                    rows.push(PropertyRow::typed(key, component.to_string(), attribute));
                }
            }
            ItemAttribute::AttributeMap(entries) => {
                for entry in entries {
                    rows.push(map_row(entry));
                }
            }
            ItemAttribute::UnknownTail(bytes) => rows.push(PropertyRow {
                key: "(unknown)".to_owned(),
                kind: PropertyKind::Unknown,
                value: format!("{} bytes", bytes.len()),
                origin: Some(RowOrigin::UnknownTail(bytes.clone())),
            }),
        }
    }
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    rows
}

fn map_row(entry: &NamedAttribute) -> PropertyRow {
    let (kind, value) = match &entry.value {
        AttributeValue::None => (PropertyKind::Unknown, String::new()),
        AttributeValue::String(value) => (
            PropertyKind::String,
            String::from_utf8_lossy(value).into_owned(),
        ),
        AttributeValue::Integer(value) => (PropertyKind::Number, value.to_string()),
        AttributeValue::Float(value) => (PropertyKind::Float, format_float(f64::from(*value))),
        AttributeValue::Double(value) => (PropertyKind::Float, format_float(*value)),
        AttributeValue::Boolean(value) => (
            PropertyKind::Boolean,
            if *value {
                "1".to_owned()
            } else {
                String::new()
            },
        ),
    };
    PropertyRow {
        key: entry.key_lossy(),
        kind,
        value,
        origin: Some(RowOrigin::Map(entry.clone())),
    }
}

/// The row with `key`, if any (the Simple tab reads its fields from the
/// same rows the Advanced grid shows, as the original keeps them in sync).
pub fn row_value<'a>(rows: &'a [PropertyRow], key: &str) -> Option<&'a str> {
    rows.iter()
        .find(|row| row.key == key)
        .map(|row| row.value.as_str())
}

/// Sets (or inserts, at the top like `SetAdvancedPropertyNumberData`)
/// a numeric row — how the Simple tab fields write through to the
/// grid. The original updates *every* row carrying the key, not
/// just the first.
pub fn set_number_row(rows: &mut Vec<PropertyRow>, key: &str, value: i64) {
    let mut found = false;
    for row in rows.iter_mut().filter(|row| row.key == key) {
        row.kind = PropertyKind::Number;
        row.value = value.to_string();
        found = true;
    }
    if !found {
        rows.insert(
            0,
            PropertyRow {
                key: key.to_owned(),
                kind: PropertyKind::Number,
                value: value.to_string(),
                origin: None,
            },
        );
    }
}

fn parse_int(row: &PropertyRow) -> Result<i64, String> {
    row.value.trim().parse::<i64>().map_err(|_| {
        format!(
            "attribute \"{}\": \"{}\" is not a whole number",
            row.key, row.value
        )
    })
}

fn parse_range(row: &PropertyRow, min: i64, max: i64, what: &str) -> Result<i64, String> {
    let value = parse_int(row)?;
    if !(min..=max).contains(&value) {
        return Err(format!(
            "{what} must be a whole number from {min} to {max}."
        ));
    }
    Ok(value)
}

/// Rebuilds an item from edited property rows. On error nothing is
/// changed and the message is the one the dialog would show.
pub fn apply_property_rows(item: &Item, rows: &[PropertyRow]) -> Result<Item, String> {
    if rows == property_rows(item).as_slice() {
        return Ok(item.clone());
    }

    let mut result = item.clone();
    result.attributes.clear();
    let mut map_entries: Vec<NamedAttribute> = Vec::new();
    let mut map_insert_at: Option<usize> = None;
    let mut destination: Option<Position> =
        item.attributes
            .iter()
            .find_map(|attribute| match attribute {
                ItemAttribute::TeleportDestination(position) => Some(*position),
                _ => None,
            });
    let mut destination_touched = false;
    let mut unknown_tail: Option<Vec<u8>> = None;
    let mut subtype_seen = false;

    // Well-known keys replace any earlier row with the same key
    // (the C++ map keeps one value per key, last write wins).
    let push_typed = |result: &mut Item, key: &str, attribute: ItemAttribute| {
        let same_key = |existing: &ItemAttribute| typed_key(existing) == Some(key);
        if let Some(slot) = result.attributes.iter_mut().find(|a| same_key(a)) {
            *slot = attribute;
        } else {
            result.attributes.push(attribute);
        }
    };

    for row in rows {
        if row.is_read_only() {
            if let Some(RowOrigin::UnknownTail(bytes)) = &row.origin {
                unknown_tail = Some(bytes.clone());
            } else if let Some(RowOrigin::Map(entry)) = &row.origin {
                // A None-valued map entry the grid cannot edit.
                if map_insert_at.is_none() {
                    map_insert_at = Some(result.attributes.len());
                }
                map_entries.retain(|existing| existing.key != entry.key);
                map_entries.push(entry.clone());
            }
            continue;
        }
        match row.key.as_str() {
            "aid" => {
                let value = parse_range(row, 0, 0xFFFF, "Action ID")? as u16;
                push_typed(&mut result, "aid", ItemAttribute::ActionId(value));
            }
            "uid" => {
                let value = parse_range(row, 0, 0xFFFF, "Unique ID")? as u16;
                push_typed(&mut result, "uid", ItemAttribute::UniqueId(value));
            }
            "doorid" => {
                let value = parse_range(row, 0, 0xFF, "Door ID")? as u8;
                push_typed(&mut result, "doorid", ItemAttribute::HouseDoorId(value));
            }
            "depotid" => {
                let value = parse_range(row, 0, 0xFFFF, "Depot ID")? as u16;
                push_typed(&mut result, "depotid", ItemAttribute::DepotId(value));
            }
            "subtype" => {
                subtype_seen = true;
                // Keep the original subtype flavour (count, rune
                // charges, charges, legacy byte) when there was one.
                match &row.origin {
                    Some(RowOrigin::LegacySubtype(_)) => {
                        result.legacy_subtype = Some(parse_range(row, 0, 0xFF, "Subtype")? as u8);
                    }
                    Some(RowOrigin::Typed(ItemAttribute::RuneCharges(_))) => {
                        let value = parse_range(row, 0, 0xFF, "Subtype")? as u8;
                        push_typed(&mut result, "subtype", ItemAttribute::RuneCharges(value));
                    }
                    Some(RowOrigin::Typed(ItemAttribute::Charges(_))) => {
                        let value = parse_range(row, 0, 0xFFFF, "Subtype")? as u16;
                        push_typed(&mut result, "subtype", ItemAttribute::Charges(value));
                    }
                    _ => {
                        let value = parse_range(row, 0, 0xFF, "Subtype")? as u8;
                        push_typed(&mut result, "subtype", ItemAttribute::Count(value));
                    }
                }
            }
            "text" => {
                let bytes =
                    unchanged_typed_bytes(row).unwrap_or_else(|| row.value.clone().into_bytes());
                push_typed(&mut result, "text", ItemAttribute::Text(bytes));
            }
            "desc" => {
                let bytes =
                    unchanged_typed_bytes(row).unwrap_or_else(|| row.value.clone().into_bytes());
                push_typed(&mut result, "desc", ItemAttribute::Description(bytes));
            }
            "destination.x" | "destination.y" | "destination.z" => {
                let max = if row.key.ends_with(".z") {
                    0xFF
                } else {
                    0xFFFF
                };
                let value = parse_range(row, 0, max, "Teleport destination")? as i32;
                let mut position = destination.unwrap_or_default();
                match row.key.as_str() {
                    "destination.x" => position.x = value,
                    "destination.y" => position.y = value,
                    _ => position.z = value,
                }
                destination = Some(position);
                destination_touched = true;
            }
            _ => {
                if map_insert_at.is_none() {
                    map_insert_at = Some(result.attributes.len());
                }
                let entry = map_entry(row)?;
                map_entries.retain(|existing| existing.key != entry.key);
                map_entries.push(entry);
            }
        }
    }

    if !subtype_seen {
        result.legacy_subtype = None;
    }
    if destination_touched {
        if let Some(position) = destination {
            push_typed(
                &mut result,
                "destination",
                ItemAttribute::TeleportDestination(position),
            );
        }
    }
    if !map_entries.is_empty() {
        // The C++ attribute map is a std::map: sorted by key on save.
        map_entries.sort_by(|a, b| a.key.cmp(&b.key));
        let at = map_insert_at.unwrap_or(result.attributes.len());
        result.attributes.insert(
            at.min(result.attributes.len()),
            ItemAttribute::AttributeMap(map_entries),
        );
    }
    if let Some(bytes) = unknown_tail {
        result.attributes.push(ItemAttribute::UnknownTail(bytes));
    }
    Ok(result)
}

fn typed_key(attribute: &ItemAttribute) -> Option<&'static str> {
    match attribute {
        ItemAttribute::Count(_) | ItemAttribute::RuneCharges(_) | ItemAttribute::Charges(_) => {
            Some("subtype")
        }
        ItemAttribute::ActionId(_) => Some("aid"),
        ItemAttribute::UniqueId(_) => Some("uid"),
        ItemAttribute::HouseDoorId(_) => Some("doorid"),
        ItemAttribute::DepotId(_) => Some("depotid"),
        ItemAttribute::Text(_) => Some("text"),
        ItemAttribute::Description(_) => Some("desc"),
        ItemAttribute::TeleportDestination(_) => Some("destination"),
        ItemAttribute::AttributeMap(_) | ItemAttribute::UnknownTail(_) => None,
    }
}

/// The original bytes of a text/desc row the user did not change, so
/// non-UTF-8 text survives an edit elsewhere in the grid.
fn unchanged_typed_bytes(row: &PropertyRow) -> Option<Vec<u8>> {
    let Some(RowOrigin::Typed(attribute)) = &row.origin else {
        return None;
    };
    let bytes = match attribute {
        ItemAttribute::Text(bytes) | ItemAttribute::Description(bytes) => bytes,
        _ => return None,
    };
    (String::from_utf8_lossy(bytes) == row.value).then(|| bytes.clone())
}

fn map_entry(row: &PropertyRow) -> Result<NamedAttribute, String> {
    // An untouched map row keeps its exact original value (Float stays
    // Float, non-UTF-8 strings stay byte-identical).
    if let Some(RowOrigin::Map(original)) = &row.origin {
        let rendered = map_row(original);
        if rendered.key == row.key && rendered.kind == row.kind && rendered.value == row.value {
            return Ok(original.clone());
        }
    }
    let value = match row.kind {
        PropertyKind::Number => {
            let value = parse_int(row)?;
            let value = i32::try_from(value)
                .map_err(|_| format!("attribute \"{}\": number out of range", row.key))?;
            AttributeValue::Integer(value)
        }
        PropertyKind::Float => {
            let value: f64 = row.value.trim().parse().map_err(|_| {
                format!(
                    "attribute \"{}\": \"{}\" is not a number",
                    row.key, row.value
                )
            })?;
            AttributeValue::Double(value)
        }
        PropertyKind::Boolean => AttributeValue::Boolean(row.value == "1"),
        PropertyKind::String => AttributeValue::String(row.value.clone().into_bytes()),
        PropertyKind::Unknown => AttributeValue::None,
    };
    Ok(NamedAttribute {
        key: row.key.clone().into_bytes(),
        value,
    })
}

/// Applies edited rows to the item at `slot`/`path` as one undoable
/// action (the properties dialog's OK).
pub fn apply_item_properties(
    map: &mut Map,
    position: Position,
    slot: ItemSlot,
    path: &[usize],
    rows: &[PropertyRow],
) -> Result<Action, String> {
    let Some(current) = item_at(map, position, slot, path) else {
        return Err("The item no longer exists.".to_owned());
    };
    let edited = apply_property_rows(current, rows)?;
    let mut builder =
        ActionBuilder::new("Change properties").with_kind(ActionKind::ChangeProperties);
    let tile = builder.tile_mut(map, position);
    if let Some(item) = item_at_mut(tile, slot, path) {
        *item = edited;
    }
    Ok(builder.finish(map))
}

// ---------------------------------------------------------------------------
// Depot / liquid choices and duplicate door ids

/// The depot choice list: every town, an "Undefined Town" entry when the
/// current id names no town, and "No Town" last (`createDepotIdChoiceCtrl`).
pub fn depot_choices(map: &Map, current: u16) -> Vec<(u16, String)> {
    // Towns iterate in id order (the original's
    // `std::map<uint32_t, Town*>`); the "Undefined Town" entry is
    // only appended when the map has towns at all — with none, the
    // choice shows only "No Town" even for a nonzero depot id.
    let mut towns: Vec<&rme_core::Town> = map.towns.iter().collect();
    towns.sort_by_key(|town| town.id);
    let mut choices: Vec<(u16, String)> = towns
        .iter()
        .map(|town| (town.id as u16, town.name_lossy()))
        .collect();
    if current != 0 && !choices.is_empty() && !choices.iter().any(|(id, _)| *id == current) {
        choices.push((current, format!("Undefined Town (id:{current})")));
    }
    choices.push((0, "No Town".to_owned()));
    choices
}

/// `Item::LiquidID2Name` (canonical table in `rme-core`).
pub use rme_core::liquid_name;

/// `Item::LiquidName2ID` (canonical table in `rme-core`).
pub use rme_core::liquid_id_from_name;

/// The Door ID spin control (`createDoorIdCtrl`): shown for door
/// items, disabled off house tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorControl {
    pub value: u8,
    pub enabled: bool,
}

/// The Fluid Type choice (`createLiquidChoiceCtrl`): shown for
/// splashes and fluid containers; only fluid containers may hold
/// "None".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiquidControl {
    pub value: u8,
    pub fluid_container: bool,
}

/// The specialised Simple/Contents controls one item gets, derived
/// from its type the way `PropertiesWindow`'s constructor and
/// `createGeneralPanel` do. Values are the item's current typed
/// attribute, or the complex-item constructor default (door/depot id
/// 0, teleport destination 0,0,0) when the attribute is absent; the
/// GUI writes a row only when the user changes a control, except
/// Door ID, which the original's OK always writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyControls {
    /// Type name for the heading (`ID x "name"`), when known.
    pub name: Option<String>,
    pub door: Option<DoorControl>,
    pub depot: Option<u16>,
    pub teleport: Option<Position>,
    pub liquid: Option<LiquidControl>,
    /// Contents-tab slot count (`Container::getVolume`, the type's
    /// volume) for container items; never below the child count, so
    /// over-full containers from a file stay fully visible.
    pub container_volume: Option<u16>,
}

/// Derives [`PropertyControls`] for `item`. `item_type` is the
/// database entry for the item's id, if a database is loaded;
/// `is_house_tile` is the tile the item sits on (container children
/// inherit their tile). A kind the type does not claim still gets
/// its control when the matching typed attribute is present (see
/// module docs); liquid and container volume need the type, apart
/// from a non-empty child list proving a container.
pub fn property_controls(
    item: &Item,
    item_type: Option<&ItemType>,
    is_house_tile: bool,
) -> PropertyControls {
    let attribute = |pick: fn(&ItemAttribute) -> Option<u16>| item.attributes.iter().find_map(pick);
    let door_id = attribute(|attribute| match attribute {
        ItemAttribute::HouseDoorId(value) => Some(u16::from(*value)),
        _ => None,
    });
    let depot_id = attribute(|attribute| match attribute {
        ItemAttribute::DepotId(value) => Some(*value),
        _ => None,
    });
    let destination = item
        .attributes
        .iter()
        .find_map(|attribute| match attribute {
            ItemAttribute::TeleportDestination(position) => Some(*position),
            _ => None,
        });
    let subtype = item
        .count()
        .or(item.legacy_subtype)
        .or_else(|| {
            item.attributes
                .iter()
                .find_map(|attribute| match attribute {
                    ItemAttribute::RuneCharges(value) => Some(*value),
                    ItemAttribute::Charges(value) => Some((*value).min(0xFF) as u8),
                    _ => None,
                })
        })
        .unwrap_or(0);
    let is = |check: fn(&ItemType) -> bool| item_type.is_some_and(check);
    PropertyControls {
        name: item_type
            .map(|item_type| item_type.name.clone())
            .filter(|name| !name.is_empty()),
        door: (is(ItemType::is_door) || door_id.is_some()).then_some(DoorControl {
            value: door_id.unwrap_or(0) as u8,
            enabled: is_house_tile,
        }),
        depot: (is(ItemType::is_depot) || depot_id.is_some()).then(|| depot_id.unwrap_or(0)),
        teleport: (is(ItemType::is_teleport) || destination.is_some())
            .then(|| destination.unwrap_or_default()),
        liquid: (is(ItemType::is_splash) || is(ItemType::is_fluid_container)).then_some(
            LiquidControl {
                value: subtype,
                fluid_container: is(ItemType::is_fluid_container),
            },
        ),
        container_volume: (is(ItemType::is_container) || !item.children.is_empty()).then(|| {
            let volume = item_type.map_or(0, |item_type| item_type.volume);
            volume.max(item.children.len().min(usize::from(u16::MAX)) as u16)
        }),
    }
}

/// The Fluid Type choice list (`createLiquidChoiceCtrl`): "None"
/// only for fluid containers, then every named liquid 1–20. An
/// unknown current subtype appends an "Unknown" entry carrying
/// liquid 0, exactly as the original does when it cannot select the
/// current value.
pub fn liquid_choices(fluid_container: bool, current: u8) -> Vec<(u8, &'static str)> {
    let mut choices = Vec::new();
    if fluid_container {
        choices.push((0, liquid_name(0)));
    }
    choices.extend((1..=20).map(|id| (id, liquid_name(id))));
    if current != 0 && liquid_name(current) == "Unknown" {
        choices.push((0, "Unknown"));
    }
    choices
}

/// The teleport Destination fields of the new properties window
/// (`createTeleportDestinationCtrl`): three separate
/// `NumberTextCtrl`s (60 px each, names "X"/"Y"/"Z"), not a
/// `PositionCtrl`. Ranges are 0..=map width / height /
/// `MapMaxLayer`, with no widening for an out-of-range destination
/// from the file — it clamps on focus loss like the original.
///
/// Quirks preserved:
/// - the clipboard-position paste handler is bound only on the X
///   field (the Y/Z creation code re-binds it on X by mistake), so
///   pasting a position into Y or Z pastes normally into that one
///   field, digit-filtered;
/// - `OnTextPosition` writes the Advanced row on every text change
///   whose *pre-filter* event string parses as an `int`
///   (`evt.GetString()` is read before `EnsureOnlyNumbers` runs,
///   so "-5" writes -5 while "99999a" writes nothing even though
///   the field shows the filtered digits), before any clamping;
/// - Enter (`OnTextEnter`) only clamps the field and writes no
///   row, unlike kill-focus;
/// - `OnKillFocus` reads the value *before* `CheckRange` clamps
///   it, so the row keeps the pre-clamp value while the field
///   shows the clamped one;
/// - an Advanced-grid edit of `destination.x/y/z` reaches the
///   field through `ChangeValue` (verbatim text, no digit filter,
///   `lastValue` untouched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeleportDestinationCtrl {
    pub x_field: NumberTextCtrl,
    pub y_field: NumberTextCtrl,
    pub z_field: NumberTextCtrl,
    /// Row texts last seen per component, so `sync_from_rows`
    /// only applies Advanced edits, not this control's own
    /// write-through (or an in-progress empty field). Text, not
    /// value: an Advanced edit to the same number with different
    /// text ("00100") still reaches the field verbatim through
    /// `ChangeValue` in the original.
    synced: [Option<String>; 3],
}

impl TeleportDestinationCtrl {
    pub const KEYS: [&'static str; 3] = ["destination.x", "destination.y", "destination.z"];

    pub fn new(destination: Position, map_width: i32, map_height: i32) -> Self {
        Self {
            x_field: NumberTextCtrl::new(i64::from(destination.x), 0, i64::from(map_width)),
            y_field: NumberTextCtrl::new(i64::from(destination.y), 0, i64::from(map_height)),
            z_field: NumberTextCtrl::new(i64::from(destination.z), 0, i64::from(MAP_MAX_LAYER)),
            synced: [
                Some(destination.x.to_string()),
                Some(destination.y.to_string()),
                Some(destination.z.to_string()),
            ],
        }
    }

    pub fn field_mut(&mut self, index: usize) -> &mut NumberTextCtrl {
        match index {
            0 => &mut self.x_field,
            1 => &mut self.y_field,
            _ => &mut self.z_field,
        }
    }

    /// `OnTextPosition`: the event string is the text *before*
    /// `EnsureOnlyNumbers` filters it, and that pre-filter string
    /// is what `ToInt` parses for the Advanced-row write-through
    /// (unclamped). Returns the row update, if any.
    pub fn on_text(&mut self, index: usize) -> Option<(&'static str, i64)> {
        let event_text = self.field_mut(index).text.clone();
        self.field_mut(index).ensure_only_numbers();
        let value = wx_string_to_int(&event_text)?;
        self.synced[index] = Some(value.to_string());
        Some((Self::KEYS[index], value))
    }

    /// `OnKillFocus`: the row update carries the value as typed,
    /// read before `CheckRange` clamps/reverts the field text.
    pub fn on_kill_focus(&mut self, index: usize) -> Option<(&'static str, i64)> {
        let value = wx_string_to_int(&self.field_mut(index).text);
        self.field_mut(index).check_range();
        let value = value?;
        self.synced[index] = Some(value.to_string());
        Some((Self::KEYS[index], value))
    }

    /// `NumberTextCtrl::OnTextEnter`: Enter only runs
    /// `CheckRange`; no Advanced row is written (the row keeps
    /// whatever the last text event wrote, e.g. -5 for a typed
    /// "-5" whose field now shows the clamped "5").
    pub fn on_text_enter(&mut self, index: usize) {
        self.field_mut(index).check_range();
    }

    /// `OnClipboardText`, bound only on the X field: a pasted
    /// clipboard position fills all three fields through
    /// `SetIntValue` (each generating the text event that writes
    /// its row) and swallows the paste; anything else returns
    /// `None` and the caller lets the normal paste happen.
    pub fn paste_clipboard_text(&mut self, text: &str) -> Option<[(&'static str, i64); 3]> {
        let (x, y, z) = parse_clipboard_position(text)?;
        self.x_field.set_int_value(x);
        self.y_field.set_int_value(y);
        self.z_field.set_int_value(z);
        self.synced = [
            Some(x.to_string()),
            Some(y.to_string()),
            Some(z.to_string()),
        ];
        Some([(Self::KEYS[0], x), (Self::KEYS[1], y), (Self::KEYS[2], z)])
    }

    /// `OnGridValueChanged` for `destination.x/y/z`: an Advanced
    /// edit reaches the field verbatim through `ChangeValue`.
    /// Rows this control wrote itself (tracked in `synced`) and
    /// removed rows leave the fields alone.
    pub fn sync_from_rows(&mut self, rows: &[PropertyRow]) {
        for (index, key) in Self::KEYS.iter().enumerate() {
            let Some(value) = row_value(rows, key) else {
                self.synced[index] = None;
                continue;
            };
            if self.synced[index].as_deref() != Some(value) {
                self.field_mut(index).text = value.to_owned();
                self.synced[index] = Some(value.to_owned());
            }
        }
    }
}

fn door_id_of(item: &Item) -> Option<u8> {
    item.attributes
        .iter()
        .find_map(|attribute| match attribute {
            ItemAttribute::HouseDoorId(value) => Some(*value),
            _ => None,
        })
}

/// `forEachHouseDoor` (`house.cpp`): visit every assigned door id
/// on the house's tiles. `pending` is the tile being edited: its
/// contents replace the live tile at that position, and it joins
/// the scan when it belongs to the house but is not a house tile
/// yet — though the live tile at its position must still exist
/// and belong to the house, or the position is skipped, exactly
/// as upstream. The first door on the pending tile carrying
/// `excluded_door_id` (the door being edited) is skipped once;
/// a second door with the same id is not. Door-type items without
/// a door-id attribute have id 0 and are skipped, as are non-door
/// items. Returning `true` from `visit` stops the scan.
fn for_each_house_door(
    map: &Map,
    house_id: u32,
    pending: Option<(Position, &Tile)>,
    excluded_door_id: u8,
    is_door_type: &dyn Fn(u16) -> bool,
    visit: &mut dyn FnMut(Position, u8) -> bool,
) -> bool {
    let mut tile_positions = map.house_tiles(house_id);
    if let Some((pending_position, pending_tile)) = pending {
        if pending_tile.house_id == Some(house_id) && !tile_positions.contains(&pending_position) {
            tile_positions.push(pending_position);
        }
    }
    let mut excluded_skipped = false;
    for position in tile_positions {
        let Some(live_tile) = map.tiles.get(&position) else {
            continue;
        };
        if live_tile.house_id != Some(house_id) {
            continue;
        }
        let tile = match pending {
            Some((pending_position, pending_tile)) if pending_position == position => pending_tile,
            _ => live_tile,
        };
        if tile.house_id != Some(house_id) {
            continue;
        }
        for item in &tile.items {
            if door_id_of(item).is_none() && !is_door_type(item.id) {
                continue;
            }
            let door_id = door_id_of(item).unwrap_or(0);
            if door_id == 0 {
                continue;
            }
            if !excluded_skipped
                && pending.is_some_and(|(pending_position, _)| pending_position == position)
                && door_id == excluded_door_id
            {
                excluded_skipped = true;
                continue;
            }
            if visit(position, door_id) {
                return true;
            }
        }
    }
    false
}

/// `House::hasDoorID`: whether another door in the house already
/// uses `door_id` (0 = unassigned, never taken), with the pending
/// tile / excluded-id semantics of [`for_each_house_door`].
pub fn house_has_door_id(
    map: &Map,
    house_id: u32,
    door_id: u8,
    pending: Option<(Position, &Tile)>,
    excluded_door_id: u8,
    is_door_type: impl Fn(u16) -> bool,
) -> bool {
    if door_id == 0 {
        return false;
    }
    for_each_house_door(
        map,
        house_id,
        pending,
        excluded_door_id,
        &is_door_type,
        &mut |_, found| found == door_id,
    )
}

/// `House::getDoorIDPositions`: every assigned door id in the
/// house mapped to the tile positions carrying it, with the
/// pending tile / excluded-id semantics of [`for_each_house_door`].
pub fn house_door_id_positions(
    map: &Map,
    house_id: u32,
    pending: Option<(Position, &Tile)>,
    excluded_door_id: u8,
    is_door_type: impl Fn(u16) -> bool,
) -> BTreeMap<u8, Vec<Position>> {
    let mut positions: BTreeMap<u8, Vec<Position>> = BTreeMap::new();
    for_each_house_door(
        map,
        house_id,
        pending,
        excluded_door_id,
        &is_door_type,
        &mut |position, door_id| {
            positions.entry(door_id).or_default().push(position);
            false
        },
    );
    positions
}

/// Positions of other doors in the house already using `proposed`
/// (0 = unassigned, never a duplicate), for the duplicate-door warning.
/// `exclude` is the door being edited.
pub fn duplicate_door_positions(
    map: &Map,
    house_id: u32,
    proposed: u8,
    exclude: Option<(Position, ItemSlot)>,
) -> Vec<Position> {
    if proposed == 0 {
        return Vec::new();
    }
    let mut positions = Vec::new();
    for (position, tile) in &map.tiles {
        if tile.house_id != Some(house_id) {
            continue;
        }
        for (index, item) in tile.items.iter().enumerate() {
            if exclude == Some((*position, ItemSlot::Item(index))) {
                continue;
            }
            if door_id_of(item) == Some(proposed) {
                positions.push(*position);
            }
        }
    }
    positions
}

/// Renumbers every door in the house 1, 2, 3, … in tile order
/// (z, y, x — the map's storage order), as one undoable action.
/// Errors when the house has more than 255 doors. Without item
/// types a "door" is an item carrying a door-id attribute; see
/// [`renumber_house_doors_typed`].
pub fn renumber_house_doors(map: &mut Map, house_id: u32) -> Result<Action, String> {
    renumber_house_doors_typed(map, house_id, |_| false)
}

/// [`renumber_house_doors`] with item types: door-type items count
/// as doors even without a door-id attribute (their id is the
/// constructor default 0) and gain the attribute, as the original's
/// renumber assigns every `Door` in the house.
pub fn renumber_house_doors_typed(
    map: &mut Map,
    house_id: u32,
    is_door_type: impl Fn(u16) -> bool,
) -> Result<Action, String> {
    let is_door = |item: &Item| door_id_of(item).is_some() || is_door_type(item.id);
    let door_count = house_door_count(map, house_id, &is_door_type);
    if door_count > 255 {
        return Err(
            "This house has more than 255 doors, so unique Door IDs cannot be assigned.".to_owned(),
        );
    }
    let positions: Vec<Position> = map
        .tiles
        .iter()
        .filter(|(_, tile)| tile.house_id == Some(house_id) && tile.items.iter().any(&is_door))
        .map(|(position, _)| *position)
        .collect();
    let mut builder =
        ActionBuilder::new("Renumber house doors").with_kind(ActionKind::ChangeProperties);
    let mut next_id: u16 = 1;
    for position in positions {
        let tile = builder.tile_mut(map, position);
        for item in &mut tile.items {
            if !is_door(item) {
                continue;
            }
            match item
                .attributes
                .iter_mut()
                .find_map(|attribute| match attribute {
                    ItemAttribute::HouseDoorId(value) => Some(value),
                    _ => None,
                }) {
                Some(value) => *value = next_id as u8,
                None => item
                    .attributes
                    .push(ItemAttribute::HouseDoorId(next_id as u8)),
            }
            next_id += 1;
        }
    }
    Ok(builder.finish(map))
}

/// How many doors renumbering would assign ids to in this house
/// (door-type items plus items carrying a door-id attribute, on
/// house tiles) — the count the original checks against 255
/// before saving anything.
pub fn house_door_count(map: &Map, house_id: u32, is_door_type: impl Fn(u16) -> bool) -> usize {
    map.tiles
        .values()
        .filter(|tile| tile.house_id == Some(house_id))
        .flat_map(|tile| tile.items.iter())
        .filter(|item| door_id_of(item).is_some() || is_door_type(item.id))
        .count()
}

/// Door ids already taken in a house, for auto-assignment checks.
pub fn taken_door_ids(map: &Map, house_id: u32) -> BTreeSet<u8> {
    map.tiles
        .values()
        .filter(|tile| tile.house_id == Some(house_id))
        .flat_map(|tile| tile.items.iter())
        .filter_map(door_id_of)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;

    fn sample_tile() -> Tile {
        let mut tile = Tile {
            ground: Some(Item::new(4526)),
            ..Tile::default()
        };
        tile.items.push(Item::new(1988));
        let mut container = Item::new(2000);
        container.children.push(Item::new(2148));
        tile.items.push(container);
        tile
    }

    #[test]
    fn browse_order_move_and_delete() {
        let position = Position::new(100, 100, 7);
        let mut map = Map::default();
        map.tiles.insert(position, sample_tile());
        let tile = map.get_tile(position).unwrap();
        assert_eq!(
            browse_entries(tile),
            vec![
                (ItemSlot::Item(1), 2000),
                (ItemSlot::Item(0), 1988),
                (ItemSlot::Ground, 4526),
            ]
        );
        assert!(!can_move_browse_item(tile, ItemSlot::Item(1), true));
        assert!(can_move_browse_item(tile, ItemSlot::Item(1), false));
        assert!(!can_move_browse_item(tile, ItemSlot::Ground, false));
        assert!(!can_move_browse_item(tile, ItemSlot::Item(0), false));

        // Row labels are "%d - %s" (id, type name), ground included.
        assert_eq!(browse_label(4526, "grass"), "4526 - grass");
        assert_eq!(browse_label(1988, ""), "1988 - ");

        // UpdateButtons: nothing selected disables everything (the
        // dialog's initial state); a single bottom item can go up
        // but not down onto the ground; the ground itself and a
        // multi-selection only enable Delete (plus RAW/Properties
        // for the single ground).
        let none: BTreeSet<ItemSlot> = BTreeSet::new();
        assert_eq!(browse_buttons(tile, &none), BrowseButtons::default());
        let bottom: BTreeSet<ItemSlot> = [ItemSlot::Item(0)].into_iter().collect();
        assert_eq!(
            browse_buttons(tile, &bottom),
            BrowseButtons {
                delete: true,
                select_raw: true,
                properties: true,
                up: true,
                down: false,
            }
        );
        let ground: BTreeSet<ItemSlot> = [ItemSlot::Ground].into_iter().collect();
        assert_eq!(
            browse_buttons(tile, &ground),
            BrowseButtons {
                delete: true,
                select_raw: true,
                properties: true,
                up: false,
                down: false,
            }
        );
        let multi: BTreeSet<ItemSlot> =
            [ItemSlot::Item(0), ItemSlot::Item(1)].into_iter().collect();
        assert_eq!(
            browse_buttons(tile, &multi),
            BrowseButtons {
                delete: true,
                ..BrowseButtons::default()
            }
        );

        // GetSelectedItem: topmost selected non-metaitem, ground
        // last; a metaitem-only selection resolves to nothing.
        assert_eq!(top_selected_browse_slot(tile, &none, |_| false), None);
        assert_eq!(
            top_selected_browse_slot(tile, &multi, |_| false),
            Some(ItemSlot::Item(1))
        );
        assert_eq!(
            top_selected_browse_slot(tile, &multi, |id| id == 2000),
            Some(ItemSlot::Item(0))
        );
        let meta_and_ground: BTreeSet<ItemSlot> =
            [ItemSlot::Item(1), ItemSlot::Ground].into_iter().collect();
        assert_eq!(
            top_selected_browse_slot(tile, &meta_and_ground, |id| id == 2000),
            Some(ItemSlot::Ground)
        );
        let top: BTreeSet<ItemSlot> = [ItemSlot::Item(1)].into_iter().collect();
        assert_eq!(top_selected_browse_slot(tile, &top, |id| id == 2000), None);

        // Move and delete carry the dialog commit's kind/label
        // (ACTION_DELETE_TILES, "Delete"), not their own.
        let mut history = History::new();
        let moved = move_browse_item(&mut map, position, ItemSlot::Item(0), true);
        assert_eq!(moved.kind, ActionKind::DeleteTiles);
        assert_eq!(moved.label, "Delete");
        history.push(moved);
        assert_eq!(map.get_tile(position).unwrap().items[1].id, 1988);
        let deleted =
            delete_browse_items(&mut map, position, &[ItemSlot::Item(0), ItemSlot::Ground]);
        assert_eq!(deleted.kind, ActionKind::DeleteTiles);
        assert_eq!(deleted.label, "Delete");
        history.push(deleted);
        let tile = map.get_tile(position).unwrap();
        assert_eq!(tile.items.len(), 1);
        assert!(tile.ground.is_none());
        assert!(history.undo(&mut map).is_some());
        assert!(history.undo(&mut map).is_some());
        assert_eq!(map.get_tile(position).unwrap(), &sample_tile());
    }

    #[test]
    fn rows_roundtrip_and_edit_typed_attributes() {
        let mut item = Item::new(1988);
        item.attributes = vec![
            ItemAttribute::ActionId(1234),
            ItemAttribute::Count(50),
            ItemAttribute::Text(b"hello".to_vec()),
            ItemAttribute::TeleportDestination(Position::new(100, 200, 7)),
            ItemAttribute::AttributeMap(vec![
                NamedAttribute {
                    key: b"charges".to_vec(),
                    value: AttributeValue::Integer(7),
                },
                NamedAttribute {
                    key: b"ratio".to_vec(),
                    value: AttributeValue::Float(1.5),
                },
            ]),
        ];
        let rows = property_rows(&item);
        assert_eq!(row_value(&rows, "aid"), Some("1234"));
        assert_eq!(row_value(&rows, "destination.y"), Some("200"));
        assert_eq!(row_value(&rows, "ratio"), Some("1.500000"));
        // Untouched rows reproduce the item exactly.
        assert_eq!(apply_property_rows(&item, &rows).unwrap(), item);

        let mut edited = rows.clone();
        set_number_row(&mut edited, "aid", 2000);
        set_number_row(&mut edited, "destination.z", 8);
        edited.retain(|row| row.key != "text");
        let mut fresh = PropertyRow::new();
        fresh.key = "owner".to_owned();
        fresh.kind = PropertyKind::String;
        fresh.value = "Filip".to_owned();
        edited.push(fresh);
        let result = apply_property_rows(&item, &edited).unwrap();
        assert_eq!(result.action_id(), Some(2000));
        assert_eq!(result.count(), Some(50));
        assert!(result
            .attributes
            .contains(&ItemAttribute::TeleportDestination(Position::new(
                100, 200, 8
            ))));
        let map = result
            .attributes
            .iter()
            .find_map(|attribute| match attribute {
                ItemAttribute::AttributeMap(entries) => Some(entries),
                _ => None,
            });
        let map = map.expect("attribute map kept");
        // Sorted by key; the untouched Float entry stayed Float.
        assert_eq!(
            map.iter()
                .map(|entry| entry.key_lossy())
                .collect::<Vec<_>>(),
            vec!["charges", "owner", "ratio"]
        );
        assert!(matches!(map[2].value, AttributeValue::Float(value) if value == 1.5));
    }

    #[test]
    fn invalid_rows_are_rejected_without_changes() {
        let mut item = Item::new(1234);
        item.attributes.push(ItemAttribute::HouseDoorId(3));
        let mut rows = property_rows(&item);
        set_number_row(&mut rows, "doorid", 300);
        assert_eq!(
            apply_property_rows(&item, &rows).unwrap_err(),
            "Door ID must be a whole number from 0 to 255."
        );
        set_number_row(&mut rows, "aid", 70_000);
        assert!(apply_property_rows(&item, &rows).is_err());
        let mut rows = property_rows(&item);
        rows[0].value = "abc".to_owned();
        assert!(apply_property_rows(&item, &rows).is_err());
    }

    #[test]
    fn subtype_flavours_and_unknown_tail_survive() {
        let mut rune = Item::new(2268);
        rune.attributes = vec![
            ItemAttribute::RuneCharges(9),
            ItemAttribute::UnknownTail(vec![0x7F, 1, 2]),
        ];
        let mut rows = property_rows(&rune);
        assert!(rows.iter().any(|row| row.is_read_only()));
        set_number_row(&mut rows, "subtype", 12);
        let result = apply_property_rows(&rune, &rows).unwrap();
        assert_eq!(
            result.attributes,
            vec![
                ItemAttribute::RuneCharges(12),
                ItemAttribute::UnknownTail(vec![0x7F, 1, 2]),
            ]
        );

        let mut legacy = Item::new(2148);
        legacy.legacy_subtype = Some(20);
        let mut rows = property_rows(&legacy);
        set_number_row(&mut rows, "subtype", 25);
        let result = apply_property_rows(&legacy, &rows).unwrap();
        assert_eq!(result.legacy_subtype, Some(25));
        assert!(result.attributes.is_empty());
    }

    #[test]
    fn container_child_properties_and_delete() {
        let position = Position::new(100, 100, 7);
        let mut map = Map::default();
        map.tiles.insert(position, sample_tile());
        let child = item_at(&map, position, ItemSlot::Item(1), &[0]).unwrap();
        assert_eq!(child.id, 2148);
        let mut rows = property_rows(child);
        set_number_row(&mut rows, "uid", 5000);
        let action =
            apply_item_properties(&mut map, position, ItemSlot::Item(1), &[0], &rows).unwrap();
        assert!(!action.is_empty());
        assert_eq!(
            item_at(&map, position, ItemSlot::Item(1), &[0])
                .unwrap()
                .unique_id(),
            Some(5000)
        );
        delete_container_child(&mut map, position, ItemSlot::Item(1), &[0]);
        assert!(item_at(&map, position, ItemSlot::Item(1), &[0]).is_none());
    }

    #[test]
    fn add_container_child_inserts_appends_and_respects_volume() {
        let position = Position::new(100, 100, 7);
        let mut map = Map::default();
        map.tiles.insert(position, sample_tile());
        let child_ids = |map: &Map| {
            item_at(map, position, ItemSlot::Item(1), &[])
                .unwrap()
                .children
                .iter()
                .map(|child| child.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(child_ids(&map), [2148]);

        // Occupied index inserts before it (popup Add on a filled
        // slot); an index past the end appends (empty slot).
        let mut history = History::new();
        history.push(add_container_child(
            &mut map,
            position,
            ItemSlot::Item(1),
            &[],
            0,
            Item::new(2160),
            Some(8),
        ));
        assert_eq!(child_ids(&map), [2160, 2148]);
        history.push(add_container_child(
            &mut map,
            position,
            ItemSlot::Item(1),
            &[],
            5,
            Item::new(2152),
            Some(8),
        ));
        assert_eq!(child_ids(&map), [2160, 2148, 2152]);

        // Full container: empty action, nothing added.
        let action = add_container_child(
            &mut map,
            position,
            ItemSlot::Item(1),
            &[],
            0,
            Item::new(2148),
            Some(3),
        );
        assert!(action.is_empty());
        assert_eq!(child_ids(&map), [2160, 2148, 2152]);

        // Nested container path and undo both work.
        history.push(add_container_child(
            &mut map,
            position,
            ItemSlot::Item(1),
            &[1],
            0,
            Item::new(2148),
            None,
        ));
        assert_eq!(
            item_at(&map, position, ItemSlot::Item(1), &[1, 0]).map(|item| item.id),
            Some(2148)
        );
        assert!(history.undo(&mut map).is_some());
        assert!(item_at(&map, position, ItemSlot::Item(1), &[1, 0]).is_none());
    }

    #[test]
    fn duplicate_doors_and_renumber() {
        let mut map = Map::default();
        for (x, door_id) in [(100, 1u8), (101, 1), (102, 5)] {
            let mut door = Item::new(1219);
            door.attributes.push(ItemAttribute::HouseDoorId(door_id));
            let tile = Tile {
                house_id: Some(42),
                items: vec![door],
                ..Tile::default()
            };
            map.tiles.insert(Position::new(x, 100, 7), tile);
        }
        assert_eq!(
            duplicate_door_positions(
                &map,
                42,
                1,
                Some((Position::new(100, 100, 7), ItemSlot::Item(0)))
            ),
            vec![Position::new(101, 100, 7)]
        );
        assert!(duplicate_door_positions(&map, 42, 0, None).is_empty());
        assert_eq!(taken_door_ids(&map, 42), BTreeSet::from([1, 5]));

        let mut history = History::new();
        history.push(renumber_house_doors(&mut map, 42).unwrap());
        let ids: Vec<u8> = map
            .tiles
            .values()
            .filter_map(|tile| door_id_of(&tile.items[0]))
            .collect();
        assert_eq!(ids, vec![1, 2, 3]);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(taken_door_ids(&map, 42), BTreeSet::from([1, 5]));
    }

    #[test]
    fn house_door_scan_pending_tile_semantics() {
        // forEachHouseDoor: the pending tile's contents replace the
        // live tile, only the first excluded id on it is skipped,
        // and a pending tile at a position whose live tile is not
        // in the house is skipped entirely.
        let door = |id: u8| {
            let mut item = Item::new(1219);
            item.attributes.push(ItemAttribute::HouseDoorId(id));
            item
        };
        let mut map = Map::default();
        map.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                house_id: Some(42),
                items: vec![door(1), door(1)],
                ..Tile::default()
            },
        );
        map.tiles.insert(
            Position::new(101, 100, 7),
            Tile {
                house_id: Some(42),
                items: vec![door(2)],
                ..Tile::default()
            },
        );
        // Pending copy of (100,100) with doors 1 and 3, excluding 1:
        // the live doors there are not seen, the excluded 1 is
        // skipped, 3 is reported.
        let pending = Tile {
            house_id: Some(42),
            items: vec![door(1), door(3)],
            ..Tile::default()
        };
        let positions = house_door_id_positions(
            &map,
            42,
            Some((Position::new(100, 100, 7), &pending)),
            1,
            |_| false,
        );
        assert_eq!(
            positions,
            BTreeMap::from([
                (2, vec![Position::new(101, 100, 7)]),
                (3, vec![Position::new(100, 100, 7)]),
            ])
        );
        assert!(!house_has_door_id(
            &map,
            42,
            1,
            Some((Position::new(100, 100, 7), &pending)),
            1,
            |_| false
        ));
        // Without pending, both live doors with id 1 are seen; with
        // the pending tile but no exclusion, its id 1 is seen once.
        assert_eq!(
            house_door_id_positions(&map, 42, None, 0, |_| false)[&1].len(),
            2
        );
        // Pending at a fresh position (no live house tile): skipped.
        assert!(!house_has_door_id(
            &map,
            42,
            3,
            Some((Position::new(200, 100, 7), &pending)),
            0,
            |_| false
        ));
        assert!(!house_has_door_id(&map, 42, 0, None, 0, |_| false));
    }

    #[test]
    fn depot_choices_and_liquids() {
        let mut map = Map::default();
        map.towns.push(rme_core::Town {
            id: 1,
            name: b"Thais".to_vec(),
            ..Default::default()
        });
        assert_eq!(
            depot_choices(&map, 9),
            vec![
                (1, "Thais".to_owned()),
                (9, "Undefined Town (id:9)".to_owned()),
                (0, "No Town".to_owned()),
            ]
        );
        // No towns at all: only "No Town", even for a nonzero
        // depot id (the Undefined entry needs a non-empty list).
        assert_eq!(
            depot_choices(&Map::default(), 9),
            vec![(0, "No Town".to_owned())]
        );
        // Towns list in id order regardless of storage order.
        let mut map = Map::default();
        for (id, name) in [(3, b"Venore".as_slice()), (1, b"Thais".as_slice())] {
            map.towns.push(rme_core::Town {
                id,
                name: name.to_vec(),
                ..Default::default()
            });
        }
        assert_eq!(
            depot_choices(&map, 1)
                .iter()
                .map(|(id, _)| *id)
                .collect::<Vec<_>>(),
            vec![1, 3, 0]
        );
        assert_eq!(liquid_name(1), "Water");
        assert_eq!(liquid_name(20), "Chocolate");
        assert_eq!(liquid_name(99), "Unknown");
    }

    fn typed(id: u16, kind: rme_data::ItemKind) -> ItemType {
        ItemType {
            id,
            name: format!("item {id}"),
            kind,
            ..ItemType::default()
        }
    }

    #[test]
    fn controls_come_from_item_type_with_attribute_fallback() {
        use rme_data::{ItemGroup, ItemKind};

        // A fresh door (no attribute yet) still gets a Door ID
        // control, disabled off a house tile.
        let door = Item::new(1219);
        let door_type = typed(1219, ItemKind::Door);
        let controls = property_controls(&door, Some(&door_type), false);
        assert_eq!(
            controls.door,
            Some(DoorControl {
                value: 0,
                enabled: false
            })
        );
        assert_eq!(controls.name.as_deref(), Some("item 1219"));
        assert!(controls.depot.is_none() && controls.teleport.is_none());
        // Without a database the attribute alone earns the control.
        let mut attributed = Item::new(1219);
        attributed.attributes.push(ItemAttribute::HouseDoorId(7));
        assert_eq!(
            property_controls(&attributed, None, true).door,
            Some(DoorControl {
                value: 7,
                enabled: true
            })
        );
        // A plain item gets nothing specialised.
        let plain = property_controls(&Item::new(2148), Some(&typed(2148, ItemKind::None)), true);
        assert!(
            plain.door.is_none()
                && plain.depot.is_none()
                && plain.teleport.is_none()
                && plain.liquid.is_none()
                && plain.container_volume.is_none()
        );

        // Depot and teleport default like their constructors.
        let depot_type = typed(2589, ItemKind::Depot);
        assert_eq!(
            property_controls(&Item::new(2589), Some(&depot_type), false).depot,
            Some(0)
        );
        let teleport_type = typed(1387, ItemKind::Teleport);
        assert_eq!(
            property_controls(&Item::new(1387), Some(&teleport_type), false).teleport,
            Some(Position::new(0, 0, 0))
        );

        // Splash vs fluid container, subtype as the liquid.
        let mut splash = Item::new(2016);
        splash.attributes.push(ItemAttribute::Count(5));
        let splash_type = ItemType {
            group: ItemGroup::Splash,
            ..typed(2016, ItemKind::None)
        };
        assert_eq!(
            property_controls(&splash, Some(&splash_type), false).liquid,
            Some(LiquidControl {
                value: 5,
                fluid_container: false
            })
        );
        let fluid_type = ItemType {
            group: ItemGroup::Fluid,
            ..typed(2006, ItemKind::None)
        };
        assert_eq!(
            property_controls(&Item::new(2006), Some(&fluid_type), false).liquid,
            Some(LiquidControl {
                value: 0,
                fluid_container: true
            })
        );
        // A count alone does not make a liquid without the type.
        assert!(property_controls(&splash, None, false).liquid.is_none());

        // Container volume from the type, never below the contents.
        let container_type = ItemType {
            volume: 8,
            ..typed(1988, ItemKind::Container)
        };
        assert_eq!(
            property_controls(&Item::new(1988), Some(&container_type), false).container_volume,
            Some(8)
        );
        let mut overfull = Item::new(1988);
        overfull.children = (0..10).map(|_| Item::new(2148)).collect();
        assert_eq!(
            property_controls(&overfull, Some(&container_type), false).container_volume,
            Some(10)
        );
        assert_eq!(
            property_controls(&overfull, None, false).container_volume,
            Some(10)
        );
    }

    #[test]
    fn teleport_destination_ctrl_matches_original() {
        let mut ctrl = TeleportDestinationCtrl::new(Position::new(100, 200, 7), 1024, 768);
        assert_eq!(ctrl.x_field.max_value, 1024);
        assert_eq!(ctrl.y_field.max_value, 768);
        assert_eq!(ctrl.z_field.max_value, 15);

        // Typing writes the row unclamped — but the value parsed
        // is the pre-filter event string: trailing junk makes
        // ToInt fail, so nothing is written even though the
        // field shows the filtered digits.
        ctrl.x_field.text = "99999a".to_owned();
        assert_eq!(ctrl.on_text(0), None);
        assert_eq!(ctrl.x_field.text, "99999");
        ctrl.x_field.text = "99999".to_owned();
        assert_eq!(ctrl.on_text(0), Some(("destination.x", 99999)));
        // A typed minus is filtered from the field but still
        // reaches the row through the event string; Enter then
        // clamps the field without rewriting the row, while
        // kill-focus writes the filtered value.
        ctrl.x_field.text = "-5".to_owned();
        assert_eq!(ctrl.on_text(0), Some(("destination.x", -5)));
        assert_eq!(ctrl.x_field.text, "5");
        ctrl.on_text_enter(0);
        assert_eq!(ctrl.x_field.text, "5");
        assert_eq!(ctrl.on_kill_focus(0), Some(("destination.x", 5)));
        // Values beyond int range fail ToInt and write nothing.
        ctrl.x_field.text = "3000000000".to_owned();
        assert_eq!(ctrl.on_text(0), None);
        assert_eq!(ctrl.on_kill_focus(0), None);
        assert_eq!(ctrl.x_field.text, "1024");
        ctrl.x_field.text = "99999".to_owned();
        // Kill focus: the row keeps the pre-clamp value while the
        // field shows the clamped one.
        assert_eq!(ctrl.on_kill_focus(0), Some(("destination.x", 99999)));
        assert_eq!(ctrl.x_field.text, "1024");
        // Empty field: no row update, revert to last value.
        ctrl.y_field.text = String::new();
        assert_eq!(ctrl.on_text(1), None);
        assert_eq!(ctrl.on_kill_focus(1), None);
        assert_eq!(ctrl.y_field.text, "200");

        // Clipboard-position paste fills all three (X binding).
        assert_eq!(
            ctrl.paste_clipboard_text("{x = 321, y = 654, z = 8}"),
            Some([
                ("destination.x", 321),
                ("destination.y", 654),
                ("destination.z", 8),
            ])
        );
        assert_eq!(ctrl.z_field.text, "8");
        assert_eq!(ctrl.paste_clipboard_text("hello"), None);

        // Advanced edits sync verbatim; own write-through and
        // removed rows leave the fields alone.
        let mut rows = Vec::new();
        set_number_row(&mut rows, "destination.x", 321);
        set_number_row(&mut rows, "destination.y", 654);
        set_number_row(&mut rows, "destination.z", 8);
        ctrl.sync_from_rows(&rows);
        assert_eq!(ctrl.x_field.text, "321");
        set_number_row(&mut rows, "destination.y", 42);
        ctrl.sync_from_rows(&rows);
        assert_eq!(ctrl.y_field.text, "42");
        // Neither SetIntValue (paste) nor ChangeValue (grid sync)
        // touches lastValue.
        assert_eq!(ctrl.y_field.last_value, 200);
        rows.retain(|row| row.key != "destination.z");
        ctrl.sync_from_rows(&rows);
        assert_eq!(ctrl.z_field.text, "8");
        // Same number, different text: ChangeValue still applies
        // it verbatim.
        rows.iter_mut()
            .find(|row| row.key == "destination.y")
            .expect("y row")
            .value = "00042".to_owned();
        ctrl.sync_from_rows(&rows);
        assert_eq!(ctrl.y_field.text, "00042");
    }

    #[test]
    fn grid_rows_sorted_and_simple_write_updates_duplicates() {
        // The Advanced grid is the std::map attribute map: rows
        // sorted by key, whatever the file order was.
        let mut item = Item::new(1988);
        item.attributes = vec![
            ItemAttribute::UniqueId(5),
            ItemAttribute::ActionId(3),
            ItemAttribute::AttributeMap(vec![NamedAttribute {
                key: b"ratio".to_vec(),
                value: AttributeValue::Double(-0.0),
            }]),
        ];
        let mut rows = property_rows(&item);
        assert_eq!(
            rows.iter().map(|row| row.key.as_str()).collect::<Vec<_>>(),
            vec!["aid", "ratio", "uid"]
        );
        // Negative zero formats as 0.000000 (`value ? value : 0.0`).
        assert_eq!(row_value(&rows, "ratio"), Some("0.000000"));
        // SetAdvancedPropertyNumberData updates every duplicate
        // row, not just the first.
        let mut duplicate = rows[0].clone();
        duplicate.value = "9".to_owned();
        rows.push(duplicate);
        set_number_row(&mut rows, "aid", 7);
        assert_eq!(
            rows.iter()
                .filter(|row| row.key == "aid")
                .map(|row| row.value.as_str())
                .collect::<Vec<_>>(),
            vec!["7", "7"]
        );
    }

    #[test]
    fn liquid_choice_list_matches_original() {
        let splash = liquid_choices(false, 1);
        assert_eq!(splash.len(), 20);
        assert_eq!(splash[0], (1, "Water"));
        let fluid = liquid_choices(true, 0);
        assert_eq!(fluid.len(), 21);
        assert_eq!(fluid[0], (0, "None"));
        // Unknown current subtype appends the "Unknown" (liquid 0)
        // entry the original selects.
        let unknown = liquid_choices(false, 99);
        assert_eq!(unknown.len(), 21);
        assert_eq!(unknown[20], (0, "Unknown"));
    }

    #[test]
    fn renumber_typed_includes_doors_without_attribute() {
        let mut map = Map::default();
        // One door with an id, one door-type item without, one plain.
        let mut attributed = Item::new(1219);
        attributed.attributes.push(ItemAttribute::HouseDoorId(9));
        for (x, item) in [
            (100, attributed),
            (101, Item::new(1220)),
            (102, Item::new(2148)),
        ] {
            map.tiles.insert(
                Position::new(x, 100, 7),
                Tile {
                    house_id: Some(42),
                    items: vec![item],
                    ..Tile::default()
                },
            );
        }
        let mut history = History::new();
        history.push(renumber_house_doors_typed(&mut map, 42, |id| id == 1220).unwrap());
        assert_eq!(
            door_id_of(&map.tiles[&Position::new(100, 100, 7)].items[0]),
            Some(1)
        );
        assert_eq!(
            door_id_of(&map.tiles[&Position::new(101, 100, 7)].items[0]),
            Some(2)
        );
        assert_eq!(
            door_id_of(&map.tiles[&Position::new(102, 100, 7)].items[0]),
            None
        );
        assert!(history.undo(&mut map).is_some());
        assert_eq!(
            door_id_of(&map.tiles[&Position::new(101, 100, 7)].items[0]),
            None
        );
    }
}
