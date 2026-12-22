//! External map files: houses, zones, monster spawns and NPC spawns XML.
//! Mirrors `IOMapOTBM::load/save{Houses,Zones,Spawns,SpawnsNpc}` in
//! `iomap_otbm.cpp`, including its warnings and quirks: root element
//! names are case-sensitive, houses XML only enriches houses that
//! house tiles already created, a house without `townid` is removed,
//! spawn creatures are validated against the map's tiles with
//! `break` (not skip) semantics, and saving skips unchanged files.

use std::path::{Path, PathBuf};

use rme_core::{HouseItemClassification, Map, Position, SpawnArea, SpawnedCreature};

use crate::{parse_xml, Error, Result};

/// `Config::DEFAULT_SPAWN_MONSTER_TIME` / `DEFAULT_SPAWN_NPC_TIME`
/// and `Config::MONSTER_DEFAULT_WEIGHT` defaults (`settings.cpp`).
/// The loaders read the live settings in the original; the headless
/// model has no settings handle here, so the defaults apply.
const DEFAULT_SPAWN_TIME: i32 = 60;
const MONSTER_DEFAULT_WEIGHT: u8 = 100;

fn escape(value: &str) -> String {
    // pugixml attribute escaping, incl. the whitespace entities.
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
        .replace('\t', "&#09;")
}

fn invalid_root(map: &mut Map, function: &str) -> Error {
    let message = format!("IOMapOTBM::{function}: Invalid rootheader.");
    map.warnings.push(message.clone());
    Error::Message(message)
}

/// `IOMapOTBM::loadHouses(doc)`: only houses already in the map
/// (created from house tiles) are enriched; unknown ids warn and
/// are skipped, absent attributes keep the current values, the
/// exit applies only when all of entryx/y/z are nonzero (and then
/// `House::setExit` still no-ops for an invalid/unchanged position
/// and creates the exit tile), and a house without `townid` is
/// removed (`Houses::removeHouse` + `House::clean`).
pub fn parse_houses(bytes: &[u8], map: &mut Map) -> Result<()> {
    let root = parse_xml(bytes)?;
    if root.name != "houses" {
        return Err(invalid_root(map, "loadHouses"));
    }
    for node in root.children_named("house") {
        let Some(id) = node.attr_u32("houseid") else {
            map.warnings.push(
                "IOMapOTBM::loadHouses: Could not load house, missing 'houseid' attribute.".into(),
            );
            continue;
        };
        let Some(index) = map.houses.iter().position(|house| house.id == id) else {
            map.warnings
                .push(format!("IOMapOTBM::loadHouses: Could not load house #{id}"));
            continue;
        };
        let house = &mut map.houses[index];
        house.name = node
            .attr("name")
            .map(str::to_owned)
            .unwrap_or_else(|| format!("House #{id}"));
        let exit = Position::new(
            node.attr_i32("entryx"),
            node.attr_i32("entryy"),
            node.attr_i32("entryz"),
        );
        if exit.x != 0 && exit.y != 0 && exit.z != 0 && exit != house.exit && exit.is_valid() {
            house.exit = exit;
            map.tiles.entry(exit).or_default();
        }
        if node.attr("rent").is_some() {
            house.rent = node.attr_i32("rent");
        }
        if node.attr("guildhall").is_some() {
            house.guildhall = node.attr_bool("guildhall");
        }
        // The `size` attribute is write-only in the original:
        // loadHouses never reads it, saveHouses recomputes it.
        if let Some(town_id) = node.attr_u32("townid") {
            house.town_id = town_id;
        } else {
            map.warnings
                .push(format!("House {id} has no town! House was removed."));
            map.houses.remove(index);
            for tile in map.tiles.values_mut() {
                if tile.house_id == Some(id) {
                    tile.house_id = None;
                }
            }
            // The original still writes clientid/beds into the
            // freed house; nothing observable survives that.
            continue;
        }
        if let Some(client_id) = node.attr_u32("clientid") {
            house.client_id = client_id;
        }
        if let Some(beds) = node.attr_u32("beds") {
            house.beds = beds;
        }
    }
    // `map.houses` is a `std::map<uint32_t, House*>`: id order.
    map.houses.sort_by_key(|house| house.id);
    Ok(())
}

pub fn serialize_houses(map: &Map) -> String {
    serialize_houses_with(map, None)
}

