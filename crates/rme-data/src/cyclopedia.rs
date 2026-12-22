//! Cyclopedia client-assets file layer: hash-named data files,
//! `catalog-content.json`, timestamped `bkps` backup snapshots and
//! the static house export (`IOMapOTBM::saveStaticData`), ported
//! from the anonymous-namespace helpers in `iomap_otbm.cpp`.
//! See the original's `docs/static-data.md` for the contract.
//!
//! Divergences: backup run names use UTC instead of local time
//! (same `export-YYYY-MM-DD_HH-MM-SS` shape); asset encoding is
//! sequential instead of the original's parallel futures (same
//! submission order, same bytes). The backup-restore helpers from
//! `main_menubar.cpp`'s anonymous namespace live here too, so the
//! GUI dialog and the CLI share them.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use rme_core::Map;

use crate::items::ItemDatabase;
use crate::map_data::{
    asset_filename, asset_origin, build_minimap_chunk, build_navigation_chunk, chunk_asset,
    chunk_jobs, collect_floor_plans, encode_asset_bytes, encode_bmp_v4, map_data_skeleton,
    resample_chunk, MapData, Raster, MINIMAP_LAYERS, NAVIGATION_LAYER, SATELLITE_LAYERS,
};
use crate::minimap::MinimapDatabase;
use crate::satellite::{
    build_satellite_chunk, SatelliteDatabase, SatelliteRenderCache, SatelliteSprites,
};
use crate::static_data::{
    build_static_map_house_templates, generate_static_data_with,
    generate_static_map_data_with_templates, merge_static_data_template,
    merge_static_map_data_template, normalize_house_name, remap_static_map_house_ids,
    reorder_static_map_houses, StaticData, StaticMapData,
};
use crate::{Error, Result};

