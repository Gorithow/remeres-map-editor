//! Headless core of the original `old_properties_window`
//! (`OldPropertiesWindow`), the dialog shown for monsters, NPCs and
//! their spawns unconditionally, and for items when
//! `USE_OLD_ITEM_PROPERTIES_WINDOW` is on (the shipped default).
//!
//! The window is one dialog with five constructors. The item one
//! picks exactly one specialised panel, in this order: container,
//! writeable (can hold text or a description), splash / fluid
//! container, depot, then the normal panel (door / teleport / plain
//! item), and always appends the read-only "Others" attribute box.
//! Monster, NPC and the two spawn windows are single-panel forms.
//!
//! Quirks preserved from the C++:
//! - depot items get no Action/Unique ID fields and skip aid/uid
//!   validation entirely, so a depot's existing aid/uid survive an OK;
//! - aid/uid are validated only when changed (uid 0 or 1000–65535 and
//!   unique on the map, aid 0 or 100–65535);
//! - a splash/fluid subtype with no liquid name selects the appended
//!   "Unknown" choice, whose client data is liquid 0 — pressing OK
//!   resets the subtype to 0, and a splash with subtype 0 selects
//!   the first choice (Water), as only fluid containers get a
//!   "None" choice;
//! - the monster Weight spin is created without an initial value and
//!   OK only writes a non-zero weight, so weight can never be cleared
//!   back to 0 from this window;
//! - the NPC spawn-interval spin caps at 3600 while the monster one
//!   caps at `max(86400, current)`;
//! - a teleport destination with no tile or a blocking tile asks
//!   "Do you want to change the destination?" — Yes returns to the
//!   dialog, No applies anyway (the inverted confirm);
//! - the Spawn NPC window title is "Spawn Npc Properties" while its
//!   box reads "Npc Spawn Properties";
//! - a depot on a map with no towns gets only the "No Town" choice
//!   (the "Undefined Town" entry is appended inside the towns
//!   branch), so OK resets its depot id to 0, and depot ids are
//!   `uint8_t` in the original, truncating town ids above 255;
//! - a container falls through to the normal-item OK branch (it has
//!   no branch of its own), so a stackable/charged container's
//!   subtype resets to 1 on OK; a container that can also hold text
//!   or is a splash/fluid dereferences the null field of the branch
//!   it takes in the original — here OK then applies only aid/uid;
//! - a depot-class item shown in the writeable/splash panel still
//!   skips aid/uid validation and application (`getDepot()` gates
//!   both, not the panel);
//! - a teleport destination tile with neither ground nor items is
//!   blocking (`Tile::update` sets `TILESTATE_BLOCKING` on void
//!   tiles), so it takes the inverted confirm too;
//! - an out-of-range creature direction selects nothing in the
//!   direction choice, so OK leaves the direction unchanged, and
//!   the spin seeds clamp to their ranges (NPC interval to 3600,
//!   weight to 100, spawn size to the configured maximum).
//!
//! Without an item database a present typed attribute (or a non-empty
//! child list) still earns its panel, as in [`crate::properties`], so
//! maps stay editable without client data.

use rme_core::{Item, ItemAttribute, Map, Position, SpawnedCreature};
use rme_data::ItemType;

use crate::controls::PositionCtrl;
use crate::properties::{duplicate_door_positions, item_at, liquid_name, ItemSlot};
use crate::{Action, ActionBuilder, ActionKind, SelectedEntity, Selection, SelectionVisibility};

/// `rme::MinUniqueId` / `MaxUniqueId` / `MinActionId` / `MaxActionId`
/// (`const.h`).
pub const MIN_UNIQUE_ID: i32 = 1000;
pub const MAX_UNIQUE_ID: i32 = 65535;
pub const MIN_ACTION_ID: i32 = 100;
pub const MAX_ACTION_ID: i32 = 65535;

/// Which specialised panel the item constructor built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldItemKind {
    Container,
    Writeable,
    Splash,
    FluidContainer,
    Depot,
    Door,
    Teleport,
    Item,
}

impl OldItemKind {
    /// The static-box heading inside the "Item Properties" dialog.
    pub fn box_title(self) -> &'static str {
        match self {
            Self::Container => "Container Properties",
            Self::Writeable => "Writeable Properties",
            Self::Splash => "Splash Properties",
            Self::FluidContainer => "Fluid Container Properties",
            Self::Depot => "Depot Properties",
            Self::Door => "Door Properties",
            Self::Teleport => "Teleport Properties",
            Self::Item => "Item Properties",
        }
    }
}

/// The entity a double-click at `position` opens properties for
/// (`MapCanvas::OnMouseLeftDoubleClick`): monster spawn, top
/// monster, NPC, NPC spawn, then the top non-metaitem item, each
/// gated by its `SHOW_*` toggle. Note NPC comes before NPC spawn
/// here, unlike the selection click priority. The original also
/// requires a tile with contents; spawn areas live outside tiles in
/// this model, so a spawn/creature target is returned even when no
/// tile exists at the position.
pub fn old_properties_target(
    map: &Map,
    position: Position,
    visibility: SelectionVisibility,
    metaitem_ids: &[u32],
) -> Option<SelectedEntity> {
    if visibility.show_spawns_monster {
        if let Some(area) = map
            .monster_spawns
            .iter()
            .position(|spawn| spawn.center == position)
        {
            return Some(SelectedEntity::MonsterSpawn(area));
        }
    }
    if visibility.show_monsters {
        let mut top = None;
        for (area, spawn) in map.monster_spawns.iter().enumerate() {
            for (creature, entry) in spawn.creatures.iter().enumerate() {
                if crate::creature_position(spawn.center, entry) == position {
                    top = Some(SelectedEntity::Monster { area, creature });
                }
            }
        }
        if top.is_some() {
            return top;
        }
    }
    if visibility.show_npcs {
        let mut top = None;
        for (area, spawn) in map.npc_spawns.iter().enumerate() {
            for (creature, entry) in spawn.creatures.iter().enumerate() {
                if crate::creature_position(spawn.center, entry) == position {
                    top = Some(SelectedEntity::Npc { area, creature });
                }
            }
        }
        if top.is_some() {
            return top;
        }
    }
    if visibility.show_spawns_npc {
        if let Some(area) = map
            .npc_spawns
            .iter()
            .position(|spawn| spawn.center == position)
        {
            return Some(SelectedEntity::NpcSpawn(area));
        }
    }
    let tile = map.tiles.get(&position)?;
    let is_meta = |id: u16| metaitem_ids.contains(&u32::from(id));
    for (index, item) in tile.items.iter().enumerate().rev() {
        if !is_meta(item.id) {
            return Some(SelectedEntity::Item(index));
        }
    }
    match &tile.ground {
        Some(ground) if !is_meta(ground.id) => Some(SelectedEntity::Ground),
        _ => None,
    }
}

