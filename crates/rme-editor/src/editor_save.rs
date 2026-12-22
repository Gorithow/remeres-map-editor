//! `Editor::saveMap`'s backup protocol (editor.cpp), headless.
//!
//! Before the actual write the original renames the current map
//! (and, for OTBM, the external house/spawn/npc/zones XML) to
//! `<stem>.<ext>~` temporary backups and drops a `.saving.txt`
//! marker in the local data directory listing the first four
//! backup paths — zones are renamed but never listed, so crash
//! recovery never restores them. On failure the backups are
//! renamed back; on success they are either moved into a
//! `backups/` folder with a date suffix (`ALWAYS_MAKE_BACKUP`)
//! or deleted. The marker is removed either way, and
//! `deleteOldBackups` prunes the backups folder afterwards.
//!
//! Quirks kept: `save_as` can never be true in the original
//! (it is only assigned when the filename is empty, comparing
//! the map filename with itself), so permanent backups are made
//! on Save As too; restore/permanent names use only the file
//! stem, dropping any subdirectory an external filename had;
//! the date suffix zero-pads the month only below October and
//! nothing else. All renames/removes are unchecked, as upstream.
//!
//! The legacy OTMM path never went through `Editor::saveMap`
//! (dead code upstream); here it gets the map-file-only variant
//! of the same protocol instead of risking the external XML.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// External XML filenames from the map header (`map.housefile`
/// and friends); empty means unset, as in the original where an
/// empty name simply never exists on disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExternalNames {
    pub house: String,
    pub spawn_monster: String,
    pub spawn_npc: String,
    pub zones: String,
}

/// The temporary backup paths; empty string = no backup was
/// made (file did not exist), exactly the original's locals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveBackups {
    pub otbm: String,
    pub house: String,
    pub spawn: String,
    pub spawn_npc: String,
    pub zones: String,
}

/// One in-flight save: everything `finish_save` needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveSession {
    /// Directory of the map file, with trailing separator
    /// semantics of `wxPATH_GET_SEPARATOR` (empty when the save
    /// path has no parent).
    pub map_dir: PathBuf,
    /// Map file stem (`converter.GetName()`).
    pub stem: String,
    /// Map extension actually written: `otbm`, `otgz` or the
    /// OTMM extension variant.
    pub extension: String,
    pub backups: SaveBackups,
    /// External stems, for restore/permanent naming.
    house_stem: String,
    spawn_stem: String,
    spawn_npc_stem: String,
    zones_stem: String,
    marker: PathBuf,
}

/// `map.unnamed` first save: auxiliary filenames derived from
/// the chosen map name, in the original's assignment order
/// (monster, npc, house, zones).
pub fn unnamed_aux_names(stem: &str) -> ExternalNames {
    ExternalNames {
        house: format!("{stem}-house.xml"),
        spawn_monster: format!("{stem}-monster.xml"),
        spawn_npc: format!("{stem}-npc.xml"),
        zones: format!("{stem}-zones.xml"),
    }
}