// ---- SHA-256 (the original hand-rolls it too) -------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of `bytes` as lowercase hex (`sha256Hex`).
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut padded = bytes.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (index, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                block[index * 4],
                block[index * 4 + 1],
                block[index * 4 + 2],
                block[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = w[index - 15].rotate_right(7)
                ^ w[index - 15].rotate_right(18)
                ^ (w[index - 15] >> 3);
            let s1 = w[index - 2].rotate_right(17)
                ^ w[index - 2].rotate_right(19)
                ^ (w[index - 2] >> 10);
            w[index] = w[index - 16]
                .wrapping_add(s0)
                .wrapping_add(w[index - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
            state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7],
        );
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(w[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

/// `buildCatalogDataFilename`: `<prefix>-<sha256>.dat`.
pub fn catalog_data_filename(prefix: &str, bytes: &[u8]) -> String {
    format!("{prefix}-{}.dat", sha256_hex(bytes))
}

/// `tryExtractSha256FromFilename`: the 64-hex segment between the
/// first `-` and the last `.`, lowercased.
pub fn extract_sha256_from_filename(path: &Path) -> Option<String> {
    let filename = path.file_name()?.to_str()?;
    let dash = filename.find('-')?;
    let dot = filename.rfind('.')?;
    if dot <= dash + 1 {
        return None;
    }
    let candidate = &filename[dash + 1..dot];
    if candidate.len() != 64 || !candidate.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(candidate.to_ascii_lowercase())
}

/// `hasMatchingEmbeddedSha256`: no embedded hash accepts as-is.
pub fn has_matching_embedded_sha256(path: &Path) -> bool {
    let Some(expected) = extract_sha256_from_filename(path) else {
        return true;
    };
    match std::fs::read(path) {
        Ok(bytes) => sha256_hex(&bytes) == expected,
        Err(_) => false,
    }
}

/// `readTemplateFileBytes`: an explicit template whose embedded
/// hash mismatches is still accepted unless
/// `require_matching_embedded_sha256` (the sibling search passes
/// the strict check separately).
pub fn read_template_file_bytes(
    path: &Path,
    require_matching_embedded_sha256: bool,
) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if let Some(expected) = extract_sha256_from_filename(path) {
        if sha256_hex(&bytes) != expected && require_matching_embedded_sha256 {
            return None;
        }
    }
    Some(bytes)
}

fn is_hash_named_catalog_data_file(path: &Path, prefix: &str) -> bool {
    let Some(filename) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    filename.starts_with(&format!("{prefix}-"))
        && path.extension().is_some_and(|ext| ext == "dat")
        && extract_sha256_from_filename(path).is_some()
}

fn is_safe_relative_path(path: &Path) -> bool {
    // The original iterates raw path parts and rejects "." and
    // ".." segments; Rust's `components()` normalizes interior
    // "." away, so check the raw string too.
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && !path
            .to_string_lossy()
            .split(['/', '\\'])
            .any(|part| part == "." || part == "..")
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

// ---- catalog-content.json ----------------------------------------------

/// The three catalog entries the exporter manages
/// (`CyclopediaCatalogFiles`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogFiles {
    pub map_file_name: String,
    pub static_map_data_file_name: String,
    pub static_data_file_name: String,
}

/// `resolveCyclopediaCatalogBasePath`: the directory holding
/// `catalog-content.json`, looking one level into `assets/`.
pub fn resolve_catalog_base_path(input: &Path) -> PathBuf {
    if input.as_os_str().is_empty() {
        return PathBuf::new();
    }
    if input.join("catalog-content.json").exists() {
        return input.to_path_buf();
    }
    let assets = input.join("assets");
    if assets.join("catalog-content.json").exists() {
        return assets;
    }
    input.to_path_buf()
}

/// `loadCyclopediaCatalogFiles`: false when the catalog is missing,
/// unparseable, not an array, or names none of the managed types.
pub fn load_catalog_files(base_path: &Path) -> Option<CatalogFiles> {
    let bytes = std::fs::read(base_path.join("catalog-content.json")).ok()?;
    let catalog: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let entries = catalog.as_array()?;
    let mut files = CatalogFiles::default();
    for entry in entries {
        if !entry.is_object() {
            continue;
        }
        // `entry.value("type", std::string())` throws on a
        // present-but-non-string value; the catch returns false
        // with whatever was accumulated before the bad entry
        // (callers use the partial result).
        let bad = ["type", "file"]
            .iter()
            .any(|key| entry.get(key).is_some_and(|value| !value.is_string()));
        if bad {
            break;
        }
        let (Some(kind), Some(file)) = (
            entry.get("type").and_then(serde_json::Value::as_str),
            entry.get("file").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        if kind.is_empty() || file.is_empty() {
            continue;
        }
        match kind {
            "map" => files.map_file_name = file.to_owned(),
            "staticmapdata" => files.static_map_data_file_name = file.to_owned(),
            "staticdata" => files.static_data_file_name = file.to_owned(),
            _ => {}
        }
    }
    if files.map_file_name.is_empty()
        && files.static_map_data_file_name.is_empty()
        && files.static_data_file_name.is_empty()
    {
        None
    } else {
        Some(files)
    }
}

/// `updateCyclopediaCatalogFiles`: upsert map / staticmapdata /
/// staticdata (in that order, first matching entry wins, new
/// entries appended), backing the old catalog up first; an
/// unchanged existing catalog is left untouched. Written as
/// 2-space-indented JSON plus a newline, like `dump(2)`.
pub fn update_catalog_files(
    base_path: &Path,
    catalog_files: &CatalogFiles,
    backup_run_path: &Path,
) -> bool {
    if base_path.as_os_str().is_empty() {
        return false;
    }
    let catalog_path = base_path.join("catalog-content.json");
    let mut catalog = serde_json::Value::Array(Vec::new());
    if catalog_path.exists() {
        let Ok(bytes) = std::fs::read(&catalog_path) else {
            return false;
        };
        let Ok(parsed) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return false;
        };
        if !parsed.is_array() {
            return false;
        }
        catalog = parsed;
    }
    // A present-but-non-string `type`/`file` makes the original's
    // `entry.value(...)` throw uncaught; fail instead of appending
    // a duplicate entry.
    if catalog.as_array().is_some_and(|entries| {
        entries.iter().any(|entry| {
            entry.is_object()
                && ["type", "file"]
                    .iter()
                    .any(|key| entry.get(key).is_some_and(|value| !value.is_string()))
        })
    }) {
        return false;
    }
    let mut changed = false;
    {
        let entries = catalog.as_array_mut().expect("catalog is an array");
        for (kind, file_name) in [
            ("map", &catalog_files.map_file_name),
            ("staticmapdata", &catalog_files.static_map_data_file_name),
            ("staticdata", &catalog_files.static_data_file_name),
        ] {
            if file_name.is_empty() {
                continue;
            }
            let mut found = false;
            for entry in entries.iter_mut() {
                if entry.get("type").and_then(serde_json::Value::as_str) != Some(kind) {
                    continue;
                }
                if entry.get("file").and_then(serde_json::Value::as_str) != Some(file_name) {
                    entry["file"] = serde_json::Value::String(file_name.clone());
                    changed = true;
                }
                found = true;
                break;
            }
            if !found {
                entries.push(serde_json::json!({"type": kind, "file": file_name}));
                changed = true;
            }
        }
    }
    if !changed && catalog_path.exists() {
        return true;
    }
    if std::fs::create_dir_all(base_path).is_err() {
        return false;
    }
    if !backup_file_if_exists(&catalog_path, base_path, backup_run_path) {
        return false;
    }
    // dump(2): float entries preserved from an existing
    // catalog respell with nlohmann's Grisu2, not ryu.
    let mut text = crate::grisu2::rewrite_json_floats(
        &serde_json::to_string_pretty(&catalog).unwrap_or_default(),
    );
    text.push('\n');
    std::fs::write(&catalog_path, text).is_ok()
}

// ---- backups ------------------------------------------------------------

fn backup_run_name(prefix: &str) -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64);
    // Civil-from-days (Howard Hinnant's algorithm), UTC.
    let days = seconds.div_euclid(86_400);
    let day_seconds = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    if month <= 2 {
        year += 1;
    }
    format!(
        "{prefix}-{year:04}-{month:02}-{day:02}_{:02}-{:02}-{:02}",
        day_seconds / 3600,
        (day_seconds % 3600) / 60,
        day_seconds % 60
    )
}

/// `createCyclopediaBackupRunPath`: `<bkps>/<prefix>-<timestamp>`,
/// numeric `-002`-style suffixes when the second is taken.
pub fn create_backup_run_path(backup_root: &Path, prefix: &str) -> Option<PathBuf> {
    if backup_root.as_os_str().is_empty() || std::fs::create_dir_all(backup_root).is_err() {
        return None;
    }
    let base_name = backup_run_name(prefix);
    for attempt in 0..1000 {
        let run_name = if attempt == 0 {
            base_name.clone()
        } else {
            format!("{base_name}-{:03}", attempt + 1)
        };
        let run_path = backup_root.join(run_name);
        match std::fs::create_dir(&run_path) {
            Ok(()) => return Some(run_path),
            // An existing directory retries with the next suffix;
            // an existing non-directory aborts the export.
            Err(error)
                if error.kind() == std::io::ErrorKind::AlreadyExists && run_path.is_dir() =>
            {
                continue
            }
            Err(_) => return None,
        }
    }
    None
}

fn unique_backup_file_path(backup_path: &Path) -> Option<PathBuf> {
    if !backup_path.exists() {
        return Some(backup_path.to_path_buf());
    }
    let parent = backup_path.parent()?;
    let filename = backup_path.file_name()?.to_str()?;
    let (base_name, suffix) = match filename.strip_suffix(".bkp") {
        Some(stripped) if !stripped.is_empty() => (stripped, ".bkp"),
        _ => (filename, ""),
    };
    (2..1000)
        .map(|attempt| parent.join(format!("{base_name}.{attempt}{suffix}")))
        .find(|candidate| !candidate.exists())
}

/// `backupFileIfExists`: move `target` into the backup run under
/// its base-relative path plus `.bkp` (filename only when it escapes
/// the base), never overwriting an earlier backup.
pub fn backup_file_if_exists(target: &Path, base_path: &Path, backup_run_path: &Path) -> bool {
    if !target.exists() {
        return true;
    }
    let relative = target
        .strip_prefix(base_path)
        .ok()
        .filter(|path| {
            !path.as_os_str().is_empty()
                && path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
        })
        .map(Path::to_path_buf)
        .unwrap_or_else(|| {
            target
                .file_name()
                .map_or_else(|| PathBuf::from("file"), PathBuf::from)
        });
    let mut backup_path = backup_run_path.join(&relative);
    backup_path.as_mut_os_string().push(".bkp");
    let Some(backup_path) = unique_backup_file_path(&backup_path) else {
        return false;
    };
    if let Some(parent) = backup_path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    if std::fs::rename(target, &backup_path).is_ok() {
        return true;
    }
    if std::fs::copy(target, &backup_path).is_err() {
        return false;
    }
    std::fs::remove_file(target).is_ok()
}

/// `backupCatalogFileIfReplaced`.
pub fn backup_catalog_file_if_replaced(
    base_path: &Path,
    backup_run_path: &Path,
    current_file_name: &str,
    replacement_file_name: &str,
) -> bool {
    if current_file_name.is_empty() || current_file_name == replacement_file_name {
        return true;
    }
    let current = Path::new(current_file_name);
    if !is_safe_relative_path(current) {
        return false;
    }
    backup_file_if_exists(&base_path.join(current), base_path, backup_run_path)
}

/// `backupStaleCatalogDataFiles`: every other hash-named
/// `<prefix>-<hash>.dat` in the base moves to the snapshot.
pub fn backup_stale_catalog_data_files(
    base_path: &Path,
    backup_run_path: &Path,
    prefix: &str,
    replacement_file_name: &str,
) -> bool {
    if base_path.as_os_str().is_empty() || !base_path.exists() {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(base_path) else {
        return true;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file()
            || path
                .file_name()
                .is_some_and(|name| name == replacement_file_name)
            || !is_hash_named_catalog_data_file(&path, prefix)
        {
            continue;
        }
        if !backup_file_if_exists(&path, base_path, backup_run_path) {
            return false;
        }
    }
    true
}

/// `findValidTemplateAssetSibling`: the same file name under a
/// sibling client directory (`<clients>/<other>/assets/…` or
/// `<clients>/<other>/…`) whose embedded hash matches.
pub fn find_valid_template_asset_sibling(base_path: &Path, file_name: &Path) -> Option<PathBuf> {
    if base_path.as_os_str().is_empty() || file_name.as_os_str().is_empty() {
        return None;
    }
    let clients_root = base_path.parent()?.parent()?;
    if !clients_root.is_dir() {
        return None;
    }
    let client_root = base_path.parent()?;
    for entry in std::fs::read_dir(clients_root).ok()?.flatten() {
        let sibling_root = entry.path();
        if !sibling_root.is_dir() || sibling_root == client_root {
            continue;
        }
        for candidate in [
            sibling_root.join("assets").join(file_name),
            sibling_root.join(file_name),
        ] {
            if candidate.exists() && has_matching_embedded_sha256(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

// ---- static house export ------------------------------------------------

/// `StaticHouseExportReport`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaticHouseExportReport {
    pub success: bool,
    pub filtered: bool,
    pub selected_filter_count: usize,
    pub matched_filter_count: usize,
    pub map_houses_total: usize,
    pub static_data_generated_houses: usize,
    pub static_data_final_houses: usize,
    pub static_map_attempted_houses: usize,
    pub static_map_generated_houses: usize,
    pub static_map_final_houses: usize,
    pub failed_static_map_houses: Vec<String>,
    pub errors: Vec<String>,
    pub output_base_path: String,
    pub static_data_file_name: String,
    pub static_map_data_file_name: String,
}

fn load_template<T>(
    candidates: &[PathBuf],
    decode: impl Fn(&[u8]) -> Result<T>,
) -> Option<(T, PathBuf)> {
    for candidate in candidates {
        if candidate.as_os_str().is_empty() {
            continue;
        }
        if let Some(bytes) = read_template_file_bytes(candidate, false) {
            if let Ok(data) = decode(&bytes) {
                return Some((data, candidate.clone()));
            }
        }
    }
    None
}

/// `IOMapOTBM::saveStaticData`: export `staticdata` +
/// `staticmapdata` for the map's houses into the assets directory
/// at `dir` (resolved through `catalog-content.json`), merging the
/// CIP template when one matches at least one house, writing
/// hash-named files, backing replaced/stale files into a fresh
/// `bkps/export-<timestamp>` snapshot and updating the catalog.
/// `client_assets_dir` is the configured client assets root the
/// templates may also come from (`ClientAssets::getPath`).
/// Non-fatal problems accumulate in the report's `errors`, exactly
/// like the original's `registerExportError`.
pub fn save_static_data(
    map: &Map,
    database: &ItemDatabase,
    dir: &Path,
    client_assets_dir: Option<&Path>,
    house_names_filter: &[String],
) -> StaticHouseExportReport {
    let mut report = StaticHouseExportReport::default();
    let base_path = resolve_catalog_base_path(dir);
    report.output_base_path = base_path.display().to_string();
    let filter: HashSet<String> = house_names_filter
        .iter()
        .map(|name| normalize_house_name(name))
        .filter(|name| !name.is_empty())
        .collect();
    let has_filter = !filter.is_empty();
    report.filtered = has_filter;
    report.selected_filter_count = filter.len();
    for house in &map.houses {
        if house.id == 0 {
            continue;
        }
        report.map_houses_total += 1;
        if has_filter && filter.contains(&normalize_house_name(&house.name)) {
            report.matched_filter_count += 1;
        }
    }
    let filter_ref = has_filter.then_some(&filter);

    let _ = std::fs::create_dir_all(&base_path);
    let Some(backup_run_path) = create_backup_run_path(&base_path.join("bkps"), "export") else {
        report
            .errors
            .push("Failed to create backup snapshot directory.".to_owned());
        return report;
    };

    let output_catalog = load_catalog_files(&base_path).unwrap_or_default();
    let client_assets_path = client_assets_dir
        .filter(|path| !path.as_os_str().is_empty())
        .map(resolve_catalog_base_path);
    let source_catalog = client_assets_path
        .as_deref()
        .and_then(load_catalog_files)
        .unwrap_or_default();

    // staticdata: generate, merge template when it matches.
    let generated =
        generate_static_data_with(map, filter_ref, database.house_classification().as_ref());
    report.static_data_generated_houses = generated.houses.len();
    if has_filter && generated.houses.is_empty() {
        report
            .errors
            .push("House filter export did not match any house name in current map.".to_owned());
        return report;
    }
    let template_file_name = if !output_catalog.static_data_file_name.is_empty() {
        output_catalog.static_data_file_name.clone()
    } else if !source_catalog.static_data_file_name.is_empty() {
        source_catalog.static_data_file_name.clone()
    } else {
        "staticdata.dat".to_owned()
    };
    let mut candidates = vec![base_path.join(&template_file_name)];
    if !source_catalog.static_data_file_name.is_empty() {
        if let Some(client_assets) = &client_assets_path {
            candidates.push(client_assets.join(&source_catalog.static_data_file_name));
        }
    }
    let template = load_template(&candidates, StaticData::decode).or_else(|| {
        let sibling =
            find_valid_template_asset_sibling(&base_path, Path::new(&template_file_name))?;
        let bytes = read_template_file_bytes(&sibling, false)?;
        StaticData::decode(&bytes).ok().map(|data| (data, sibling))
    });

    let mut final_static_data = generated.clone();
    let mut house_id_remap = std::collections::HashMap::new();
    let mut use_template = false;
    match template {
        Some((template_data, _path)) => {
            let merge = merge_static_data_template(&template_data, &generated);
            if merge.stats.matched_template_houses > 0 {
                final_static_data = merge.data;
                house_id_remap = merge.house_id_remap;
                use_template = true;
            } else {
                report.errors.push(
                    "Staticdata template did not match any current map house; exporting current map houses without CIP template merge."
                        .to_owned(),
                );
            }
        }
        None => {
            report.errors.push(
                "No valid staticdata template file found; exporting current map houses without CIP template merge."
                    .to_owned(),
            );
        }
    }
    let house_order: Vec<u32> = final_static_data
        .houses
        .iter()
        .map(|house| house.house_id.unwrap_or(0))
        .collect();
    report.static_data_final_houses = final_static_data.houses.len();
    let static_data_bytes = final_static_data.encode();
    let static_data_file_name = catalog_data_filename("staticdata", &static_data_bytes);
    report.static_data_file_name = static_data_file_name.clone();
    let output_path = base_path.join(&static_data_file_name);
    if !backup_catalog_file_if_replaced(
        &base_path,
        &backup_run_path,
        &output_catalog.static_data_file_name,
        &static_data_file_name,
    ) {
        report
            .errors
            .push("Failed to backup previous staticdata file.".to_owned());
        return report;
    }
    if !backup_stale_catalog_data_files(
        &base_path,
        &backup_run_path,
        "staticdata",
        &static_data_file_name,
    ) {
        report
            .errors
            .push("Failed to backup stale staticdata files.".to_owned());
        return report;
    }
    if !backup_file_if_exists(&output_path, &base_path, &backup_run_path) {
        report
            .errors
            .push("Failed to create backup for staticdata file.".to_owned());
        return report;
    }
    if std::fs::write(&output_path, &static_data_bytes).is_err() {
        report
            .errors
            .push("Failed to save staticdata protobuf file.".to_owned());
        return report;
    }

    // staticmapdata: template framing only with a used template.
    let mut templates = std::collections::HashMap::new();
    let mut template_static_map_data = None;
    if use_template {
        let template_file_name = if !output_catalog.static_map_data_file_name.is_empty() {
            output_catalog.static_map_data_file_name.clone()
        } else if !source_catalog.static_map_data_file_name.is_empty() {
            source_catalog.static_map_data_file_name.clone()
        } else {
            "staticmapdata.dat".to_owned()
        };
        let mut candidates = vec![base_path.join(&template_file_name)];
        if !source_catalog.static_map_data_file_name.is_empty() {
            if let Some(client_assets) = &client_assets_path {
                candidates.push(client_assets.join(&source_catalog.static_map_data_file_name));
            }
        }
        let loaded = load_template(&candidates, StaticMapData::decode).or_else(|| {
            let sibling =
                find_valid_template_asset_sibling(&base_path, Path::new(&template_file_name))?;
            let bytes = read_template_file_bytes(&sibling, false)?;
            StaticMapData::decode(&bytes)
                .ok()
                .map(|data| (data, sibling))
        });
        match loaded {
            Some((template_data, _path)) => {
                templates = build_static_map_house_templates(&template_data, &house_id_remap);
                template_static_map_data = Some(template_data);
            }
            None => {
                report.errors.push(
                    "No valid staticmapdata template file found; exporting dynamic staticmapdata from current map."
                        .to_owned(),
                );
            }
        }
    }
    let (generated_map_data, map_report) =
        generate_static_map_data_with_templates(map, database, filter_ref, &templates);
    report.static_map_attempted_houses = map_report.attempted;
    report.static_map_generated_houses = map_report.exported;
    report.failed_static_map_houses = map_report.failed_house_names;
    let mut final_map_data = if house_id_remap.is_empty() {
        generated_map_data
    } else {
        remap_static_map_house_ids(&generated_map_data, &house_id_remap)
    };
    if has_filter {
        if let Some(template_data) = &template_static_map_data {
            final_map_data = merge_static_map_data_template(template_data, &final_map_data);
        }
    }
    if !house_order.is_empty() {
        final_map_data = reorder_static_map_houses(&final_map_data, &house_order);
    }
    report.static_map_final_houses = final_map_data.houses.len();
    let static_map_bytes = final_map_data.encode();
    let static_map_file_name = catalog_data_filename("staticmapdata", &static_map_bytes);
    report.static_map_data_file_name = static_map_file_name.clone();
    let static_map_path = base_path.join(&static_map_file_name);
    if !backup_catalog_file_if_replaced(
        &base_path,
        &backup_run_path,
        &output_catalog.static_map_data_file_name,
        &static_map_file_name,
    ) {
        report
            .errors
            .push("Failed to backup previous staticmapdata file.".to_owned());
        return report;
    }
    if !backup_stale_catalog_data_files(
        &base_path,
        &backup_run_path,
        "staticmapdata",
        &static_map_file_name,
    ) {
        report
            .errors
            .push("Failed to backup stale staticmapdata files.".to_owned());
        return report;
    }
    if !backup_file_if_exists(&static_map_path, &base_path, &backup_run_path) {
        report
            .errors
            .push("Failed to create backup for staticmapdata file.".to_owned());
        return report;
    }
    if std::fs::write(&static_map_path, &static_map_bytes).is_err() {
        report
            .errors
            .push("Failed to save staticmapdata protobuf file.".to_owned());
        return report;
    }

    let mut updated_catalog = output_catalog;
    updated_catalog.static_data_file_name = static_data_file_name;
    updated_catalog.static_map_data_file_name = static_map_file_name;
    if !update_catalog_files(&base_path, &updated_catalog, &backup_run_path) {
        report
            .errors
            .push("Failed to update catalog-content.json for static house export.".to_owned());
        return report;
    }
    report.success = true;
    report
}

/// Convenience wrapper returning the report as an error when the
/// export did not succeed (last error message).
pub fn save_static_data_checked(
    map: &Map,
    database: &ItemDatabase,
    dir: &Path,
    client_assets_dir: Option<&Path>,
    house_names_filter: &[String],
) -> Result<StaticHouseExportReport> {
    let report = save_static_data(map, database, dir, client_assets_dir, house_names_filter);
    if report.success {
        Ok(report)
    } else {
        Err(Error::Message(
            report
                .errors
                .last()
                .cloned()
                .unwrap_or_else(|| "static house export failed".to_owned()),
        ))
    }
}

// ---- cyclopedia mapdata export ------------------------------------------

/// Satellite rendering inputs for [`serialize_cyclopedia_map_data`].
/// Without them the satellite layer falls back to the resampled
/// minimap chunk, exactly like a failed
/// `buildCyclopediaSatelliteChunk` in the original.
pub struct SatelliteContext<'a> {
    pub database: &'a SatelliteDatabase,
    pub sprites: &'a mut dyn SatelliteSprites,
    pub cache: &'a mut SatelliteRenderCache,
    pub icon_background: u8,
}

/// `serializeCyclopediaMapData` output: the generated `MapData`
/// plus its encoded asset files in submission order.
#[derive(Debug, Clone, Default)]
pub struct SerializedMapData {
    pub data: MapData,
    pub assets: Vec<(String, Vec<u8>)>,
    pub jobs: usize,
    pub skipped_no_data: usize,
    pub satellite_assets: usize,
    pub raster_bytes: usize,
}

const PROGRESS_SPINNER: [char; 4] = ['|', '/', '-', '\\'];
const PROGRESS_MIN_INTERVAL_MS: u128 = 250;

/// `IOMapOTBM::serializeCyclopediaMapData`: render every chunk job
/// (navigation first where the layer shares its chunk size, then
/// minimap, then satellite), encode BMP V4 + CIP LZMA assets and
/// build the `MapData`. A failed navigation asset aborts; a failed
/// minimap/satellite asset is silently dropped; a chunk without
/// coloured data keeps only its navigation asset. `progress`
/// receives throttled `(percent, message)` reports like the
/// original and returning `false` cancels. Errors carry the
/// original's warning wording where it has one.
pub fn serialize_cyclopedia_map_data(
    map: &Map,
    minimap_database: &MinimapDatabase,
    mut satellite: Option<&mut SatelliteContext<'_>>,
    progress: &mut dyn FnMut(i32, &str) -> bool,
) -> std::result::Result<SerializedMapData, String> {
    let mut has_report = false;
    let mut last_report = std::time::Instant::now();
    let mut report = |done: i32,
                      message: &str,
                      force: bool,
                      progress: &mut dyn FnMut(i32, &str) -> bool|
     -> bool {
        let now = std::time::Instant::now();
        if !force
            && has_report
            && now.duration_since(last_report).as_millis() < PROGRESS_MIN_INTERVAL_MS
        {
            return true;
        }
        has_report = true;
        last_report = now;
        progress(done.clamp(0, 100), message)
    };
    if !report(0, "Scanning map floors... [|]", true, progress) {
        return Err("Cyclopedia export cancelled.".to_owned());
    }
    let Some((plans, min_x, min_y, max_x, max_y)) = collect_floor_plans(map) else {
        return Err("Map has no cyclopedia tile data.".to_owned());
    };
    let jobs = chunk_jobs(&plans);
    // Origins are validated for every job before rendering starts.
    let mut origins = Vec::with_capacity(jobs.len());
    for job in &jobs {
        match asset_origin(&job.area) {
            Some(origin) => origins.push(origin),
            None => {
                return Err(format!(
                    "Cannot export cyclopedia map chunk at ({}, {}, {}): projected origin is outside 0..65535.",
                    job.area.start_x, job.area.start_y, job.area.floor
                ));
            }
        }
    }
    if jobs.is_empty() {
        return Err("Map has no cyclopedia chunk jobs.".to_owned());
    }
    let navigation_chunks = jobs
        .iter()
        .filter(|job| MINIMAP_LAYERS[job.layer_index].chunk_size == NAVIGATION_LAYER.chunk_size)
        .count();
    let total_assets = (jobs.len() * 2 + navigation_chunks).max(1);
    let mut submitted_assets = 0usize;
    let mut out = SerializedMapData {
        data: map_data_skeleton(min_x, min_y, max_x, max_y),
        jobs: jobs.len(),
        ..SerializedMapData::default()
    };
    let mut has_any_asset = false;

    // appendCyclopediaAsset + flush: encode one raster and record
    // it. Encode failure drops non-navigation assets silently and
    // aborts on navigation, as in the original.
    macro_rules! append_asset {
        ($config:expr, $area:expr, $origin:expr, $raster:expr, $done:expr, $spinner:expr) => {{
            let config = $config;
            let raster: &Raster = $raster;
            let encoded = encode_bmp_v4(raster).and_then(|bmp| encode_asset_bytes(&bmp));
            match encoded {
                Some(encoded) => {
                    submitted_assets += 1;
                    let message = format!(
                        "Encoding assets... ({}/{}) [{}]",
                        submitted_assets, total_assets, $spinner
                    );
                    if !report($done, &message, false, progress) {
                        return Err("Cyclopedia export cancelled.".to_owned());
                    }
                    let filename = asset_filename(
                        config.minimap,
                        config.scale,
                        $area.start_x,
                        $area.start_y,
                        $area.floor,
                        &encoded.hash_hex,
                        config.navigation,
                    );
                    let entry = chunk_asset(config, $area, $origin, filename.clone());
                    if config.navigation {
                        out.data.navigation_assets.push(entry);
                    } else {
                        out.data.map_assets.push(entry);
                        has_any_asset = true;
                        if !config.minimap {
                            out.satellite_assets += 1;
                        }
                    }
                    out.assets.push((filename, encoded.bytes));
                    true
                }
                None => !config.navigation,
            }
        }};
    }

    for (index, (job, origin)) in jobs.iter().zip(&origins).enumerate() {
        let processed = index + 1;
        let done = (processed * 100 / jobs.len()) as i32;
        let spinner = PROGRESS_SPINNER[processed % PROGRESS_SPINNER.len()];
        let message = format!(
            "Rendering chunks... ({}/{}) [{}]",
            processed,
            jobs.len(),
            spinner
        );
        if !report(done, &message, false, progress) {
            return Err("Cyclopedia export cancelled.".to_owned());
        }
        let area = &job.area;
        let config = &MINIMAP_LAYERS[job.layer_index];
        if config.chunk_size == NAVIGATION_LAYER.chunk_size {
            let Some(navigation) = build_navigation_chunk(map, minimap_database, area) else {
                return Err("Failed to build cyclopedia navigation chunk.".to_owned());
            };
            out.raster_bytes += navigation.rgb.len();
            if !append_asset!(&NAVIGATION_LAYER, area, *origin, &navigation, done, spinner) {
                return Err("Failed to encode cyclopedia navigation asset.".to_owned());
            }
        }
        let Some((chunk, has_data)) = build_minimap_chunk(map, minimap_database, area) else {
            out.skipped_no_data += 1;
            continue;
        };
        if !has_data {
            out.skipped_no_data += 1;
            continue;
        }
        if let Some(resampled) =
            resample_chunk(&chunk, area.width, area.height, config.pixels_per_square)
        {
            out.raster_bytes += resampled.rgb.len();
            // Non-navigation: encode failure is dropped inside.
            let _ = append_asset!(config, area, *origin, &resampled, done, spinner);
        }
        let satellite_config = &SATELLITE_LAYERS[job.layer_index];
        let satellite_chunk = match satellite.as_deref_mut() {
            Some(context) => build_satellite_chunk(
                map,
                context.database,
                context.sprites,
                context.cache,
                area,
                satellite_config.pixels_per_square,
                &chunk,
                context.icon_background,
            ),
            None => None,
        }
        .or_else(|| {
            resample_chunk(
                &chunk,
                area.width,
                area.height,
                satellite_config.pixels_per_square,
            )
        });
        if let Some(satellite_chunk) = satellite_chunk {
            out.raster_bytes += satellite_chunk.rgb.len();
            let _ = append_asset!(
                satellite_config,
                area,
                *origin,
                &satellite_chunk,
                done,
                spinner
            );
        }
    }
    if !has_any_asset {
        return Err("Map produced no cyclopedia minimap assets.".to_owned());
    }
    if !report(100, "Rendering chunks... done [|]", true, progress) {
        return Err("Cyclopedia export cancelled.".to_owned());
    }
    Ok(out)
}

/// `mergeCyclopediaTemplateMapData`: template area/NPC data and
/// `SUBAREA` map assets are preserved ahead of the generated
/// minimap/satellite/navigation assets; edges come from the
/// generated data when present, else the template. Top-level
/// unknown fields of both inputs are dropped, as in the original
/// (it builds a fresh `MapData`); nested unknown fields ride along
/// with their copied entries.
pub fn merge_template_map_data(template: &MapData, generated: &MapData) -> MapData {
    let mut merged = MapData {
        area_data: template.area_data.clone(),
        npc_data: template.npc_data.clone(),
        map_assets: template
            .map_assets
            .iter()
            .filter(|asset| {
                asset
                    .asset_type
                    .unwrap_or(crate::map_data::asset_type::SUBAREA)
                    == crate::map_data::asset_type::SUBAREA
            })
            .cloned()
            .collect(),
        top_left_edge: generated
            .top_left_edge
            .clone()
            .or_else(|| template.top_left_edge.clone()),
        bottom_right_edge: generated
            .bottom_right_edge
            .clone()
            .or_else(|| template.bottom_right_edge.clone()),
        navigation_assets: generated.navigation_assets.clone(),
        unknown_fields: Vec::new(),
    };
    merged
        .map_assets
        .extend(generated.map_assets.iter().cloned());
    merged
}

/// `getCyclopediaAssetReplacementKey`: the filename stem before the
/// 64-hex hash for minimap/satellite/navigation `.bmp.lzma` assets.
pub fn asset_replacement_key(path: &Path) -> Option<String> {
    let filename = path.file_name()?.to_str()?;
    if !filename.starts_with("minimap-")
        && !filename.starts_with("satellite-")
        && !filename.starts_with("navigation-")
    {
        return None;
    }
    let stem = filename.strip_suffix(".bmp.lzma")?;
    let (key, hash) = stem.rsplit_once('-')?;
    if key.is_empty() || hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(key.to_owned())
}

/// `collectCyclopediaAssetBackupKeys`.
pub fn collect_asset_backup_keys(
    assets: &[(String, Vec<u8>)],
) -> (HashSet<String>, HashSet<String>) {
    let mut file_names = HashSet::new();
    let mut replacement_keys = HashSet::new();
    for (name, _) in assets {
        file_names.insert(Path::new(name).to_string_lossy().replace('\\', "/"));
        if let Some(key) = asset_replacement_key(Path::new(name)) {
            replacement_keys.insert(key);
        }
    }
    (file_names, replacement_keys)
}

fn backup_file_candidates(backup_run_path: &Path, relative: &Path) -> Vec<PathBuf> {
    // collectCyclopediaBackupFileCandidates: the run itself, the
    // bkps root, then every run directory newest first (mtime,
    // then path descending).
    let mut candidates: Vec<PathBuf> = Vec::new();
    let add = |root: &Path, candidates: &mut Vec<PathBuf>| {
        if root.as_os_str().is_empty() {
            return;
        }
        let mut candidate = root.join(relative);
        candidate.as_mut_os_string().push(".bkp");
        if !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    };
    add(backup_run_path, &mut candidates);
    let backup_root = if backup_run_path.file_name().is_some_and(|n| n == "bkps") {
        Some(backup_run_path.to_path_buf())
    } else if backup_run_path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "bkps")
    {
        backup_run_path.parent().map(Path::to_path_buf)
    } else {
        None
    };
    let Some(backup_root) = backup_root.filter(|root| root.exists()) else {
        return candidates;
    };
    add(&backup_root, &mut candidates);
    let mut runs: Vec<PathBuf> = std::fs::read_dir(&backup_root)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    runs.sort_by(|left, right| {
        let left_time = std::fs::metadata(left).and_then(|m| m.modified()).ok();
        let right_time = std::fs::metadata(right).and_then(|m| m.modified()).ok();
        match (left_time, right_time) {
            (Some(l), Some(r)) if l != r => r.cmp(&l),
            _ => right.cmp(left),
        }
    });
    for run in &runs {
        add(run, &mut candidates);
    }
    candidates
}

/// `restoreCyclopediaMapAssets`: every referenced asset file that
/// is missing in the output base is copied back from the backup
/// candidates or the template base; a file found nowhere fails.
/// `subarea_only` restricts to template `SUBAREA` assets (the
/// pre-write restore); the post-write pass checks everything.
pub fn restore_map_assets(
    base_path: &Path,
    backup_run_path: &Path,
    template_base_path: Option<&Path>,
    data: &MapData,
    subarea_only: bool,
) -> bool {
    let mut restored: HashSet<Vec<u8>> = HashSet::new();
    for asset in data.map_assets.iter().chain(&data.navigation_assets) {
        if subarea_only
            && asset
                .asset_type
                .unwrap_or(crate::map_data::asset_type::SUBAREA)
                != crate::map_data::asset_type::SUBAREA
        {
            continue;
        }
        let Some(filename) = asset.filename.as_ref().filter(|name| !name.is_empty()) else {
            continue;
        };
        let relative = Path::new(filename);
        if !is_safe_relative_path(relative) {
            return false;
        }
        let normalized: Vec<u8> = filename
            .as_bytes()
            .iter()
            .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
            .collect();
        if !restored.insert(normalized) {
            continue;
        }
        let target = base_path.join(relative);
        if target.exists() {
            continue;
        }
        let mut sources = backup_file_candidates(backup_run_path, relative);
        if let Some(template_base) = template_base_path {
            sources.push(template_base.join(relative));
        }
        let mut copied = false;
        for source in &sources {
            if !source.is_file() {
                continue;
            }
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::copy(source, &target).is_ok() {
                copied = true;
            }
            break;
        }
        if !copied {
            return false;
        }
    }
    true
}

/// `backupMapAssetsFromPreviousMapData`: non-subarea assets the
/// previous catalog map referenced that the new export does not
/// replace move into the snapshot. An unreadable previous map is
/// not an error.
pub fn backup_map_assets_from_previous(
    base_path: &Path,
    backup_run_path: &Path,
    previous_map_file_name: &str,
    replacement_map_file_name: &str,
    replacement_asset_file_names: &HashSet<String>,
) -> bool {
    if previous_map_file_name.is_empty() || previous_map_file_name == replacement_map_file_name {
        return true;
    }
    let previous = Path::new(previous_map_file_name);
    if !is_safe_relative_path(previous) {
        return false;
    }
    let Some(previous_data) = std::fs::read(base_path.join(previous))
        .ok()
        .and_then(|bytes| MapData::decode(&bytes).ok())
    else {
        return true;
    };
    let mut backed_up: HashSet<Vec<u8>> = HashSet::new();
    for asset in previous_data
        .map_assets
        .iter()
        .chain(&previous_data.navigation_assets)
    {
        if asset
            .asset_type
            .unwrap_or(crate::map_data::asset_type::SUBAREA)
            == crate::map_data::asset_type::SUBAREA
        {
            continue;
        }
        let Some(filename) = asset.filename.as_ref().filter(|name| !name.is_empty()) else {
            continue;
        };
        let relative = Path::new(filename);
        if !is_safe_relative_path(relative) {
            return false;
        }
        let normalized: Vec<u8> = filename
            .as_bytes()
            .iter()
            .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
            .collect();
        if std::str::from_utf8(&normalized)
            .is_ok_and(|name| replacement_asset_file_names.contains(name))
            || !backed_up.insert(normalized)
        {
            continue;
        }
        if !backup_file_if_exists(&base_path.join(relative), base_path, backup_run_path) {
            return false;
        }
    }
    true
}

/// `backupStaleCyclopediaAssetFiles`: hash-named assets in the base
/// whose replacement key the new export also produces (but under a
/// different hash name) move into the snapshot.
pub fn backup_stale_asset_files(
    base_path: &Path,
    backup_run_path: &Path,
    replacement_asset_file_names: &HashSet<String>,
    replacement_asset_keys: &HashSet<String>,
) -> bool {
    if base_path.as_os_str().is_empty() || !base_path.exists() || replacement_asset_keys.is_empty()
    {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(base_path) else {
        return true;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(filename) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if replacement_asset_file_names.contains(filename) {
            continue;
        }
        let Some(key) = asset_replacement_key(&path) else {
            continue;
        };
        if !replacement_asset_keys.contains(&key) {
            continue;
        }
        if !backup_file_if_exists(&path, base_path, backup_run_path) {
            return false;
        }
    }
    true
}

/// Outcome of [`save_cyclopedia_map_data`]; `errors` carries the
/// original's warning wording for the failing step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CyclopediaMapExportReport {
    pub success: bool,
    pub errors: Vec<String>,
    pub output_base_path: String,
    pub map_data_file_name: String,
    pub static_map_data_file_name: String,
    pub assets_written: usize,
    pub map_assets: usize,
    pub navigation_assets: usize,
    pub template_merged: bool,
}

/// `IOMapOTBM::saveCyclopediaMapData`: serialize the mapdata,
/// merge the CIP template (output catalog first, then the client
/// assets catalog) preserving area/NPC/subarea data, restore
/// preserved subarea asset files, back replaced/stale/previous
/// files into a fresh `bkps/export-<timestamp>` snapshot, write
/// the hash-named `map-<sha256>.dat` plus assets, copy a missing
/// `staticmapdata` from the client assets, and update the catalog.
/// `progress` is clamped to 0..=99 like the original.
pub fn save_cyclopedia_map_data(
    map: &Map,
    minimap_database: &MinimapDatabase,
    satellite: Option<&mut SatelliteContext<'_>>,
    dir: &Path,
    client_assets_dir: Option<&Path>,
    progress: &mut dyn FnMut(i32, &str) -> bool,
) -> CyclopediaMapExportReport {
    let mut report = CyclopediaMapExportReport::default();
    let fail = |report: &mut CyclopediaMapExportReport, message: &str| {
        report.errors.push(message.to_owned());
    };
    let report_progress =
        |done: i32, message: &str, progress: &mut dyn FnMut(i32, &str) -> bool| {
            progress(done.clamp(0, 99), message)
        };
    if !report_progress(0, "Preparing cyclopedia export... [|]", progress) {
        fail(&mut report, "Cyclopedia export cancelled.");
        return report;
    }
    let base_path = resolve_catalog_base_path(dir);
    report.output_base_path = base_path.display().to_string();
    let _ = std::fs::create_dir_all(&base_path);
    let Some(backup_run_path) = create_backup_run_path(&base_path.join("bkps"), "export") else {
        fail(
            &mut report,
            "Failed to create cyclopedia backup snapshot directory.",
        );
        return report;
    };
    let output_catalog = load_catalog_files(&base_path).unwrap_or_default();
    let client_assets_path = client_assets_dir
        .filter(|path| !path.as_os_str().is_empty())
        .map(resolve_catalog_base_path);
    let source_catalog = client_assets_path
        .as_deref()
        .and_then(load_catalog_files)
        .unwrap_or_default();

    // Template filename: output catalog, else map.dat, upgraded to
    // the source catalog's name when only the default was found.
    let mut template_file_name = if output_catalog.map_file_name.is_empty() {
        "map.dat".to_owned()
    } else {
        output_catalog.map_file_name.clone()
    };
    if template_file_name == "map.dat" && !source_catalog.map_file_name.is_empty() {
        template_file_name = source_catalog.map_file_name.clone();
    }

    let serialized = {
        let mut inner = |done: i32, message: &str| report_progress(done.min(95), message, progress);
        match serialize_cyclopedia_map_data(map, minimap_database, satellite, &mut inner) {
            Ok(serialized) => serialized,
            Err(error) => {
                fail(&mut report, &error);
                return report;
            }
        }
    };
    let assets = serialized.assets;
    let mut map_data = serialized.data;

    // loadCyclopediaMapDataTemplate: exists + parses, no hash check.
    let load_template = |path: &Path| -> Option<MapData> {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| MapData::decode(&bytes).ok())
    };
    let mut template =
        load_template(&base_path.join(&template_file_name)).map(|data| (data, base_path.clone()));
    if template.is_none() && !source_catalog.map_file_name.is_empty() {
        if let Some(client_assets) = &client_assets_path {
            template = load_template(&client_assets.join(&source_catalog.map_file_name))
                .map(|data| (data, client_assets.clone()));
        }
    }
    let mut template_base_path: Option<PathBuf> = None;
    if let Some((template_data, template_base)) = template {
        map_data = merge_template_map_data(&template_data, &map_data);
        report.template_merged = true;
        template_base_path = Some(template_base);
        if !restore_map_assets(
            &base_path,
            &backup_run_path,
            template_base_path.as_deref(),
            &template_data,
            true,
        ) {
            fail(
                &mut report,
                "Failed to restore preserved cyclopedia subarea asset files.",
            );
            return report;
        }
    }

    let map_data_bytes = map_data.encode();
    let map_data_file_name = catalog_data_filename("map", &map_data_bytes);
    report.map_data_file_name = map_data_file_name.clone();
    report.map_assets = map_data.map_assets.len();
    report.navigation_assets = map_data.navigation_assets.len();
    let (asset_file_names, asset_replacement_keys) = collect_asset_backup_keys(&assets);
    if !report_progress(96, "Writing map protobuf... [|]", progress) {
        fail(&mut report, "Cyclopedia export cancelled.");
        return report;
    }
    let map_data_path = base_path.join(&map_data_file_name);
    if !backup_map_assets_from_previous(
        &base_path,
        &backup_run_path,
        &output_catalog.map_file_name,
        &map_data_file_name,
        &asset_file_names,
    ) {
        fail(
            &mut report,
            "Failed to backup previous cyclopedia map asset files.",
        );
        return report;
    }
    if !backup_catalog_file_if_replaced(
        &base_path,
        &backup_run_path,
        &output_catalog.map_file_name,
        &map_data_file_name,
    ) {
        fail(
            &mut report,
            "Failed to backup previous cyclopedia mapdata protobuf file.",
        );
        return report;
    }
    if !backup_stale_catalog_data_files(&base_path, &backup_run_path, "map", &map_data_file_name) {
        fail(
            &mut report,
            "Failed to backup stale cyclopedia mapdata protobuf files.",
        );
        return report;
    }
    if !backup_stale_asset_files(
        &base_path,
        &backup_run_path,
        &asset_file_names,
        &asset_replacement_keys,
    ) {
        fail(
            &mut report,
            "Failed to backup stale cyclopedia asset files.",
        );
        return report;
    }
    if !backup_file_if_exists(&map_data_path, &base_path, &backup_run_path) {
        fail(
            &mut report,
            "Failed to create backup for cyclopedia mapdata protobuf file.",
        );
        return report;
    }
    if std::fs::write(&map_data_path, &map_data_bytes).is_err() {
        fail(
            &mut report,
            "Failed to save cyclopedia mapdata protobuf file.",
        );
        return report;
    }

    let total_assets = assets.len().max(1);
    for (index, (relative, bytes)) in assets.iter().enumerate() {
        let target = base_path.join(relative);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if !backup_file_if_exists(&target, &base_path, &backup_run_path) {
            fail(
                &mut report,
                "Failed to create backup for cyclopedia asset file.",
            );
            return report;
        }
        if std::fs::write(&target, bytes).is_err() {
            fail(&mut report, "Failed to save cyclopedia asset file.");
            return report;
        }
        report.assets_written += 1;
        let done = 96 + ((index + 1) * 3 / total_assets) as i32;
        let spinner = PROGRESS_SPINNER[(index + 1) % PROGRESS_SPINNER.len()];
        let message = format!(
            "Writing assets... ({}/{}) [{}]",
            index + 1,
            total_assets,
            spinner
        );
        if !report_progress(done, &message, progress) {
            fail(&mut report, "Cyclopedia export cancelled.");
            return report;
        }
    }

    let Ok(written) = MapData::decode(&map_data_bytes) else {
        fail(
            &mut report,
            "Failed to validate written cyclopedia mapdata protobuf content.",
        );
        return report;
    };
    if !restore_map_assets(
        &base_path,
        &backup_run_path,
        template_base_path.as_deref(),
        &written,
        false,
    ) {
        fail(
            &mut report,
            "Failed to restore referenced cyclopedia map asset files.",
        );
        return report;
    }

    // A staticmapdata the output catalog does not name yet is
    // copied over from the client assets.
    let mut static_map_data_file_name = output_catalog.static_map_data_file_name.clone();
    if static_map_data_file_name.is_empty() {
        static_map_data_file_name = source_catalog.static_map_data_file_name.clone();
        if !static_map_data_file_name.is_empty() {
            if let Some(client_assets) = &client_assets_path {
                let source = client_assets.join(&static_map_data_file_name);
                let target = base_path.join(&static_map_data_file_name);
                if source.exists() {
                    let same = std::fs::canonicalize(&source)
                        .ok()
                        .zip(std::fs::canonicalize(&target).ok())
                        .is_some_and(|(a, b)| a == b);
                    if !same {
                        if let Some(parent) = target.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if !backup_file_if_exists(&target, &base_path, &backup_run_path) {
                            fail(
                                &mut report,
                                "Failed to create backup for staticmapdata file.",
                            );
                            return report;
                        }
                        if std::fs::copy(&source, &target).is_err() {
                            fail(&mut report, "Failed to copy staticmapdata file.");
                            return report;
                        }
                    }
                }
            }
        }
    }
    report.static_map_data_file_name = static_map_data_file_name.clone();

    let mut updated_catalog = output_catalog;
    updated_catalog.map_file_name = map_data_file_name;
    if !static_map_data_file_name.is_empty() {
        updated_catalog.static_map_data_file_name = static_map_data_file_name;
    }
    if !update_catalog_files(&base_path, &updated_catalog, &backup_run_path) {
        fail(
            &mut report,
            "Failed to update catalog-content.json for cyclopedia map export.",
        );
        return report;
    }
    if !report_progress(99, "Cyclopedia export completed. [|]", progress) {
        fail(&mut report, "Cyclopedia export cancelled.");
        return report;
    }
    report.success = true;
    report
}

// ---- backup snapshot restore (main_menubar.cpp) -------------------------

/// `AssetsBackupSnapshot`: one restorable `bkps` snapshot — a
/// timestamped run directory, or the legacy flat `.bkp` files
/// directly under `bkps/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetsBackupSnapshot {
    pub root_path: PathBuf,
    pub label: String,
    pub file_count: usize,
    pub legacy: bool,
}

/// Outcome of [`restore_backup_snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreBackupReport {
    pub restored_file_count: usize,
    pub safety_snapshot_path: PathBuf,
}

