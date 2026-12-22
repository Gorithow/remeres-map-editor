//! Bootstrap import of the materials XML into SQLite, ported headlessly
//! from the anonymous-namespace helpers and the `Materials` methods
//! `initializeBrushDatabase`, `shouldSkipSqliteBootstrapImports`,
//! `bootstrapSqliteDatabase`, `migrateSingleBrushToSQLite`,
//! `migrateGroundsToSQLite`, `migrateWallsToSQLite`,
//! `migrateDecorativeBrushesToSQLite` and `migrateTilesetsToSQLite` in
//! `materials.cpp`.
//!
//! The original reads three globals: the `USE_SQLITE_MATERIALS` setting,
//! `GUI::GetDataDirectory()` (where `materials/materials.db` lives) and
//! `g_gui.getFoundDataDirectory()` (where the materials XML was found).
//! Here those are explicit fields of [`SqliteBootstrap`], and the global
//! `g_brush_database` is an explicit `&mut BrushDatabase` parameter.
//! Warnings are collected into a caller-provided `Vec<String>` exactly
//! as the original fills its `wxArrayString`; the original's
//! `bool` + `wxString &error` becomes `Result<_, String>` carrying the
//! same error text.
//!
//! Like the original, the import works on the raw XML (not the semantic
//! [`crate::materials::MaterialsDatabase`]): element names are compared
//! lower-cased (`as_lower_str`), attribute names are case-sensitive, and
//! attribute values follow pugixml's `as_int` / `as_bool` conversion.
//! One deviation: files are parsed with this crate's lenient
//! [`crate::parse_xml`] instead of pugixml, so some malformed XML that
//! pugixml would reject (and report as "could not read") is imported
//! best-effort instead. Missing files and a non-`materials` root are
//! reported with the original wording.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::brush_database::{
    BorderSetItemRecord, BorderSetRecord, BrushDatabase, BrushItemRecord, BrushLinkRecord,
    BrushRecord, CarpetNodeItemRecord, CarpetNodeRecord, DoodadAlternativeRecord,
    DoodadCompositeRecord, DoodadCompositeTileItemRecord, DoodadCompositeTileRecord,
    DoodadSingleItemRecord, GroundBorderCaseActionRecord, GroundBorderCaseConditionRecord,
    GroundBorderCaseRecord, GroundBrushBorderRecord, TableNodeItemRecord, TableNodeRecord,
    TilesetEntryRecord, TilesetSectionRecord, TilesetStorageRecord, WallPartDoorRecord,
    WallPartItemRecord, WallPartRecord,
};
use crate::XmlElement;

/// The error every entry point reports when the database is not open.
pub const DATABASE_NOT_OPEN_ERROR: &str = "SQLite brush database is not open.";

/// Outcome of [`SqliteBootstrap::should_skip_bootstrap_imports`]: the
/// original's `outSkip` plus its human-readable `reason`. When the
/// backend is disabled both are the defaults (`false`, empty), exactly
/// as the original leaves them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootstrapSkip {
    pub skip: bool,
    pub reason: String,
}

/// Headless equivalent of the `Materials` SQLite bootstrap state: the
/// `USE_SQLITE_MATERIALS` setting and the two data directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqliteBootstrap {
    /// `Config::USE_SQLITE_MATERIALS`. When `false`, every method is a
    /// successful no-op, as in the original.
    pub enabled: bool,
    /// `GUI::GetDataDirectory()`: `materials/materials.db` is created
    /// under this directory.
    pub data_directory: PathBuf,
    /// `g_gui.getFoundDataDirectory()`: the materials XML
    /// (`materials/borders.xml`, `materials/brushs.xml`,
    /// `materials/tilesets.xml`) is read from under this directory.
    pub found_data_directory: PathBuf,
}

impl SqliteBootstrap {
    pub fn new(
        enabled: bool,
        data_directory: impl Into<PathBuf>,
        found_data_directory: impl Into<PathBuf>,
    ) -> Self {
        Self {
            enabled,
            data_directory: data_directory.into(),
            found_data_directory: found_data_directory.into(),
        }
    }

    /// Both directories the same, the common case when the XML tree and
    /// the database live side by side.
    pub fn in_data_directory(enabled: bool, data_directory: impl Into<PathBuf>) -> Self {
        let data_directory = data_directory.into();
        Self {
            enabled,
            found_data_directory: data_directory.clone(),
            data_directory,
        }
    }

    /// `data_directory/materials/materials.db`, the path
    /// `initializeBrushDatabase` opens.
    pub fn database_path(&self) -> PathBuf {
        self.data_directory.join("materials").join("materials.db")
    }

    /// `Materials::initializeBrushDatabase`: open (creating and
    /// migrating as needed) `materials/materials.db` and test the
    /// connection. Returns the database path, or `None` when disabled.
    /// On failure the original warning is both pushed to `warnings`
    /// and returned as the error.
    pub fn initialize_brush_database(
        &self,
        database: &mut BrushDatabase,
        warnings: &mut Vec<String>,
    ) -> Result<Option<PathBuf>, String> {
        if !self.enabled {
            return Ok(None);
        }
        let database_path = self.database_path();
        if let Err(error) = database.initialize(&database_path) {
            let warning = format!("SQLite brush database initialization failed: {error}");
            warnings.push(warning.clone());
            return Err(warning);
        }
        if let Err(error) = database.test_database_connection() {
            let warning = format!("SQLite brush database connection test failed: {error}");
            warnings.push(warning.clone());
            return Err(warning);
        }
        Ok(Some(database_path))
    }

    /// `Materials::shouldSkipSqliteBootstrapImports`.
    pub fn should_skip_bootstrap_imports(
        &self,
        database: &mut BrushDatabase,
    ) -> Result<BootstrapSkip, String> {
        if !self.enabled {
            return Ok(BootstrapSkip::default());
        }
        if !database.is_open() {
            return Err(DATABASE_NOT_OPEN_ERROR.to_owned());
        }
        let skip = database.has_complete_import_for_current_schema()?;
        let version = database.expected_schema_version();
        let reason = if skip {
            format!(
                "SQLite materials import skipped: materials.db already matches schema version {version} and contains imported data."
            )
        } else {
            format!(
                "SQLite materials import required: materials.db is missing imported data for schema version {version}."
            )
        };
        Ok(BootstrapSkip { skip, reason })
    }

    /// `Materials::bootstrapSqliteDatabase`: grounds, walls, decorative
    /// brushes and tilesets, in that order, inside one transaction, so
    /// a failure anywhere rolls the whole import back.
    pub fn bootstrap_sqlite_database(
        &self,
        database: &mut BrushDatabase,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if !database.is_open() {
            return Err(DATABASE_NOT_OPEN_ERROR.to_owned());
        }
        let result = database.run_in_transaction(|database| {
            self.migrate_grounds_to_sqlite(database, warnings)?;
            self.migrate_walls_to_sqlite(database, warnings)?;
            self.migrate_decorative_brushes_to_sqlite(database, warnings)?;
            self.migrate_tilesets_to_sqlite(database, warnings)
        });
        match result {
            Ok(()) => Ok(()),
            // The original: `if (!imported && error.IsEmpty()) error =
            // g_brush_database.getLastError();`
            Err(error) if error.is_empty() => Err(database.last_error().to_owned()),
            Err(error) => Err(error),
        }
    }

    /// `Materials::migrateSingleBrushToSQLite`: find one brush by name
    /// in the materials XML include tree rooted at `identifier` and
    /// store it. Only simple brushes with direct `<item>` nodes are
    /// supported; a `<composite>` child is rejected.
    pub fn migrate_single_brush_to_sqlite(
        &self,
        database: &mut BrushDatabase,
        identifier: &Path,
        brush_name: &str,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if !database.is_open() {
            return Err(DATABASE_NOT_OPEN_ERROR.to_owned());
        }
        let mut visited = HashSet::new();
        let (brush, mut items) = match find_and_extract_simple_brush_recursive(
            identifier,
            brush_name,
            warnings,
            &mut visited,
        ) {
            SimpleBrushSearch::Found(brush, items) => (brush, items),
            SimpleBrushSearch::Failed(error) => return Err(error),
            SimpleBrushSearch::NotFound => {
                return Err(format!(
                    "Brush \"{brush_name}\" was not found in materials XML includes."
                ));
            }
        };
        let brush_id = database.upsert_brush(&brush)?;
        for item in &mut items {
            item.brush_id = brush_id;
        }
        database.replace_brush_items(brush_id, &items)
    }

    /// `Materials::migrateGroundsToSQLite`: replace all ground brushes
    /// and global border sets from `materials/borders.xml` plus every
    /// ground brush reachable from the `materials/brushs.xml` include
    /// tree, then resolve ground reference names.
    pub fn migrate_grounds_to_sqlite(
        &self,
        database: &mut BrushDatabase,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if !database.is_open() {
            return Err(DATABASE_NOT_OPEN_ERROR.to_owned());
        }
        let borders_file = self.materials_file("borders.xml");
        // Ground brushes are not confined to grounds.xml in the current
        // dataset, so import every ground brush reachable from the
        // shared brushs.xml include tree.
        let brushs_root = self.materials_file("brushs.xml");

        database.delete_brushes_by_type("ground")?;
        database.delete_border_sets_by_scope("global")?;

        let mut visited = HashSet::new();
        if !import_global_borders_recursive(database, &borders_file, warnings, &mut visited) {
            return Err("Failed to import border sets into SQLite.".to_owned());
        }
        if !import_ground_brushes_file(database, &brushs_root, warnings) {
            return Err("Failed to import ground brushes into SQLite.".to_owned());
        }
        database.resolve_ground_reference_names()
    }

    /// `Materials::migrateWallsToSQLite`: replace all wall brushes from
    /// the `materials/brushs.xml` include tree, then resolve ground
    /// reference names (wall friend links included).
    pub fn migrate_walls_to_sqlite(
        &self,
        database: &mut BrushDatabase,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if !database.is_open() {
            return Err(DATABASE_NOT_OPEN_ERROR.to_owned());
        }
        // Wall brushes are not confined to walls.xml in the current
        // dataset, so import every wall brush reachable from the
        // shared brushs.xml include tree.
        let brushs_root = self.materials_file("brushs.xml");
        database.delete_brushes_by_type("wall")?;
        if !import_wall_brushes_file(database, &brushs_root, warnings) {
            return Err("Failed to import wall brushes into SQLite.".to_owned());
        }
        database.resolve_ground_reference_names()
    }