/// `saveHouses` with the item database's classification: the
/// `size` attribute is `House::size()` recomputed from the house
/// tiles, never a stored value. Houses write in id order.
pub fn serialize_houses_with(
    map: &Map,
    classification: Option<&HouseItemClassification>,
) -> String {
    let mut houses: Vec<_> = map.houses.iter().collect();
    houses.sort_by_key(|house| house.id);
    if houses.is_empty() {
        return "<?xml version=\"1.0\"?>\n<houses />\n".into();
    }
    let mut out = String::from("<?xml version=\"1.0\"?>\n<houses>\n");
    for house in houses {
        out.push_str(&format!(
            "\t<house name=\"{}\" houseid=\"{}\" entryx=\"{}\" entryy=\"{}\" entryz=\"{}\" rent=\"{}\"{} townid=\"{}\" size=\"{}\" clientid=\"{}\" beds=\"{}\" />\n",
            escape(&house.name),
            house.id,
            house.exit.x,
            house.exit.y,
            house.exit.z,
            house.rent,
            if house.guildhall { " guildhall=\"true\"" } else { "" },
            house.town_id,
            map.house_size(house.id, classification),
            house.client_id,
            house.beds,
        ));
    }
    out.push_str("</houses>\n");
    out
}

/// `IOMapOTBM::loadZones(doc)`. Zone ids are `unsigned int` in the
/// original; ids above the model's `u16` are skipped (documented
/// cap, as in `import_zones_xml`).
pub fn parse_zones(bytes: &[u8], map: &mut Map) -> Result<()> {
    let root = parse_xml(bytes)?;
    if root.name != "zones" {
        return Err(invalid_root(map, "loadZones"));
    }
    for node in root.children_named("zone") {
        let id = node.attr_u32("zoneid").unwrap_or_default();
        if id > u32::from(u16::MAX) {
            continue;
        }
        // `Zones::addZone(name, id)`: a duplicate name or id keeps
        // the first zone (id 0 registers, as upstream).
        map.add_zone_with_id(node.attr("name").unwrap_or_default(), id as u16);
    }
    // `Zones` is a `std::map<std::string, uint32_t>`: name order.
    map.zones.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(())
}

pub fn serialize_zones(map: &Map) -> String {
    let mut zones: Vec<_> = map.zones.iter().filter(|zone| zone.id > 0).collect();
    zones.sort_by(|a, b| a.name.cmp(&b.name));
    if zones.is_empty() {
        return "<?xml version=\"1.0\"?>\n<zones />\n".into();
    }
    let mut out = String::from("<?xml version=\"1.0\"?>\n<zones>\n");
    for zone in zones {
        out.push_str(&format!(
            "\t<zone name=\"{}\" zoneid=\"{}\" />\n",
            escape(&zone.name),
            zone.id
        ));
    }
    out.push_str("</zones>\n");
    out
}

/// The monster `weight` parse of `loadSpawnsMonster`: trimmed,
/// optional `+`, optional `0x` hex, then a full-match `uint8_t`
/// `from_chars`; anything else keeps the default weight.
fn parse_weight(value: Option<&str>) -> u8 {
    let Some(value) = value else {
        return MONSTER_DEFAULT_WEIGHT;
    };
    let value = value.trim_matches([' ', '\t', '\r', '\n']);
    let value = value.strip_prefix('+').unwrap_or(value);
    let (digits, radix) = match value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        Some(hex) => (hex, 16),
        None => (value, 10),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return MONSTER_DEFAULT_WEIGHT;
    }
    u8::from_str_radix(digits, radix).unwrap_or(MONSTER_DEFAULT_WEIGHT)
}