fn is_safe_relative_backup_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn is_backup_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "bkp")
}

fn collect_backup_files(root: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if recursive {
                collect_backup_files(&path, true, out);
            }
        } else if path.is_file() && is_backup_file(&path) {
            out.push(path);
        }
    }
}

fn count_backup_files(root: &Path, legacy: bool) -> usize {
    if root.as_os_str().is_empty() || !root.exists() {
        return 0;
    }
    let mut files = Vec::new();
    collect_backup_files(root, !legacy, &mut files);
    files.len()
}

/// `collectBackupSnapshots`: the legacy flat backup (when `bkps/`
/// itself holds `.bkp` files) plus every snapshot subdirectory
/// holding at least one, newest first with the legacy snapshot
/// last. Empty when there is nothing restorable.
pub fn collect_backup_snapshots(base_path: &Path) -> Vec<AssetsBackupSnapshot> {
    let backup_root = base_path.join("bkps");
    if !backup_root.is_dir() {
        return Vec::new();
    }
    let mut snapshots = Vec::new();
    let legacy_count = count_backup_files(&backup_root, true);
    if legacy_count > 0 {
        snapshots.push(AssetsBackupSnapshot {
            root_path: backup_root.clone(),
            label: format!("legacy flat backup ({legacy_count} files)"),
            file_count: legacy_count,
            legacy: true,
        });
    }
    if let Ok(entries) = std::fs::read_dir(&backup_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let file_count = count_backup_files(&path, false);
            if file_count == 0 {
                continue;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            snapshots.push(AssetsBackupSnapshot {
                label: format!("{name} ({file_count} files)"),
                root_path: path,
                file_count,
                legacy: false,
            });
        }
    }
    snapshots.sort_by(|left, right| {
        if left.legacy != right.legacy {
            return left.legacy.cmp(&right.legacy);
        }
        let left_time = std::fs::metadata(&left.root_path).and_then(|m| m.modified());
        let right_time = std::fs::metadata(&right.root_path).and_then(|m| m.modified());
        if let (Ok(left_time), Ok(right_time)) = (left_time, right_time) {
            if left_time != right_time {
                return right_time.cmp(&left_time);
            }
        }
        right.label.cmp(&left.label)
    });
    snapshots
}