fn stem_of(name: &str) -> String {
    Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Rename `source` to `backup` if it exists, removing a stale
/// backup first; returns the backup path or empty.
fn make_temp_backup(source: &Path, backup: PathBuf) -> String {
    if !source.exists() {
        return String::new();
    }
    let _ = std::fs::remove_file(&backup);
    let _ = std::fs::rename(source, &backup);
    backup.to_string_lossy().into_owned()
}

/// Phase 1 of `Editor::saveMap`: temporary backups + marker.
/// `external` is `None` for OTGZ (XML lives in the archive) and
/// OTMM (map file only).
pub fn begin_save(savefile: &Path, external: Option<&ExternalNames>, marker: &Path) -> SaveSession {
    let map_dir = savefile.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = savefile
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let raw_extension = savefile
        .extension()
        .map(|ext| ext.to_string_lossy().into_owned())
        .unwrap_or_default();
    // The original compares `converter.GetExt() == "otgz"`
    // case-sensitively and otherwise always writes `.otbm~`
    // (restore and permanent names likewise); only the legacy
    // OTMM deviation keeps its own extension.
    let extension = if raw_extension == "otgz" {
        "otgz".to_owned()
    } else if raw_extension.eq_ignore_ascii_case("otmm") {
        "otmm".to_owned()
    } else {
        "otbm".to_owned()
    };
    let mut backups = SaveBackups {
        otbm: make_temp_backup(savefile, map_dir.join(format!("{stem}.{extension}~"))),
        ..SaveBackups::default()
    };
    let (mut house_stem, mut spawn_stem, mut spawn_npc_stem, mut zones_stem) =
        (String::new(), String::new(), String::new(), String::new());
    if let Some(external) = external {
        house_stem = stem_of(&external.house);
        spawn_stem = stem_of(&external.spawn_monster);
        spawn_npc_stem = stem_of(&external.spawn_npc);
        zones_stem = stem_of(&external.zones);
        backups.house = make_temp_backup(
            &map_dir.join(&external.house),
            map_dir.join(format!("{house_stem}.xml~")),
        );
        backups.spawn = make_temp_backup(
            &map_dir.join(&external.spawn_monster),
            map_dir.join(format!("{spawn_stem}.xml~")),
        );
        backups.spawn_npc = make_temp_backup(
            &map_dir.join(&external.spawn_npc),
            map_dir.join(format!("{spawn_npc_stem}.xml~")),
        );
        backups.zones = make_temp_backup(
            &map_dir.join(&external.zones),
            map_dir.join(format!("{zones_stem}.xml~")),
        );
    }
    // The marker lists four backups; zones are omitted.
    if let Some(parent) = marker.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(
        marker,
        format!(
            "{}\n{}\n{}\n{}\n",
            backups.otbm, backups.house, backups.spawn, backups.spawn_npc
        ),
    );
    SaveSession {
        map_dir,
        stem,
        extension,
        backups,
        house_stem,
        spawn_stem,
        spawn_npc_stem,
        zones_stem,
        marker: marker.to_path_buf(),
    }
}

/// The permanent-backup date suffix: `YYYY-MM-D-H-M-S` with the
/// month zero-padded only when `tm_mon < 9` (January–September)
/// and day/hour/minute/second never padded. `month` is 1-based.
pub fn backup_date_string(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> String {
    if month <= 9 {
        format!("{year}-0{month}-{day}-{hour}-{minute}-{second}")
    } else {
        format!("{year}-{month}-{day}-{hour}-{minute}-{second}")
    }
}

/// Civil date/time (UTC) from Unix seconds, for the backup
/// suffix; the original uses `localtime`, we have no tz database
/// headlessly, so the GUI passes UTC parts.
pub fn civil_from_unix(unix_seconds: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = unix_seconds.div_euclid(86_400);
    let secs = unix_seconds.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (y + i64::from(month <= 2)) as i32;
    (
        year,
        month,
        day,
        (secs / 3600) as u32,
        ((secs % 3600) / 60) as u32,
        (secs % 60) as u32,
    )
}

/// `Editor::deleteOldBackups`: with `DELETE_BACKUP_DAYS > 0`,
/// remove regular files in `backup_dir` whose age in whole days
/// (`hours / 24`, truncating) exceeds the limit. A missing
/// directory is the original's caught `filesystem_error`.
/// Returns the removed paths (the original prints them).
pub fn delete_old_backups(backup_dir: &Path, days_to_delete: i32, now: SystemTime) -> Vec<PathBuf> {
    if days_to_delete <= 0 {
        return Vec::new();
    }
    let mut deleted = Vec::new();
    let Ok(entries) = std::fs::read_dir(backup_dir) else {
        return deleted;
    };
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        let age_hours = match now.duration_since(modified) {
            Ok(age) => (age.as_secs() / 3600) as i64,
            // Future mtime: C++ duration_cast truncates toward
            // zero, so mirror with a negative hour count.
            Err(error) => -((error.duration().as_secs() / 3600) as i64),
        };
        if age_hours / 24 > i64::from(days_to_delete) {
            let path = entry.path();
            if std::fs::remove_file(&path).is_ok() {
                deleted.push(path);
            }
        }
    }
    deleted
}

/// Phase 2 of `Editor::saveMap`, after the write attempt.
/// `date` is the permanent-backup suffix (see
/// [`backup_date_string`]); `now` feeds `deleteOldBackups`,
/// which runs on success only, as upstream (failure returns
/// before it).
pub fn finish_save(
    session: &SaveSession,
    success: bool,
    always_make_backup: bool,
    delete_backup_days: i32,
    date: &str,
    now: SystemTime,
) {
    let backups = &session.backups;
    if !success {
        // Rename the temporary backups back, stem-only targets.
        let restore = |backup: &str, target: PathBuf| {
            if !backup.is_empty() {
                let _ = std::fs::rename(backup, target);
            }
        };
        restore(
            &backups.otbm,
            session
                .map_dir
                .join(format!("{}.{}", session.stem, session.extension)),
        );
        restore(
            &backups.house,
            session.map_dir.join(format!("{}.xml", session.house_stem)),
        );
        restore(
            &backups.spawn,
            session.map_dir.join(format!("{}.xml", session.spawn_stem)),
        );
        restore(
            &backups.spawn_npc,
            session
                .map_dir
                .join(format!("{}.xml", session.spawn_npc_stem)),
        );
        restore(
            &backups.zones,
            session.map_dir.join(format!("{}.xml", session.zones_stem)),
        );
    }
    // Remove temporary save runfile, success or failure.
    let _ = std::fs::remove_file(&session.marker);
    if !success {
        return;
    }
    if always_make_backup {
        // `!save_as` is always true upstream (see module docs).
        let backup_dir = session.map_dir.join("backups");
        if !backup_dir.exists() {
            let _ = std::fs::create_dir(&backup_dir);
        }
        let move_backup = |backup: &str, target: PathBuf| {
            if !backup.is_empty() {
                let _ = std::fs::rename(backup, target);
            }
        };
        move_backup(
            &backups.otbm,
            backup_dir.join(format!("{}.{date}.{}", session.stem, session.extension)),
        );
        move_backup(
            &backups.house,
            backup_dir.join(format!("{}.{date}.xml", session.house_stem)),
        );
        move_backup(
            &backups.spawn,
            backup_dir.join(format!("{}.{date}.xml", session.spawn_stem)),
        );
        move_backup(
            &backups.spawn_npc,
            backup_dir.join(format!("{}.{date}.xml", session.spawn_npc_stem)),
        );
        move_backup(
            &backups.zones,
            backup_dir.join(format!("{}.{date}.xml", session.zones_stem)),
        );
    } else {
        for backup in [
            &backups.otbm,
            &backups.house,
            &backups.spawn,
            &backups.spawn_npc,
            &backups.zones,
        ] {
            if !backup.is_empty() {
                let _ = std::fs::remove_file(backup);
            }
        }
    }
    delete_old_backups(&session.map_dir.join("backups"), delete_backup_days, now);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rme-editor-save-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn names() -> ExternalNames {
        ExternalNames {
            house: "map-house.xml".into(),
            spawn_monster: "map-monster.xml".into(),
            spawn_npc: "map-npc.xml".into(),
            zones: "map-zones.xml".into(),
        }
    }

    #[test]
    fn begin_and_finish_success_deletes_temp_backups_and_marker() {
        let dir = temp_dir("success");
        let map = dir.join("map.otbm");
        std::fs::write(&map, b"old map").unwrap();
        std::fs::write(dir.join("map-house.xml"), b"old houses").unwrap();
        std::fs::write(dir.join("map-zones.xml"), b"old zones").unwrap();
        let marker = dir.join("data/.saving.txt");
        let session = begin_save(&map, Some(&names()), &marker);
        // Originals renamed away, marker lists four (no zones).
        assert!(!map.exists());
        assert_eq!(std::fs::read(dir.join("map.otbm~")).unwrap(), b"old map");
        let marker_text = std::fs::read_to_string(&marker).unwrap();
        let lines: Vec<&str> = marker_text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].ends_with("map.otbm~"));
        assert!(lines[1].ends_with("map-house.xml~"));
        assert_eq!(lines[2], "");
        assert_eq!(lines[3], "");
        assert!(session.backups.zones.ends_with("map-zones.xml~"));

        std::fs::write(&map, b"new map").unwrap();
        finish_save(
            &session,
            true,
            false,
            0,
            "2026-12-19-1-2-3",
            SystemTime::now(),
        );
        assert_eq!(std::fs::read(&map).unwrap(), b"new map");
        assert!(!dir.join("map.otbm~").exists());
        assert!(!dir.join("map-zones.xml~").exists());
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failure_restores_backups_and_removes_marker() {
        let dir = temp_dir("failure");
        let map = dir.join("map.otbm");
        std::fs::write(&map, b"old map").unwrap();
        std::fs::write(dir.join("map-house.xml"), b"old houses").unwrap();
        let marker = dir.join(".saving.txt");
        let session = begin_save(&map, Some(&names()), &marker);
        // Partial write, then failure: backups rename back over.
        std::fs::write(&map, b"partial").unwrap();
        std::fs::write(dir.join("map-house.xml"), b"partial").unwrap();
        finish_save(
            &session,
            false,
            true,
            30,
            "2026-12-19-1-2-3",
            SystemTime::now(),
        );
        assert_eq!(std::fs::read(&map).unwrap(), b"old map");
        assert_eq!(
            std::fs::read(dir.join("map-house.xml")).unwrap(),
            b"old houses"
        );
        assert!(!marker.exists());
        assert!(!dir.join("backups").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn permanent_backup_moves_to_dated_backups_dir() {
        let dir = temp_dir("permanent");
        let map = dir.join("map.otgz");
        std::fs::write(&map, b"old").unwrap();
        let marker = dir.join(".saving.txt");
        // OTGZ: no external backups.
        let session = begin_save(&map, None, &marker);
        assert!(session.backups.house.is_empty());
        std::fs::write(&map, b"new").unwrap();
        finish_save(
            &session,
            true,
            true,
            0,
            "2026-01-5-3-4-5",
            SystemTime::now(),
        );
        assert_eq!(
            std::fs::read(dir.join("backups/map.2026-01-5-3-4-5.otgz")).unwrap(),
            b"old"
        );
        assert!(!dir.join("map.otgz~").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn date_string_pads_month_only_below_october() {
        assert_eq!(backup_date_string(2026, 1, 5, 3, 4, 5), "2026-01-5-3-4-5");
        assert_eq!(
            backup_date_string(2026, 9, 30, 23, 59, 59),
            "2026-09-30-23-59-59"
        );
        assert_eq!(backup_date_string(2026, 10, 1, 0, 0, 0), "2026-10-1-0-0-0");
        assert_eq!(
            backup_date_string(2026, 12, 19, 15, 45, 4),
            "2026-12-19-15-45-4"
        );
    }

    #[test]
    fn civil_from_unix_matches_known_instants() {
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        // 2026-12-19 15:45:04 UTC.
        assert_eq!(civil_from_unix(1_797_695_104), (2026, 12, 19, 15, 45, 4));
        // Leap day 2024-02-29 12:00:00 UTC.
        assert_eq!(civil_from_unix(1_709_208_000), (2024, 2, 29, 12, 0, 0));
    }

    #[test]
    fn delete_old_backups_uses_whole_day_age() {
        let dir = temp_dir("prune");
        let old = dir.join("old.otbm");
        let fresh = dir.join("fresh.otbm");
        std::fs::write(&old, b"x").unwrap();
        std::fs::write(&fresh, b"x").unwrap();
        let now = SystemTime::now();
        // Age the "old" file by rewriting is not enough; use a
        // future `now` instead: both files are ~40 days old then,
        // but only files older than the limit in whole days go.
        let later = now + Duration::from_secs(40 * 86_400 + 3600);
        assert!(delete_old_backups(&dir, 0, later).is_empty());
        assert!(delete_old_backups(&dir, -1, later).is_empty());
        // 40 whole days > 39: both deleted; missing dir is fine.
        let deleted = delete_old_backups(&dir, 39, later);
        assert_eq!(deleted.len(), 2);
        assert!(delete_old_backups(&dir.join("nope"), 1, later).is_empty());
        // Boundary: exactly 40 whole days is not > 40.
        std::fs::write(&old, b"x").unwrap();
        assert!(delete_old_backups(&dir, 40, later).is_empty());
        assert!(old.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unnamed_aux_names_follow_original_order() {
        let aux = unnamed_aux_names("world");
        assert_eq!(aux.spawn_monster, "world-monster.xml");
        assert_eq!(aux.spawn_npc, "world-npc.xml");
        assert_eq!(aux.house, "world-house.xml");
        assert_eq!(aux.zones, "world-zones.xml");
    }

    #[test]
    fn backup_extension_is_otgz_only_for_exact_lowercase() {
        let dir = temp_dir("ext");
        for (file, backup) in [
            ("map.OTGZ", "map.otbm~"),
            ("map.txt", "map.otbm~"),
            ("map.otgz", "map.otgz~"),
            ("map.OTMM", "map.otmm~"),
        ] {
            let path = dir.join(file);
            std::fs::write(&path, b"old").unwrap();
            let session = begin_save(&path, None, &dir.join(".saving.txt"));
            assert!(session.backups.otbm.ends_with(backup), "{file}");
            finish_save(
                &session,
                false,
                false,
                0,
                "2026-1-1-0-0-0",
                SystemTime::now(),
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