    /// `Materials::migrateDecorativeBrushesToSQLite`: replace all
    /// doodad, carpet and table brushes from the
    /// `materials/brushs.xml` include tree.
    pub fn migrate_decorative_brushes_to_sqlite(
        &self,
        database: &mut BrushDatabase,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if !database.is_open() {
            return Err(DATABASE_NOT_OPEN_ERROR.to_owned());
        }
        let brushs_root = self.materials_file("brushs.xml");
        database.delete_brushes_by_type("doodad")?;
        database.delete_brushes_by_type("carpet")?;
        database.delete_brushes_by_type("table")?;

        let mut visited = HashSet::new();
        if !import_decorative_brushes_recursive(database, &brushs_root, warnings, &mut visited) {
            return Err("Failed to import doodad/carpet/table brushes into SQLite.".to_owned());
        }
        Ok(())
    }

    /// `Materials::migrateTilesetsToSQLite`: replace all tilesets from
    /// the `materials/tilesets.xml` include tree.
    pub fn migrate_tilesets_to_sqlite(
        &self,
        database: &mut BrushDatabase,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if !database.is_open() {
            return Err(DATABASE_NOT_OPEN_ERROR.to_owned());
        }
        let tilesets_root = self.materials_file("tilesets.xml");
        let mut tilesets_to_store = Vec::new();
        let mut visited = HashSet::new();
        if !import_tilesets_recursive(
            &tilesets_root,
            warnings,
            &mut visited,
            &mut tilesets_to_store,
        ) {
            return Err("Failed to import tilesets into SQLite.".to_owned());
        }
        database.replace_all_tilesets(&tilesets_to_store)
    }

    fn materials_file(&self, name: &str) -> PathBuf {
        self.found_data_directory.join("materials").join(name)
    }
}

// ---------------------------------------------------------------------------
// Raw-XML attribute access with pugixml semantics. Element names are
// compared lower-cased (`as_lower_str`); attribute names are exact.

fn lower_name(element: &XmlElement) -> String {
    element.name.to_ascii_lowercase()
}

fn attr<'a>(element: &'a XmlElement, name: &str) -> Option<&'a str> {
    element
        .attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn attr_str<'a>(element: &'a XmlElement, name: &str) -> &'a str {
    attr(element, name).unwrap_or_default()
}

/// pugixml `as_int(default)`: leading whitespace and sign, then digits
/// up to the first non-digit; no digits (or a missing attribute) yields
/// the default.
fn attr_int_or(element: &XmlElement, name: &str, default: i32) -> i32 {
    let Some(value) = attr(element, name) else {
        return default;
    };
    let value = value.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let (sign, digits) = match value.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1i64, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut parsed: i64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        if !byte.is_ascii_digit() {
            break;
        }
        any = true;
        parsed = parsed
            .saturating_mul(10)
            .saturating_add(i64::from(byte - b'0'));
    }
    if any {
        (sign * parsed).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    } else {
        default
    }
}

fn attr_int(element: &XmlElement, name: &str) -> i32 {
    attr_int_or(element, name, 0)
}

/// pugixml `as_bool()`: only the first character decides
/// (`1`/`t`/`T`/`y`/`Y` true, no trim).
fn attr_bool(element: &XmlElement, name: &str) -> bool {
    matches!(
        attr(element, name).and_then(|value| value.as_bytes().first()),
        Some(b'1' | b't' | b'T' | b'y' | b'Y')
    )
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `MaterialSourcePath`: `wxFileName::GetFullPath`, absolute
/// against the working directory.
fn material_source_path(path: &Path) -> String {
    if path.is_absolute() {
        path.display().to_string()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path).display().to_string())
            .unwrap_or_else(|_| path.display().to_string())
    }
}

/// `LoadMaterialsDocumentRoot`: read the file and require a `materials`
/// root element, warning with the caller's context otherwise.
fn load_materials_document_root(
    filename: &Path,
    context: &str,
    warnings: &mut Vec<String>,
) -> Option<XmlElement> {
    let root = std::fs::read(filename)
        .ok()
        .and_then(|bytes| crate::parse_xml(&bytes).ok());
    let Some(root) = root else {
        warnings.push(format!("{context} could not read {}", file_name(filename)));
        return None;
    };
    if root.name != "materials" {
        warnings.push(format!(
            "{context} found invalid root in {}",
            file_name(filename)
        ));
        return None;
    }
    Some(root)
}

/// `ResolveMaterialInclude`: the include path relative to the including
/// file's directory.
fn resolve_material_include(base_file: &Path, include_path: &str) -> PathBuf {
    // String concatenation in the original: an absolute include
    // path is appended, not substituted.
    match base_file.parent() {
        Some(parent) => parent.join(include_path.trim_start_matches('/')),
        None => PathBuf::from(include_path),
    }
}

// ---------------------------------------------------------------------------
// Single simple brush (`ExtractSimpleBrushNode` and friends).

enum SimpleBrushSearch {
    Found(BrushRecord, Vec<BrushItemRecord>),
    /// The brush was found but rejected; carries the original `error`.
    Failed(String),
    NotFound,
}

fn extract_simple_brush_node(
    brush_node: &XmlElement,
    warnings: &mut Vec<String>,
) -> SimpleBrushSearch {
    let (Some(name), Some(brush_type)) = (attr(brush_node, "name"), attr(brush_node, "type"))
    else {
        return SimpleBrushSearch::Failed(
            "Brush node is missing required name/type attributes.".to_owned(),
        );
    };
    let brush = BrushRecord {
        name: name.to_owned(),
        brush_type: brush_type.to_owned(),
        // `server_lookid` wins over `lookid` when present; neither the
        // separate server look id nor the source file is recorded.
        look_id: if attr(brush_node, "server_lookid").is_some() {
            attr_int(brush_node, "server_lookid")
        } else {
            attr_int(brush_node, "lookid")
        },
        z_order: attr_int(brush_node, "z-order"),
        ..BrushRecord::default()
    };
    let mut items = Vec::new();
    for child in &brush_node.children {
        match lower_name(child).as_str() {
            "item" => {
                if attr(child, "id").is_none() {
                    continue;
                }
                items.push(BrushItemRecord {
                    brush_id: 0,
                    item_id: attr_int(child, "id"),
                    chance: attr_int_or(child, "chance", 1),
                    sort_order: 0,
                });
            }
            "composite" => {
                return SimpleBrushSearch::Failed(
                    "Only simple brushes with direct <item> nodes are supported by the SQLite validation import."
                        .to_owned(),
                );
            }
            _ => {}
        }
    }
    if items.is_empty() {
        warnings.push(format!(
            "SQLite validation import found brush \"{}\" without direct item nodes.",
            brush.name
        ));
    }
    SimpleBrushSearch::Found(brush, items)
}

fn find_and_extract_simple_brush_recursive(
    filename: &Path,
    brush_name: &str,
    warnings: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
) -> SimpleBrushSearch {
    if !visited.insert(filename.to_path_buf()) {
        return SimpleBrushSearch::NotFound;
    }
    let Some(materials_node) =
        load_materials_document_root(filename, "SQLite validation import", warnings)
    else {
        return SimpleBrushSearch::NotFound;
    };
    // A found-but-rejected brush does not stop the search: the
    // original keeps scanning later definitions/includes and only
    // reports the rejection when nothing usable turns up.
    let mut rejected: Option<String> = None;
    for child in &materials_node.children {
        match lower_name(child).as_str() {
            "brush" => {
                if attr(child, "name") == Some(brush_name) {
                    match extract_simple_brush_node(child, warnings) {
                        found @ SimpleBrushSearch::Found(..) => return found,
                        SimpleBrushSearch::Failed(error) => rejected = Some(error),
                        SimpleBrushSearch::NotFound => {}
                    }
                }
            }
            "include" => {
                let Some(include_path) = attr(child, "file") else {
                    continue;
                };
                // The original resolves this include through
                // `wxFileName::SetPath` + `SetName`, which for the
                // relative paths in the data amounts to the same join.
                let include_name = resolve_material_include(filename, include_path);
                match find_and_extract_simple_brush_recursive(
                    &include_name,
                    brush_name,
                    warnings,
                    visited,
                ) {
                    found @ SimpleBrushSearch::Found(..) => return found,
                    SimpleBrushSearch::Failed(error) => rejected = Some(error),
                    SimpleBrushSearch::NotFound => {}
                }
            }
            _ => {}
        }
    }
    match rejected {
        Some(error) => SimpleBrushSearch::Failed(error),
        None => SimpleBrushSearch::NotFound,
    }
}

// ---------------------------------------------------------------------------
// Shared border / thickness parsing.

/// `ParseBorderTargetMode`: returns `(target_mode, target_brush_name)`.
fn parse_border_target_mode(border_node: &XmlElement) -> (String, String) {
    let to_value = attr_str(border_node, "to");
    if to_value.is_empty() || to_value == "all" {
        ("all".to_owned(), String::new())
    } else if to_value == "none" {
        ("none".to_owned(), String::new())
    } else {
        ("brush".to_owned(), to_value.to_owned())
    }
}

fn parse_border_align(border_node: &XmlElement) -> String {
    let align = attr_str(border_node, "align");
    if align.is_empty() {
        "outer".to_owned()
    } else {
        align.to_owned()
    }
}

/// `ParseThicknessString`: `"thickness"` or `"thickness/ceiling"`, each
/// side parsed whole (`wxString::ToLong`); unparseable sides stay 0.
fn parse_thickness_string(thickness_string: &str) -> (i32, i32) {
    if thickness_string.is_empty() {
        return (0, 0);
    }
    let (before_slash, after_slash) = match thickness_string.split_once('/') {
        Some((before, after)) => (before, after),
        None => (thickness_string, ""),
    };
    let parse = |value: &str| -> i32 {
        if value.is_empty() {
            return 0;
        }
        // `wxString::ToLong`: strtol with trailing whitespace
        // allowed, overflow clamped to `long`, then truncated to
        // `int` by the cast.
        let value = value.trim();
        let (negative, digits) = match value.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, value.strip_prefix('+').unwrap_or(value)),
        };
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return 0;
        }
        let mut parsed: i64 = 0;
        for byte in digits.bytes() {
            parsed = parsed
                .saturating_mul(10)
                .saturating_add(i64::from(byte - b'0'));
        }
        if negative {
            parsed = parsed.saturating_neg();
        }
        parsed as i32
    };
    let thickness = parse(before_slash);
    let thickness_ceiling = if after_slash.is_empty() || after_slash == thickness_string {
        0
    } else {
        parse(after_slash)
    };
    (thickness, thickness_ceiling)
}

fn collect_border_set_items(border_node: &XmlElement) -> Vec<BorderSetItemRecord> {
    let mut items = Vec::new();
    let mut sort_order = 0;
    for child in &border_node.children {
        if lower_name(child) != "borderitem" {
            continue;
        }
        let edge = attr_str(child, "edge");
        let item_id = attr_int(child, "item");
        if edge.is_empty() || item_id <= 0 {
            continue;
        }
        items.push(BorderSetItemRecord {
            border_set_id: 0,
            edge: edge.to_owned(),
            item_id,
            sort_order,
        });
        sort_order += 1;
    }
    items
}

// ---------------------------------------------------------------------------
// Ground brushes and global borders.