/// `collectBackupFilesForSnapshot`: the snapshot's `.bkp` files,
/// `catalog-content.json.bkp` last so the catalog lands after the
/// files it names.
fn collect_backup_files_for_snapshot(snapshot: &AssetsBackupSnapshot) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if snapshot.root_path.as_os_str().is_empty() || !snapshot.root_path.exists() {
        return files;
    }
    collect_backup_files(&snapshot.root_path, !snapshot.legacy, &mut files);
    files.sort_by(|left, right| {
        let left_catalog = left
            .file_name()
            .is_some_and(|n| n == "catalog-content.json.bkp");
        let right_catalog = right
            .file_name()
            .is_some_and(|n| n == "catalog-content.json.bkp");
        if left_catalog != right_catalog {
            return left_catalog.cmp(&right_catalog);
        }
        left.to_string_lossy().cmp(&right.to_string_lossy())
    });
    files
}

/// `getRestoreRelativePath`: snapshot-relative path with the `.bkp`
/// suffix stripped, rejecting anything that could escape the base.
fn restore_relative_path(snapshot: &AssetsBackupSnapshot, backup_file: &Path) -> Option<PathBuf> {
    let relative = backup_file.strip_prefix(&snapshot.root_path).ok()?;
    if !is_safe_relative_backup_path(relative) || !is_backup_file(relative) {
        return None;
    }
    let filename = relative.file_name()?.to_str()?;
    let stripped = filename.strip_suffix(".bkp")?;
    if stripped.is_empty() {
        return None;
    }
    let relative = relative.with_file_name(stripped);
    is_safe_relative_backup_path(&relative).then_some(relative)
}

