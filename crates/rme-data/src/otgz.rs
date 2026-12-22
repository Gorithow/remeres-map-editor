//! OTGZ archives: the original editor's single-file map container.
//!
//! Mirrors the `OTGZ_SUPPORT` paths in `IOMapOTBM::loadMap` / `saveMap` /
//! `getVersionInfo` (compiled out in this fork, `OTGZ_SUPPORT 0`, but the
//! format is what other RME builds read and write): a gzip-compressed tar
//! (libarchive `pax_restricted` on write, any filter/format on read) with
//! entries, in save order,
//!
//! - `world/monsters.xml` — monster spawns,
//! - `world/houses.xml` — houses,
//! - `world/npcs.xml` — NPC spawns,
//! - `world/map.otbm` — the map, always with the `OTBM` identifier.
//!
//! Zones are notably *not* part of the archive in the original; saving
//! to OTGZ drops the zone registry (zone ids on tiles survive in the
//! OTBM). Unknown entries are ignored on load, a missing or invalid
//! `world/map.otbm` is an error, and unparseable XML entries are
//! warnings, exactly like the original. Duplicate entries: the last one
//! wins (the original reloads the map per duplicate, which no sane
//! archive relies on).
//!
//! The tar layer is implemented here rather than pulled in as a crate:
//! reading covers ustar prefixes, pax extended headers (`path`/`size`
//! overrides) and GNU long names, with header checksums verified;
//! writing emits plain ustar headers (what `pax_restricted` produces
//! for these short ASCII names) with mode 0644 and zero mtime/uid/gid,
//! so archives are byte-deterministic for a given map.

use std::io::Read;
use std::path::Path;

use rme_core::{HouseItemClassification, Map};

use crate::external;
use crate::{Error, Result};

pub const MONSTERS_ENTRY: &str = "world/monsters.xml";
pub const HOUSES_ENTRY: &str = "world/houses.xml";
pub const NPCS_ENTRY: &str = "world/npcs.xml";
pub const MAP_ENTRY: &str = "world/map.otbm";

/// Decompressed-size ceiling. The original streams through libarchive
/// with no cap; we hold the archive in memory, so refuse absurd inputs
/// instead of exhausting RAM on a corrupt or hostile file.
const MAX_DECOMPRESSED: u64 = 1 << 30;