/// The entity the popup menu's Properties entry opens
/// (`MapCanvas::OnProperties`, single-tile selection checked by the
/// caller): monster spawn, then the last *selected* monster (a
/// shown but unselected monster blocks the fall-through and opens
/// nothing), NPC, NPC spawn, then the top selected item (ground
/// last, metaitems not skipped). Spawn/NPC entries are not required
/// to be selected, matching the original's tile-member checks.
pub fn old_properties_selected_target(
    map: &Map,
    position: Position,
    visibility: SelectionVisibility,
    selection: &Selection,
) -> Option<SelectedEntity> {
    if visibility.show_spawns_monster {
        if let Some(area) = map
            .monster_spawns
            .iter()
            .position(|spawn| spawn.center == position)
        {
            return Some(SelectedEntity::MonsterSpawn(area));
        }
    }
    if visibility.show_monsters {
        let mut any = false;
        let mut top_selected = None;
        for (area, spawn) in map.monster_spawns.iter().enumerate() {
            for (creature, entry) in spawn.creatures.iter().enumerate() {
                if crate::creature_position(spawn.center, entry) == position {
                    any = true;
                    let entity = SelectedEntity::Monster { area, creature };
                    if selection.is_entity_selected(position, entity) {
                        top_selected = Some(entity);
                    }
                }
            }
        }
        if any {
            return top_selected;
        }
    }
    if visibility.show_npcs {
        let mut top = None;
        for (area, spawn) in map.npc_spawns.iter().enumerate() {
            for (creature, entry) in spawn.creatures.iter().enumerate() {
                if crate::creature_position(spawn.center, entry) == position {
                    top = Some(SelectedEntity::Npc { area, creature });
                }
            }
        }
        if top.is_some() {
            return top;
        }
    }
    if visibility.show_spawns_npc {
        if let Some(area) = map
            .npc_spawns
            .iter()
            .position(|spawn| spawn.center == position)
        {
            return Some(SelectedEntity::NpcSpawn(area));
        }
    }
    let tile = map.tiles.get(&position)?;
    for index in (0..tile.items.len()).rev() {
        let entity = SelectedEntity::Item(index);
        if selection.is_entity_selected(position, entity) {
            return Some(entity);
        }
    }
    if tile.ground.is_some() && selection.is_entity_selected(position, SelectedEntity::Ground) {
        return Some(SelectedEntity::Ground);
    }
    None
}

