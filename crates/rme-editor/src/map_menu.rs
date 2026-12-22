//! The Map menu's headless core: Edit Towns (`EditTownsDialog`),
//! Map Properties (`MapPropertiesWindow`) and Map Statistics
//! (`MainMenuBar::OnMapStatistics`), all in `common_windows.cpp` /
//! `main_menubar.cpp` of the original. Edit Items / Edit Monsters
//! are empty handlers there (`;`), so they need no port beyond the
//! menu entries.
//!
//! Semantics ported from the C++ original:
//! - towns are edited on a copy; Add creates `++max_id` named
//!   "Unnamed Town" with temple (0,0,0) (`max_id` is recomputed
//!   from the list after every add/remove, so removing the highest
//!   town makes the next Add reuse its id); Remove is refused
//!   while a house still references the town; OK validates every
//!   town in list order (empty name, then temple position valid
//!   and within the map size) before replacing the map's towns.
//!   Neither dialog records undo — the original only calls
//!   `map.doChange()`.
//! - properties edits description, OTBM version (the six labels
//!   of the version choice, `MAP_OTBM_1..=6` = raw 0..=5),
//!   dimensions (spin range 256..=65000) and the four external
//!   filenames. `Map::convert(MapVersion)` only sets the version
//!   field; the surrounding reload of client assets / monster
//!   reconciliation in `OnClickOK` is GUI work. A version change
//!   clears selection and action history there, which the GUI
//!   layer mirrors.
//! - statistics counts non-empty tiles, detailed tiles (a
//!   non-ground, non-border item), blocking vs walkable tiles,
//!   items (ground + top-level only, as the original's
//!   `ANALYZE_ITEM` never recurses into containers), loose
//!   (moveable) items, depots, non-empty containers, action/unique
//!   id items, monster/NPC spawns and creatures, towns/houses and
//!   house-tile sqm per house/town with the largest of each. The
//!   rendered text is the original's, byte for byte in shape
//!   (tabs, two-decimal fixed floats, lines omitted when a mean
//!   or percent is undefined, the disabled XML export button is
//!   not part of the text).
//!
//! Model adaptations, documented where they differ:
//! - the map description is a list of OTBM description tags here;
//!   the original keeps one string (its loader overwrites on each
//!   tag, so the last wins — that is what statistics prints). The
//!   properties draft joins the tags with newlines for editing
//!   and only collapses them back to a single tag when the text
//!   actually changed, so an untouched OK stays lossless.
//! - spawns/creatures live in map-level lists here, not on tiles,
//!   so a spawn centre with no tile still counts as a (blocking,
//!   empty) tile, matching `Tile::empty()` in the original.
//! - house sqm is `House::size()` recomputed from the house tiles
//!   (wall tiles excluded unless they carry a table or a top door);
//!   the external houses XML `size` attribute is write-only there
//!   and is never read back.
//! - item classification (ground/border/moveable/depot/container,
//!   unpassable for blocking) needs the item database. Without
//!   one, unknown types get the original's default `ItemType`:
//!   not ground, not border, moveable, passable — the same
//!   convention as `cleanup`/`building`. Note the ground slot
//!   itself does not make an item a ground tile: an unclassified
//!   ground item counts as detailed, exactly as it would in the
//!   original with no client assets loaded.

use std::collections::BTreeMap;

use rme_core::{Item, Map, Position, Town};
use rme_data::ItemDatabase;

/// The version choice labels of `MapPropertiesWindow`, in order;
/// index = raw OTBM version (`MAP_OTBM_1` = 0 .. `MAP_OTBM_6` = 5).
pub const OTBM_VERSION_LABELS: [&str; 6] = [
    "0.5.0",
    "0.6.0",
    "0.6.1",
    "0.7.0 (revscriptsys)",
    "1.0.0",
    "1.1.0 (revscriptsys)",
];