fn make_restore_backup_path(snapshot_path: &Path, relative_path: &Path) -> PathBuf {
    let mut backup_path = snapshot_path.join(relative_path);
    let filename = format!(
        "{}.bkp",
        backup_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    );
    backup_path.set_file_name(filename);
    backup_path
}

/// `backupExistingTargetBeforeRestore`: move the file about to be
/// overwritten into the safety snapshot (rename, else copy+remove).
fn backup_existing_target_before_restore(
    base_path: &Path,
    target_path: &Path,
    safety_snapshot_path: &Path,
) -> std::result::Result<(), String> {
    if !target_path.exists() {
        return Ok(());
    }
    let relative = target_path
        .strip_prefix(base_path)
        .ok()
        .filter(|path| is_safe_relative_backup_path(path))
        .ok_or_else(|| format!("Unsafe restore target path: {}", target_path.display()))?;
    let backup_path = make_restore_backup_path(safety_snapshot_path, relative);
    if let Some(parent) = backup_path.parent() {
        if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
            return Err(format!(
                "Failed to create restore safety backup folder: {}",
                parent.display()
            ));
        }
    }
    if std::fs::rename(target_path, &backup_path).is_ok() {
        return Ok(());
    }
    // `copy_file(..., none)`: an existing safety file is a failure.
    if backup_path.exists() || std::fs::copy(target_path, &backup_path).is_err() {
        return Err(format!(
            "Failed to backup current file before restore: {}",
            target_path.display()
        ));
    }
    if std::fs::remove_file(target_path).is_err() {
        return Err(format!(
            "Failed to remove current file before restore: {}",
            target_path.display()
        ));
    }
    Ok(())
}