/// Editable state of the item dialog, seeded from the item exactly as
/// the constructor seeds its controls (spin ranges clamp the seed).
#[derive(Debug, Clone, PartialEq)]
pub struct OldItemDraft {
    pub kind: OldItemKind,
    pub item_id: u16,
    /// Type name for the `ID x "name"` row; empty without a database.
    pub name: String,
    /// Count/Charges spin (normal panel only).
    pub count: i32,
    pub count_max: i32,
    pub count_enabled: bool,
    pub count_label: &'static str,
    pub action_id: i32,
    pub unique_id: i32,
    pub door_id: Option<i32>,
    pub door_enabled: bool,
    pub depot_id: Option<i32>,
    /// Selected liquid id (splash/fluid panel); an unknown current
    /// subtype seeds 0, the "Unknown" choice's client data.
    pub liquid: Option<i32>,
    /// The current subtype had no liquid name, so the choice shows
    /// the appended "Unknown" entry (client data 0) until the user
    /// picks another entry.
    pub liquid_unknown: bool,
    pub text: String,
    /// The teleport panel's `PositionCtrl` ("Destination", maxima
    /// are the map width/height and `MapMaxLayer`); seeded even
    /// for other panels, where the original leaves the field null.
    pub destination_ctrl: PositionCtrl,
    /// The read-only "Others" box, in constructor order.
    pub others: Vec<(&'static str, bool)>,
    /// Contents slot count and grid columns (container panel;
    /// 6 columns with large icons, 12 without).
    pub container_volume: u16,
    pub container_columns: usize,
    original_action_id: i32,
    original_unique_id: i32,
    original_text: String,
    original_text_bytes: Option<Vec<u8>>,
    /// `edit_item->getDepot()`: gates aid/uid even when another
    /// panel (writeable/splash) is shown for a depot-class item.
    depot_class: bool,
    /// A container whose type also takes the writeable/splash OK
    /// branch, which dereferences a null field in the original.
    container_ok_blocked: bool,
    can_hold_text: bool,
    max_write_len: u16,
}

fn subtype_value(item: &Item) -> i32 {
    if let Some(charges) = item
        .attributes
        .iter()
        .find_map(|attribute| match attribute {
            ItemAttribute::Charges(value) => Some(i32::from(*value)),
            _ => None,
        })
    {
        return charges;
    }
    item.count()
        .map(i32::from)
        .or_else(|| item.legacy_subtype.map(i32::from))
        .unwrap_or(0)
}

fn attribute_u16(item: &Item, pick: fn(&ItemAttribute) -> Option<u16>) -> Option<u16> {
    item.attributes.iter().find_map(pick)
}

/// Seeds an [`OldItemDraft`] for `item`. `is_house_tile` gates the
/// Door ID spin; `use_large_container_icons` is
/// `USE_LARGE_CONTAINER_ICONS`; `map_width`/`map_height` bound the
/// teleport `PositionCtrl`, as in the original constructor.
pub fn old_item_draft(
    item: &Item,
    item_type: Option<&ItemType>,
    is_house_tile: bool,
    use_large_container_icons: bool,
    map_width: i32,
    map_height: i32,
) -> OldItemDraft {
    let is = |check: fn(&ItemType) -> bool| item_type.is_some_and(check);
    let door_id = attribute_u16(item, |attribute| match attribute {
        ItemAttribute::HouseDoorId(value) => Some(u16::from(*value)),
        _ => None,
    });
    let depot_id = attribute_u16(item, |attribute| match attribute {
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
    let text_bytes = item
        .attributes
        .iter()
        .find_map(|attribute| match attribute {
            ItemAttribute::Text(bytes) => Some(bytes.clone()),
            _ => None,
        });
    let can_hold_text = item_type.is_some_and(|t| t.can_read_text || t.can_write_text);
    let can_hold_description = item_type.is_some_and(|t| t.allow_dist_read);
    // Typed attributes only earn their panel without an item
    // database; with a type, the panel follows the type alone, as
    // the original's dynamic casts and type traits do.
    let no_type = item_type.is_none();
    let kind = if is(ItemType::is_container) || (no_type && !item.children.is_empty()) {
        OldItemKind::Container
    } else if can_hold_text || can_hold_description || (no_type && text_bytes.is_some()) {
        OldItemKind::Writeable
    } else if is(ItemType::is_splash) {
        OldItemKind::Splash
    } else if is(ItemType::is_fluid_container) {
        OldItemKind::FluidContainer
    } else if is(ItemType::is_depot) || (no_type && depot_id.is_some()) {
        OldItemKind::Depot
    } else if is(ItemType::is_door) || (no_type && door_id.is_some()) {
        OldItemKind::Door
    } else if is(ItemType::is_teleport) || (no_type && destination.is_some()) {
        OldItemKind::Teleport
    } else {
        OldItemKind::Item
    };
    let charged = item_type.is_some_and(|t| t.is_client_charged() || t.is_extra_charged());
    let count_max = if item_type.is_some_and(|t| t.is_extra_charged()) {
        65500
    } else if item_type.is_some_and(|t| t.is_client_charged()) {
        250
    } else {
        100
    };
    let stackable = item_type.is_some_and(|t| t.stackable);
    let subtype = subtype_value(item);
    let liquid_unknown = matches!(kind, OldItemKind::Splash | OldItemKind::FluidContainer)
        && subtype != 0
        && liquid_name(subtype.clamp(0, 255) as u8) == "Unknown";
    let liquid = matches!(kind, OldItemKind::Splash | OldItemKind::FluidContainer).then(|| {
        let current = subtype.clamp(0, 255) as u8;
        if liquid_unknown {
            0
        } else if current == 0 && kind == OldItemKind::Splash {
            // No "None" choice for splashes: selection 0 is Water.
            1
        } else {
            i32::from(current)
        }
    });
    let text = text_bytes
        .as_deref()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default();
    let yn = |value: bool| value;
    OldItemDraft {
        kind,
        item_id: item.id,
        name: item_type.map_or_else(String::new, |t| t.name.clone()),
        count: subtype.clamp(1, count_max),
        count_max,
        count_enabled: stackable || charged,
        count_label: if charged { "Charges" } else { "Count" },
        action_id: i32::from(item.action_id().unwrap_or(0)),
        unique_id: i32::from(item.unique_id().unwrap_or(0)),
        door_id: (kind == OldItemKind::Door).then(|| i32::from(door_id.unwrap_or(0))),
        door_enabled: is_house_tile,
        depot_id: (kind == OldItemKind::Depot).then(|| i32::from(depot_id.unwrap_or(0) as u8)),
        liquid,
        liquid_unknown,
        text: text.clone(),
        destination_ctrl: {
            let destination = destination.unwrap_or_default();
            PositionCtrl::with_max(
                "Destination",
                i64::from(destination.x),
                i64::from(destination.y),
                i64::from(destination.z),
                map_width,
                map_height,
                rme_core::MAP_MAX_LAYER,
            )
        },
        others: vec![
            ("Stackable", yn(stackable)),
            ("Movable", item_type.is_some_and(|t| t.moveable)),
            ("Pickupable", item_type.is_some_and(|t| t.pickupable)),
            ("Hangable", item_type.is_some_and(|t| t.hangable)),
            (
                "Block Missiles",
                item_type.is_some_and(|t| t.block_missiles),
            ),
            (
                "Block Pathfinder",
                item_type.is_some_and(|t| t.block_pathfinder),
            ),
            ("Has Elevation", item_type.is_some_and(|t| t.has_elevation)),
        ],
        container_volume: if kind == OldItemKind::Container {
            // `Container::getVolume` is the type volume alone;
            // children past it get no slot. Without a type, fall
            // back to the child count so contents stay editable.
            item_type.map_or_else(
                || item.children.len().min(usize::from(u16::MAX)) as u16,
                |t| t.volume,
            )
        } else {
            0
        },
        container_columns: if use_large_container_icons { 6 } else { 12 },
        original_action_id: i32::from(item.action_id().unwrap_or(0)),
        original_unique_id: i32::from(item.unique_id().unwrap_or(0)),
        original_text: text,
        original_text_bytes: text_bytes,
        depot_class: is(ItemType::is_depot) || (no_type && depot_id.is_some()),
        container_ok_blocked: kind == OldItemKind::Container
            && (can_hold_text
                || can_hold_description
                || is(ItemType::is_splash)
                || is(ItemType::is_fluid_container)),
        can_hold_text,
        max_write_len: item_type.map_or(0, |t| t.max_text_len),
    }
}

/// The depot choice list of the old dialog: towns in id order
/// (`TownMap` is a `std::map`), an "Undefined Town" entry when the
/// current id names no town, and "No Town" last. With no towns at
/// all the undefined entry is not appended, leaving only
/// "No Town" — OK then resets the depot id to 0.
pub fn old_depot_choices(map: &Map, current: u16) -> Vec<(u16, String)> {
    let mut towns: Vec<&rme_core::Town> = map.towns.iter().collect();
    towns.sort_by_key(|town| town.id);
    let mut choices: Vec<(u16, String)> = towns
        .iter()
        .map(|town| (town.id as u16, town.name_lossy()))
        .collect();
    if !choices.is_empty() && current != 0 && !choices.iter().any(|(id, _)| *id == current) {
        choices.push((current, format!("Undefined Town (id:{current})")));
    }
    choices.push((0, "No Town".to_owned()));
    choices
}

/// Confirmations the caller has already collected for this OK press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OldApplyOptions {
    /// `WARN_FOR_DUPLICATE_ID`.
    pub warn_duplicate_door: bool,
    /// The user answered No to "change the destination?" (apply the
    /// nowhere/blocking teleport destination anyway).
    pub teleport_confirmed: bool,
    /// The user answered Yes to exceeding the book's write length.
    pub text_length_confirmed: bool,
    /// The user chose Continue in the duplicate-door dialog.
    pub keep_duplicate_door: bool,
}

/// Result of pressing OK in the old item dialog.
#[derive(Debug, Clone, PartialEq)]
pub enum OldApplyOutcome {
    Applied(Box<Action>),
    /// Validation error popup; the dialog stays open.
    Error(String),
    /// "Text is longer than the maximum supported length of this
    /// book type, do you still want to change it?"
    ConfirmTextTooLong,
    /// "This teleport leads nowhere, or to an invalid location. Do
    /// you want to change the destination?" (Yes = back to dialog).
    ConfirmTeleportDestination,
    /// Another door in the house already uses this id; the caller
    /// offers Renumber / Continue / Cancel.
    DuplicateDoor {
        house_id: u32,
        door_id: u8,
    },
}

fn set_typed(item: &mut Item, attribute: ItemAttribute) {
    let key = std::mem::discriminant(&attribute);
    if let Some(slot) = item
        .attributes
        .iter_mut()
        .find(|existing| std::mem::discriminant(*existing) == key)
    {
        *slot = attribute;
    } else {
        item.attributes.push(attribute);
    }
}

fn remove_typed(item: &mut Item, sample: &ItemAttribute) {
    let key = std::mem::discriminant(sample);
    item.attributes
        .retain(|existing| std::mem::discriminant(existing) != key);
}

fn set_subtype(item: &mut Item, value: i32) {
    if item.legacy_subtype.is_some() {
        item.legacy_subtype = Some(value.clamp(0, 255) as u8);
        return;
    }
    if item
        .attributes
        .iter()
        .any(|a| matches!(a, ItemAttribute::Charges(_)))
    {
        set_typed(item, ItemAttribute::Charges(value.clamp(0, 0xFFFF) as u16));
    } else if item
        .attributes
        .iter()
        .any(|a| matches!(a, ItemAttribute::RuneCharges(_)))
    {
        set_typed(item, ItemAttribute::RuneCharges(value.clamp(0, 255) as u8));
    } else if value > 255 {
        set_typed(item, ItemAttribute::Charges(value.min(0xFFFF) as u16));
    } else {
        set_typed(item, ItemAttribute::Count(value.clamp(0, 255) as u8));
    }
}

fn map_has_unique_id(map: &Map, uid: u16, exclude: (Position, ItemSlot, &[usize])) -> bool {
    fn item_has(item: &Item, uid: u16, path: &[usize], exclude_path: &[usize]) -> bool {
        if path != exclude_path && item.unique_id() == Some(uid) {
            return true;
        }
        item.children.iter().enumerate().any(|(index, child)| {
            let mut child_path = path.to_vec();
            child_path.push(index);
            item_has(child, uid, &child_path, exclude_path)
        })
    }
    map.tiles.iter().any(|(position, tile)| {
        let excluded = |slot: ItemSlot| {
            if *position == exclude.0 && slot == exclude.1 {
                exclude.2
            } else {
                &[][..]
            }
        };
        // A path of length usize::MAX never matches, marking "not
        // the excluded item" for tiles/slots other than the target.
        let never: &[usize] = &[usize::MAX];
        let ground_hit = tile.ground.as_ref().is_some_and(|item| {
            let path = if *position == exclude.0 && exclude.1 == ItemSlot::Ground {
                exclude.2
            } else {
                never
            };
            item_has(item, uid, &[], path)
        });
        ground_hit
            || tile.items.iter().enumerate().any(|(index, item)| {
                let slot = ItemSlot::Item(index);
                let path = if *position == exclude.0 && slot == exclude.1 {
                    excluded(slot)
                } else {
                    never
                };
                item_has(item, uid, &[], path)
            })
    })
}

/// Applies the draft to the item at `slot`/`path` as one undoable
/// action, following `OldPropertiesWindow::OnClickOK` order.
/// `blocking_item_ids` decides the teleport-destination warning
/// (`Tile::isBlocking` needs item types).
#[allow(clippy::too_many_arguments)]
pub fn apply_old_item_properties(
    map: &mut Map,
    position: Position,
    slot: ItemSlot,
    path: &[usize],
    draft: &OldItemDraft,
    options: OldApplyOptions,
    blocking_item_ids: &[u16],
) -> OldApplyOutcome {
    let Some(current) = item_at(map, position, slot, path).cloned() else {
        return OldApplyOutcome::Error("The item no longer exists.".to_owned());
    };
    let is_depot = draft.depot_class;
    let new_uid = if is_depot { 0 } else { draft.unique_id };
    let new_aid = if is_depot { 0 } else { draft.action_id };
    let uid_changed = !is_depot && new_uid != draft.original_unique_id;
    let aid_changed = !is_depot && new_aid != draft.original_action_id;
    if uid_changed {
        if new_uid != 0 && !(MIN_UNIQUE_ID..=MAX_UNIQUE_ID).contains(&new_uid) {
            return OldApplyOutcome::Error(format!(
                "Unique ID must be between {MIN_UNIQUE_ID} and {MAX_UNIQUE_ID}."
            ));
        }
        if new_uid >= MIN_UNIQUE_ID
            && map_has_unique_id(map, new_uid as u16, (position, slot, path))
        {
            return OldApplyOutcome::Error(
                "Unique ID must be unique, this UID is already taken.".to_owned(),
            );
        }
    }
    if aid_changed && new_aid != 0 && !(MIN_ACTION_ID..=MAX_ACTION_ID).contains(&new_aid) {
        return OldApplyOutcome::Error(format!(
            "Action ID must be between {MIN_ACTION_ID} and {MAX_ACTION_ID}."
        ));
    }

    match draft.kind {
        OldItemKind::Writeable => {
            if draft.text.len() >= 0xFFFF {
                return OldApplyOutcome::Error(
                    "Text is longer than 65535 characters, this is not supported by \
                     OpenTibia. Reduce the length of the text."
                        .to_owned(),
                );
            }
            if draft.can_hold_text
                && draft.text.len() > usize::from(draft.max_write_len)
                && !options.text_length_confirmed
            {
                return OldApplyOutcome::ConfirmTextTooLong;
            }
        }
        OldItemKind::Teleport => {
            let destination = draft.destination_ctrl.get_position();
            let blocked = match map.tiles.get(&destination) {
                None => true,
                // A void tile (no ground, no items) is blocking.
                Some(tile) => {
                    (tile.ground.is_none() && tile.items.is_empty())
                        || tile
                            .ground
                            .iter()
                            .chain(tile.items.iter())
                            .any(|item| blocking_item_ids.contains(&item.id))
                }
            };
            if blocked && !options.teleport_confirmed {
                return OldApplyOutcome::ConfirmTeleportDestination;
            }
        }
        OldItemKind::Door
            if options.warn_duplicate_door && !options.keep_duplicate_door && path.is_empty() =>
        {
            // The caller requires the house to exist
            // (`houses.getHouse(...) != nullptr`).
            if let Some(house_id) = map
                .tiles
                .get(&position)
                .and_then(|tile| tile.house_id)
                .filter(|house_id| map.houses.iter().any(|house| house.id == *house_id))
            {
                let proposed = draft.door_id.unwrap_or(0).clamp(0, 255) as u8;
                let duplicates =
                    duplicate_door_positions(map, house_id, proposed, Some((position, slot)));
                if !duplicates.is_empty() {
                    return OldApplyOutcome::DuplicateDoor {
                        house_id,
                        door_id: proposed,
                    };
                }
            }
        }
        _ => {}
    }

    let mut edited = current;
    match draft.kind {
        OldItemKind::Container => {
            // No container branch in OnClickOK: the normal branch
            // runs with a null count field (new_count 1), resetting
            // a stackable/charged container's subtype. The
            // writeable/splash branches a container type can also
            // take dereference null fields in the original; here
            // they apply nothing beyond aid/uid below.
            if !draft.container_ok_blocked && draft.count_enabled {
                set_subtype(&mut edited, 1);
            }
        }
        OldItemKind::Writeable => {
            // setText runs unconditionally; unchanged text keeps
            // its original bytes (the draft text is lossy UTF-8).
            let bytes = if draft.text == draft.original_text {
                draft
                    .original_text_bytes
                    .clone()
                    .unwrap_or_else(|| draft.text.clone().into_bytes())
            } else {
                draft.text.clone().into_bytes()
            };
            set_typed(&mut edited, ItemAttribute::Text(bytes));
        }
        OldItemKind::Splash | OldItemKind::FluidContainer => {
            set_subtype(&mut edited, draft.liquid.unwrap_or(0));
        }
        OldItemKind::Depot => {
            set_typed(
                &mut edited,
                // `Depot::setDepotID(uint8_t)` truncates.
                ItemAttribute::DepotId(u16::from(draft.depot_id.unwrap_or(0) as u8)),
            );
        }
        OldItemKind::Door | OldItemKind::Teleport | OldItemKind::Item => {
            if draft.kind == OldItemKind::Teleport {
                set_typed(
                    &mut edited,
                    ItemAttribute::TeleportDestination(draft.destination_ctrl.get_position()),
                );
            }
            if draft.count_enabled {
                set_subtype(&mut edited, draft.count.clamp(1, draft.count_max));
            }
            if draft.kind == OldItemKind::Door {
                set_typed(
                    &mut edited,
                    ItemAttribute::HouseDoorId(draft.door_id.unwrap_or(0).clamp(0, 255) as u8),
                );
            }
        }
    }
    if uid_changed {
        if new_uid == 0 {
            remove_typed(&mut edited, &ItemAttribute::UniqueId(0));
        } else {
            set_typed(&mut edited, ItemAttribute::UniqueId(new_uid as u16));
        }
    }
    if aid_changed {
        if new_aid == 0 {
            remove_typed(&mut edited, &ItemAttribute::ActionId(0));
        } else {
            set_typed(&mut edited, ItemAttribute::ActionId(new_aid as u16));
        }
    }

    let mut builder =
        ActionBuilder::new("Change properties").with_kind(ActionKind::ChangeProperties);
    let tile = builder.tile_mut(map, position);
    let target = match slot {
        ItemSlot::Ground => tile.ground.as_mut(),
        ItemSlot::Item(index) => tile.items.get_mut(index),
    };
    let mut target = target;
    for &index in path {
        target = target.and_then(|item| item.children.get_mut(index));
    }
    if let Some(item) = target {
        *item = edited;
    }
    OldApplyOutcome::Applied(Box::new(builder.finish(map)))
}

/// `Monster::DirID2Name` / `Npc::DirID2Name` (identical tables).
pub fn direction_name(direction: i32) -> &'static str {
    match direction {
        0 => "North",
        1 => "East",
        2 => "South",
        3 => "West",
        _ => "Unknown",
    }
}

/// Editable state of the Monster / Npc dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldCreatureDraft {
    pub monster: bool,
    pub name: String,
    pub spawn_interval: i32,
    pub interval_max: i32,
    /// Monster only; 0 on OK leaves the weight unchanged.
    pub weight: Option<i32>,
    /// `None` when the stored direction is out of range: the
    /// choice then has no selection and OK leaves it unchanged.
    pub direction: Option<i32>,
}