/// `rme::MapMinWidth`/`MapMinHeight`: the dimension spin minimum.
pub const MAP_MIN_DIMENSION: i32 = 256;
/// `rme::MapMaxWidth`/`MapMaxHeight`.
pub const MAP_MAX_DIMENSION: i32 = 65_000;

/// `Map::getMapDescription`: the original loader overwrites its
/// single description on every OTBM description tag, so the last
/// tag is the description.
pub fn map_description(map: &Map) -> String {
    map.descriptions
        .last()
        .map(|description| String::from_utf8_lossy(description).into_owned())
        .unwrap_or_default()
}

/// Editable copy of the map properties (`MapPropertiesWindow`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapProperties {
    /// All description tags joined with newlines (see module docs).
    pub description: String,
    /// Raw OTBM version, 0..=5 (index into [`OTBM_VERSION_LABELS`]).
    pub otbm_version: u32,
    pub width: i32,
    pub height: i32,
    pub house_file: String,
    pub zone_file: String,
    pub spawn_monster_file: String,
    pub spawn_npc_file: String,
}

impl MapProperties {
    pub fn from_map(map: &Map) -> Self {
        let text = |value: &Option<Vec<u8>>| {
            value
                .as_ref()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                .unwrap_or_default()
        };
        Self {
            description: map
                .descriptions
                .iter()
                .map(|description| String::from_utf8_lossy(description).into_owned())
                .collect::<Vec<_>>()
                .join("\n"),
            // The original's switch defaults unknown versions to
            // the first choice (0.5.0).
            otbm_version: if map.otbm_version <= 5 {
                map.otbm_version
            } else {
                0
            },
            width: i32::from(map.width),
            height: i32::from(map.height),
            house_file: text(&map.house_file),
            zone_file: text(&map.zone_file),
            spawn_monster_file: text(&map.spawn_monster_file),
            spawn_npc_file: text(&map.spawn_npc_file),
        }
    }

    /// Applies the draft (`OnClickOK` after any version-change
    /// confirmation). Returns whether the OTBM version changed,
    /// which is when the original clears selection and history.
    /// Dimensions clamp to the spin range; external filenames are
    /// written even when empty, as the original always writes
    /// them (an empty field becomes an empty filename tag).
    pub fn apply(&self, map: &mut Map) -> bool {
        let version_changed = self.otbm_version != map.otbm_version;
        map.otbm_version = self.otbm_version.min(5);
        let joined = map
            .descriptions
            .iter()
            .map(|description| String::from_utf8_lossy(description).into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        if self.description != joined {
            map.descriptions = vec![self.description.clone().into_bytes()];
        }
        // The original's filename setters also clear `unnamed`.
        map.set_house_filename(self.house_file.as_bytes().to_vec());
        map.set_zone_filename(self.zone_file.as_bytes().to_vec());
        map.set_spawn_monster_filename(self.spawn_monster_file.as_bytes().to_vec());
        map.set_spawn_npc_filename(self.spawn_npc_file.as_bytes().to_vec());
        map.width = self.width.clamp(MAP_MIN_DIMENSION, MAP_MAX_DIMENSION) as u16;
        map.height = self.height.clamp(MAP_MIN_DIMENSION, MAP_MAX_DIMENSION) as u16;
        version_changed
    }
}

/// Editable copy of the town list (`EditTownsDialog::town_list`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TownsDraft {
    pub towns: Vec<Town>,
}

impl TownsDraft {
    pub fn from_map(map: &Map) -> Self {
        Self {
            towns: map.towns.clone(),
        }
    }

    /// `OnClickAdd`: id is one above the current maximum (the
    /// dialog recomputes `max_town_id` from the list on every
    /// rebuild), name "Unnamed Town", temple (0,0,0). Returns the
    /// new town's index, which the dialog selects.
    pub fn add(&mut self) -> usize {
        let id = self.towns.iter().map(|town| town.id).max().unwrap_or(0) + 1;
        self.towns.push(Town {
            id,
            name: b"Unnamed Town".to_vec(),
            temple: Position::new(0, 0, 0),
            unknown_tail: Vec::new(),
        });
        self.towns.len() - 1
    }