struct PendingBorderSetImport {
    border_set: BorderSetRecord,
    items: Vec<BorderSetItemRecord>,
}

struct PendingGroundBrushBorderImport {
    xml_border_id: i32,
    inline_border_index: i32,
    border: GroundBrushBorderRecord,
}

impl Default for PendingGroundBrushBorderImport {
    fn default() -> Self {
        Self {
            xml_border_id: 0,
            inline_border_index: -1,
            border: GroundBrushBorderRecord::default(),
        }
    }
}

#[derive(Default)]
struct PendingGroundBrushImport {
    brush: BrushRecord,
    items: Vec<BrushItemRecord>,
    optional_inline_borders: Vec<PendingBorderSetImport>,
    optional_borders: Vec<PendingGroundBrushBorderImport>,
    normal_inline_borders: Vec<PendingBorderSetImport>,
    normal_borders: Vec<PendingGroundBrushBorderImport>,
    links: Vec<BrushLinkRecord>,
}

fn try_parse_ground_case_condition(
    condition_node: &XmlElement,
    sort_order: i32,
) -> Option<GroundBorderCaseConditionRecord> {
    let condition_name = lower_name(condition_node);
    if !matches!(
        condition_name.as_str(),
        "match_border" | "match_group" | "match_item"
    ) {
        return None;
    }
    Some(GroundBorderCaseConditionRecord {
        match_value: if condition_name == "match_group" {
            attr_int(condition_node, "group")
        } else {
            attr_int(condition_node, "id")
        },
        edge: attr_str(condition_node, "edge").to_owned(),
        condition_type: condition_name,
        sort_order,
    })
}

fn collect_ground_case_conditions(
    conditions_node: &XmlElement,
    conditions: &mut Vec<GroundBorderCaseConditionRecord>,
) {
    let mut sort_order = conditions.len() as i32;
    for condition_node in &conditions_node.children {
        if let Some(condition) = try_parse_ground_case_condition(condition_node, sort_order) {
            conditions.push(condition);
            sort_order += 1;
        }
    }
}

fn try_parse_ground_case_action(
    action_node: &XmlElement,
    sort_order: i32,
) -> Option<GroundBorderCaseActionRecord> {
    let action_name = lower_name(action_node);
    if !matches!(
        action_name.as_str(),
        "replace_border" | "replace_item" | "delete_borders"
    ) {
        return None;
    }
    Some(GroundBorderCaseActionRecord {
        target_value: attr_int(action_node, "id"),
        edge: attr_str(action_node, "edge").to_owned(),
        replacement_value: attr_int(action_node, "with"),
        action_type: action_name,
        sort_order,
    })
}

fn collect_ground_case_actions(
    actions_node: &XmlElement,
    actions: &mut Vec<GroundBorderCaseActionRecord>,
) {
    let mut sort_order = actions.len() as i32;
    for action_node in &actions_node.children {
        if let Some(action) = try_parse_ground_case_action(action_node, sort_order) {
            actions.push(action);
            sort_order += 1;
        }
    }
}

/// `ParseGroundSpecificCases`.
fn parse_ground_specific_cases(border_node: &XmlElement) -> Vec<GroundBorderCaseRecord> {
    let mut cases = Vec::new();
    let mut case_sort_order = 0;
    for specific_node in &border_node.children {
        if lower_name(specific_node) != "specific" {
            continue;
        }
        let mut case_record = GroundBorderCaseRecord {
            sort_order: case_sort_order,
            ..GroundBorderCaseRecord::default()
        };
        case_sort_order += 1;
        for branch_node in &specific_node.children {
            match lower_name(branch_node).as_str() {
                "conditions" => {
                    collect_ground_case_conditions(branch_node, &mut case_record.conditions)
                }
                "actions" => collect_ground_case_actions(branch_node, &mut case_record.actions),
                _ => {}
            }
        }
        cases.push(case_record);
    }
    cases
}