impl OldCreatureDraft {
    pub fn title(&self) -> &'static str {
        if self.monster {
            "Monster Properties"
        } else {
            "Npc Properties"
        }
    }
    pub fn name_label(&self) -> &'static str {
        if self.monster {
            "Monster name "
        } else {
            "Npc name "
        }
    }
}

/// Seeds the Monster/Npc dialog from a spawned creature. Direction
/// defaults to South, the creature constructor default.
pub fn old_creature_draft(creature: &SpawnedCreature, monster: bool) -> OldCreatureDraft {
    let interval_max = if monster {
        86400.max(creature.spawn_time)
    } else {
        3600
    };
    OldCreatureDraft {
        monster,
        name: creature.name.clone(),
        // The spin seed clamps to its range.
        spawn_interval: creature.spawn_time.clamp(10, interval_max),
        interval_max,
        weight: monster.then(|| i32::from(creature.weight.unwrap_or(0)).clamp(0, 100)),
        direction: match creature.direction {
            None => Some(2),
            Some(direction) if (0..=3).contains(&direction) => Some(direction),
            Some(_) => None,
        },
    }
}

/// Applies the Monster/Npc dialog as one undoable action. The spin
/// ranges clamp the values; a zero monster weight is not written.
pub fn apply_old_creature_properties(
    map: &mut Map,
    area: usize,
    creature: usize,
    draft: &OldCreatureDraft,
) -> Action {
    let mut builder =
        ActionBuilder::new("Change properties").with_kind(ActionKind::ChangeProperties);
    builder.record_map_lists(map);
    let spawns = if draft.monster {
        &mut map.monster_spawns
    } else {
        &mut map.npc_spawns
    };
    if let Some(entry) = spawns
        .get_mut(area)
        .and_then(|spawn| spawn.creatures.get_mut(creature))
    {
        entry.spawn_time = draft.spawn_interval.clamp(10, draft.interval_max.max(10));
        if let Some(weight) = draft.weight {
            let weight = weight.clamp(0, 100);
            if weight != 0 {
                entry.weight = Some(weight as u8);
            }
        }
        if let Some(direction) = draft.direction {
            entry.direction = Some(direction.clamp(0, 3));
        }
    }
    builder.finish(map)
}