/// `IOMapOTBM::loadSpawnsMonster(doc)` / `loadSpawnsNpc(doc)`.
/// Creatures live on tiles in the original, so validation consults
/// the map: duplicate spawn centre skips the spawn, and a creature
/// with a missing name, missing `x`/`y`, no tile at its position,
/// or a duplicate on its tile warns and *breaks* the spawn's
/// remaining creatures. The centre tile is created when absent;
/// a creature no covering spawn square reaches gets a new
/// radius-1 spawn on its own tile. The creature `z` attribute is
/// ignored (the floor is the centre's), `spawntime` 0 becomes the
/// default, and a direction outside 0..=3 becomes NORTH.
fn parse_spawns(
    bytes: &[u8],
    map: &mut Map,
    root_name: &str,
    child_name: &str,
    function: &str,
    npc: bool,
) -> Result<Vec<SpawnArea>> {
    let root = parse_xml(bytes)?;
    if root.name != root_name {
        return Err(invalid_root(map, function));
    }
    let kind = if npc { "npc" } else { "monster" };
    let mut areas: Vec<SpawnArea> = Vec::new();
    // Creatures already placed on tiles, for duplicate detection:
    // same-name monsters, or any NPC, on one tile.
    let mut placed: Vec<(Position, String)> = Vec::new();
    for node in root.children_named(child_name) {
        let center = Position::new(
            node.attr_i32("centerx"),
            node.attr_i32("centery"),
            node.attr_i32("centerz"),
        );
        if center.x == 0 || center.y == 0 {
            map.warnings.push(format!(
                "Bad position data on one {kind} spawn, discarding..."
            ));
            continue;
        }
        let radius = node.attr_i32("radius");
        if radius < 1 {
            map.warnings.push(format!(
                "Couldn't read radius of {kind} spawn.. discarding spawn..."
            ));
            continue;
        }
        if areas.iter().any(|area| area.center == center) {
            map.warnings.push(format!(
                "Duplicate {kind} spawn on position {}:{}:{}\n",
                center.x, center.y, center.z
            ));
            continue;
        }
        map.tiles.entry(center).or_default();
        areas.push(SpawnArea {
            center,
            radius,
            creatures: Vec::new(),
            ..Default::default()
        });
        let owner = areas.len() - 1;

        for creature_node in node.children_named(child_name) {
            let name = creature_node.attr("name").unwrap_or_default();
            if name.is_empty() {
                map.warnings.push(format!(
                    "Bad {kind} position data, discarding {kind} at spawn {}:{}:{} due to missing name.",
                    center.x, center.y, center.z
                ));
                break;
            }
            let mut spawn_time = creature_node.attr_i32("spawntime");
            if spawn_time == 0 {
                spawn_time = DEFAULT_SPAWN_TIME;
            }
            let direction = match creature_node.attr("direction") {
                Some(value) => {
                    let dir = crate::parse_pugi_i32(value);
                    // `as_int(-1)` default only matters when the
                    // attribute is absent; a present non-numeric
                    // value parses to 0 (NORTH) either way.
                    if (1..=3).contains(&dir) {
                        Some(dir)
                    } else {
                        None
                    }
                }
                None => None,
            };
            let (Some(x), Some(y)) = (creature_node.attr("x"), creature_node.attr("y")) else {
                map.warnings.push(format!(
                    "Bad {kind} position data, discarding {kind} \"{name}\" at spawn {}:{}:{} due to invalid position.",
                    center.x, center.y, center.z
                ));
                break;
            };
            let position = Position::new(
                center.x + crate::parse_pugi_i32(x),
                center.y + crate::parse_pugi_i32(y),
                center.z,
            );
            if !map.tiles.contains_key(&position) {
                // The monster branch has no trailing period here;
                // the npc branch does.
                let period = if npc { "." } else { "" };
                map.warnings.push(format!(
                    "Discarding {kind} \"{name}\" at {}:{}:{} due to invalid position{period}",
                    position.x, position.y, position.z
                ));
                break;
            }
            let duplicate = placed.iter().any(|(placed_at, placed_name)| {
                *placed_at == position && (npc || placed_name == name)
            });
            if duplicate {
                map.warnings.push(format!(
                    "Duplicate {kind} \"{name}\" at {}:{}:{} was discarded.",
                    position.x, position.y, position.z
                ));
                break;
            }
            placed.push((position, name.to_owned()));
            let creature = SpawnedCreature {
                name: name.to_owned(),
                x: position.x - center.x,
                y: position.y - center.y,
                z: center.z,
                spawn_time,
                direction,
                weight: if npc {
                    None
                } else {
                    Some(parse_weight(creature_node.attr("weight")))
                },
                ..SpawnedCreature::default()
            };
            // No covering spawn square: the original creates a
            // radius-1 spawn on the creature's tile. (The radius
            // expansion in the loader is a dead local — the
            // declared radius is what the spawn keeps.)
            let covered = areas.iter().any(|area| {
                area.center.z == position.z
                    && (position.x - area.center.x).abs() <= area.radius
                    && (position.y - area.center.y).abs() <= area.radius
            });
            if covered {
                areas[owner].creatures.push(creature);
            } else {
                areas.push(SpawnArea {
                    center: position,
                    radius: 1,
                    creatures: vec![SpawnedCreature {
                        x: 0,
                        y: 0,
                        ..creature
                    }],
                    ..Default::default()
                });
            }
        }
    }
    Ok(areas)
}