    /// `OnClickRemove`: refused, with the original's message,
    /// while any house on the map still references the town.
    /// Returns the index the dialog selects afterwards:
    /// `UpdateSelection(selection_index - 1)`, so removing the
    /// first town leaves nothing selected (the -1 wraps past the
    /// list size and the fields disable), even when towns remain.
    pub fn remove(&mut self, map: &Map, index: usize) -> Result<Option<usize>, String> {
        let Some(town) = self.towns.get(index) else {
            return Ok(None);
        };
        if map.houses.iter().any(|house| house.town_id == town.id) {
            return Err(
                "You cannot delete a town which still has houses associated with it.".to_owned(),
            );
        }
        self.towns.remove(index);
        Ok(index.checked_sub(1).filter(|_| !self.towns.is_empty()))
    }

    /// The `OnClickOK` validation, in list order, with the
    /// original's messages.
    pub fn validate(&self, map: &Map) -> Result<(), String> {
        for town in &self.towns {
            if town.name.is_empty() {
                return Err("You can't have a town with an empty name.".to_owned());
            }
            if !town.temple.is_valid()
                || town.temple.x > i32::from(map.width)
                || town.temple.y > i32::from(map.height)
            {
                return Err(format!(
                    "The town {} has an invalid temple position.",
                    town.name_lossy()
                ));
            }
        }
        Ok(())
    }

    /// Replaces the map's towns (`towns.clear()` + `addTown` for
    /// each; the original's `TownMap` is id-ordered, so the list
    /// is stored sorted by id).
    pub fn apply(&self, map: &mut Map) {
        map.towns = self.towns.clone();
        map.towns.sort_by_key(|town| town.id);
    }
}

/// The counts behind `OnMapStatistics`. Means/percents are
/// derived in [`MapStatistics::render`], where the original
/// omits lines whose divisor is zero.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapStatistics {
    pub description: String,
    pub tile_count: u64,
    pub walkable_tile_count: u64,
    pub blocking_tile_count: u64,
    pub detailed_tile_count: u64,
    pub item_count: u64,
    pub loose_item_count: u64,
    pub depot_count: u64,
    pub container_count: u64,
    pub action_item_count: u64,
    pub unique_item_count: u64,
    pub monster_count: u64,
    pub monster_spawn_count: u64,
    pub npc_count: u64,
    pub npc_spawn_count: u64,
    pub town_count: u64,
    pub house_count: u64,
    pub house_tile_count: u64,
    pub largest_town: Option<(String, u64)>,
    pub largest_house: Option<(String, u64)>,
}