/// Editable state of the Spawn Monster / Spawn Npc dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OldSpawnDraft {
    pub monster: bool,
    pub size: i32,
    /// `MAX_SPAWN_MONSTER_RADIUS` / `MAX_SPAWN_NPC_RADIUS`.
    pub max_size: i32,
}

impl OldSpawnDraft {
    pub fn title(&self) -> &'static str {
        if self.monster {
            "Spawn Monster Properties"
        } else {
            "Spawn Npc Properties"
        }
    }
    pub fn box_title(&self) -> &'static str {
        if self.monster {
            "Spawn Monster Properties"
        } else {
            // The original's box heading differs from its title.
            "Npc Spawn Properties"
        }
    }
}

pub fn old_spawn_draft(monster: bool, size: i32, max_size: i32) -> OldSpawnDraft {
    OldSpawnDraft {
        monster,
        // The spin seed clamps to 1..=MAX_SPAWN_*_RADIUS.
        size: size.clamp(1, max_size.max(1)),
        max_size,
    }
}

/// Applies the spawn-size dialog as one undoable action.
pub fn apply_old_spawn_properties(map: &mut Map, area: usize, draft: &OldSpawnDraft) -> Action {
    let mut builder =
        ActionBuilder::new("Change properties").with_kind(ActionKind::ChangeProperties);
    builder.record_map_lists(map);
    let spawns = if draft.monster {
        &mut map.monster_spawns
    } else {
        &mut map.npc_spawns
    };
    if let Some(spawn) = spawns.get_mut(area) {
        spawn.radius = draft.size.clamp(1, draft.max_size.max(1));
    }
    builder.finish(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;
    use rme_core::{SpawnArea, Tile};

    fn typed_item(id: u16, attributes: Vec<ItemAttribute>) -> Item {
        Item {
            id,
            attributes,
            ..Item::default()
        }
    }

    fn map_with(position: Position, tile: Tile) -> Map {
        let mut map = Map::default();
        map.tiles.insert(position, tile);
        map
    }

    #[test]
    fn target_priority_npc_before_npc_spawn() {
        let position = Position::new(100, 100, 7);
        let mut map = map_with(
            position,
            Tile {
                ground: Some(Item::new(4526)),
                items: vec![Item::new(2148)],
                ..Tile::default()
            },
        );
        let creature = |name: &str| SpawnedCreature {
            name: name.to_owned(),
            z: 7,
            spawn_time: 60,
            ..SpawnedCreature::default()
        };
        map.npc_spawns.push(SpawnArea {
            center: position,
            radius: 3,
            creatures: vec![creature("Cipfried")],
            ..Default::default()
        });
        let visibility = SelectionVisibility::default();
        // NPC beats its own spawn centre in this dialog's order.
        assert_eq!(
            old_properties_target(&map, position, visibility, &[]),
            Some(SelectedEntity::Npc {
                area: 0,
                creature: 0
            })
        );
        let no_npcs = SelectionVisibility {
            show_npcs: false,
            ..visibility
        };
        assert_eq!(
            old_properties_target(&map, position, no_npcs, &[]),
            Some(SelectedEntity::NpcSpawn(0))
        );
        let none_shown = SelectionVisibility {
            show_spawns_monster: false,
            show_monsters: false,
            show_spawns_npc: false,
            show_npcs: false,
        };
        assert_eq!(
            old_properties_target(&map, position, none_shown, &[]),
            Some(SelectedEntity::Item(0))
        );
        // Metaitem top item is skipped for the ground.
        assert_eq!(
            old_properties_target(&map, position, none_shown, &[2148]),
            Some(SelectedEntity::Ground)
        );
        map.monster_spawns.push(SpawnArea {
            center: position,
            radius: 2,
            creatures: vec![creature("Rat"), creature("Orc")],
            ..Default::default()
        });
        assert_eq!(
            old_properties_target(&map, position, visibility, &[]),
            Some(SelectedEntity::MonsterSpawn(0))
        );
        let no_spawn = SelectionVisibility {
            show_spawns_monster: false,
            ..visibility
        };
        // Top monster is the last one on the tile.
        assert_eq!(
            old_properties_target(&map, position, no_spawn, &[]),
            Some(SelectedEntity::Monster {
                area: 0,
                creature: 1
            })
        );
    }

    #[test]
    fn uid_aid_validation_only_when_changed() {
        let position = Position::new(100, 100, 7);
        let other = Position::new(101, 100, 7);
        let mut map = map_with(
            position,
            Tile {
                items: vec![typed_item(
                    2148,
                    vec![ItemAttribute::UniqueId(5000), ItemAttribute::ActionId(50)],
                )],
                ..Tile::default()
            },
        );
        map.tiles.insert(
            other,
            Tile {
                items: vec![typed_item(2148, vec![ItemAttribute::UniqueId(6000)])],
                ..Tile::default()
            },
        );
        // Unchanged out-of-range aid (50 < 100) passes.
        let draft = old_item_draft(
            &map.tiles[&position].items[0],
            None,
            false,
            false,
            1024,
            1024,
        );
        assert!(matches!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Applied(_)
        ));
        let mut draft = draft.clone();
        draft.unique_id = 999;
        assert_eq!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Error("Unique ID must be between 1000 and 65535.".to_owned())
        );
        draft.unique_id = 6000;
        assert_eq!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Error(
                "Unique ID must be unique, this UID is already taken.".to_owned()
            )
        );
        draft.unique_id = 0;
        draft.action_id = 99;
        assert_eq!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Error("Action ID must be between 100 and 65535.".to_owned())
        );
        draft.action_id = 0;
        let OldApplyOutcome::Applied(action) = apply_old_item_properties(
            &mut map,
            position,
            ItemSlot::Item(0),
            &[],
            &draft,
            OldApplyOptions::default(),
            &[],
        ) else {
            panic!("expected applied");
        };
        // Clearing removes the attributes; undo restores them.
        assert!(map.tiles[&position].items[0].attributes.is_empty());
        let mut history = History::default();
        history.push(*action);
        history.undo(&mut map);
        assert_eq!(map.tiles[&position].items[0].unique_id(), Some(5000));
    }

    #[test]
    fn depot_skips_aid_uid_and_unknown_liquid_resets() {
        let position = Position::new(100, 100, 7);
        let depot_type = ItemType {
            kind: rme_data::ItemKind::Depot,
            ..ItemType::default()
        };
        let item = typed_item(
            2594,
            vec![
                ItemAttribute::DepotId(1),
                ItemAttribute::ActionId(1234),
                ItemAttribute::UniqueId(5000),
            ],
        );
        let mut map = map_with(
            position,
            Tile {
                items: vec![item.clone()],
                ..Tile::default()
            },
        );
        let mut draft = old_item_draft(&item, Some(&depot_type), false, false, 1024, 1024);
        assert_eq!(draft.kind, OldItemKind::Depot);
        draft.depot_id = Some(0);
        draft.action_id = 1;
        draft.unique_id = 1;
        assert!(matches!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Applied(_)
        ));
        let applied = &map.tiles[&position].items[0];
        assert_eq!(applied.action_id(), Some(1234));
        assert_eq!(applied.unique_id(), Some(5000));

        let splash_type = ItemType {
            group: rme_data::ItemGroup::Splash,
            ..ItemType::default()
        };
        let splash = typed_item(2016, vec![ItemAttribute::Count(99)]);
        let draft = old_item_draft(&splash, Some(&splash_type), false, false, 1024, 1024);
        assert_eq!(draft.kind, OldItemKind::Splash);
        assert_eq!(draft.liquid, Some(0));
    }

    #[test]
    fn writeable_teleport_and_door_confirms() {
        let position = Position::new(100, 100, 7);
        let book_type = ItemType {
            can_write_text: true,
            max_text_len: 5,
            ..ItemType::default()
        };
        let book = typed_item(1950, vec![ItemAttribute::Text(b"hi".to_vec())]);
        let mut map = map_with(
            position,
            Tile {
                items: vec![book.clone()],
                ..Tile::default()
            },
        );
        let mut draft = old_item_draft(&book, Some(&book_type), false, false, 1024, 1024);
        assert_eq!(draft.kind, OldItemKind::Writeable);
        draft.text = "123456".to_owned();
        assert_eq!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::ConfirmTextTooLong
        );
        assert!(matches!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions {
                    text_length_confirmed: true,
                    ..OldApplyOptions::default()
                },
                &[],
            ),
            OldApplyOutcome::Applied(_)
        ));

        let teleport_type = ItemType {
            kind: rme_data::ItemKind::Teleport,
            ..ItemType::default()
        };
        let teleport = typed_item(
            1387,
            vec![ItemAttribute::TeleportDestination(Position::new(
                200, 200, 7,
            ))],
        );
        let mut map = map_with(
            position,
            Tile {
                items: vec![teleport.clone()],
                ..Tile::default()
            },
        );
        let mut draft = old_item_draft(&teleport, Some(&teleport_type), false, false, 1024, 1024);
        assert_eq!(draft.kind, OldItemKind::Teleport);
        // The Destination PositionCtrl is seeded from the item,
        // bounded by the map size, and pasting a clipboard
        // position fills all three fields; apply reads the ctrl.
        assert_eq!(draft.destination_ctrl.label, "Destination");
        assert_eq!(
            draft.destination_ctrl.get_position(),
            Position::new(200, 200, 7)
        );
        assert_eq!(draft.destination_ctrl.x_field.max_value, 1024);
        assert!(draft
            .destination_ctrl
            .paste_clipboard_text("{x = 200, y = 200, z = 7}"));
        draft.destination_ctrl.x_field.user_edit("99999");
        draft.destination_ctrl.x_field.check_range();
        assert_eq!(draft.destination_ctrl.get_position().x, 1024);
        draft
            .destination_ctrl
            .set_position(Position::new(200, 200, 7));
        assert_eq!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::ConfirmTeleportDestination
        );
        assert!(matches!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions {
                    teleport_confirmed: true,
                    ..OldApplyOptions::default()
                },
                &[],
            ),
            OldApplyOutcome::Applied(_)
        ));
    }

    #[test]
    fn creature_and_spawn_dialogs_clamp_and_keep_weight() {
        let mut map = Map::default();
        map.monster_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 3,
            creatures: vec![SpawnedCreature {
                name: "Rat".to_owned(),
                spawn_time: 90000,
                direction: Some(1),
                weight: Some(40),
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        let mut draft = old_creature_draft(&map.monster_spawns[0].creatures[0], true);
        assert_eq!(draft.interval_max, 90000);
        assert_eq!(draft.title(), "Monster Properties");
        draft.spawn_interval = 5;
        draft.weight = Some(0);
        draft.direction = Some(9);
        let action = apply_old_creature_properties(&mut map, 0, 0, &draft);
        let entry = &map.monster_spawns[0].creatures[0];
        assert_eq!(entry.spawn_time, 10);
        assert_eq!(entry.weight, Some(40));
        assert_eq!(entry.direction, Some(3));
        let mut history = History::default();
        history.push(action);
        history.undo(&mut map);
        assert_eq!(map.monster_spawns[0].creatures[0].spawn_time, 90000);

        let npc = SpawnedCreature {
            name: "Cipfried".to_owned(),
            spawn_time: 60,
            ..SpawnedCreature::default()
        };
        let draft = old_creature_draft(&npc, false);
        assert_eq!(draft.interval_max, 3600);
        assert_eq!(draft.weight, None);
        assert_eq!(draft.direction, Some(2));
        assert_eq!(direction_name(0), "North");
        assert_eq!(direction_name(7), "Unknown");

        let mut spawn = old_spawn_draft(false, 99, 30);
        assert_eq!(spawn.size, 30);
        assert_eq!(spawn.title(), "Spawn Npc Properties");
        assert_eq!(spawn.box_title(), "Npc Spawn Properties");
        map.npc_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 3,
            creatures: Vec::new(),
            ..Default::default()
        });
        apply_old_spawn_properties(&mut map, 0, &spawn);
        assert_eq!(map.npc_spawns[0].radius, 30);
        spawn.size = 0;
        apply_old_spawn_properties(&mut map, 0, &spawn);
        assert_eq!(map.npc_spawns[0].radius, 1);
    }

    #[test]
    fn container_columns_and_count_ranges() {
        let container_type = ItemType {
            kind: rme_data::ItemKind::Container,
            volume: 8,
            ..ItemType::default()
        };
        let mut container = Item::new(1988);
        container.children.push(Item::new(2148));
        let draft = old_item_draft(&container, Some(&container_type), false, true, 1024, 1024);
        assert_eq!(draft.kind, OldItemKind::Container);
        assert_eq!(draft.container_volume, 8);
        assert_eq!(draft.container_columns, 6);
        let draft = old_item_draft(&container, Some(&container_type), false, false, 1024, 1024);
        assert_eq!(draft.container_columns, 12);

        let charged_type = ItemType {
            extra_chargeable: true,
            ..ItemType::default()
        };
        let item = typed_item(2120, vec![ItemAttribute::Charges(5000)]);
        let draft = old_item_draft(&item, Some(&charged_type), false, false, 1024, 1024);
        assert_eq!(draft.count_label, "Charges");
        assert_eq!(draft.count_max, 65500);
        assert_eq!(draft.count, 5000);
        assert!(draft.count_enabled);
        assert_eq!(draft.others.len(), 7);
        assert_eq!(draft.others[0], ("Stackable", false));
    }

    #[test]
    fn audit_panel_quirks_splash_depot_container_text() {
        let position = Position::new(100, 100, 7);
        // Splash subtype 0 selects Water; fluid subtype 0 is None;
        // an unknown subtype shows Unknown and resets to 0.
        let splash_type = ItemType {
            group: rme_data::ItemGroup::Splash,
            ..ItemType::default()
        };
        let draft = old_item_draft(&Item::new(2016), Some(&splash_type), false, false, 10, 10);
        assert_eq!(draft.liquid, Some(1));
        assert!(!draft.liquid_unknown);
        let fluid_type = ItemType {
            group: rme_data::ItemGroup::Fluid,
            ..ItemType::default()
        };
        let draft = old_item_draft(&Item::new(2006), Some(&fluid_type), false, false, 10, 10);
        assert_eq!(draft.liquid, Some(0));
        let unknown = typed_item(2016, vec![ItemAttribute::Count(99)]);
        let draft = old_item_draft(&unknown, Some(&splash_type), false, false, 10, 10);
        assert_eq!(draft.liquid, Some(0));
        assert!(draft.liquid_unknown);

        // Depot choices: no towns leaves only No Town; towns sort
        // by id and an unknown current id gets Undefined Town.
        let mut map = Map::default();
        assert_eq!(old_depot_choices(&map, 5), vec![(0, "No Town".to_owned())]);
        for (id, name) in [(2, "Beta"), (1, "Alpha")] {
            map.towns.push(rme_core::Town {
                id,
                name: name.as_bytes().to_vec(),
                temple: Position::new(100, 100, 7),
                unknown_tail: Vec::new(),
            });
        }
        let choices = old_depot_choices(&map, 9);
        assert_eq!(choices[0].0, 1);
        assert_eq!(choices[1].0, 2);
        assert_eq!(choices[2], (9, "Undefined Town (id:9)".to_owned()));
        assert_eq!(choices[3].0, 0);
        // Depot id truncates to uint8 on seed and apply.
        let depot_type = ItemType {
            kind: rme_data::ItemKind::Depot,
            ..ItemType::default()
        };
        let depot = typed_item(2594, vec![ItemAttribute::DepotId(300)]);
        let mut map = map_with(
            position,
            Tile {
                items: vec![depot.clone()],
                ..Tile::default()
            },
        );
        let mut draft = old_item_draft(&depot, Some(&depot_type), false, false, 10, 10);
        assert_eq!(draft.depot_id, Some(44));
        draft.depot_id = Some(301);
        assert!(matches!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Applied(_)
        ));
        assert!(map.tiles[&position].items[0]
            .attributes
            .contains(&ItemAttribute::DepotId(45)));

        // A depot-class writeable item skips aid/uid entirely.
        let depot_book_type = ItemType {
            kind: rme_data::ItemKind::Depot,
            can_write_text: true,
            max_text_len: 100,
            ..ItemType::default()
        };
        let book = typed_item(
            1950,
            vec![ItemAttribute::ActionId(1234), ItemAttribute::UniqueId(5000)],
        );
        let mut map = map_with(
            position,
            Tile {
                items: vec![book.clone()],
                ..Tile::default()
            },
        );
        let mut draft = old_item_draft(&book, Some(&depot_book_type), false, false, 10, 10);
        assert_eq!(draft.kind, OldItemKind::Writeable);
        draft.action_id = 1;
        draft.unique_id = 1;
        assert!(matches!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Applied(_)
        ));
        let applied = &map.tiles[&position].items[0];
        assert_eq!(applied.action_id(), Some(1234));
        assert_eq!(applied.unique_id(), Some(5000));
        // setText ran even though the text was empty and absent.
        assert!(applied
            .attributes
            .contains(&ItemAttribute::Text(Vec::new())));

        // Typed attributes do not earn a panel when a type exists.
        let plain_type = ItemType::default();
        let stray = typed_item(2148, vec![ItemAttribute::DepotId(3)]);
        let draft = old_item_draft(&stray, Some(&plain_type), false, false, 10, 10);
        assert_eq!(draft.kind, OldItemKind::Item);

        // Container: volume is the type volume (extra children get
        // no slot) and a stackable container's subtype resets to 1.
        let container_type = ItemType {
            kind: rme_data::ItemKind::Container,
            volume: 1,
            stackable: true,
            ..ItemType::default()
        };
        let mut container = typed_item(1988, vec![ItemAttribute::Count(50)]);
        container.children.push(Item::new(2148));
        container.children.push(Item::new(2152));
        let draft = old_item_draft(&container, Some(&container_type), false, false, 10, 10);
        assert_eq!(draft.container_volume, 1);
        let mut map = map_with(
            position,
            Tile {
                items: vec![container],
                ..Tile::default()
            },
        );
        assert!(matches!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::Applied(_)
        ));
        assert_eq!(map.tiles[&position].items[0].count(), Some(1));
        assert_eq!(map.tiles[&position].items[0].children.len(), 2);
    }

    #[test]
    fn audit_selected_target_and_seed_clamps() {
        let position = Position::new(100, 100, 7);
        let mut map = map_with(
            position,
            Tile {
                ground: Some(Item::new(4526)),
                items: vec![Item::new(2148), Item::new(2152)],
                ..Tile::default()
            },
        );
        let creature = |name: &str| SpawnedCreature {
            name: name.to_owned(),
            z: 7,
            spawn_time: 60,
            ..SpawnedCreature::default()
        };
        map.monster_spawns.push(SpawnArea {
            center: Position::new(90, 90, 7),
            radius: 3,
            creatures: vec![creature("Rat")],
            ..Default::default()
        });
        // Rat lands on the tile via its offset.
        map.monster_spawns[0].creatures[0].x = 10;
        map.monster_spawns[0].creatures[0].y = 10;
        let visibility = SelectionVisibility::default();
        let mut selection = Selection::new();
        selection.add_entity(position, SelectedEntity::Item(0));
        // A shown but unselected monster blocks the item fall-through.
        assert_eq!(
            old_properties_selected_target(&map, position, visibility, &selection),
            None
        );
        selection.add_entity(
            position,
            SelectedEntity::Monster {
                area: 0,
                creature: 0,
            },
        );
        assert_eq!(
            old_properties_selected_target(&map, position, visibility, &selection),
            Some(SelectedEntity::Monster {
                area: 0,
                creature: 0
            })
        );
        // Hiding monsters reaches the top selected item (index 0,
        // not the top item 1); no selected item opens nothing.
        let no_monsters = SelectionVisibility {
            show_monsters: false,
            ..visibility
        };
        assert_eq!(
            old_properties_selected_target(&map, position, no_monsters, &selection),
            Some(SelectedEntity::Item(0))
        );
        let empty = Selection::new();
        assert_eq!(
            old_properties_selected_target(&map, position, no_monsters, &empty),
            None
        );

        // Seed clamps: NPC interval, weight, invalid direction.
        let npc = SpawnedCreature {
            name: "Cipfried".to_owned(),
            spawn_time: 90000,
            direction: Some(9),
            ..SpawnedCreature::default()
        };
        let draft = old_creature_draft(&npc, false);
        assert_eq!(draft.spawn_interval, 3600);
        assert_eq!(draft.direction, None);
        let monster = SpawnedCreature {
            name: "Rat".to_owned(),
            spawn_time: 5,
            weight: Some(200),
            ..SpawnedCreature::default()
        };
        let draft = old_creature_draft(&monster, true);
        assert_eq!(draft.spawn_interval, 10);
        assert_eq!(draft.weight, Some(100));

        // A void destination tile takes the teleport confirm.
        let destination = Position::new(101, 100, 7);
        let teleport_type = ItemType {
            kind: rme_data::ItemKind::Teleport,
            ..ItemType::default()
        };
        let teleport = typed_item(1387, vec![ItemAttribute::TeleportDestination(destination)]);
        let mut map = map_with(
            position,
            Tile {
                items: vec![teleport.clone()],
                ..Tile::default()
            },
        );
        map.tiles.insert(destination, Tile::default());
        let draft = old_item_draft(&teleport, Some(&teleport_type), false, false, 1024, 1024);
        assert_eq!(
            apply_old_item_properties(
                &mut map,
                position,
                ItemSlot::Item(0),
                &[],
                &draft,
                OldApplyOptions::default(),
                &[],
            ),
            OldApplyOutcome::ConfirmTeleportDestination
        );
    }
}