fn import_global_borders_recursive(
    database: &mut BrushDatabase,
    filename: &Path,
    warnings: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
) -> bool {
    if !visited.insert(filename.to_path_buf()) {
        return true;
    }
    let Some(materials_node) =
        load_materials_document_root(filename, "SQLite border import", warnings)
    else {
        return false;
    };
    for child in &materials_node.children {
        match lower_name(child).as_str() {
            "include" => {
                let include_path = attr_str(child, "file");
                if !include_path.is_empty()
                    && !import_global_borders_recursive(
                        database,
                        &resolve_material_include(filename, include_path),
                        warnings,
                        visited,
                    )
                {
                    return false;
                }
            }
            "border" => {
                let xml_border_id = attr_int(child, "id");
                if xml_border_id <= 0 {
                    continue;
                }
                let border_type = attr_str(child, "type");
                let border_set = BorderSetRecord {
                    xml_border_id,
                    border_scope: "global".to_owned(),
                    border_type: if border_type.is_empty() {
                        "normal".to_owned()
                    } else {
                        border_type.to_owned()
                    },
                    border_group: attr_int(child, "group"),
                    source_file: material_source_path(filename),
                    ..BorderSetRecord::default()
                };
                let border_set_id = match database.upsert_border_set(&border_set) {
                    Ok(id) => id,
                    Err(error) => {
                        warnings.push(format!(
                            "SQLite border import failed for border id {xml_border_id}: {error}"
                        ));
                        return false;
                    }
                };
                let items = collect_border_set_items(child);
                if let Err(error) = database.replace_border_set_items(border_set_id, &items) {
                    warnings.push(format!(
                        "SQLite border item import failed for border id {xml_border_id}: {error}"
                    ));
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

fn build_inline_border_set(
    node: &XmlElement,
    border_type: &str,
    source_file: &Path,
) -> PendingBorderSetImport {
    PendingBorderSetImport {
        border_set: BorderSetRecord {
            border_scope: "inline".to_owned(),
            border_type: border_type.to_owned(),
            ground_equivalent: attr_int(node, "ground_equivalent"),
            source_file: material_source_path(source_file),
            ..BorderSetRecord::default()
        },
        items: collect_border_set_items(node),
    }
}

/// `ParseGroundBrushNode`; `None` when the brush is not a ground brush
/// or has no name (the latter with a warning).
fn parse_ground_brush_node(
    source_file: &Path,
    brush_node: &XmlElement,
    warnings: &mut Vec<String>,
) -> Option<PendingGroundBrushImport> {
    if attr_str(brush_node, "type") != "ground" {
        return None;
    }
    let mut pending = PendingGroundBrushImport {
        brush: BrushRecord {
            name: attr_str(brush_node, "name").to_owned(),
            brush_type: "ground".to_owned(),
            look_id: attr_int(brush_node, "lookid"),
            server_look_id: attr_int(brush_node, "server_lookid"),
            z_order: attr_int(brush_node, "z-order"),
            randomize: attr_bool(brush_node, "randomize"),
            solo_optional: attr_bool(brush_node, "solo_optional"),
            source_file: material_source_path(source_file),
            ..BrushRecord::default()
        },
        ..PendingGroundBrushImport::default()
    };
    if pending.brush.name.is_empty() {
        warnings.push(format!(
            "SQLite ground import found ground brush without name in {}",
            file_name(source_file)
        ));
        return None;
    }

    let mut link_sort_order = 0;
    let mut optional_sort_order = 0;
    let mut border_sort_order = 0;
    for child in &brush_node.children {
        match lower_name(child).as_str() {
            "item" => {
                let item_id = attr_int(child, "id");
                if item_id <= 0 {
                    continue;
                }
                pending.items.push(BrushItemRecord {
                    brush_id: 0,
                    item_id,
                    chance: attr_int_or(child, "chance", 1),
                    sort_order: 0,
                });
            }
            "optional" => {
                let mut border_import = PendingGroundBrushBorderImport {
                    border: GroundBrushBorderRecord {
                        border_role: "optional".to_owned(),
                        align: "optional".to_owned(),
                        target_mode: "none".to_owned(),
                        sort_order: optional_sort_order,
                        ..GroundBrushBorderRecord::default()
                    },
                    ..PendingGroundBrushBorderImport::default()
                };
                optional_sort_order += 1;
                if attr(child, "id").is_some() {
                    border_import.xml_border_id = attr_int(child, "id");
                } else if attr(child, "ground_equivalent").is_some() {
                    border_import.inline_border_index =
                        pending.optional_inline_borders.len() as i32;
                    pending
                        .optional_inline_borders
                        .push(build_inline_border_set(child, "optional", source_file));
                }
                pending.optional_borders.push(border_import);
            }
            "border" => {
                let (target_mode, target_brush_name) = parse_border_target_mode(child);
                let mut border_import = PendingGroundBrushBorderImport {
                    border: GroundBrushBorderRecord {
                        border_role: "normal".to_owned(),
                        align: parse_border_align(child),
                        target_mode,
                        target_brush_name,
                        super_border: attr_bool(child, "super"),
                        sort_order: border_sort_order,
                        cases: parse_ground_specific_cases(child),
                        ..GroundBrushBorderRecord::default()
                    },
                    ..PendingGroundBrushBorderImport::default()
                };
                border_sort_order += 1;
                if attr(child, "id").is_some() {
                    border_import.xml_border_id = attr_int(child, "id");
                } else if attr(child, "ground_equivalent").is_some() {
                    border_import.inline_border_index = pending.normal_inline_borders.len() as i32;
                    pending.normal_inline_borders.push(build_inline_border_set(
                        child,
                        "normal",
                        source_file,
                    ));
                }
                pending.normal_borders.push(border_import);
            }
            "friend" | "enemy" => {
                pending.links.push(BrushLinkRecord {
                    brush_id: 0,
                    target_brush_id: 0,
                    target_brush_name: attr_str(child, "name").to_owned(),
                    relation_type: lower_name(child),
                    sort_order: link_sort_order,
                });
                link_sort_order += 1;
            }
            // Only the normal borders are cleared, not the optional
            // ones; `clear_friends` clears enemy links too.
            "clear_borders" => {
                pending.normal_inline_borders.clear();
                pending.normal_borders.clear();
                border_sort_order = 0;
            }
            "clear_friends" => {
                pending.links.clear();
                link_sort_order = 0;
            }
            _ => {}
        }
    }
    Some(pending)
}

fn import_pending_ground_inline_borders(
    database: &mut BrushDatabase,
    pending_inline_borders: &mut [PendingBorderSetImport],
    brush_id: i64,
    brush_name: &str,
    import_failure_context: &str,
    item_import_failure_context: &str,
    warnings: &mut Vec<String>,
) -> Option<Vec<i64>> {
    let mut border_set_ids = vec![0; pending_inline_borders.len()];
    for (index, pending) in pending_inline_borders.iter_mut().enumerate() {
        pending.border_set.owner_brush_id = brush_id;
        let border_set_id = match database.upsert_border_set(&pending.border_set) {
            Ok(id) => id,
            Err(error) => {
                warnings.push(format!(
                    "{import_failure_context} for \"{brush_name}\": {error}"
                ));
                return None;
            }
        };
        border_set_ids[index] = border_set_id;
        if let Err(error) = database.replace_border_set_items(border_set_id, &pending.items) {
            warnings.push(format!(
                "{item_import_failure_context} for \"{brush_name}\": {error}"
            ));
            return None;
        }
    }
    Some(border_set_ids)
}

fn append_resolved_ground_borders(
    database: &mut BrushDatabase,
    pending_borders: &[PendingGroundBrushBorderImport],
    inline_border_ids: &[i64],
    brush_name: &str,
    missing_border_context: &str,
    borders: &mut Vec<GroundBrushBorderRecord>,
    warnings: &mut Vec<String>,
) -> bool {
    for pending_border in pending_borders {
        let border_set_id = if pending_border.xml_border_id > 0 {
            match database.find_border_set_by_xml_border_id(pending_border.xml_border_id) {
                Ok(Some(border_set)) => border_set.id,
                // A lookup error is reported the same as "not found",
                // as in the original's bool-returning find.
                _ => {
                    warnings.push(format!(
                        "{missing_border_context} {} not found for \"{brush_name}\"",
                        pending_border.xml_border_id
                    ));
                    return false;
                }
            }
        } else if pending_border.inline_border_index >= 0
            && (pending_border.inline_border_index as usize) < inline_border_ids.len()
        {
            inline_border_ids[pending_border.inline_border_index as usize]
        } else {
            0
        };
        if border_set_id <= 0 {
            continue;
        }
        let mut border = pending_border.border.clone();
        border.border_set_id = border_set_id;
        borders.push(border);
    }
    true
}

fn import_pending_ground_brush(
    database: &mut BrushDatabase,
    mut pending: PendingGroundBrushImport,
    warnings: &mut Vec<String>,
) -> bool {
    let brush_name = pending.brush.name.clone();
    let brush_id = match database.upsert_brush(&pending.brush) {
        Ok(id) => id,
        Err(error) => {
            warnings.push(format!(
                "SQLite ground import failed for brush \"{brush_name}\": {error}"
            ));
            return false;
        }
    };
    if let Err(error) = database.delete_owned_border_sets_for_brush(brush_id) {
        warnings.push(format!(
            "SQLite ground import failed cleaning inline borders for \"{brush_name}\": {error}"
        ));
        return false;
    }
    for item in &mut pending.items {
        item.brush_id = brush_id;
    }
    if let Err(error) = database.replace_brush_items(brush_id, &pending.items) {
        warnings.push(format!(
            "SQLite ground import failed writing items for \"{brush_name}\": {error}"
        ));
        return false;
    }
    let Some(optional_inline_ids) = import_pending_ground_inline_borders(
        database,
        &mut pending.optional_inline_borders,
        brush_id,
        &brush_name,
        "SQLite optional border import failed",
        "SQLite optional border item import failed",
        warnings,
    ) else {
        return false;
    };
    let Some(normal_inline_ids) = import_pending_ground_inline_borders(
        database,
        &mut pending.normal_inline_borders,
        brush_id,
        &brush_name,
        "SQLite inline border import failed",
        "SQLite inline border item import failed",
        warnings,
    ) else {
        return false;
    };
    // Optional borders are stored before normal ones, each group with
    // its own sort-order counter.
    let mut borders = Vec::new();
    if !append_resolved_ground_borders(
        database,
        &pending.optional_borders,
        &optional_inline_ids,
        &brush_name,
        "SQLite optional border id",
        &mut borders,
        warnings,
    ) {
        return false;
    }
    if !append_resolved_ground_borders(
        database,
        &pending.normal_borders,
        &normal_inline_ids,
        &brush_name,
        "SQLite border id",
        &mut borders,
        warnings,
    ) {
        return false;
    }
    if let Err(error) = database.replace_ground_brush_borders(brush_id, &borders) {
        warnings.push(format!(
            "SQLite ground border import failed for \"{brush_name}\": {error}"
        ));
        return false;
    }
    for link in &mut pending.links {
        link.brush_id = brush_id;
    }
    if let Err(error) = database.replace_brush_links(brush_id, &pending.links) {
        warnings.push(format!(
            "SQLite brush link import failed for \"{brush_name}\": {error}"
        ));
        return false;
    }
    true
}

fn import_ground_brushes_file(
    database: &mut BrushDatabase,
    grounds_file: &Path,
    warnings: &mut Vec<String>,
) -> bool {
    let mut visited = HashSet::new();
    import_ground_brushes_recursive(database, grounds_file, warnings, &mut visited)
}

fn import_ground_brushes_recursive(
    database: &mut BrushDatabase,
    grounds_file: &Path,
    warnings: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
) -> bool {
    if !visited.insert(grounds_file.to_path_buf()) {
        return true;
    }
    let Some(materials_node) =
        load_materials_document_root(grounds_file, "SQLite ground import", warnings)
    else {
        return false;
    };
    for child in &materials_node.children {
        match lower_name(child).as_str() {
            "include" => {
                let include_path = attr_str(child, "file");
                if !include_path.is_empty()
                    && !import_ground_brushes_recursive(
                        database,
                        &resolve_material_include(grounds_file, include_path),
                        warnings,
                        visited,
                    )
                {
                    return false;
                }
            }
            "brush" => {
                let Some(pending) = parse_ground_brush_node(grounds_file, child, warnings) else {
                    continue;
                };
                if !import_pending_ground_brush(database, pending, warnings) {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Wall brushes.

fn collect_wall_item_nodes(parent_node: &XmlElement, items: &mut Vec<WallPartItemRecord>) {
    let mut sort_order = items.len() as i32;
    for child in &parent_node.children {
        if lower_name(child) != "item" {
            continue;
        }
        let item_id = attr_int(child, "id");
        if item_id <= 0 {
            continue;
        }
        items.push(WallPartItemRecord {
            item_id,
            // Unlike ground items, the chance default is 0 here.
            chance: attr_int(child, "chance"),
            sort_order,
        });
        sort_order += 1;
    }
}

fn collect_wall_door_nodes(parent_node: &XmlElement, doors: &mut Vec<WallPartDoorRecord>) {
    let mut sort_order = doors.len() as i32;
    for child in &parent_node.children {
        if lower_name(child) != "door" {
            continue;
        }
        let item_id = attr_int(child, "id");
        if item_id <= 0 {
            continue;
        }
        doors.push(WallPartDoorRecord {
            item_id,
            door_type: attr_str(child, "type").to_owned(),
            is_open: attr_bool(child, "open"),
            wall_hate_me: attr_bool(child, "hate"),
            sort_order,
        });
        sort_order += 1;
    }
}

fn wall_part_has_content(part: &WallPartRecord) -> bool {
    !part.items.is_empty() || !part.doors.is_empty()
}

/// `GetOrCreateWallPart`: parts merge by type; the returned index is
/// into `parts`. A newly created part keeps the given sort order even
/// if it stays empty (and is stored that way).
fn get_or_create_wall_part(
    parts: &mut Vec<WallPartRecord>,
    part_type: &str,
    sort_order: i32,
) -> usize {
    if let Some(index) = parts.iter().position(|part| part.part_type == part_type) {
        return index;
    }
    parts.push(WallPartRecord {
        part_type: part_type.to_owned(),
        sort_order,
        items: Vec::new(),
        doors: Vec::new(),
    });
    parts.len() - 1
}

/// `PopulateWallPartContent`: true when the part went from empty to
/// having content, which is what advances the sort-order counter.
fn populate_wall_part_content(source_node: &XmlElement, part: &mut WallPartRecord) -> bool {
    let was_empty = !wall_part_has_content(part);
    collect_wall_item_nodes(source_node, &mut part.items);
    collect_wall_door_nodes(source_node, &mut part.doors);
    was_empty && wall_part_has_content(part)
}

fn collect_nested_wall_alternates(
    wall_node: &XmlElement,
    base_part_type: &str,
    parts: &mut Vec<WallPartRecord>,
    part_sort_order: &mut i32,
) {
    let mut local_alternate_index = 0;
    for sub_child in &wall_node.children {
        if lower_name(sub_child) != "alternate" {
            continue;
        }
        let alternate_part_type = format!("{base_part_type}/alternate/{local_alternate_index}");
        local_alternate_index += 1;
        let index = get_or_create_wall_part(parts, &alternate_part_type, *part_sort_order);
        if populate_wall_part_content(sub_child, &mut parts[index]) {
            *part_sort_order += 1;
        }
    }
}

fn collect_wall_part_node(
    child_node: &XmlElement,
    parts: &mut Vec<WallPartRecord>,
    part_sort_order: &mut i32,
) {
    let part_type = attr_str(child_node, "type");
    if part_type.is_empty() {
        return;
    }
    let index = get_or_create_wall_part(parts, part_type, *part_sort_order);
    if populate_wall_part_content(child_node, &mut parts[index]) {
        *part_sort_order += 1;
    }
    let base_part_type = parts[index].part_type.clone();
    collect_nested_wall_alternates(child_node, &base_part_type, parts, part_sort_order);
}

fn collect_standalone_wall_alternate_node(
    child_node: &XmlElement,
    parts: &mut Vec<WallPartRecord>,
    part_sort_order: &mut i32,
    alternate_index: &mut i32,
) {
    // Standalone alternates never merge, and empty ones are dropped.
    let mut alternate_part = WallPartRecord {
        part_type: format!("alternate/{alternate_index}"),
        sort_order: *part_sort_order,
        items: Vec::new(),
        doors: Vec::new(),
    };
    *alternate_index += 1;
    if !populate_wall_part_content(child_node, &mut alternate_part) {
        return;
    }
    *part_sort_order += 1;
    parts.push(alternate_part);
}

fn append_wall_friend_links(
    child_node: &XmlElement,
    links: &mut Vec<BrushLinkRecord>,
    link_sort_order: &mut i32,
) {
    let target_name = attr_str(child_node, "name");
    if target_name.is_empty() {
        return;
    }
    links.push(BrushLinkRecord {
        brush_id: 0,
        target_brush_id: 0,
        target_brush_name: target_name.to_owned(),
        relation_type: "friend".to_owned(),
        sort_order: *link_sort_order,
    });
    *link_sort_order += 1;
    if !attr_bool(child_node, "redirect") {
        return;
    }
    links.push(BrushLinkRecord {
        brush_id: 0,
        target_brush_id: 0,
        target_brush_name: target_name.to_owned(),
        relation_type: "redirect".to_owned(),
        sort_order: *link_sort_order,
    });
    *link_sort_order += 1;
}

/// The brush fields wall and doodad brushes share.
fn parse_draggable_brush(
    source_file: &Path,
    brush_node: &XmlElement,
    brush_type: &str,
) -> BrushRecord {
    let (thickness, thickness_ceiling) = parse_thickness_string(attr_str(brush_node, "thickness"));
    BrushRecord {
        name: attr_str(brush_node, "name").to_owned(),
        brush_type: brush_type.to_owned(),
        look_id: attr_int(brush_node, "lookid"),
        server_look_id: attr_int(brush_node, "server_lookid"),
        draggable: attr_bool(brush_node, "draggable"),
        on_blocking: attr_bool(brush_node, "on_blocking"),
        on_duplicate: attr_bool(brush_node, "on_duplicate"),
        redo_borders: attr_bool(brush_node, "redo_borders") || attr_bool(brush_node, "reborder"),
        one_size: attr_bool(brush_node, "one_size"),
        thickness,
        thickness_ceiling,
        source_file: material_source_path(source_file),
        ..BrushRecord::default()
    }
}

/// `ParseWallBrushNode`.
fn parse_wall_brush_node(
    source_file: &Path,
    brush_node: &XmlElement,
    warnings: &mut Vec<String>,
) -> Option<(BrushRecord, Vec<WallPartRecord>, Vec<BrushLinkRecord>)> {
    if attr_str(brush_node, "type") != "wall" {
        return None;
    }
    let brush = parse_draggable_brush(source_file, brush_node, "wall");
    if brush.name.is_empty() {
        warnings.push(format!(
            "SQLite wall import found wall brush without name in {}",
            file_name(source_file)
        ));
        return None;
    }
    let mut parts = Vec::new();
    let mut links = Vec::new();
    let mut part_sort_order = 0;
    let mut alternate_index = 0;
    let mut link_sort_order = 0;
    for child in &brush_node.children {
        match lower_name(child).as_str() {
            "wall" => collect_wall_part_node(child, &mut parts, &mut part_sort_order),
            "alternate" => collect_standalone_wall_alternate_node(
                child,
                &mut parts,
                &mut part_sort_order,
                &mut alternate_index,
            ),
            "friend" => append_wall_friend_links(child, &mut links, &mut link_sort_order),
            _ => {}
        }
    }
    Some((brush, parts, links))
}

fn import_wall_brushes_file(
    database: &mut BrushDatabase,
    walls_file: &Path,
    warnings: &mut Vec<String>,
) -> bool {
    let mut visited = HashSet::new();
    import_wall_brushes_recursive(database, walls_file, warnings, &mut visited)
}

fn import_wall_brushes_recursive(
    database: &mut BrushDatabase,
    walls_file: &Path,
    warnings: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
) -> bool {
    if !visited.insert(walls_file.to_path_buf()) {
        return true;
    }
    let Some(materials_node) =
        load_materials_document_root(walls_file, "SQLite wall import", warnings)
    else {
        return false;
    };
    for child in &materials_node.children {
        match lower_name(child).as_str() {
            "include" => {
                let include_path = attr_str(child, "file");
                if !include_path.is_empty()
                    && !import_wall_brushes_recursive(
                        database,
                        &resolve_material_include(walls_file, include_path),
                        warnings,
                        visited,
                    )
                {
                    return false;
                }
            }
            "brush" => {
                let Some((brush, parts, mut links)) =
                    parse_wall_brush_node(walls_file, child, warnings)
                else {
                    continue;
                };
                let brush_id = match database.upsert_brush(&brush) {
                    Ok(id) => id,
                    Err(error) => {
                        warnings.push(format!(
                            "SQLite wall import failed for brush \"{}\": {error}",
                            brush.name
                        ));
                        return false;
                    }
                };
                if let Err(error) = database.replace_wall_parts(brush_id, &parts) {
                    warnings.push(format!(
                        "SQLite wall parts import failed for brush \"{}\": {error}",
                        brush.name
                    ));
                    return false;
                }
                for link in &mut links {
                    link.brush_id = brush_id;
                }
                if let Err(error) = database.replace_brush_links(brush_id, &links) {
                    warnings.push(format!(
                        "SQLite wall links import failed for brush \"{}\": {error}",
                        brush.name
                    ));
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Decorative brushes (doodad / carpet / table).

fn collect_doodad_alternative_content(
    source_node: &XmlElement,
    alternative: &mut DoodadAlternativeRecord,
) {
    let mut single_sort_order = alternative.single_items.len() as i32;
    let mut composite_sort_order = alternative.composites.len() as i32;
    for child in &source_node.children {
        match lower_name(child).as_str() {
            "item" => {
                let item_id = attr_int(child, "id");
                if item_id <= 0 {
                    continue;
                }
                alternative.single_items.push(DoodadSingleItemRecord {
                    item_id,
                    chance: attr_int(child, "chance"),
                    sort_order: single_sort_order,
                });
                single_sort_order += 1;
            }
            "composite" => {
                // The sort-order counter advances even when the
                // composite is dropped for having no tiles.
                let mut composite = DoodadCompositeRecord {
                    chance: attr_int(child, "chance"),
                    sort_order: composite_sort_order,
                    tiles: Vec::new(),
                };
                composite_sort_order += 1;
                let mut tile_sort_order = 0;
                for tile_node in &child.children {
                    if lower_name(tile_node) != "tile" {
                        continue;
                    }
                    let mut tile = DoodadCompositeTileRecord {
                        offset_x: attr_int(tile_node, "x"),
                        offset_y: attr_int(tile_node, "y"),
                        offset_z: attr_int(tile_node, "z"),
                        sort_order: tile_sort_order,
                        items: Vec::new(),
                    };
                    tile_sort_order += 1;
                    let mut tile_item_sort_order = 0;
                    for item_node in &tile_node.children {
                        if lower_name(item_node) != "item" {
                            continue;
                        }
                        let item_id = attr_int(item_node, "id");
                        if item_id <= 0 {
                            continue;
                        }
                        tile.items.push(DoodadCompositeTileItemRecord {
                            item_id,
                            sort_order: tile_item_sort_order,
                        });
                        tile_item_sort_order += 1;
                    }
                    if !tile.items.is_empty() {
                        composite.tiles.push(tile);
                    }
                }
                if !composite.tiles.is_empty() {
                    alternative.composites.push(composite);
                }
            }
            _ => {}
        }
    }
}

fn node_has_doodad_content(node: &XmlElement) -> bool {
    node.children
        .iter()
        .any(|child| matches!(lower_name(child).as_str(), "item" | "composite"))
}

/// `ParseDoodadBrushNode`.
fn parse_doodad_brush_node(
    source_file: &Path,
    brush_node: &XmlElement,
    warnings: &mut Vec<String>,
) -> Option<(BrushRecord, Vec<DoodadAlternativeRecord>)> {
    if attr_str(brush_node, "type") != "doodad" {
        return None;
    }
    let brush = parse_draggable_brush(source_file, brush_node, "doodad");
    if brush.name.is_empty() {
        warnings.push(format!(
            "SQLite doodad import found brush without name in {}",
            file_name(source_file)
        ));
        return None;
    }
    let mut alternatives = Vec::new();
    let mut sort_order = 0;
    for child in &brush_node.children {
        if lower_name(child) != "alternate" {
            continue;
        }
        // Empty alternatives are kept, with their sort order.
        let mut alternative = DoodadAlternativeRecord {
            sort_order,
            ..DoodadAlternativeRecord::default()
        };
        sort_order += 1;
        collect_doodad_alternative_content(child, &mut alternative);
        alternatives.push(alternative);
    }
    if node_has_doodad_content(brush_node) {
        // Direct content goes into a fresh alternative, or is appended
        // to the last `<alternate>` when there is one.
        if alternatives.is_empty() {
            let mut alternative = DoodadAlternativeRecord {
                sort_order,
                ..DoodadAlternativeRecord::default()
            };
            collect_doodad_alternative_content(brush_node, &mut alternative);
            alternatives.push(alternative);
        } else if let Some(last) = alternatives.last_mut() {
            collect_doodad_alternative_content(brush_node, last);
        }
    }
    Some((brush, alternatives))
}

/// `(align, sort_order, [(item_id, chance, sort_order)])`, the shared
/// shape of carpet and table nodes.
type AlignedNode = (String, i32, Vec<(i32, i32, i32)>);

/// `ParseAlignedBrushNode` (carpet and table). Carpet containers may
/// carry a direct `id` instead of nested items; table containers may
/// not.
fn parse_aligned_brush_node(
    source_file: &Path,
    brush_node: &XmlElement,
    expected_brush_type: &str,
    container_node_name: &str,
    allow_direct_id_fallback: bool,
    warnings: &mut Vec<String>,
) -> Option<(BrushRecord, Vec<AlignedNode>)> {
    if attr_str(brush_node, "type") != expected_brush_type {
        return None;
    }
    let brush = BrushRecord {
        name: attr_str(brush_node, "name").to_owned(),
        brush_type: expected_brush_type.to_owned(),
        look_id: attr_int(brush_node, "lookid"),
        server_look_id: attr_int(brush_node, "server_lookid"),
        source_file: material_source_path(source_file),
        ..BrushRecord::default()
    };
    if brush.name.is_empty() {
        warnings.push(format!(
            "SQLite {expected_brush_type} import found brush without name in {}",
            file_name(source_file)
        ));
        return None;
    }
    let mut nodes = Vec::new();
    let mut node_sort_order = 0;
    for child in &brush_node.children {
        if lower_name(child) != container_node_name {
            continue;
        }
        // The counter advances even when the node is dropped for
        // having no items.
        let align = attr_str(child, "align").to_owned();
        let sort_order = node_sort_order;
        node_sort_order += 1;
        let mut items = Vec::new();
        let mut item_sort_order = 0;
        let mut has_nested_items = false;
        for item_node in &child.children {
            if lower_name(item_node) != "item" {
                continue;
            }
            has_nested_items = true;
            let item_id = attr_int(item_node, "id");
            if item_id <= 0 {
                continue;
            }
            items.push((item_id, attr_int(item_node, "chance"), item_sort_order));
            item_sort_order += 1;
        }
        if allow_direct_id_fallback && !has_nested_items {
            let item_id = attr_int(child, "id");
            if item_id > 0 {
                items.push((item_id, 1, 0));
            }
        }
        if !items.is_empty() {
            nodes.push((align, sort_order, items));
        }
    }
    Some((brush, nodes))
}

enum ParsedDecorativeBrush {
    Doodad(BrushRecord, Vec<DoodadAlternativeRecord>),
    Carpet(BrushRecord, Vec<CarpetNodeRecord>),
    Table(BrushRecord, Vec<TableNodeRecord>),
}

impl ParsedDecorativeBrush {
    fn brush(&self) -> &BrushRecord {
        match self {
            Self::Doodad(brush, _) | Self::Carpet(brush, _) | Self::Table(brush, _) => brush,
        }
    }
}

/// `ParseDecorativeBrushNode`: doodad, then carpet, then table.
fn parse_decorative_brush_node(
    filename: &Path,
    brush_node: &XmlElement,
    warnings: &mut Vec<String>,
) -> Option<ParsedDecorativeBrush> {
    if let Some((brush, alternatives)) = parse_doodad_brush_node(filename, brush_node, warnings) {
        return Some(ParsedDecorativeBrush::Doodad(brush, alternatives));
    }
    if let Some((brush, nodes)) =
        parse_aligned_brush_node(filename, brush_node, "carpet", "carpet", true, warnings)
    {
        return Some(ParsedDecorativeBrush::Carpet(
            brush,
            nodes
                .into_iter()
                .map(|(align, sort_order, items)| CarpetNodeRecord {
                    align,
                    sort_order,
                    items: items
                        .into_iter()
                        .map(|(item_id, chance, sort_order)| CarpetNodeItemRecord {
                            item_id,
                            chance,
                            sort_order,
                        })
                        .collect(),
                })
                .collect(),
        ));
    }
    if let Some((brush, nodes)) =
        parse_aligned_brush_node(filename, brush_node, "table", "table", false, warnings)
    {
        return Some(ParsedDecorativeBrush::Table(
            brush,
            nodes
                .into_iter()
                .map(|(align, sort_order, items)| TableNodeRecord {
                    align,
                    sort_order,
                    items: items
                        .into_iter()
                        .map(|(item_id, chance, sort_order)| TableNodeItemRecord {
                            item_id,
                            chance,
                            sort_order,
                        })
                        .collect(),
                })
                .collect(),
        ));
    }
    None
}

/// `StoreDecorativeBrushContent`.
fn store_decorative_brush_content(
    database: &mut BrushDatabase,
    parsed: &ParsedDecorativeBrush,
    brush_id: i64,
    warnings: &mut Vec<String>,
) -> bool {
    let brush_name = &parsed.brush().name;
    let (kind, result) = match parsed {
        ParsedDecorativeBrush::Doodad(_, alternatives) => (
            "doodad",
            database.replace_doodad_alternatives(brush_id, alternatives),
        ),
        ParsedDecorativeBrush::Carpet(_, nodes) => {
            ("carpet", database.replace_carpet_nodes(brush_id, nodes))
        }
        ParsedDecorativeBrush::Table(_, nodes) => {
            ("table", database.replace_table_nodes(brush_id, nodes))
        }
    };
    match result {
        Ok(()) => true,
        Err(error) => {
            warnings.push(format!(
                "SQLite {kind} import failed for brush \"{brush_name}\": {error}"
            ));
            false
        }
    }
}

fn import_decorative_brushes_recursive(
    database: &mut BrushDatabase,
    filename: &Path,
    warnings: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
) -> bool {
    if !visited.insert(filename.to_path_buf()) {
        return true;
    }
    let Some(materials_node) =
        load_materials_document_root(filename, "SQLite decorative import", warnings)
    else {
        return false;
    };
    for child in &materials_node.children {
        match lower_name(child).as_str() {
            "include" => {
                let include_path = attr_str(child, "file");
                if !include_path.is_empty()
                    && !import_decorative_brushes_recursive(
                        database,
                        &resolve_material_include(filename, include_path),
                        warnings,
                        visited,
                    )
                {
                    return false;
                }
            }
            "brush" => {
                let Some(parsed) = parse_decorative_brush_node(filename, child, warnings) else {
                    continue;
                };
                let brush_id = match database.upsert_brush(parsed.brush()) {
                    Ok(id) => id,
                    Err(error) => {
                        warnings.push(format!(
                            "SQLite decorative import failed for brush \"{}\": {error}",
                            parsed.brush().name
                        ));
                        return false;
                    }
                };
                if !store_decorative_brush_content(database, &parsed, brush_id, warnings) {
                    return false;
                }
                if let Err(error) = database.replace_brush_links(brush_id, &[]) {
                    warnings.push(format!(
                        "SQLite decorative link cleanup failed for brush \"{}\": {error}",
                        parsed.brush().name
                    ));
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Tilesets.

fn normalize_tileset_section_type(node_name: &str) -> Option<&'static str> {
    match node_name {
        "terrain" | "terrain_and_raw" => Some("terrain"),
        "doodad" | "doodad_and_raw" => Some("doodad"),
        "items" | "items_and_raw" => Some("items"),
        _ => None,
    }
}

fn collect_tileset_section_entries(section_node: &XmlElement, section: &mut TilesetSectionRecord) {
    let mut sort_order = 0;
    for entry_node in &section_node.children {
        let entry_node_name = lower_name(entry_node);
        if entry_node_name != "brush" && entry_node_name != "item" {
            continue;
        }
        let mut entry = TilesetEntryRecord {
            entry_kind: entry_node_name,
            brush_name: attr_str(entry_node, "name").to_owned(),
            item_id: attr_int(entry_node, "id"),
            from_item_id: attr_int(entry_node, "fromid"),
            to_item_id: attr_int(entry_node, "toid"),
            after_brush_name: attr_str(entry_node, "after").to_owned(),
            after_item_id: attr_int(entry_node, "afteritem"),
            sort_order,
            ..TilesetEntryRecord::default()
        };
        // The counter advances even for entries filtered out below.
        sort_order += 1;
        if entry.to_item_id == 0 {
            entry.to_item_id = if entry.from_item_id != 0 {
                entry.from_item_id
            } else {
                entry.item_id
            };
        }
        let keep = (entry.entry_kind == "brush" && !entry.brush_name.is_empty())
            || (entry.entry_kind == "item" && (entry.item_id > 0 || entry.from_item_id > 0));
        if keep {
            section.entries.push(entry);
        }
    }
}

/// `ParseTilesetNode`.
fn parse_tileset_node(
    source_file: &Path,
    tileset_node: &XmlElement,
    warnings: &mut Vec<String>,
) -> Option<TilesetStorageRecord> {
    let mut tileset = TilesetStorageRecord {
        name: attr_str(tileset_node, "name").to_owned(),
        source_file: material_source_path(source_file),
        sections: Vec::new(),
    };
    if tileset.name.is_empty() {
        warnings.push(format!(
            "SQLite tileset import found tileset without name in {}",
            file_name(source_file)
        ));
        return None;
    }
    let mut section_sort_order = 0;
    for child in &tileset_node.children {
        let Some(section_type) = normalize_tileset_section_type(&lower_name(child)) else {
            continue;
        };
        let mut section = TilesetSectionRecord {
            section_type: section_type.to_owned(),
            sort_order: section_sort_order,
            entries: Vec::new(),
        };
        section_sort_order += 1;
        collect_tileset_section_entries(child, &mut section);
        tileset.sections.push(section);
    }
    Some(tileset)
}

fn import_tilesets_recursive(
    filename: &Path,
    warnings: &mut Vec<String>,
    visited: &mut HashSet<PathBuf>,
    tilesets: &mut Vec<TilesetStorageRecord>,
) -> bool {
    if !visited.insert(filename.to_path_buf()) {
        return true;
    }
    let Some(materials_node) =
        load_materials_document_root(filename, "SQLite tileset import", warnings)
    else {
        return false;
    };
    for child in &materials_node.children {
        match lower_name(child).as_str() {
            "include" => {
                let include_path = attr_str(child, "file");
                if !include_path.is_empty()
                    && !import_tilesets_recursive(
                        &resolve_material_include(filename, include_path),
                        warnings,
                        visited,
                        tilesets,
                    )
                {
                    return false;
                }
            }
            "tileset" => {
                if let Some(tileset) = parse_tileset_node(filename, child, warnings) {
                    tilesets.push(tileset);
                }
            }
            _ => {}
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "rme-sqlite-bootstrap-{tag}-{}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, contents: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    /// A small synthetic materials tree exercising every brush kind.
    /// `brushs/grounds.xml` includes itself to prove the visited set.
    fn write_materials_tree(data_dir: &Path) {
        let materials = data_dir.join("materials");
        write_file(
            &materials.join("borders.xml"),
            r#"<materials><include file="borders/borders.xml"/></materials>"#,
        );
        write_file(
            &materials.join("borders/borders.xml"),
            r#"<materials>
                <border id="1" group="3">
                    <borderitem edge="n" item="1001"/>
                    <borderitem edge="s" item="1002"/>
                    <borderitem edge="" item="1003"/>
                    <borderitem edge="e" item="0"/>
                </border>
                <border id="2" type="optional">
                    <borderitem edge="cnw" item="1004"/>
                </border>
                <border id="0"><borderitem edge="n" item="1005"/></border>
            </materials>"#,
        );
        write_file(
            &materials.join("brushs.xml"),
            r#"<materials>
                <include file="brushs/grounds.xml"/>
                <include file="brushs/walls.xml"/>
                <include file="brushs/decorative.xml"/>
            </materials>"#,
        );
        write_file(
            &materials.join("brushs/grounds.xml"),
            r#"<materials>
                <include file="grounds.xml"/>
                <brush name="grass" type="ground" lookid="4526" server_lookid="4527" z-order="2900" randomize="true" solo_optional="true">
                    <item id="4526" chance="2500"/>
                    <item id="4527"/>
                    <item id="0"/>
                    <friend name="dirt"/>
                    <enemy name="water"/>
                    <optional id="2"/>
                    <optional ground_equivalent="4526">
                        <borderitem edge="n" item="2001"/>
                    </optional>
                    <border align="inner" id="1" to="dirt" super="true">
                        <specific>
                            <conditions>
                                <match_border id="1" edge="s"/>
                                <match_group group="3" edge="e"/>
                                <match_item id="999" edge="n"/>
                            </conditions>
                            <actions>
                                <replace_border id="1" edge="e" with="6652"/>
                                <delete_borders edge="w"/>
                            </actions>
                        </specific>
                    </border>
                    <border ground_equivalent="4527" to="none">
                        <borderitem edge="w" item="2002"/>
                    </border>
                    <border id="1"/>
                </brush>
                <brush name="dirt" type="ground" lookid="103">
                    <item id="103" chance="100"/>
                    <border id="1" to="all"/>
                    <friend name="grass"/>
                    <clear_friends/>
                    <enemy name="water"/>
                </brush>
                <brush name="cleared" type="ground" lookid="200">
                    <item id="200"/>
                    <border id="1"/>
                    <clear_borders/>
                    <optional id="2"/>
                </brush>
                <brush type="ground"><item id="1"/></brush>
            </materials>"#,
        );
        write_file(
            &materials.join("brushs/walls.xml"),
            r#"<materials>
                <brush name="stone wall" type="wall" server_lookid="5314" draggable="true" thickness="2/3">
                    <wall type="horizontal">
                        <item id="5314" chance="100"/>
                        <item id="5317"/>
                        <door id="5110" type="normal" open="true" hate="true"/>
                        <alternate>
                            <item id="6001" chance="50"/>
                        </alternate>
                    </wall>
                    <wall type="vertical">
                        <item id="5315" chance="100"/>
                    </wall>
                    <wall type="horizontal">
                        <item id="5318" chance="10"/>
                        <alternate>
                            <item id="6002" chance="50"/>
                        </alternate>
                    </wall>
                    <wall type="empty"/>
                    <alternate>
                        <item id="6003" chance="25"/>
                    </alternate>
                    <alternate/>
                    <friend name="dirt" redirect="true"/>
                    <friend name=""/>
                </brush>
                <brush type="wall"><wall type="horizontal"><item id="1"/></wall></brush>
            </materials>"#,
        );
        write_file(
            &materials.join("brushs/decorative.xml"),
            r#"<materials>
                <brush name="firefly" type="doodad" lookid="6490" draggable="true" thickness="10/10">
                    <alternate>
                        <item id="6490" chance="10"/>
                        <composite chance="5">
                            <tile x="0" y="0"><item id="7001"/><item id="7002"/></tile>
                            <tile x="1" y="0" z="-1"><item id="7003"/></tile>
                            <tile x="2" y="0"/>
                        </composite>
                    </alternate>
                    <alternate/>
                    <item id="6493" chance="10"/>
                </brush>
                <brush name="ice floe" type="carpet" server_lookid="7145">
                    <carpet align="n" id="7147"/>
                    <carpet align="e"><item id="7148" chance="10"/><item id="7149"/></carpet>
                    <carpet align="s"/>
                </brush>
                <brush name="log" type="table" server_lookid="3927">
                    <table align="north"><item id="3930" chance="10"/></table>
                    <table align="vertical" id="3931"/>
                </brush>
            </materials>"#,
        );
        write_file(
            &materials.join("tilesets.xml"),
            r#"<materials><include file="tilesets/main.xml"/></materials>"#,
        );
        write_file(
            &materials.join("tilesets/main.xml"),
            r#"<materials>
                <tileset name="Nature">
                    <terrain_and_raw>
                        <brush name="grass"/>
                        <brush name=""/>
                        <item id="4526"/>
                    </terrain_and_raw>
                    <doodad><brush name="firefly"/></doodad>
                    <items_and_raw>
                        <item fromid="6493" toid="6494"/>
                        <item id="6490" afteritem="4526"/>
                        <item id="0"/>
                    </items_and_raw>
                    <unknown><brush name="grass"/></unknown>
                </tileset>
                <tileset><terrain><brush name="grass"/></terrain></tileset>
            </materials>"#,
        );
    }

    fn initialized_bootstrap(tag: &str) -> (PathBuf, SqliteBootstrap, BrushDatabase) {
        let data_dir = temp_dir(tag);
        write_materials_tree(&data_dir);
        let bootstrap = SqliteBootstrap::in_data_directory(true, &data_dir);
        let mut database = BrushDatabase::new();
        let mut warnings = Vec::new();
        let path = bootstrap
            .initialize_brush_database(&mut database, &mut warnings)
            .unwrap();
        assert_eq!(path, Some(data_dir.join("materials/materials.db")));
        assert!(warnings.is_empty(), "{warnings:?}");
        (data_dir, bootstrap, database)
    }

    fn complete_brush(
        database: &mut BrushDatabase,
        name: &str,
        brush_type: &str,
    ) -> crate::brush_database::BrushStorageRecord {
        let id = brush_id(database, name, brush_type);
        database.get_complete_brush_by_id(id).unwrap()
    }

    fn brush_id(database: &mut BrushDatabase, name: &str, brush_type: &str) -> i64 {
        database
            .find_brush_by_name_and_type(name, brush_type)
            .unwrap()
            .unwrap_or_else(|| panic!("brush {name}/{brush_type} not found"))
            .id
    }

    #[test]
    fn bootstrap_imports_everything_and_then_skips() {
        let (data_dir, bootstrap, mut database) = initialized_bootstrap("full");

        // Before the import: required, with the exact reason.
        let skip = bootstrap
            .should_skip_bootstrap_imports(&mut database)
            .unwrap();
        assert!(!skip.skip);
        assert_eq!(
            skip.reason,
            "SQLite materials import required: materials.db is missing imported data for schema version 6."
        );

        let mut warnings = Vec::new();
        bootstrap
            .bootstrap_sqlite_database(&mut database, &mut warnings)
            .unwrap_or_else(|error| panic!("{error}; warnings: {warnings:?}"));
        // Only the nameless ground, wall and tileset warn.
        assert_eq!(
            warnings,
            vec![
                "SQLite ground import found ground brush without name in grounds.xml",
                "SQLite wall import found wall brush without name in walls.xml",
                "SQLite tileset import found tileset without name in main.xml",
            ]
        );

        let report = database.generate_audit_report().unwrap();
        assert_eq!(report.brush_count, 7); // 3 ground, 1 wall, doodad+carpet+table
        assert_eq!(report.border_set_count, 4); // 2 global + 2 inline
        assert_eq!(report.tileset_count, 1);
        assert_eq!(report.tileset_section_count, 3);
        assert_eq!(report.tileset_entry_count, 5);
        assert_eq!(report.unresolved_ground_targets, 0);
        // "water" is not a brush, so grass/dirt enemy links stay open.
        assert_eq!(report.unresolved_brush_links, 2);

        // Ground brush: items, borders (optional first), cases, links.
        let grass_id = brush_id(&mut database, "grass", "ground");
        let grass = database.get_complete_brush_by_id(grass_id).unwrap();
        assert_eq!(grass.brush.look_id, 4526);
        assert_eq!(grass.brush.server_look_id, 4527);
        assert_eq!(grass.brush.z_order, 2900);
        assert!(grass.brush.randomize && grass.brush.solo_optional);
        assert!(grass.brush.source_file.ends_with("brushs/grounds.xml"));
        assert_eq!(
            grass
                .items
                .iter()
                .map(|item| (item.item_id, item.chance))
                .collect::<Vec<_>>(),
            vec![(4526, 2500), (4527, 1)]
        );
        let roles: Vec<(&str, &str, &str, i32)> = grass
            .borders
            .iter()
            .map(|border| {
                (
                    border.border_role.as_str(),
                    border.align.as_str(),
                    border.target_mode.as_str(),
                    border.sort_order,
                )
            })
            .collect();
        assert_eq!(
            roles,
            // Read back ordered by sort_order, so the two groups
            // interleave; within one sort order the optional border
            // (inserted first) precedes the normal one.
            vec![
                ("optional", "optional", "none", 0),
                ("normal", "inner", "brush", 0),
                ("optional", "optional", "none", 1),
                ("normal", "outer", "none", 1),
                ("normal", "outer", "all", 2),
            ]
        );
        let targeted = &grass.borders[1];
        assert!(targeted.super_border);
        assert_eq!(targeted.target_brush_name, "dirt");
        assert_eq!(
            targeted.target_brush_id,
            brush_id(&mut database, "dirt", "ground")
        );
        assert_eq!(targeted.cases.len(), 1);
        let case = &targeted.cases[0];
        assert_eq!(
            case.conditions
                .iter()
                .map(|c| (c.condition_type.as_str(), c.match_value, c.edge.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("match_border", 1, "s"),
                ("match_group", 3, "e"),
                ("match_item", 999, "n"),
            ]
        );
        assert_eq!(
            case.actions
                .iter()
                .map(|a| (a.action_type.as_str(), a.target_value, a.replacement_value))
                .collect::<Vec<_>>(),
            vec![("replace_border", 1, 6652), ("delete_borders", 0, 0)]
        );
        assert_eq!(
            grass
                .links
                .iter()
                .map(|link| (link.relation_type.as_str(), link.target_brush_name.as_str()))
                .collect::<Vec<_>>(),
            vec![("friend", "dirt"), ("enemy", "water")]
        );
        assert_eq!(
            grass.links[0].target_brush_id,
            brush_id(&mut database, "dirt", "ground")
        );

        // clear_friends wiped dirt's friend link; clear_borders wiped
        // the normal border but kept the optional one.
        let dirt = complete_brush(&mut database, "dirt", "ground");
        assert_eq!(dirt.links.len(), 1);
        assert_eq!(dirt.links[0].relation_type, "enemy");
        let cleared = complete_brush(&mut database, "cleared", "ground");
        assert_eq!(cleared.borders.len(), 1);
        assert_eq!(cleared.borders[0].border_role, "optional");

        // Wall: merged parts, nested/standalone alternates, door,
        // redirect link, thickness.
        let wall = complete_brush(&mut database, "stone wall", "wall");
        assert_eq!((wall.brush.thickness, wall.brush.thickness_ceiling), (2, 3));
        assert!(wall.brush.draggable);
        let part_types: Vec<(&str, i32)> = wall
            .wall_parts
            .iter()
            .map(|part| (part.part_type.as_str(), part.sort_order))
            .collect();
        assert_eq!(
            part_types,
            vec![
                ("horizontal", 0),
                ("horizontal/alternate/0", 1),
                ("vertical", 2),
                ("empty", 3),
                ("alternate/0", 3),
            ]
        );
        let horizontal = &wall.wall_parts[0];
        assert_eq!(
            horizontal
                .items
                .iter()
                .map(|item| (item.item_id, item.chance))
                .collect::<Vec<_>>(),
            vec![(5314, 100), (5317, 0), (5318, 10)]
        );
        assert_eq!(horizontal.doors.len(), 1);
        assert_eq!(horizontal.doors[0].item_id, 5110);
        assert_eq!(horizontal.doors[0].door_type, "normal");
        assert!(horizontal.doors[0].is_open && horizontal.doors[0].wall_hate_me);
        assert_eq!(
            wall.wall_parts[1]
                .items
                .iter()
                .map(|item| item.item_id)
                .collect::<Vec<_>>(),
            vec![6001, 6002]
        );
        assert_eq!(
            wall.links
                .iter()
                .map(|link| link.relation_type.as_str())
                .collect::<Vec<_>>(),
            vec!["friend", "redirect"]
        );

        // Doodad: direct item appended to the last (empty) alternate.
        let doodad = complete_brush(&mut database, "firefly", "doodad");
        assert_eq!(doodad.doodad_alternatives.len(), 2);
        let first = &doodad.doodad_alternatives[0];
        assert_eq!(first.single_items.len(), 1);
        assert_eq!(first.composites.len(), 1);
        assert_eq!(first.composites[0].chance, 5);
        assert_eq!(first.composites[0].tiles.len(), 2);
        assert_eq!(first.composites[0].tiles[1].offset_z, -1);
        assert_eq!(
            doodad.doodad_alternatives[1]
                .single_items
                .iter()
                .map(|item| item.item_id)
                .collect::<Vec<_>>(),
            vec![6493]
        );

        // Carpet direct-id fallback; table has none, so its `id`-only
        // node is dropped. The empty carpet node leaves a sort gap.
        let carpet = complete_brush(&mut database, "ice floe", "carpet");
        assert_eq!(carpet.carpet_nodes.len(), 2);
        assert_eq!(carpet.carpet_nodes[0].items[0].item_id, 7147);
        assert_eq!(carpet.carpet_nodes[0].items[0].chance, 1);
        assert_eq!(carpet.carpet_nodes[1].items.len(), 2);
        let table = complete_brush(&mut database, "log", "table");
        assert_eq!(table.table_nodes.len(), 1);
        assert_eq!(table.table_nodes[0].align, "north");

        // Tileset: section normalisation, entry filtering and gaps.
        let tilesets = database.get_all_tilesets().unwrap();
        assert_eq!(tilesets.len(), 1);
        let nature = &tilesets[0];
        assert_eq!(
            nature
                .sections
                .iter()
                .map(|section| section.section_type.as_str())
                .collect::<Vec<_>>(),
            vec!["terrain", "doodad", "items"]
        );
        let terrain = &nature.sections[0].entries;
        assert_eq!(terrain.len(), 2);
        assert_eq!(terrain[0].brush_name, "grass");
        assert_eq!(terrain[0].brush_id, grass_id);
        assert_eq!(terrain[1].item_id, 4526);
        assert_eq!(terrain[1].sort_order, 2); // gap from the empty brush
        let items = &nature.sections[2].entries;
        assert_eq!((items[0].from_item_id, items[0].to_item_id), (6493, 6494));
        assert_eq!(items[1].after_item_id, 4526);
        assert_eq!(items[1].to_item_id, 6490);

        // After the import: skip, with the exact reason.
        let skip = bootstrap
            .should_skip_bootstrap_imports(&mut database)
            .unwrap();
        assert!(skip.skip);
        assert_eq!(
            skip.reason,
            "SQLite materials import skipped: materials.db already matches schema version 6 and contains imported data."
        );

        database.close();
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn bootstrap_reimport_replaces_previous_data() {
        let (data_dir, bootstrap, mut database) = initialized_bootstrap("reimport");
        let mut warnings = Vec::new();
        bootstrap
            .bootstrap_sqlite_database(&mut database, &mut warnings)
            .unwrap_or_else(|error| panic!("{error}; warnings: {warnings:?}"));
        let first = database.generate_audit_report().unwrap();

        // Idempotent: a second run yields the same counts.
        warnings.clear();
        bootstrap
            .bootstrap_sqlite_database(&mut database, &mut warnings)
            .unwrap_or_else(|error| panic!("{error}; warnings: {warnings:?}"));
        assert_eq!(database.generate_audit_report().unwrap(), first);

        // Removing a brush from the XML removes it from the database,
        // inline borders included.
        write_file(
            &data_dir.join("materials/brushs/decorative.xml"),
            r#"<materials>
                <brush name="firefly" type="doodad"><item id="6490"/></brush>
            </materials>"#,
        );
        warnings.clear();
        bootstrap
            .bootstrap_sqlite_database(&mut database, &mut warnings)
            .unwrap_or_else(|error| panic!("{error}; warnings: {warnings:?}"));
        assert!(database
            .find_brush_by_name_and_type("ice floe", "carpet")
            .unwrap()
            .is_none());
        assert!(database
            .find_brush_by_name_and_type("log", "table")
            .unwrap()
            .is_none());
        let report = database.generate_audit_report().unwrap();
        assert_eq!(report.brush_count, first.brush_count - 2);
        assert_eq!(report.border_set_count, first.border_set_count);

        database.close();
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn missing_border_reference_rolls_back_bootstrap() {
        let (data_dir, bootstrap, mut database) = initialized_bootstrap("missing-border");
        write_file(
            &data_dir.join("materials/brushs/grounds.xml"),
            r#"<materials>
                <brush name="grass" type="ground"><item id="1"/><border id="999"/></brush>
            </materials>"#,
        );
        let mut warnings = Vec::new();
        let error = bootstrap
            .bootstrap_sqlite_database(&mut database, &mut warnings)
            .unwrap_err();
        assert_eq!(error, "Failed to import ground brushes into SQLite.");
        assert!(warnings.contains(&"SQLite border id 999 not found for \"grass\"".to_owned()));
        // The transaction rolled back: no brushes, no border sets.
        let report = database.generate_audit_report().unwrap();
        assert_eq!(report.brush_count, 0);
        assert_eq!(report.border_set_count, 0);

        database.close();
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn disabled_backend_is_a_noop() {
        let data_dir = temp_dir("disabled");
        write_materials_tree(&data_dir);
        let bootstrap = SqliteBootstrap::in_data_directory(false, &data_dir);
        let mut database = BrushDatabase::new();
        let mut warnings = Vec::new();
        assert_eq!(
            bootstrap
                .initialize_brush_database(&mut database, &mut warnings)
                .unwrap(),
            None
        );
        assert!(!database.is_open());
        assert!(!data_dir.join("materials/materials.db").exists());
        assert_eq!(
            bootstrap
                .should_skip_bootstrap_imports(&mut database)
                .unwrap(),
            BootstrapSkip::default()
        );
        bootstrap
            .bootstrap_sqlite_database(&mut database, &mut warnings)
            .unwrap_or_else(|error| panic!("{error}; warnings: {warnings:?}"));
        bootstrap
            .migrate_grounds_to_sqlite(&mut database, &mut warnings)
            .unwrap();
        bootstrap
            .migrate_walls_to_sqlite(&mut database, &mut warnings)
            .unwrap();
        bootstrap
            .migrate_decorative_brushes_to_sqlite(&mut database, &mut warnings)
            .unwrap();
        bootstrap
            .migrate_tilesets_to_sqlite(&mut database, &mut warnings)
            .unwrap();
        bootstrap
            .migrate_single_brush_to_sqlite(
                &mut database,
                &data_dir.join("materials/brushs.xml"),
                "grass",
                &mut warnings,
            )
            .unwrap();
        assert!(warnings.is_empty());
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn not_open_database_errors() {
        let data_dir = temp_dir("not-open");
        let bootstrap = SqliteBootstrap::in_data_directory(true, &data_dir);
        let mut database = BrushDatabase::new();
        let mut warnings = Vec::new();
        assert_eq!(
            bootstrap
                .should_skip_bootstrap_imports(&mut database)
                .unwrap_err(),
            DATABASE_NOT_OPEN_ERROR
        );
        assert_eq!(
            bootstrap
                .bootstrap_sqlite_database(&mut database, &mut warnings)
                .unwrap_err(),
            DATABASE_NOT_OPEN_ERROR
        );
        assert_eq!(
            bootstrap
                .migrate_grounds_to_sqlite(&mut database, &mut warnings)
                .unwrap_err(),
            DATABASE_NOT_OPEN_ERROR
        );
        assert_eq!(
            bootstrap
                .migrate_single_brush_to_sqlite(
                    &mut database,
                    &data_dir.join("materials/brushs.xml"),
                    "grass",
                    &mut warnings,
                )
                .unwrap_err(),
            DATABASE_NOT_OPEN_ERROR
        );
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn migrate_single_brush_simple_composite_and_missing() {
        let data_dir = temp_dir("single");
        let materials = data_dir.join("materials");
        write_file(
            &materials.join("brushs.xml"),
            r#"<materials><include file="brushs/more.xml"/></materials>"#,
        );
        write_file(
            &materials.join("brushs/more.xml"),
            r#"<materials>
                <brush name="simple" type="ground" lookid="10" server_lookid="11" z-order="5">
                    <item id="100" chance="3"/>
                    <item chance="3"/>
                    <item id="101"/>
                </brush>
                <brush name="empty" type="doodad"/>
                <brush name="composite" type="doodad">
                    <item id="200"/>
                    <composite><tile x="0" y="0"><item id="201"/></tile></composite>
                </brush>
                <brush name="untyped"><item id="300"/></brush>
            </materials>"#,
        );
        let bootstrap = SqliteBootstrap::in_data_directory(true, &data_dir);
        let mut database = BrushDatabase::new();
        let mut warnings = Vec::new();
        bootstrap
            .initialize_brush_database(&mut database, &mut warnings)
            .unwrap();
        let root = materials.join("brushs.xml");

        bootstrap
            .migrate_single_brush_to_sqlite(&mut database, &root, "simple", &mut warnings)
            .unwrap();
        let simple = complete_brush(&mut database, "simple", "ground");
        // server_lookid wins for look_id; source file stays empty.
        assert_eq!(simple.brush.look_id, 11);
        assert_eq!(simple.brush.server_look_id, 0);
        assert_eq!(simple.brush.z_order, 5);
        assert_eq!(simple.brush.source_file, "");
        assert_eq!(
            simple
                .items
                .iter()
                .map(|item| (item.item_id, item.chance))
                .collect::<Vec<_>>(),
            vec![(100, 3), (101, 1)]
        );

        warnings.clear();
        bootstrap
            .migrate_single_brush_to_sqlite(&mut database, &root, "empty", &mut warnings)
            .unwrap();
        assert_eq!(
            warnings,
            vec!["SQLite validation import found brush \"empty\" without direct item nodes."]
        );

        assert_eq!(
            bootstrap
                .migrate_single_brush_to_sqlite(&mut database, &root, "composite", &mut warnings)
                .unwrap_err(),
            "Only simple brushes with direct <item> nodes are supported by the SQLite validation import."
        );
        assert_eq!(
            bootstrap
                .migrate_single_brush_to_sqlite(&mut database, &root, "untyped", &mut warnings)
                .unwrap_err(),
            "Brush node is missing required name/type attributes."
        );
        assert_eq!(
            bootstrap
                .migrate_single_brush_to_sqlite(&mut database, &root, "nope", &mut warnings)
                .unwrap_err(),
            "Brush \"nope\" was not found in materials XML includes."
        );

        database.close();
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn pugixml_attribute_semantics() {
        let root = crate::parse_xml(
            br#"<materials><brush name="x" type="ground" lookid=" 42abc" z-order="-7" randomize="yes" solo_optional="TRUE" draggable="on" one_size="1x"/></materials>"#,
        )
        .unwrap();
        let brush = &root.children[0];
        assert_eq!(attr_int(brush, "lookid"), 42);
        assert_eq!(attr_int(brush, "z-order"), -7);
        assert_eq!(attr_int_or(brush, "missing", 1), 1);
        // pugixml `as_bool` reads only the first character.
        assert!(attr_bool(brush, "randomize"));
        assert!(attr_bool(brush, "solo_optional"));
        assert!(!attr_bool(brush, "draggable"));
        assert!(attr_bool(brush, "one_size"));
        assert_eq!(parse_thickness_string("10/100"), (10, 100));
        assert_eq!(parse_thickness_string("10"), (10, 0));
        assert_eq!(parse_thickness_string(""), (0, 0));
        assert_eq!(parse_thickness_string("x/y"), (0, 0));
        assert_eq!(parse_thickness_string("5 / 6 "), (5, 6));
    }
}