/// Collects the statistics. `items_db` classifies item types;
/// without it every type is the original's default (see module
/// docs), so ground/border/depot/container counts stay at their
/// no-assets values instead of being invented.
pub fn map_statistics(map: &Map, items_db: Option<&ItemDatabase>) -> MapStatistics {
    let mut stats = MapStatistics {
        description: map_description(map),
        town_count: map.towns.len() as u64,
        house_count: map.houses.len() as u64,
        monster_spawn_count: map.monster_spawns.len() as u64,
        npc_spawn_count: map.npc_spawns.len() as u64,
        monster_count: map
            .monster_spawns
            .iter()
            .map(|area| area.creatures.len() as u64)
            .sum(),
        npc_count: map
            .npc_spawns
            .iter()
            .map(|area| area.creatures.len() as u64)
            .sum(),
        ..MapStatistics::default()
    };

    // Spawn centres count as tiles even without a tile record
    // (`Tile::empty()` is false for a spawn tile in the original).
    let mut spawn_centres: Vec<Position> = map
        .monster_spawns
        .iter()
        .chain(&map.npc_spawns)
        .map(|area| area.center)
        .collect();
    spawn_centres.sort();
    spawn_centres.dedup();

    let analyze = |stats: &mut MapStatistics, item: &Item, detailed: &mut bool| {
        stats.item_count += 1;
        let item_type = items_db.and_then(|database| database.get(item.id));
        let is_ground = item_type.is_some_and(|item_type| item_type.is_ground_tile());
        let is_border = item_type.is_some_and(|item_type| item_type.is_border);
        if !is_ground && !is_border {
            *detailed = true;
            // Default ItemType is moveable; unknown ids keep that.
            if item_type.map_or(true, |item_type| item_type.moveable) {
                stats.loose_item_count += 1;
            }
            if item_type.is_some_and(|item_type| item_type.is_depot()) {
                stats.depot_count += 1;
            }
            if item.action_id().is_some_and(|id| id > 0) {
                stats.action_item_count += 1;
            }
            if item.unique_id().is_some_and(|id| id > 0) {
                stats.unique_item_count += 1;
            }
            // The original counts a Container object with contents;
            // contents only exist on container items here.
            if !item.children.is_empty() {
                stats.container_count += 1;
            }
        }
    };

    for (position, tile) in &map.tiles {
        let has_spawn = spawn_centres.binary_search(position).is_ok();
        if tile.is_empty() && !has_spawn {
            continue;
        }
        stats.tile_count += 1;
        let mut detailed = false;
        if let Some(ground) = &tile.ground {
            analyze(&mut stats, ground, &mut detailed);
        }
        for item in &tile.items {
            analyze(&mut stats, item, &mut detailed);
        }
        if detailed {
            stats.detailed_tile_count += 1;
        }
        // `Tile::isBlocking`: no ground and no items blocks, as
        // does any unpassable ground/item type.
        let unpassable = |item: &Item| {
            items_db
                .and_then(|database| database.get(item.id))
                .is_some_and(|item_type| item_type.unpassable)
        };
        let blocking = (tile.ground.is_none() && tile.items.is_empty())
            || tile.ground.as_ref().is_some_and(unpassable)
            || tile.items.iter().any(unpassable);
        if blocking {
            stats.blocking_tile_count += 1;
        } else {
            stats.walkable_tile_count += 1;
        }
    }
    // Spawn centres with no tile record: empty, hence blocking.
    for centre in &spawn_centres {
        if !map.tiles.contains_key(centre) {
            stats.tile_count += 1;
            stats.blocking_tile_count += 1;
        }
    }

    // House sqm is `House::size()` over each house's tiles; ties
    // keep the first house/town in id order, as the original's
    // strict `>` over its id-ordered maps does.
    let classification = items_db.and_then(|database| database.house_classification());
    let mut town_tiles: BTreeMap<u32, u64> = BTreeMap::new();
    let mut houses: Vec<_> = map.houses.iter().collect();
    houses.sort_by_key(|house| house.id);
    for house in houses {
        let size = map.house_size(house.id, classification.as_ref()) as u64;
        stats.house_tile_count += size;
        *town_tiles.entry(house.town_id).or_default() += size;
        if stats
            .largest_house
            .as_ref()
            .map_or(size > 0, |(_, largest)| size > *largest)
        {
            stats.largest_house = Some((house.name.clone(), size));
        }
    }
    for (town_id, size) in &town_tiles {
        // Houses pointing at a missing town contribute sqm to no
        // town, as in the original.
        if let Some(town) = map.towns.iter().find(|town| town.id == *town_id) {
            if stats
                .largest_town
                .as_ref()
                .map_or(*size > 0, |(_, largest)| *size > *largest)
            {
                stats.largest_town = Some((town.name_lossy(), *size));
            }
        }
    }
    stats
}