/// `IOMapOTBM::saveSpawns` / `saveSpawnsNpc`. In the original the
/// creatures live on tiles and each spawn scans its radius square
/// (y, then x), claiming every not-yet-`saved` creature it finds
/// (`Monster::save`/`Npc::save`, reset afterwards): a creature in
/// overlapping squares is written once, under the first covering
/// spawn, with offsets and `z` relative to that spawn's centre,
/// and `direction` omitted when NORTH. Spawn centres iterate a
/// `std::set<Position>` (z, then y, then x), which decides both
/// output order and which overlapping spawn claims a creature.
/// Our creatures are listed per area, so the same creature can
/// appear in several lists; identity is (tile, name) for monsters
/// — the loader discards a second same-name monster on a tile —
/// and the tile alone for NPCs, of which a tile holds one. A
/// creature no square covers (radius shrunk after placement)
/// stays under its own area instead of being dropped as in the
/// original, and a creature already flagged `saved` on entry is
/// skipped, as the original skips it without resetting the flag.
fn serialize_spawns(areas: &[SpawnArea], root_name: &str, child_name: &str, npc: bool) -> String {
    // `std::set<Position>` order: z, then y, then x.
    let mut order: Vec<usize> = (0..areas.len()).collect();
    order.sort_by_key(|&index| {
        let center = areas[index].center;
        (center.z, center.y, center.x)
    });

    // Flatten to (absolute position, owning area, creature) and
    // assign each creature to the first covering spawn square in
    // set order.
    let mut assigned: Vec<Vec<(i32, i32, usize, &SpawnedCreature)>> = vec![Vec::new(); areas.len()];
    let mut sequence = 0usize;
    for &owner in &order {
        let area = &areas[owner];
        for creature in &area.creatures {
            sequence += 1;
            if creature.is_saved() {
                continue;
            }
            let position = Position::new(
                area.center.x + creature.x,
                area.center.y + creature.y,
                creature.z,
            );
            let claim = order
                .iter()
                .copied()
                .find(|&candidate| {
                    let candidate = &areas[candidate];
                    candidate.center.z == position.z
                        && (position.x - candidate.center.x).abs() <= candidate.radius
                        && (position.y - candidate.center.y).abs() <= candidate.radius
                })
                .unwrap_or(owner);
            let centre = areas[claim].center;
            assigned[claim].push((
                position.y - centre.y,
                position.x - centre.x,
                sequence,
                creature,
            ));
        }
    }

    if areas.is_empty() {
        return format!("<?xml version=\"1.0\"?>\n<{root_name} />\n");
    }
    let mut out = format!("<?xml version=\"1.0\"?>\n<{root_name}>\n");
    let mut written: Vec<(Position, &str)> = Vec::new();
    for &index in &order {
        let area = &areas[index];
        // The original's square scan order: y, then x, then the
        // tile's own creature order (our list order).
        assigned[index].sort_by_key(|(dy, dx, sequence, _)| (*dy, *dx, *sequence));
        let mut creatures_out = String::new();
        for (dy, dx, _, creature) in &assigned[index] {
            let position = Position::new(area.center.x + dx, area.center.y + dy, area.center.z);
            let identity = (position, if npc { "" } else { creature.name.as_str() });
            if written.contains(&identity) {
                continue;
            }
            written.push(identity);
            creatures_out.push_str(&format!(
                "\t\t<{child_name} name=\"{}\" x=\"{dx}\" y=\"{dy}\" z=\"{}\" spawntime=\"{}\"",
                escape(&creature.name),
                area.center.z,
                creature.spawn_time
            ));
            // NORTH is the constructor default and is not written.
            if let Some(direction) = creature.direction.filter(|direction| *direction != 0) {
                creatures_out.push_str(&format!(" direction=\"{direction}\""));
            }
            if !npc {
                if let Some(weight) = creature.weight {
                    creatures_out.push_str(&format!(" weight=\"{weight}\""));
                }
            }
            creatures_out.push_str(" />\n");
        }
        if creatures_out.is_empty() {
            out.push_str(&format!(
                "\t<{child_name} centerx=\"{}\" centery=\"{}\" centerz=\"{}\" radius=\"{}\" />\n",
                area.center.x, area.center.y, area.center.z, area.radius
            ));
        } else {
            out.push_str(&format!(
                "\t<{child_name} centerx=\"{}\" centery=\"{}\" centerz=\"{}\" radius=\"{}\">\n",
                area.center.x, area.center.y, area.center.z, area.radius
            ));
            out.push_str(&creatures_out);
            out.push_str(&format!("\t</{child_name}>\n"));
        }
    }
    out.push_str(&format!("</{root_name}>\n"));
    out
}