pub fn is_otgz_path(path: &Path) -> bool {
    // `identifier.GetExt() == "otgz"` in the original: the
    // extension check is case-sensitive, so `map.OTGZ` is plain
    // OTBM plus external XML.
    path.extension().is_some_and(|ext| ext == "otgz")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtgzEntry {
    pub name: String,
    pub size: usize,
}

/// Lists the regular-file entries of an OTGZ archive in archive order.
pub fn otgz_entries(bytes: &[u8]) -> Result<Vec<OtgzEntry>> {
    Ok(read_tar(&decompress(bytes)?)?
        .into_iter()
        .map(|(name, data)| OtgzEntry {
            name,
            size: data.len(),
        })
        .collect())
}

/// The raw `world/map.otbm` payload, identifier included.
pub fn extract_otbm(bytes: &[u8]) -> Result<Vec<u8>> {
    read_tar(&decompress(bytes)?)?
        .into_iter()
        .rev()
        .find(|(name, _)| name == MAP_ENTRY)
        .map(|(_, data)| data)
        .ok_or_else(|| Error::Message("OTBM file not found inside archive".into()))
}

/// `IOMapOTBM::getVersionInfo` for OTGZ: the raw OTBM version value
/// from the archived map's root node, after validating the prefix the
/// way the original does (identifier `OTBM` or wildcard, then the root
/// node start byte).
pub fn otgz_otbm_version(bytes: &[u8]) -> Result<u32> {
    let otbm = extract_otbm(bytes)?;
    let valid_prefix = otbm.len() >= 5
        && (otbm[..4] == *b"OTBM" || otbm[..4] == [0, 0, 0, 0])
        && otbm[4] == rme_otbm::NODE_START;
    if !valid_prefix {
        return Err(Error::Message(
            "could not read OTBM file header inside archive".into(),
        ));
    }
    // The original probes only the first 8096 bytes and reads
    // just the root version (`getVersionInfo`).
    Map::otbm_version_info(&otbm[..otbm.len().min(8096)])
        .ok_or_else(|| Error::Message("could not read OTBM version inside archive".into()))
}

/// Loads a map plus its houses/monster/NPC spawn XML from an archive.
pub fn load_otgz(bytes: &[u8]) -> Result<Map> {
    load_otgz_with(bytes, None, None)
}

/// [`load_otgz`] with item-database classification for the
/// archived OTBM (the original's classified load) and the
/// answer to its unsupported-version prompt.
pub fn load_otgz_with(
    bytes: &[u8],
    classification: Option<&rme_core::OtbmItemClassification>,
    allow_unsupported_version: Option<bool>,
) -> Result<Map> {
    let entries = read_tar(&decompress(bytes)?)?;
    let find = |wanted: &str| {
        entries
            .iter()
            .rev()
            .find(|(name, _)| name == wanted)
            .map(|(_, data)| data.as_slice())
    };
    let otbm = find(MAP_ENTRY)
        .ok_or_else(|| Error::Message("OTBM file not found inside archive".into()))?;
    let valid_prefix = otbm.len() >= 5
        && (otbm[..4] == *b"OTBM" || otbm[..4] == [0, 0, 0, 0])
        && otbm[4] == rme_otbm::NODE_START;
    if !valid_prefix {
        return Err(Error::Message(
            "could not read OTBM file header inside archive".into(),
        ));
    }
    let mut map = Map::load_bytes_with(
        otbm,
        &rme_core::LoadOptions {
            classification: classification.cloned(),
            allow_unsupported_version,
            ..Default::default()
        },
    )
    .map_err(|error| Error::Message(format!("could not load OTBM file inside archive: {error}")))?;
    // Same order and warning-only failure as the original.
    if let Some(houses) = find(HOUSES_ENTRY) {
        if external::parse_houses(houses, &mut map).is_err() {
            map.warnings.push("Failed to load houses.".into());
        }
    }
    if let Some(monsters) = find(MONSTERS_ENTRY) {
        if external::parse_monster_spawns(monsters, &mut map).is_err() {
            map.warnings.push("Failed to load monsters spawns.".into());
        }
    }
    if let Some(npcs) = find(NPCS_ENTRY) {
        if external::parse_npc_spawns(npcs, &mut map).is_err() {
            map.warnings.push("Failed to load npcs spawns.".into());
        }
    }
    Ok(map)
}

/// Serializes a map to an OTGZ archive in the original's entry order.
/// The archived OTBM always carries the `OTBM` identifier, whatever
/// identifier (or wildcard) the map was loaded with.
pub fn save_otgz(map: &Map) -> Result<Vec<u8>> {
    save_otgz_with(map, None)
}

/// [`save_otgz`] with the classification `House::size()` needs for
/// the archived houses XML `size` attribute.
pub fn save_otgz_with(
    map: &Map,
    classification: Option<&HouseItemClassification>,
) -> Result<Vec<u8>> {
    save_otgz_with_classification(map, classification, None)
}

/// [`save_otgz_with`] plus item classification: the archived OTBM
/// is the canonical save (identifier always `OTBM` in OTGZ).
pub fn save_otgz_with_classification(
    map: &Map,
    classification: Option<&HouseItemClassification>,
    otbm_classification: Option<&rme_core::OtbmItemClassification>,
) -> Result<Vec<u8>> {
    let saved = match otbm_classification {
        Some(class) => map.save_bytes_with(&rme_core::SaveOptions {
            classification: Some(class.clone()),
            save_with_otb_magic_number: true,
        }),
        None => map.save_bytes(),
    };
    let mut otbm = Vec::with_capacity(saved.len());
    otbm.extend_from_slice(b"OTBM");
    otbm.extend_from_slice(&saved[4..]);
    let entries: [(&str, Vec<u8>); 4] = [
        (
            MONSTERS_ENTRY,
            external::serialize_monster_spawns(map).into_bytes(),
        ),
        (
            HOUSES_ENTRY,
            external::serialize_houses_with(map, classification).into_bytes(),
        ),
        (NPCS_ENTRY, external::serialize_npc_spawns(map).into_bytes()),
        (MAP_ENTRY, otbm),
    ];
    let tar = write_tar(&entries);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    use std::io::Write;
    encoder.write_all(&tar)?;
    Ok(encoder.finish()?)
}

fn decompress(bytes: &[u8]) -> Result<Vec<u8>> {
    // libarchive is told to support every filter/format; in practice
    // OTGZ is gzip, and a plain tar is the only other thing worth
    // accepting rather than erroring on.
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = flate2::read::GzDecoder::new(bytes);
        let mut out = Vec::new();
        decoder
            .by_ref()
            .take(MAX_DECOMPRESSED + 1)
            .read_to_end(&mut out)
            .map_err(|error| Error::Message(format!("cannot decompress OTGZ archive: {error}")))?;
        if out.len() as u64 > MAX_DECOMPRESSED {
            return Err(Error::Message(
                "OTGZ archive decompresses to more than 1 GiB".into(),
            ));
        }
        Ok(out)
    } else {
        Ok(bytes.to_vec())
    }
}