impl MapStatistics {
    /// The dialog text, in the original's exact shape. `version`
    /// is this build's version for the footer line (the original
    /// prints its own `__RME_VERSION__`).
    pub fn render(&self, version: &str) -> String {
        let mut out = String::new();
        let percent = |part: u64| {
            (self.tile_count != 0).then(|| 100.0 * part as f64 / self.tile_count as f64)
        };
        out.push_str(&format!(
            "Map statistics for the map \"{}\"\n",
            self.description
        ));
        out.push_str("\tTile data:\n");
        out.push_str(&format!("\t\tTotal number of tiles: {}\n", self.tile_count));
        out.push_str(&format!(
            "\t\tNumber of pathable tiles: {}\n",
            self.walkable_tile_count
        ));
        out.push_str(&format!(
            "\t\tNumber of unpathable tiles: {}\n",
            self.blocking_tile_count
        ));
        if let Some(percent) = percent(self.walkable_tile_count) {
            out.push_str(&format!("\t\tPercent walkable tiles: {percent:.2}%\n"));
        }
        out.push_str(&format!(
            "\t\tDetailed tiles: {}\n",
            self.detailed_tile_count
        ));
        if let Some(percent) = percent(self.detailed_tile_count) {
            out.push_str(&format!("\t\tPercent detailed tiles: {percent:.2}%\n"));
        }
        out.push_str("\tItem data:\n");
        out.push_str(&format!("\t\tTotal number of items: {}\n", self.item_count));
        out.push_str(&format!(
            "\t\tNumber of moveable tiles: {}\n",
            self.loose_item_count
        ));
        out.push_str(&format!("\t\tNumber of depots: {}\n", self.depot_count));
        out.push_str(&format!(
            "\t\tNumber of containers: {}\n",
            self.container_count
        ));
        out.push_str(&format!(
            "\t\tNumber of items with Action ID: {}\n",
            self.action_item_count
        ));
        out.push_str(&format!(
            "\t\tNumber of items with Unique ID: {}\n",
            self.unique_item_count
        ));
        out.push_str("\tMonster data:\n");
        out.push_str(&format!(
            "\t\tTotal monster count: {}\n",
            self.monster_count
        ));
        out.push_str(&format!(
            "\t\tTotal monster spawn count: {}\n",
            self.monster_spawn_count
        ));
        out.push_str(&format!("\t\tTotal npc count: {}\n", self.npc_count));
        out.push_str(&format!(
            "\t\tTotal npc spawn count: {}\n",
            self.npc_spawn_count
        ));
        if self.monster_spawn_count != 0 {
            out.push_str(&format!(
                "\t\tMean monsters per spawn: {:.2}\n",
                self.monster_count as f64 / self.monster_spawn_count as f64
            ));
        }
        if self.npc_spawn_count != 0 {
            out.push_str(&format!(
                "\t\tMean npcs per spawn: {:.2}\n",
                self.npc_count as f64 / self.npc_spawn_count as f64
            ));
        }
        out.push_str("\tTown/House data:\n");
        out.push_str(&format!("\t\tTotal number of towns: {}\n", self.town_count));
        out.push_str(&format!(
            "\t\tTotal number of houses: {}\n",
            self.house_count
        ));
        if self.town_count != 0 {
            out.push_str(&format!(
                "\t\tMean houses per town: {:.2}\n",
                self.house_count as f64 / self.town_count as f64
            ));
        }
        out.push_str(&format!(
            "\t\tTotal amount of housetiles: {}\n",
            self.house_tile_count
        ));
        if self.house_count != 0 {
            out.push_str(&format!(
                "\t\tMean tiles per house: {:.2}\n",
                self.house_tile_count as f64 / self.house_count as f64
            ));
        }
        if self.town_count != 0 {
            out.push_str(&format!(
                "\t\tMean tiles per town: {:.2}\n",
                self.house_tile_count as f64 / self.town_count as f64
            ));
        }
        if let Some((name, size)) = &self.largest_town {
            out.push_str(&format!("\t\tLargest Town: \"{name}\" ({size} sqm)\n"));
        }
        if let Some((name, size)) = &self.largest_house {
            out.push_str(&format!("\t\tLargest House: \"{name}\" ({size} sqm)\n"));
        }
        out.push_str(&format!(
            "\nGenerated by Canary's Map Editor version {version}\n"
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::{House, ItemAttribute, SpawnArea, SpawnedCreature, Tile};
    use rme_data::{ItemGroup, ItemKind, ItemType};

    fn tile(ground: Option<u16>, items: Vec<Item>) -> Tile {
        Tile {
            ground: ground.map(Item::new),
            items,
            ..Tile::default()
        }
    }

    /// ItemDatabase has no public insert; build one from synthetic
    /// appearances (as the cleanup/search tests do), then overwrite
    /// each type with the template the test wants.
    fn database() -> ItemDatabase {
        use rme_data::appearances::{Appearance, AppearanceFlags};
        use rme_data::Appearances;

        let types = vec![
            ItemType {
                id: 4526,
                name: "grass".to_owned(),
                group: ItemGroup::Ground,
                moveable: false,
                ..ItemType::default()
            },
            ItemType {
                id: 4527,
                is_border: true,
                moveable: false,
                ..ItemType::default()
            },
            ItemType {
                id: 1987,
                kind: ItemKind::Container,
                ..ItemType::default()
            },
            ItemType {
                id: 2594,
                kind: ItemKind::Depot,
                moveable: false,
                ..ItemType::default()
            },
            ItemType {
                id: 1497,
                unpassable: true,
                moveable: false,
                ..ItemType::default()
            },
        ];
        let mut appearances = Appearances::default();
        appearances.objects = types
            .iter()
            .map(|item_type| Appearance {
                id: u32::from(item_type.id),
                flags: Some(AppearanceFlags::default()),
                ..Appearance::default()
            })
            .collect();
        let mut database = ItemDatabase::from_appearances(&appearances);
        for item_type in types {
            let id = item_type.id;
            *database.get_mut(id).expect("synthetic type") = item_type;
        }
        database
    }

    #[test]
    fn statistics_counts_and_render_match_original_shape() {
        let mut map = Map {
            descriptions: vec![b"first".to_vec(), b"test map".to_vec()],
            ..Map::default()
        };
        // Detailed, walkable: ground + border + container with a
        // child + depot + action/unique loose item.
        let mut container = Item::new(1987);
        container.children.push(Item::new(2160));
        let mut coin = Item::new(2160);
        coin.attributes.push(ItemAttribute::ActionId(100));
        coin.attributes.push(ItemAttribute::UniqueId(200));
        map.tiles.insert(
            Position::new(100, 100, 7),
            tile(
                Some(4526),
                vec![Item::new(4527), container, Item::new(2594), coin],
            ),
        );
        // Plain ground: not detailed, walkable.
        map.tiles
            .insert(Position::new(101, 100, 7), tile(Some(4526), vec![]));
        // Unpassable item: blocking, detailed.
        map.tiles.insert(
            Position::new(102, 100, 7),
            tile(Some(4526), vec![Item::new(1497)]),
        );
        // Empty tile record: not counted.
        map.tiles
            .insert(Position::new(103, 100, 7), Tile::default());
        // Spawn centre without a tile: counted, blocking.
        map.monster_spawns.push(SpawnArea {
            center: Position::new(200, 200, 7),
            radius: 2,
            creatures: vec![
                SpawnedCreature {
                    name: "Rat".to_owned(),
                    ..SpawnedCreature::default()
                },
                SpawnedCreature {
                    name: "Rat".to_owned(),
                    ..SpawnedCreature::default()
                },
            ],
            ..Default::default()
        });
        map.npc_spawns.push(SpawnArea {
            center: Position::new(201, 200, 7),
            radius: 1,
            creatures: vec![SpawnedCreature {
                name: "Cipfried".to_owned(),
                ..SpawnedCreature::default()
            }],
            ..Default::default()
        });
        map.towns = vec![
            Town {
                id: 1,
                name: b"Thais".to_vec(),
                temple: Position::new(100, 100, 7),
                unknown_tail: vec![],
            },
            Town {
                id: 2,
                name: b"Venore".to_vec(),
                temple: Position::new(110, 100, 7),
                unknown_tail: vec![],
            },
        ];
        map.houses = vec![
            House {
                id: 1,
                name: "Big House".to_owned(),
                town_id: 1,
                ..House::default()
            },
            House {
                id: 2,
                name: "Small House".to_owned(),
                town_id: 1,
                ..House::default()
            },
            House {
                id: 3,
                name: "Orphan".to_owned(),
                town_id: 99,
                ..House::default()
            },
        ];
        for (x, house_id) in [(100, 1), (101, 1), (102, 2), (104, 3)] {
            let mut house_tile = tile(Some(4526), vec![]);
            house_tile.house_id = Some(house_id);
            map.tiles.insert(Position::new(x, 101, 7), house_tile);
        }

        let stats = map_statistics(&map, Some(&database()));
        assert_eq!(stats.description, "test map");
        assert_eq!(stats.tile_count, 3 + 4 + 2);
        assert_eq!(stats.walkable_tile_count, 2 + 4);
        assert_eq!(stats.blocking_tile_count, 1 + 2);
        assert_eq!(stats.detailed_tile_count, 2);
        // Grounds and top-level only: container child not counted.
        assert_eq!(stats.item_count, 5 + 1 + 2 + 4);
        assert_eq!(stats.loose_item_count, 2);
        assert_eq!(stats.depot_count, 1);
        assert_eq!(stats.container_count, 1);
        assert_eq!(stats.action_item_count, 1);
        assert_eq!(stats.unique_item_count, 1);
        assert_eq!(stats.monster_count, 2);
        assert_eq!(stats.npc_count, 1);
        assert_eq!(stats.house_tile_count, 4);
        assert_eq!(stats.largest_town, Some(("Thais".to_owned(), 3)));
        assert_eq!(stats.largest_house, Some(("Big House".to_owned(), 2)));

        let text = stats.render("0.1.0");
        assert!(text.starts_with("Map statistics for the map \"test map\"\n\tTile data:\n"));
        assert!(text.contains("\t\tPercent walkable tiles: 66.67%\n"));
        assert!(text.contains("\t\tNumber of moveable tiles: 2\n"));
        assert!(text.contains("\t\tMean monsters per spawn: 2.00\n"));
        assert!(text.contains("\t\tMean houses per town: 1.50\n"));
        assert!(text.contains("\t\tLargest Town: \"Thais\" (3 sqm)\n"));
        assert!(text.ends_with("\nGenerated by Canary's Map Editor version 0.1.0\n"));

        // Without a database the default type applies: every item
        // is detailed and moveable, nothing blocks by type.
        let bare = map_statistics(&map, None);
        assert_eq!(bare.detailed_tile_count, 7);
        assert_eq!(bare.loose_item_count, bare.item_count);
        assert_eq!(bare.depot_count, 0);
        assert_eq!(bare.blocking_tile_count, 2);
    }

    #[test]
    fn statistics_empty_map_omits_undefined_lines() {
        let stats = map_statistics(&Map::default(), None);
        let text = stats.render("0.1.0");
        assert!(text.contains("Total number of tiles: 0\n"));
        assert!(!text.contains("Percent"));
        assert!(!text.contains("Mean"));
        assert!(!text.contains("Largest"));
    }

    #[test]
    fn towns_draft_add_remove_validate_apply() {
        let mut map = Map {
            towns: vec![Town {
                id: 5,
                name: b"Thais".to_vec(),
                temple: Position::new(100, 100, 7),
                unknown_tail: vec![],
            }],
            houses: vec![House {
                id: 1,
                town_id: 5,
                ..House::default()
            }],
            ..Map::default()
        };
        let mut draft = TownsDraft::from_map(&map);
        // A town with houses cannot be removed.
        assert_eq!(
            draft.remove(&map, 0).unwrap_err(),
            "You cannot delete a town which still has houses associated with it."
        );
        let index = draft.add();
        assert_eq!(draft.towns[index].id, 6);
        assert_eq!(draft.towns[index].name_lossy(), "Unnamed Town");
        // Temple (0,0,0) is invalid until set, as in the original.
        assert_eq!(
            draft.validate(&map).unwrap_err(),
            "The town Unnamed Town has an invalid temple position."
        );
        draft.towns[index].temple = Position::new(2000, 100, 7);
        assert!(draft.validate(&map).is_err(), "temple beyond map width");
        draft.towns[index].temple = Position::new(200, 100, 7);
        draft.towns[index].name = Vec::new();
        assert_eq!(
            draft.validate(&map).unwrap_err(),
            "You can't have a town with an empty name."
        );
        draft.towns[index].name = b"Venore".to_vec();
        draft.validate(&map).unwrap();
        // Removing the highest town frees its id for the next Add.
        assert_eq!(draft.remove(&map, index).unwrap(), Some(0));
        let index = draft.add();
        assert_eq!(draft.towns[index].id, 6);
        draft.towns[index].temple = Position::new(200, 100, 7);
        draft.apply(&mut map);
        assert_eq!(
            map.towns.iter().map(|town| town.id).collect::<Vec<_>>(),
            vec![5, 6]
        );
        // Removing the first town selects nothing afterwards
        // (`UpdateSelection(-1)`), even with towns remaining.
        map.houses.clear();
        let mut draft = TownsDraft::from_map(&map);
        assert_eq!(draft.remove(&map, 0).unwrap(), None);
        assert_eq!(draft.towns.len(), 1);
    }

    #[test]
    fn properties_draft_roundtrip_and_apply() {
        let mut map = Map {
            descriptions: vec![b"Saved with RME".to_vec(), b"my map".to_vec()],
            house_file: Some(b"houses.xml".to_vec()),
            ..Map::default()
        };
        let draft = MapProperties::from_map(&map);
        assert_eq!(draft.description, "Saved with RME\nmy map");
        assert_eq!(draft.otbm_version, 2);
        assert_eq!(OTBM_VERSION_LABELS[draft.otbm_version as usize], "0.6.1");
        // Untouched apply keeps both description tags (lossless)
        // and reports no version change.
        let mut untouched = map.clone();
        assert!(!draft.apply(&mut untouched));
        assert_eq!(untouched.descriptions, map.descriptions);

        let mut edited = draft.clone();
        edited.description = "new description".to_owned();
        edited.otbm_version = 5;
        edited.width = 10;
        edited.height = 100_000;
        edited.zone_file = "zones.xml".to_owned();
        assert!(edited.apply(&mut map));
        assert_eq!(map.descriptions, vec![b"new description".to_vec()]);
        assert_eq!(map.otbm_version, 5);
        assert_eq!(map.width, MAP_MIN_DIMENSION as u16);
        assert_eq!(map.height, MAP_MAX_DIMENSION as u16);
        assert_eq!(map.zone_file, Some(b"zones.xml".to_vec()));
        assert_eq!(map.house_file, Some(b"houses.xml".to_vec()));
        // Empty external filenames are written as empty tags.
        assert_eq!(map.spawn_monster_file, Some(Vec::new()));

        // Unknown raw versions select the first choice, as the
        // original's switch default does.
        map.otbm_version = 9;
        assert_eq!(MapProperties::from_map(&map).otbm_version, 0);
    }
}