pub fn parse_monster_spawns(bytes: &[u8], map: &mut Map) -> Result<()> {
    map.monster_spawns = parse_spawns(
        bytes,
        map,
        "monsters",
        "monster",
        "loadSpawnsMonster",
        false,
    )?;
    Ok(())
}

pub fn parse_npc_spawns(bytes: &[u8], map: &mut Map) -> Result<()> {
    map.npc_spawns = parse_spawns(bytes, map, "npcs", "npc", "loadSpawnsNpc", true)?;
    Ok(())
}

pub fn serialize_monster_spawns(map: &Map) -> String {
    serialize_spawns(&map.monster_spawns, "monsters", "monster", false)
}

pub fn serialize_npc_spawns(map: &Map) -> String {
    serialize_spawns(&map.npc_spawns, "npcs", "npc", true)
}

/// The original joins the map directory and the header file name
/// verbatim (subdirectories allowed); an empty/absent name joins
/// to the directory itself, which then fails to load.
fn external_path(dir: &Path, file: &Option<Vec<u8>>) -> PathBuf {
    let name = file
        .as_ref()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default();
    dir.join(name.trim_start_matches('/'))
}

/// The auxiliary-file tail of `IOMapOTBM::loadMap(map, filename)`:
/// houses, zones, monster spawns, NPC spawns are attempted in
/// that order; each failure warns `Failed to load …` and replaces
/// the header file name with `<stem>-house.xml` and friends, even
/// when the header named a custom file or nothing at all.
pub fn load_external_files(map: &mut Map, map_path: &Path) {
    let dir = map_path.parent().unwrap_or_else(|| Path::new(""));
    let stem = map_path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    type ParseFn = fn(&[u8], &mut Map) -> Result<()>;
    type FileOfFn = fn(&mut Map) -> &mut Option<Vec<u8>>;
    let jobs: [(&str, &str, ParseFn, FileOfFn); 4] = [
        ("houses", "house", parse_houses, |map| &mut map.house_file),
        ("zones", "zones", parse_zones, |map| &mut map.zone_file),
        ("monsters spawns", "monster", parse_monster_spawns, |map| {
            &mut map.spawn_monster_file
        }),
        ("npcs spawns", "npc", parse_npc_spawns, |map| {
            &mut map.spawn_npc_file
        }),
    ];
    for (label, suffix, parse, file_of) in jobs {
        let path = external_path(dir, file_of(map));
        let loaded = std::fs::read(&path)
            .map_err(Error::Io)
            .and_then(|bytes| parse(&bytes, map));
        if loaded.is_err() {
            map.warnings.push(format!("Failed to load {label}."));
            *file_of(map) = Some(format!("{stem}-{suffix}.xml").into_bytes());
        }
    }
}

/// `saveXmlFileIfChanged`: unchanged content (ignoring line
/// endings) is not rewritten; a missing file whose `~` backup
/// already matches is restored by renaming the backup back. This
/// interacts with the editor backup protocol so unchanged XML
/// produces no dated backup and keeps its mtime.
fn save_xml_if_changed(path: &Path, contents: &str) -> Result<()> {
    fn matches(path: &Path, contents: &str) -> bool {
        let Ok(existing) = std::fs::read(path) else {
            return false;
        };
        let normalize = |bytes: &[u8]| -> Vec<u8> {
            bytes
                .iter()
                .copied()
                .filter(|byte| *byte != b'\r')
                .collect()
        };
        normalize(&existing) == normalize(contents.as_bytes())
    }
    if matches(path, contents) {
        return Ok(());
    }
    let backup = PathBuf::from(format!("{}~", path.display()));
    if !path.exists() && matches(&backup, contents) {
        std::fs::rename(&backup, path)?;
        return Ok(());
    }
    std::fs::write(path, contents)?;
    Ok(())
}

pub fn save_external_files(map: &Map, dir: &Path) -> Result<()> {
    save_external_files_with(map, dir, None)
}