// ---------------------------------------------------------------------------
// Tar reading

fn read_tar(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut entries = Vec::new();
    let mut offset = 0usize;
    let mut pax_path: Option<String> = None;
    let mut pax_size: Option<u64> = None;
    let mut gnu_long_name: Option<String> = None;
    while offset + 512 <= bytes.len() {
        let header = &bytes[offset..offset + 512];
        if header.iter().all(|&byte| byte == 0) {
            break; // end-of-archive marker (two zero blocks; one is enough)
        }
        verify_checksum(header)?;
        let size = match pax_size.take() {
            Some(size) => size,
            None => parse_number(&header[124..136])?,
        };
        let size = usize::try_from(size)
            .map_err(|_| Error::Message("tar entry size does not fit in memory".into()))?;
        let data_start = offset + 512;
        let data_end = data_start
            .checked_add(size)
            .filter(|&end| end <= bytes.len())
            .ok_or_else(|| Error::Message("tar entry data is truncated".into()))?;
        let data = &bytes[data_start..data_end];
        let typeflag = header[156];
        match typeflag {
            b'x' => {
                // pax extended header for the next entry.
                let (path, size) = parse_pax(data);
                if path.is_some() {
                    pax_path = path;
                }
                if size.is_some() {
                    pax_size = size;
                }
            }
            b'g' => {} // global pax header: nothing we honour
            b'L' => {
                gnu_long_name = Some(c_string(data));
            }
            b'0' | 0 => {
                let name = pax_path
                    .take()
                    .or_else(|| gnu_long_name.take())
                    .unwrap_or_else(|| header_name(header));
                entries.push((name, data.to_vec()));
            }
            _ => {
                // Directories, links, devices…: skipped, and any pending
                // pax/long-name overrides belong to this entry only.
                pax_path = None;
                gnu_long_name = None;
            }
        }
        offset = data_start + size.div_ceil(512) * 512;
    }
    Ok(entries)
}