/// `restoreBackupSnapshot`: copy every `.bkp` file of the snapshot
/// back over the assets base (catalog last), first moving each
/// overwritten file into a fresh `bkps/restore-<timestamp>` safety
/// snapshot. Errors carry the original's wording.
pub fn restore_backup_snapshot(
    base_path: &Path,
    snapshot: &AssetsBackupSnapshot,
) -> std::result::Result<RestoreBackupReport, String> {
    let backup_files = collect_backup_files_for_snapshot(snapshot);
    if backup_files.is_empty() {
        return Err("Selected backup snapshot has no restorable files.".to_owned());
    }
    let safety_snapshot_path = create_backup_run_path(&base_path.join("bkps"), "restore")
        .ok_or_else(|| "Failed to create restore safety backup snapshot.".to_owned())?;
    let mut restored_file_count = 0usize;
    for backup_file in &backup_files {
        let relative = restore_relative_path(snapshot, backup_file)
            .ok_or_else(|| format!("Unsafe backup file path: {}", backup_file.display()))?;
        let target_path = base_path.join(&relative);
        backup_existing_target_before_restore(base_path, &target_path, &safety_snapshot_path)?;
        if let Some(parent) = target_path.parent() {
            if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
                return Err(format!(
                    "Failed to create restore target folder: {}",
                    parent.display()
                ));
            }
        }
        if std::fs::copy(backup_file, &target_path).is_err() {
            return Err(format!(
                "Failed to restore backup file: {}",
                backup_file.display()
            ));
        }
        restored_file_count += 1;
    }
    Ok(RestoreBackupReport {
        restored_file_count,
        safety_snapshot_path,
    })
}