/// [`save_external_files`] with the classification `House::size()`
/// needs for the houses XML `size` attribute. The original order
/// is monsters, houses, zones, NPCs, and every file is attempted
/// even when an earlier one fails (the failures themselves are
/// ignored by `saveMap`; the first is reported here so callers
/// can surface it).
pub fn save_external_files_with(
    map: &Map,
    dir: &Path,
    classification: Option<&HouseItemClassification>,
) -> Result<()> {
    // An absent/empty header name joins to the directory in the
    // original; writing there fails and is ignored, so those
    // jobs are skipped outright.
    let named = |file: &Option<Vec<u8>>| file.as_ref().is_some_and(|name| !name.is_empty());
    let jobs: [(bool, PathBuf, String); 4] = [
        (
            named(&map.spawn_monster_file),
            external_path(dir, &map.spawn_monster_file),
            serialize_monster_spawns(map),
        ),
        (
            named(&map.house_file),
            external_path(dir, &map.house_file),
            serialize_houses_with(map, classification),
        ),
        (
            named(&map.zone_file),
            external_path(dir, &map.zone_file),
            serialize_zones(map),
        ),
        (
            named(&map.spawn_npc_file),
            external_path(dir, &map.spawn_npc_file),
            serialize_npc_spawns(map),
        ),
    ];
    let mut first_error = None;
    for (is_named, path, contents) in jobs {
        if !is_named {
            continue;
        }
        if let Err(error) = save_xml_if_changed(&path, &contents) {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::{House, Tile};

    fn seed_house(map: &mut Map, id: u32) {
        map.add_house(House {
            id,
            ..House::default()
        });
    }

    fn seed_tile(map: &mut Map, x: i32, y: i32, z: i32) {
        map.tiles.insert(Position::new(x, y, z), Tile::default());
    }

    #[test]
    fn external_xml_roundtrip() {
        let mut map = Map::default();
        seed_house(&mut map, 1);
        seed_tile(&mut map, 5854, 5298, 5);
        seed_tile(&mut map, 101, 100, 7);
        parse_houses(
            br#"<?xml version="1.0"?>
            <houses>
                <house name="NPC &amp; Co" houseid="1" entryx="19977" entryy="19988" entryz="7" rent="0" townid="3" size="17" clientid="0" beds="0" />
            </houses>"#,
            &mut map,
        )
        .unwrap();
        parse_zones(
            br#"<zones><zone name="pvp" zoneid="5" /></zones>"#,
            &mut map,
        )
        .unwrap();
        parse_npc_spawns(
            br#"<npcs><npc centerx="5854" centery="5300" centerz="5" radius="6">
                <npc name="Canary" x="0" y="-2" z="5" spawntime="60" />
            </npc></npcs>"#,
            &mut map,
        )
        .unwrap();
        parse_monster_spawns(
            br#"<monsters><monster centerx="100" centery="100" centerz="7" radius="2">
                <monster name="Rat" x="1" y="0" z="7" spawntime="60" direction="2" weight="10" />
            </monster></monsters>"#,
            &mut map,
        )
        .unwrap();

        let mut reloaded = Map::default();
        seed_house(&mut reloaded, 1);
        seed_tile(&mut reloaded, 5854, 5298, 5);
        seed_tile(&mut reloaded, 101, 100, 7);
        parse_houses(serialize_houses(&map).as_bytes(), &mut reloaded).unwrap();
        parse_zones(serialize_zones(&map).as_bytes(), &mut reloaded).unwrap();
        parse_npc_spawns(serialize_npc_spawns(&map).as_bytes(), &mut reloaded).unwrap();
        parse_monster_spawns(serialize_monster_spawns(&map).as_bytes(), &mut reloaded).unwrap();

        // The input size="17" is not read back: saveHouses writes
        // House::size() recomputed from the tiles (none here).
        assert!(serialize_houses(&map).contains("size=\"0\""));
        assert_eq!(map.houses, reloaded.houses);
        assert_eq!(map.zones, reloaded.zones);
        assert_eq!(map.npc_spawns, reloaded.npc_spawns);
        assert_eq!(map.monster_spawns, reloaded.monster_spawns);
        assert_eq!(map.houses[0].name, "NPC & Co");
        assert!(map.warnings.is_empty(), "{:?}", map.warnings);
    }

    #[test]
    fn load_houses_original_quirks() {
        let mut map = Map::default();
        seed_house(&mut map, 1);
        seed_house(&mut map, 2);
        seed_house(&mut map, 3);
        map.houses[0].rent = 500;
        map.houses[0].client_id = 9;
        // House 9 does not exist (warned + skipped, not created);
        // house 1 keeps rent/clientid (absent attributes) and its
        // exit (entryz=0); house 2 has no townid and is removed
        // with its tiles; house 3 gets the default name.
        map.tiles.insert(
            Position::new(50, 50, 7),
            Tile {
                house_id: Some(2),
                ..Tile::default()
            },
        );
        parse_houses(
            br#"<houses>
                <house name="Ghost" houseid="9" townid="1" />
                <house name="Kept" houseid="1" entryx="10" entryy="10" entryz="0" townid="4" beds="2" />
                <house name="NoTown" houseid="2" rent="10" />
                <house houseid="3" townid="1" />
                <house name="NoId" townid="1" />
            </houses>"#,
            &mut map,
        )
        .unwrap();
        let ids: Vec<u32> = map.houses.iter().map(|house| house.id).collect();
        assert_eq!(ids, [1, 3]);
        assert_eq!(map.houses[0].rent, 500);
        assert_eq!(map.houses[0].client_id, 9);
        assert_eq!(map.houses[0].beds, 2);
        assert_eq!(map.houses[0].exit, Position::new(0, 0, 0));
        assert_eq!(map.houses[1].name, "House #3");
        assert_eq!(
            map.tiles[&Position::new(50, 50, 7)].house_id,
            None,
            "removed house cleans its tiles"
        );
        assert_eq!(
            map.warnings,
            [
                "IOMapOTBM::loadHouses: Could not load house #9",
                "House 2 has no town! House was removed.",
                "IOMapOTBM::loadHouses: Could not load house, missing 'houseid' attribute.",
            ]
        );
        // Root name is case-sensitive.
        let mut map = Map::default();
        assert!(parse_houses(b"<Houses />", &mut map).is_err());
        assert_eq!(map.warnings, ["IOMapOTBM::loadHouses: Invalid rootheader."]);
    }

    #[test]
    fn load_spawns_original_quirks() {
        let mut map = Map::default();
        for x in 98..=110 {
            for y in 98..=110 {
                seed_tile(&mut map, x, y, 7);
            }
        }
        // Duplicate centre skipped; spawntime 0 -> 60; direction 7
        // -> NORTH; hex weight; creature z ignored; the Orc is
        // outside the radius and gets a radius-1 spawn; the
        // duplicate Rat breaks the spawn (the Snake after it is
        // discarded too).
        parse_monster_spawns(
            br#"<monsters>
                <monster centerx="100" centery="100" centerz="7" radius="2">
                    <monster name="Rat" x="1" y="0" z="3" spawntime="0" direction="7" weight="0x10" />
                    <monster name="Orc" x="9" y="0" z="7" spawntime="30" />
                    <monster name="Rat" x="1" y="0" z="7" spawntime="30" />
                    <monster name="Snake" x="0" y="1" z="7" spawntime="30" />
                </monster>
                <monster centerx="100" centery="100" centerz="7" radius="5">
                    <monster name="Troll" x="0" y="0" z="7" spawntime="30" />
                </monster>
                <monster centerx="0" centery="100" centerz="7" radius="5" />
                <monster centerx="105" centery="105" centerz="7" radius="0" />
            </monsters>"#,
            &mut map,
        )
        .unwrap();
        assert_eq!(map.monster_spawns.len(), 2);
        let rat = &map.monster_spawns[0].creatures[0];
        assert_eq!(rat.spawn_time, 60);
        assert_eq!(rat.direction, None);
        assert_eq!(rat.weight, Some(16));
        assert_eq!(rat.z, 7);
        assert_eq!(map.monster_spawns[1].center, Position::new(109, 100, 7));
        assert_eq!(map.monster_spawns[1].radius, 1);
        assert_eq!(map.monster_spawns[1].creatures[0].name, "Orc");
        assert!(
            !format!("{:?}", map.monster_spawns).contains("Snake"),
            "break discards the rest of the spawn"
        );
        assert_eq!(
            map.warnings,
            [
                "Duplicate monster \"Rat\" at 101:100:7 was discarded.",
                "Duplicate monster spawn on position 100:100:7\n",
                "Bad position data on one monster spawn, discarding...",
                "Couldn't read radius of monster spawn.. discarding spawn...",
            ]
        );

        // Missing x/y and a tile-less position break with the
        // original wording; weight defaults when invalid.
        let mut map = Map::default();
        seed_tile(&mut map, 100, 100, 7);
        parse_monster_spawns(
            br#"<monsters><monster centerx="100" centery="100" centerz="7" radius="2">
                <monster name="Rat" x="0" y="0" spawntime="10" weight="999" />
                <monster name="Orc" x="5" y="5" spawntime="10" />
                <monster name="Snake" x="0" y="0" spawntime="10" />
            </monster></monsters>"#,
            &mut map,
        )
        .unwrap();
        assert_eq!(map.monster_spawns[0].creatures.len(), 1);
        assert_eq!(map.monster_spawns[0].creatures[0].weight, Some(100));
        assert_eq!(
            map.warnings,
            ["Discarding monster \"Orc\" at 105:105:7 due to invalid position"]
        );
    }

    #[test]
    fn serialize_spawns_claims_overlapping_creatures_once() {
        let creature = |name: &str, x: i32, y: i32| SpawnedCreature {
            name: name.to_owned(),
            x,
            y,
            z: 7,
            spawn_time: 60,
            ..SpawnedCreature::default()
        };
        let mut map = Map::default();
        // Two overlapping monster spawns; the Rat at (102,100) is
        // listed under both (the second list is the same tile
        // creature seen from the other spawn) and must be written
        // once, under the first covering spawn in set order
        // (z, y, x), in square-scan (y, then x) order with NORTH
        // direction omitted.
        let mut rat = creature("Rat", 2, 0);
        rat.direction = Some(0);
        rat.weight = Some(100);
        let mut duplicate_rat = creature("Rat", -1, 0);
        duplicate_rat.weight = Some(100);
        let mut saved = creature("Cave Rat", 0, 1);
        saved.save();
        map.monster_spawns = vec![
            SpawnArea {
                center: Position::new(103, 100, 7),
                radius: 3,
                creatures: vec![duplicate_rat, creature("Spider", 2, 2)],
                ..Default::default()
            },
            SpawnArea {
                center: Position::new(100, 100, 7),
                radius: 3,
                creatures: vec![rat, creature("Snake", -1, -2), saved],
                ..Default::default()
            },
        ];
        let xml = serialize_monster_spawns(&map);
        // Set order puts the (100,100) centre first even though it
        // is listed second.
        assert!(
            xml.find("centerx=\"100\"").unwrap() < xml.find("centerx=\"103\"").unwrap(),
            "{xml}"
        );
        assert_eq!(xml.matches("name=\"Rat\"").count(), 1, "{xml}");
        assert!(
            !xml.contains("Cave Rat"),
            "pre-saved creature skipped: {xml}"
        );
        assert!(!xml.contains("direction"), "NORTH omitted: {xml}");
        // Scan order inside the first spawn: Snake (y=-2) before
        // Rat (y=0), although the list has Rat first.
        assert!(
            xml.find("Snake").unwrap() < xml.find("Rat").unwrap(),
            "{xml}"
        );
        // The Spider is only covered by the second spawn and is
        // written under it with its own offsets.
        let second = xml.split("centerx=\"103\"").nth(1).unwrap();
        assert!(
            second.contains("name=\"Spider\" x=\"2\" y=\"2\" z=\"7\""),
            "{xml}"
        );

        // NPC identity is the tile alone: two names on one tile
        // collapse to the first, and NPC weight is never written.
        let mut npc = creature("Cipfried", 1, 0);
        npc.weight = Some(50);
        map.npc_spawns = vec![SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 2,
            creatures: vec![npc, creature("Other", 1, 0)],
            ..Default::default()
        }];
        let xml = serialize_npc_spawns(&map);
        assert!(xml.contains("Cipfried") && !xml.contains("Other"), "{xml}");
        assert!(!xml.contains("weight"), "{xml}");
    }

    #[test]
    fn save_xml_if_changed_and_empty_roots() {
        let dir = std::env::temp_dir().join(format!("rme-external-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("houses.xml");
        // CRLF variant counts as unchanged: the file is untouched.
        std::fs::write(&path, "<houses />\r\n").unwrap();
        save_xml_if_changed(&path, "<houses />\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "<houses />\r\n");
        // Missing file with a matching ~ backup: renamed back.
        std::fs::remove_file(&path).unwrap();
        std::fs::write(dir.join("houses.xml~"), "<houses />\n").unwrap();
        save_xml_if_changed(&path, "<houses />\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "<houses />\n");
        assert!(!dir.join("houses.xml~").exists());
        std::fs::remove_dir_all(&dir).unwrap();

        let map = Map::default();
        assert_eq!(
            serialize_houses(&map),
            "<?xml version=\"1.0\"?>\n<houses />\n"
        );
        assert_eq!(
            serialize_monster_spawns(&map),
            "<?xml version=\"1.0\"?>\n<monsters />\n"
        );
    }
}