fn header_name(header: &[u8]) -> String {
    let name = c_string(&header[0..100]);
    // ustar prefix (only meaningful with the ustar magic).
    if &header[257..262] == b"ustar" {
        let prefix = c_string(&header[345..500]);
        if !prefix.is_empty() {
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn c_string(field: &[u8]) -> String {
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// Tar numeric field: octal ASCII, or GNU base-256 when the high bit of
/// the first byte is set.
fn parse_number(field: &[u8]) -> Result<u64> {
    if field.first().is_some_and(|byte| byte & 0x80 != 0) {
        let mut value: u64 = u64::from(field[0] & 0x7f);
        for &byte in &field[1..] {
            value = value
                .checked_shl(8)
                .and_then(|value| value.checked_add(u64::from(byte)))
                .ok_or_else(|| Error::Message("tar numeric field overflows".into()))?;
        }
        return Ok(value);
    }
    let text = c_string(field);
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8)
        .map_err(|_| Error::Message(format!("invalid tar numeric field: {text:?}")))
}

fn verify_checksum(header: &[u8]) -> Result<()> {
    let stored = parse_number(&header[148..156])?;
    let unsigned: u64 = header
        .iter()
        .enumerate()
        .map(|(index, &byte)| {
            if (148..156).contains(&index) {
                u64::from(b' ')
            } else {
                u64::from(byte)
            }
        })
        .sum();
    // Some old tars sum signed bytes.
    let signed: i64 = header
        .iter()
        .enumerate()
        .map(|(index, &byte)| {
            if (148..156).contains(&index) {
                i64::from(b' ')
            } else {
                i64::from(byte as i8)
            }
        })
        .sum();
    if stored == unsigned || i64::try_from(stored).is_ok_and(|stored| stored == signed) {
        Ok(())
    } else {
        Err(Error::Message("tar header checksum mismatch".into()))
    }
}

/// pax records: `"<len> <key>=<value>\n"` repeated.
fn parse_pax(data: &[u8]) -> (Option<String>, Option<u64>) {
    let mut path = None;
    let mut size = None;
    let mut rest = data;
    while !rest.is_empty() {
        let Some(space) = rest.iter().position(|&byte| byte == b' ') else {
            break;
        };
        let Ok(length) = std::str::from_utf8(&rest[..space])
            .unwrap_or_default()
            .parse::<usize>()
        else {
            break;
        };
        if length <= space + 1 || length > rest.len() {
            break;
        }
        let record = &rest[space + 1..length];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(equal) = record.iter().position(|&byte| byte == b'=') {
            let (key, value) = (&record[..equal], &record[equal + 1..]);
            match key {
                b"path" => path = Some(String::from_utf8_lossy(value).into_owned()),
                b"size" => {
                    size = std::str::from_utf8(value)
                        .ok()
                        .and_then(|value| value.parse().ok());
                }
                _ => {}
            }
        }
        rest = &rest[length..];
    }
    (path, size)
}

// ---------------------------------------------------------------------------
// Tar writing (ustar, mode 0644, zero mtime/uid/gid — deterministic)

fn write_tar(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in entries {
        debug_assert!(name.len() <= 100);
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        write_octal(&mut header[100..108], 0o644);
        write_octal(&mut header[108..116], 0);
        write_octal(&mut header[116..124], 0);
        write_octal(&mut header[124..136], data.len() as u64);
        write_octal(&mut header[136..148], 0);
        header[148..156].fill(b' ');
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        write_octal(&mut header[329..337], 0);
        write_octal(&mut header[337..345], 0);
        let checksum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
        let text = format!("{checksum:06o}\0 ");
        header[148..156].copy_from_slice(text.as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        let padding = (512 - data.len() % 512) % 512;
        out.resize(out.len() + padding, 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

fn write_octal(field: &mut [u8], value: u64) {
    let text = format!("{:0width$o}\0", value, width = field.len() - 1);
    field.copy_from_slice(text.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::{House, Position, SpawnArea, SpawnedCreature, Tile, Zone};

    fn sample_map() -> Map {
        let mut map = Map {
            identifier: rme_otbm::WILDCARD_IDENTIFIER,
            house_file: Some(b"map-house.xml".to_vec()),
            spawn_monster_file: Some(b"map-monster.xml".to_vec()),
            spawn_npc_file: Some(b"map-npc.xml".to_vec()),
            ..Map::default()
        };
        // A house tile, so the house exists before houses.xml
        // enriches it (the original loader creates no houses).
        let tile = Tile {
            ground: Some(rme_core::Item::new(4526)),
            house_id: Some(1),
            ..Tile::default()
        };
        map.tiles.insert(Position::new(100, 100, 7), tile);
        map.houses.push(House {
            id: 1,
            name: "Villa".into(),
            exit: Position::new(99, 100, 7),
            rent: 500,
            town_id: 1,
            ..House::default()
        });
        let creature = |name: &str| SpawnedCreature {
            name: name.into(),
            // Creature z is absolute; the spawn writer emits the
            // spawn centre's z, as in the original.
            z: 7,
            spawn_time: 60,
            ..SpawnedCreature::default()
        };
        map.monster_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 2,
            creatures: vec![SpawnedCreature {
                weight: Some(100),
                ..creature("Rat")
            }],
            ..Default::default()
        });
        map.npc_spawns.push(SpawnArea {
            center: Position::new(101, 100, 7),
            radius: 1,
            creatures: vec![creature("Cipfried")],
            ..Default::default()
        });
        map.zones.push(Zone {
            id: 3,
            name: "arena".into(),
        });
        map
    }

    #[test]
    fn otgz_roundtrip_preserves_map_except_zones() {
        let map = sample_map();
        let archive = save_otgz(&map).unwrap();
        assert!(archive.starts_with(&[0x1f, 0x8b]), "gzip magic");

        let entries = otgz_entries(&archive).unwrap();
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(
            names,
            [MONSTERS_ENTRY, HOUSES_ENTRY, NPCS_ENTRY, MAP_ENTRY],
            "original save order"
        );

        let loaded = load_otgz(&archive).unwrap();
        assert_eq!(loaded.identifier, *b"OTBM", "identifier forced on save");
        assert!(loaded.zones.is_empty(), "zones are not archived");
        let mut expected = map.clone();
        expected.identifier = *b"OTBM";
        expected.zones.clear();
        assert!(loaded.semantic_eq(&expected), "{loaded:?} vs {expected:?}");
        assert_eq!(otgz_otbm_version(&archive).unwrap(), map.otbm_version);
        assert_eq!(&extract_otbm(&archive).unwrap()[..4], b"OTBM");

        // Deterministic: same map, same archive bytes.
        assert_eq!(save_otgz(&map).unwrap(), archive);
    }

    #[test]
    fn otgz_load_tolerates_unknown_and_bad_xml_entries() {
        let map = sample_map();
        let otbm = map.save_bytes();
        // Hand-built archive: unknown entry, broken houses XML, no
        // monsters/npcs entries, plain (uncompressed) tar.
        let tar = write_tar(&[
            ("readme.txt", b"hello".to_vec()),
            (HOUSES_ENTRY, b"<houses><house".to_vec()),
            (MAP_ENTRY, otbm),
        ]);
        let loaded = load_otgz(&tar).unwrap();
        assert_eq!(loaded.tile_count(), 1);
        // The house tile's house survives the broken houses XML,
        // still unnamed.
        assert_eq!(loaded.houses.len(), 1);
        assert_eq!(loaded.houses[0].name, "");
        assert!(loaded.monster_spawns.is_empty());
        assert!(
            loaded.warnings.iter().any(|w| w.contains("houses")),
            "{:?}",
            loaded.warnings
        );
    }

    #[test]
    fn otgz_load_rejects_missing_or_invalid_map() {
        let no_map = write_tar(&[(HOUSES_ENTRY, b"<houses/>".to_vec())]);
        assert!(load_otgz(&no_map).is_err());
        let bad_map = write_tar(&[(MAP_ENTRY, b"NOPE....".to_vec())]);
        assert!(load_otgz(&bad_map).is_err());
        assert!(load_otgz(b"not an archive at all").is_err());
        assert!(load_otgz(&[0x1f, 0x8b, 1, 2, 3]).is_err());
    }

    #[test]
    fn tar_reader_handles_pax_and_gnu_long_names() {
        // pax header renaming the next entry to world/map.otbm, with a
        // size override; then a GNU long-name entry.
        let payload = b"data".to_vec();
        let record = |key: &str, value: &str| {
            let body = format!(" {key}={value}\n");
            let mut length = body.len() + 1;
            while length.to_string().len() + body.len() != length {
                length = length.to_string().len() + body.len();
            }
            format!("{length}{body}").into_bytes()
        };
        let mut pax = record("path", MAP_ENTRY);
        pax.extend(record("size", "4"));
        let long_name = format!("{}/{}", "a".repeat(60), "b".repeat(60));
        let tar = write_tar(&[
            ("pax", pax.clone()),
            ("short", payload.clone()),
            ("././@LongLink", {
                let mut name = long_name.clone().into_bytes();
                name.push(0);
                name
            }),
            ("short2", payload),
        ]);
        // write_tar marks every entry regular; patch typeflags of the
        // pax (first) and long-link (third) headers and fix checksums.
        let mut tar = tar;
        let first_data_blocks = pax.len().div_ceil(512);
        let third_header = 512 + first_data_blocks * 512 + 512 + 512;
        for (offset, flag) in [(0usize, b'x'), (third_header, b'L')] {
            tar[offset + 156] = flag;
            tar[offset + 148..offset + 156].fill(b' ');
            let checksum: u32 = tar[offset..offset + 512]
                .iter()
                .map(|&byte| u32::from(byte))
                .sum();
            let text = format!("{checksum:06o}\0 ");
            tar[offset + 148..offset + 156].copy_from_slice(text.as_bytes());
        }
        let entries = read_tar(&tar).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, MAP_ENTRY);
        assert_eq!(entries[0].1, b"data");
        assert_eq!(entries[1].0, long_name);
    }
}