/// The house-name filter parsing of `selectStaticHouseExportFilter`:
/// names separated by comma, semicolon or line break, trimmed,
/// empties dropped.
pub fn parse_house_names_filter(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\n', '\r'])
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `buildStaticHouseExportSummary`: the export report as the
/// original's summary dialog text.
pub fn build_static_house_export_summary(report: &StaticHouseExportReport) -> String {
    let mut summary = String::new();
    summary += if report.success {
        "Static house export completed.\n\n"
    } else {
        "Static house export failed.\n\n"
    };
    if !report.output_base_path.is_empty() {
        summary += &format!("Output base: {}\n", report.output_base_path);
        summary += &format!("Backups: {}/bkps\n", report.output_base_path);
    }
    if !report.static_data_file_name.is_empty() {
        summary += &format!("staticdata file: {}\n", report.static_data_file_name);
    }
    if !report.static_map_data_file_name.is_empty() {
        summary += &format!("staticmapdata file: {}\n", report.static_map_data_file_name);
    }
    summary += "\nExport mode: ";
    summary += if report.filtered {
        "specific houses\n"
    } else {
        "all houses\n"
    };
    if report.filtered {
        summary += &format!("Requested house names: {}\n", report.selected_filter_count);
        summary += &format!(
            "Matched house names on map: {}\n",
            report.matched_filter_count
        );
    }
    summary += &format!("Total houses on map: {}\n\n", report.map_houses_total);
    summary += "Counts:\n";
    summary += &format!(
        " - staticdata: generated={}, final={}\n",
        report.static_data_generated_houses, report.static_data_final_houses
    );
    summary += &format!(
        " - staticmapdata: attempted={}, generated={}, final={}\n\n",
        report.static_map_attempted_houses,
        report.static_map_generated_houses,
        report.static_map_final_houses
    );
    if !report.failed_static_map_houses.is_empty() {
        summary += &format!(
            "Houses with staticmap build failure ({}):\n",
            report.failed_static_map_houses.len()
        );
        for name in report.failed_static_map_houses.iter().take(20) {
            summary += &format!(" - {name}\n");
        }
        if report.failed_static_map_houses.len() > 20 {
            summary += &format!(
                " - ... and {} more\n",
                report.failed_static_map_houses.len() - 20
            );
        }
        summary += "\n";
    }
    if !report.errors.is_empty() {
        summary += &format!("Errors/Warnings ({}):\n", report.errors.len());
        for error in report.errors.iter().take(20) {
            summary += &format!(" - {error}\n");
        }
        if report.errors.len() > 20 {
            summary += &format!(" - ... and {} more\n", report.errors.len() - 20);
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::ItemType;
    use crate::static_data::{ProtoPosition, StaticHouse};
    use rme_core::{House, Item, Position, Tile};

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        assert_eq!(
            extract_sha256_from_filename(Path::new(&format!(
                "staticdata-{}.dat",
                sha256_hex(b"x")
            ))),
            Some(sha256_hex(b"x"))
        );
        assert_eq!(
            extract_sha256_from_filename(Path::new("staticdata.dat")),
            None
        );
    }

    fn map_with_house() -> (Map, ItemDatabase) {
        let mut map = Map::default();
        map.houses.push(House {
            id: 7,
            name: "Beach House".to_owned(),
            exit: Position::new(101, 102, 7),
            rent: 500,
            guildhall: false,
            town_id: 0,
            client_id: 0,
            beds: 3,
        });
        let mut tile = Tile {
            house_id: Some(7),
            ground: Some(Item::new(100)),
            ..Tile::default()
        };
        tile.items = vec![];
        map.tiles.insert(Position::new(100, 100, 7), tile);
        let mut database = ItemDatabase::new();
        database.insert(ItemType {
            id: 100,
            client_id: 1000,
            ..ItemType::default()
        });
        (map, database)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rme-cyclopedia-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn export_without_template_writes_hash_files_and_catalog() {
        let (map, database) = map_with_house();
        let dir = temp_dir("plain");
        // A stale hash-named file must move into the snapshot.
        let stale = catalog_data_filename("staticdata", b"old");
        std::fs::write(dir.join(&stale), b"old").unwrap();

        let report = save_static_data(&map, &database, &dir, None, &[]);
        assert!(report.success, "{:?}", report.errors);
        assert_eq!(report.static_data_final_houses, 1);
        assert_eq!(report.static_map_final_houses, 1);
        // No template: the original still reports that as an error.
        assert_eq!(report.errors.len(), 1);
        for name in [
            &report.static_data_file_name,
            &report.static_map_data_file_name,
        ] {
            let bytes = std::fs::read(dir.join(name)).unwrap();
            assert_eq!(
                &catalog_data_filename(name.split('-').next().unwrap(), &bytes),
                name
            );
        }
        assert!(!dir.join(&stale).exists());
        let catalog = load_catalog_files(&dir).unwrap();
        assert_eq!(catalog.static_data_file_name, report.static_data_file_name);
        assert_eq!(
            catalog.static_map_data_file_name,
            report.static_map_data_file_name
        );
        // Snapshot holds the stale file with .bkp appended.
        let bkps = std::fs::read_dir(dir.join("bkps"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(bkps.join(format!("{stale}.bkp")).exists());

        // Second export: identical content, previous files backed up,
        // catalog unchanged in content.
        let report2 = save_static_data(&map, &database, &dir, None, &[]);
        assert!(report2.success, "{:?}", report2.errors);
        assert_eq!(report2.static_data_file_name, report.static_data_file_name);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_merges_template_and_remaps_ids() {
        let (map, database) = map_with_house();
        let dir = temp_dir("template");
        // Template: same house under CIP id 40503 (alias match via
        // dropped "house"? no — exact name), plus an unmatched one.
        let template = StaticData {
            houses: vec![
                StaticHouse {
                    house_id: Some(40503),
                    name: Some("Beach House".into()),
                    price: Some(1),
                    beds: Some(1),
                    position: Some(ProtoPosition::new(200, 200, 7)),
                    city: Some("Thais".into()),
                    ..StaticHouse::default()
                },
                StaticHouse {
                    house_id: Some(40504),
                    name: Some("Far Away".into()),
                    ..StaticHouse::default()
                },
            ],
            unknown_fields: Vec::new(),
        };
        std::fs::write(dir.join("staticdata.dat"), template.encode()).unwrap();

        let report = save_static_data(&map, &database, &dir, None, &[]);
        assert!(report.success, "{:?}", report.errors);
        assert_eq!(report.static_data_final_houses, 2);
        let bytes = std::fs::read(dir.join(&report.static_data_file_name)).unwrap();
        let merged = StaticData::decode(&bytes).unwrap();
        assert_eq!(merged.houses[0].house_id, Some(40503));
        // Template position/city kept, generated beds/price win.
        assert_eq!(
            merged.houses[0].position,
            Some(ProtoPosition::new(200, 200, 7))
        );
        assert_eq!(
            merged.houses[0].city.as_ref().map(|city| city.as_bytes()),
            Some(&b"Thais"[..])
        );
        assert_eq!(merged.houses[0].beds, Some(3));
        assert_eq!(merged.houses[0].price, Some(500));
        // Preview id remapped 7 -> 40503, ordered by staticdata.
        let map_bytes = std::fs::read(dir.join(&report.static_map_data_file_name)).unwrap();
        let previews = StaticMapData::decode(&map_bytes).unwrap();
        assert_eq!(previews.houses.len(), 1);
        assert_eq!(previews.houses[0].house_id, Some(40503));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn catalog_upsert_preserves_other_entries() {
        let dir = temp_dir("catalog");
        std::fs::write(
            dir.join("catalog-content.json"),
            "[{\"type\":\"appearances\",\"file\":\"appearances.dat\",\"v\":1626983080611305.8},{\"type\":\"staticdata\",\"file\":\"old.dat\"}]\n",
        )
        .unwrap();
        let run = create_backup_run_path(&dir.join("bkps"), "export").unwrap();
        let files = CatalogFiles {
            static_data_file_name: "staticdata-new.dat".to_owned(),
            ..CatalogFiles::default()
        };
        assert!(update_catalog_files(&dir, &files, &run));
        let text = std::fs::read_to_string(dir.join("catalog-content.json")).unwrap();
        assert!(text.contains("appearances.dat"));
        assert!(text.contains("staticdata-new.dat"));
        // Preserved float entries respell with nlohmann's
        // Grisu2 (dump(2)), not serde_json/ryu.
        assert!(text.contains("1.6269830806113057e+15"), "{text}");
        assert!(run.join("catalog-content.json.bkp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_template_map_data_preserves_subarea_only() {
        use crate::map_data::{asset_type, AreaData, MapAsset, MapPosition, NpcData};
        let asset = |kind: i32, name: &str| MapAsset {
            asset_type: Some(kind),
            filename: Some(name.into()),
            ..MapAsset::default()
        };
        let template = MapData {
            area_data: vec![AreaData {
                area_id: Some(1),
                name: Some("Thais".into()),
                ..AreaData::default()
            }],
            npc_data: vec![NpcData {
                name: Some("Cipfried".into()),
                ..NpcData::default()
            }],
            map_assets: vec![
                asset(asset_type::SUBAREA, "subarea-1.bmp.lzma"),
                asset(asset_type::MINIMAP, "old-minimap.bmp.lzma"),
            ],
            top_left_edge: Some(MapPosition::new(1, 2, 0)),
            unknown_fields: vec![vec![0xF8, 0x01]],
            ..MapData::default()
        };
        let generated = MapData {
            map_assets: vec![asset(asset_type::MINIMAP, "minimap-new.bmp.lzma")],
            navigation_assets: vec![asset(asset_type::MINIMAP, "navigation-new.bmp.lzma")],
            top_left_edge: Some(MapPosition::new(100, 100, 0)),
            ..MapData::default()
        };
        let merged = merge_template_map_data(&template, &generated);
        assert_eq!(merged.area_data.len(), 1);
        assert_eq!(merged.npc_data.len(), 1);
        let names: Vec<_> = merged
            .map_assets
            .iter()
            .filter_map(|a| a.filename.as_ref().map(|name| name.as_bytes()))
            .collect();
        assert_eq!(
            names,
            [&b"subarea-1.bmp.lzma"[..], &b"minimap-new.bmp.lzma"[..]]
        );
        assert_eq!(merged.navigation_assets.len(), 1);
        assert_eq!(merged.top_left_edge, generated.top_left_edge);
        // Template bottom edge absent in both stays absent; top-level
        // unknown fields drop like the original's fresh MapData.
        assert!(merged.bottom_right_edge.is_none());
        assert!(merged.unknown_fields.is_empty());
        // Replacement keys.
        let hash = "a".repeat(64);
        assert_eq!(
            asset_replacement_key(Path::new(&format!(
                "minimap-64-0003-0003-07-{hash}.bmp.lzma"
            ))),
            Some("minimap-64-0003-0003-07".to_owned())
        );
        assert_eq!(
            asset_replacement_key(Path::new("minimap-64-0003.bmp.lzma")),
            None
        );
        assert_eq!(
            asset_replacement_key(Path::new(&format!("other-{hash}.bmp.lzma"))),
            None
        );
    }

    #[test]
    fn mapdata_export_merges_template_restores_subarea_and_backs_up_stale() {
        use crate::map_data::{asset_type, AreaData, MapAsset};
        use crate::minimap::{MinimapDatabase, MinimapItemInfo};
        let mut map = Map::default();
        map.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                ground: Some(Item::new(100)),
                ..Tile::default()
            },
        );
        let mut minimap = MinimapDatabase::new();
        minimap.insert(
            100,
            MinimapItemInfo {
                color: 30,
                ground_speed: 100,
                ..MinimapItemInfo::default()
            },
        );
        let dir = temp_dir("mapdata");
        // Template in the output dir (default map.dat name): area +
        // subarea asset whose file lives only in a previous backup
        // snapshot, so the restore must pull it from bkps.
        let template = MapData {
            area_data: vec![AreaData {
                area_id: Some(9),
                name: Some("Venore".into()),
                ..AreaData::default()
            }],
            map_assets: vec![MapAsset {
                asset_type: Some(asset_type::SUBAREA),
                filename: Some("subarea-9.bmp.lzma".into()),
                ..MapAsset::default()
            }],
            ..MapData::default()
        };
        std::fs::write(dir.join("map.dat"), template.encode()).unwrap();
        let old_run = dir.join("bkps").join("export-2000-01-01_00-00-00");
        std::fs::create_dir_all(&old_run).unwrap();
        std::fs::write(old_run.join("subarea-9.bmp.lzma.bkp"), b"subarea-bytes").unwrap();
        // A stale hash-named map file and a stale asset sharing a
        // replacement key with the coming export (chunk at 100,100
        // floor 7, coarsest layer: minimap-64-0003-0003-07).
        let stale_map = catalog_data_filename("map", b"old-map");
        std::fs::write(dir.join(&stale_map), b"old-map").unwrap();
        let stale_asset = format!("minimap-64-0003-0003-07-{}.bmp.lzma", "b".repeat(64));
        std::fs::write(dir.join(&stale_asset), b"stale").unwrap();

        let mut progress = |_done: i32, _message: &str| true;
        let report = save_cyclopedia_map_data(&map, &minimap, None, &dir, None, &mut progress);
        assert!(report.success, "{:?}", report.errors);
        assert!(report.template_merged);
        assert!(report.assets_written > 0);
        assert_eq!(
            std::fs::read(dir.join("subarea-9.bmp.lzma")).unwrap(),
            b"subarea-bytes"
        );
        assert!(!dir.join(&stale_map).exists());
        assert!(!dir.join(&stale_asset).exists());
        let bytes = std::fs::read(dir.join(&report.map_data_file_name)).unwrap();
        assert_eq!(
            catalog_data_filename("map", &bytes),
            report.map_data_file_name
        );
        let written = MapData::decode(&bytes).unwrap();
        assert_eq!(written.area_data.len(), 1);
        assert_eq!(
            written.map_assets[0]
                .filename
                .as_ref()
                .map(|name| name.as_bytes()),
            Some(&b"subarea-9.bmp.lzma"[..])
        );
        // Every referenced generated asset exists on disk.
        for asset in written.map_assets.iter().chain(&written.navigation_assets) {
            let name = asset.filename.as_ref().unwrap();
            assert!(dir.join(Path::new(name)).exists(), "{name}");
        }
        let catalog = load_catalog_files(&dir).unwrap();
        assert_eq!(catalog.map_file_name, report.map_data_file_name);

        // Re-export: previous map + its assets are backed up, the
        // catalog still points at the (identical) hash name.
        let report2 = save_cyclopedia_map_data(&map, &minimap, None, &dir, None, &mut progress);
        assert!(report2.success, "{:?}", report2.errors);
        assert_eq!(report2.map_data_file_name, report.map_data_file_name);
        assert!(dir.join(&report2.map_data_file_name).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mapdata_export_copies_staticmapdata_from_client_assets() {
        use crate::minimap::{MinimapDatabase, MinimapItemInfo};
        let mut map = Map::default();
        map.tiles.insert(
            Position::new(100, 100, 7),
            Tile {
                ground: Some(Item::new(100)),
                ..Tile::default()
            },
        );
        let mut minimap = MinimapDatabase::new();
        minimap.insert(
            100,
            MinimapItemInfo {
                color: 30,
                ..MinimapItemInfo::default()
            },
        );
        let dir = temp_dir("mapdata-out");
        let client = temp_dir("mapdata-client");
        std::fs::write(
            client.join("catalog-content.json"),
            "[{\"type\":\"staticmapdata\",\"file\":\"staticmapdata-abc.dat\"}]\n",
        )
        .unwrap();
        std::fs::write(client.join("staticmapdata-abc.dat"), b"previews").unwrap();
        let mut progress = |_done: i32, _message: &str| true;
        let report =
            save_cyclopedia_map_data(&map, &minimap, None, &dir, Some(&client), &mut progress);
        assert!(report.success, "{:?}", report.errors);
        assert_eq!(report.static_map_data_file_name, "staticmapdata-abc.dat");
        assert_eq!(
            std::fs::read(dir.join("staticmapdata-abc.dat")).unwrap(),
            b"previews"
        );
        let catalog = load_catalog_files(&dir).unwrap();
        assert_eq!(catalog.static_map_data_file_name, "staticmapdata-abc.dat");
        // Cancelled progress fails before writing anything.
        let dir2 = temp_dir("mapdata-cancel");
        let mut cancel = |_done: i32, _message: &str| false;
        let report = save_cyclopedia_map_data(&map, &minimap, None, &dir2, None, &mut cancel);
        assert!(!report.success);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&client);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn backup_snapshots_collect_sort_and_restore_with_safety() {
        let dir = temp_dir("restore");
        // No bkps yet: nothing restorable.
        assert!(collect_backup_snapshots(&dir).is_empty());

        // Current assets plus two run snapshots and a legacy flat
        // backup; an empty run directory is skipped.
        std::fs::write(dir.join("catalog-content.json"), b"current catalog").unwrap();
        std::fs::write(dir.join("map-new.dat"), b"current map").unwrap();
        let bkps = dir.join("bkps");
        let older = bkps.join("export-2026-12-18_10-00-00");
        std::fs::create_dir_all(&older).unwrap();
        std::fs::write(older.join("catalog-content.json.bkp"), b"older catalog").unwrap();
        std::fs::create_dir_all(bkps.join("export-empty")).unwrap();
        std::fs::write(bkps.join("legacy.dat.bkp"), b"legacy").unwrap();
        // Let mtimes separate so newest-first is observable.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let newer = bkps.join("export-2026-12-19_10-00-00");
        std::fs::create_dir_all(newer.join("sub")).unwrap();
        std::fs::write(newer.join("catalog-content.json.bkp"), b"restored catalog").unwrap();
        std::fs::write(newer.join("map-new.dat.bkp"), b"restored map").unwrap();
        std::fs::write(newer.join("sub").join("asset.dat.bkp"), b"restored asset").unwrap();
        std::fs::write(newer.join("not-a-backup.txt"), b"ignored").unwrap();

        let snapshots = collect_backup_snapshots(&dir);
        assert_eq!(snapshots.len(), 3, "{snapshots:?}");
        assert_eq!(snapshots[0].label, "export-2026-12-19_10-00-00 (3 files)");
        assert_eq!(snapshots[1].label, "export-2026-12-18_10-00-00 (1 files)");
        assert_eq!(snapshots[2].label, "legacy flat backup (1 files)");
        assert!(snapshots[2].legacy);

        // Restore the newest: files land (nested dirs recreated),
        // overwritten current files move to the safety snapshot,
        // the snapshot itself is copied, not consumed.
        let report = restore_backup_snapshot(&dir, &snapshots[0]).unwrap();
        assert_eq!(report.restored_file_count, 3);
        assert_eq!(
            std::fs::read(dir.join("catalog-content.json")).unwrap(),
            b"restored catalog"
        );
        assert_eq!(
            std::fs::read(dir.join("map-new.dat")).unwrap(),
            b"restored map"
        );
        assert_eq!(
            std::fs::read(dir.join("sub").join("asset.dat")).unwrap(),
            b"restored asset"
        );
        assert!(report
            .safety_snapshot_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("restore-"));
        assert_eq!(
            std::fs::read(report.safety_snapshot_path.join("catalog-content.json.bkp")).unwrap(),
            b"current catalog"
        );
        assert_eq!(
            std::fs::read(report.safety_snapshot_path.join("map-new.dat.bkp")).unwrap(),
            b"current map"
        );
        assert!(newer.join("catalog-content.json.bkp").exists());

        // Legacy flat restore only takes the flat files.
        let legacy = collect_backup_snapshots(&dir)
            .into_iter()
            .find(|snapshot| snapshot.legacy)
            .unwrap();
        let report = restore_backup_snapshot(&dir, &legacy).unwrap();
        assert_eq!(report.restored_file_count, 1);
        assert_eq!(std::fs::read(dir.join("legacy.dat")).unwrap(), b"legacy");

        // An emptied snapshot reports the original wording.
        let empty = AssetsBackupSnapshot {
            root_path: bkps.join("export-empty"),
            label: "export-empty (0 files)".to_owned(),
            file_count: 0,
            legacy: false,
        };
        assert_eq!(
            restore_backup_snapshot(&dir, &empty).unwrap_err(),
            "Selected backup snapshot has no restorable files."
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn house_filter_parse_and_static_summary_wording() {
        assert_eq!(
            parse_house_names_filter("Coastwood 3\nCoastwood 4, Beach House;  \r\n\n"),
            vec!["Coastwood 3", "Coastwood 4", "Beach House"]
        );
        assert!(parse_house_names_filter(" ,; \n").is_empty());

        let report = StaticHouseExportReport {
            success: true,
            filtered: true,
            selected_filter_count: 2,
            matched_filter_count: 1,
            map_houses_total: 5,
            static_data_generated_houses: 1,
            static_data_final_houses: 3,
            static_map_attempted_houses: 1,
            static_map_generated_houses: 1,
            static_map_final_houses: 3,
            failed_static_map_houses: (0..25).map(|i| format!("House {i}")).collect(),
            errors: vec!["a warning".to_owned()],
            output_base_path: "/assets".to_owned(),
            static_data_file_name: "staticdata-x.dat".to_owned(),
            static_map_data_file_name: "staticmapdata-y.dat".to_owned(),
        };
        let summary = build_static_house_export_summary(&report);
        assert!(
            summary.starts_with(
                "Static house export completed.\n\nOutput base: /assets\nBackups: /assets/bkps\n\
             staticdata file: staticdata-x.dat\nstaticmapdata file: staticmapdata-y.dat\n\n\
             Export mode: specific houses\nRequested house names: 2\n\
             Matched house names on map: 1\nTotal houses on map: 5\n\nCounts:\n\
             \x20- staticdata: generated=1, final=3\n\
             \x20- staticmapdata: attempted=1, generated=1, final=3\n\n"
            ),
            "{summary}"
        );
        assert!(summary.contains("Houses with staticmap build failure (25):\n"));
        assert!(summary.contains(" - House 19\n - ... and 5 more\n"));
        assert!(!summary.contains("House 20"));
        assert!(summary.ends_with("Errors/Warnings (1):\n - a warning\n"));

        let failed = build_static_house_export_summary(&StaticHouseExportReport::default());
        assert!(failed.starts_with("Static house export failed.\n\n\nExport mode: all houses\n"));
    }
}
