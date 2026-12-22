//! SQLite materials storage, ported from `brush_database.h` /
//! `brush_database.cpp`: the session (open modes, pragmas, nested
//! savepoint transactions), the schema manager (migrations v1..=v6,
//! including the destructive table recreates in v3..=v6) and the brush
//! and catalog repositories, behind the same `BrushDatabase` facade.
//!
//! The original reports failure as `bool` plus a `lastError` string; here
//! methods return `Result<T, String>` where the `String` is exactly that
//! message, and [`BrushDatabase::last_error`] is kept updated the same
//! way. The `find_*` methods, which return `false` without setting an
//! error when nothing matches, return `Ok(None)` instead.
//!
//! Not wired up yet: importing the materials XML into SQLite and the
//! inspector GUI that reads it back are separate modules; this is the
//! headless storage layer only.

use std::path::{Path, PathBuf};

use rusqlite::types::{ToSql, ValueRef};
use rusqlite::{params, Connection, OpenFlags, Row};

/// Schema version this port creates and expects (the original's
/// `kBrushDatabaseSchemaVersion`).
pub const EXPECTED_SCHEMA_VERSION: i32 = 6;

const BRUSH_SELECT_COLUMNS: &str = "id, name, type, look_id, z_order, source_file, \
    server_look_id, draggable, on_blocking, on_duplicate, redo_borders, randomize, \
    one_size, solo_optional, thickness, thickness_ceiling";

const RECREATE_TILESET_TABLES_SQL: &str = concat!(
    "DROP TABLE IF EXISTS tileset_brush_entries;",
    "DROP TABLE IF EXISTS tileset_sections;",
    "DROP TABLE IF EXISTS tilesets;",
    "CREATE TABLE tilesets (",
    "id INTEGER PRIMARY KEY AUTOINCREMENT,",
    "name TEXT NOT NULL UNIQUE,",
    "source_file TEXT NOT NULL DEFAULT '',",
    "created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,",
    "updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP",
    ");",
    "CREATE TABLE tileset_sections (",
    "id INTEGER PRIMARY KEY AUTOINCREMENT,",
    "tileset_id INTEGER NOT NULL,",
    "section_type TEXT NOT NULL,",
    "sort_order INTEGER NOT NULL DEFAULT 0,",
    "FOREIGN KEY (tileset_id) REFERENCES tilesets(id) ON DELETE CASCADE",
    ");",
    "CREATE TABLE tileset_brush_entries (",
    "id INTEGER PRIMARY KEY AUTOINCREMENT,",
    "tileset_section_id INTEGER NOT NULL,",
    "entry_kind TEXT NOT NULL DEFAULT 'brush',",
    "brush_id INTEGER,",
    "brush_name TEXT NOT NULL DEFAULT '',",
    "item_id INTEGER NOT NULL DEFAULT 0,",
    "from_item_id INTEGER NOT NULL DEFAULT 0,",
    "to_item_id INTEGER NOT NULL DEFAULT 0,",
    "after_brush_name TEXT NOT NULL DEFAULT '',",
    "after_item_id INTEGER NOT NULL DEFAULT 0,",
    "sort_order INTEGER NOT NULL DEFAULT 0,",
    "FOREIGN KEY (tileset_section_id) REFERENCES tileset_sections(id) ON DELETE CASCADE,",
    "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE SET NULL",
    ");",
    "CREATE INDEX idx_tileset_brush_entries_section ON tileset_brush_entries(tileset_section_id, sort_order);",
    "CREATE INDEX idx_tileset_brush_entries_name ON tileset_brush_entries(brush_name);",
    "CREATE INDEX idx_tileset_brush_entries_item ON tileset_brush_entries(item_id, from_item_id, to_item_id);",
);

// ---------------------------------------------------------------------------
// Records (the header's structs, field for field; `type` becomes
// `brush_type` since `type` is a Rust keyword).

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushRecord {
    pub id: i64,
    pub name: String,
    pub brush_type: String,
    pub look_id: i32,
    pub z_order: i32,
    pub source_file: String,
    pub server_look_id: i32,
    pub draggable: bool,
    pub on_blocking: bool,
    pub on_duplicate: bool,
    pub redo_borders: bool,
    pub randomize: bool,
    pub one_size: bool,
    pub solo_optional: bool,
    pub thickness: i32,
    pub thickness_ceiling: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushItemRecord {
    pub brush_id: i64,
    pub item_id: i32,
    pub chance: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BorderSetRecord {
    pub id: i64,
    pub xml_border_id: i32,
    pub owner_brush_id: i64,
    pub border_scope: String,
    pub border_type: String,
    pub border_group: i32,
    pub ground_equivalent: i32,
    pub source_file: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BorderSetItemRecord {
    pub border_set_id: i64,
    pub edge: String,
    pub item_id: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroundBorderCaseConditionRecord {
    pub condition_type: String,
    pub match_value: i32,
    pub edge: String,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroundBorderCaseActionRecord {
    pub action_type: String,
    pub target_value: i32,
    pub edge: String,
    pub replacement_value: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroundBorderCaseRecord {
    pub sort_order: i32,
    pub conditions: Vec<GroundBorderCaseConditionRecord>,
    pub actions: Vec<GroundBorderCaseActionRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroundBrushBorderRecord {
    pub border_set_id: i64,
    pub border_role: String,
    pub align: String,
    pub target_mode: String,
    pub target_brush_id: i64,
    pub target_brush_name: String,
    pub super_border: bool,
    pub sort_order: i32,
    pub cases: Vec<GroundBorderCaseRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushLinkRecord {
    pub brush_id: i64,
    pub target_brush_id: i64,
    pub target_brush_name: String,
    pub relation_type: String,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WallPartItemRecord {
    pub item_id: i32,
    pub chance: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WallPartDoorRecord {
    pub item_id: i32,
    pub door_type: String,
    pub is_open: bool,
    pub wall_hate_me: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WallPartRecord {
    pub part_type: String,
    pub sort_order: i32,
    pub items: Vec<WallPartItemRecord>,
    pub doors: Vec<WallPartDoorRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarpetNodeItemRecord {
    pub item_id: i32,
    pub chance: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarpetNodeRecord {
    pub align: String,
    pub sort_order: i32,
    pub items: Vec<CarpetNodeItemRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableNodeItemRecord {
    pub item_id: i32,
    pub chance: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableNodeRecord {
    pub align: String,
    pub sort_order: i32,
    pub items: Vec<TableNodeItemRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadSingleItemRecord {
    pub item_id: i32,
    pub chance: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadCompositeTileItemRecord {
    pub item_id: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadCompositeTileRecord {
    pub offset_x: i32,
    pub offset_y: i32,
    pub offset_z: i32,
    pub sort_order: i32,
    pub items: Vec<DoodadCompositeTileItemRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadCompositeRecord {
    pub chance: i32,
    pub sort_order: i32,
    pub tiles: Vec<DoodadCompositeTileRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadAlternativeRecord {
    pub sort_order: i32,
    pub single_items: Vec<DoodadSingleItemRecord>,
    pub composites: Vec<DoodadCompositeRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TilesetEntryRecord {
    pub entry_kind: String,
    pub brush_id: i64,
    pub brush_name: String,
    pub item_id: i32,
    pub from_item_id: i32,
    pub to_item_id: i32,
    pub after_brush_name: String,
    pub after_item_id: i32,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TilesetSectionRecord {
    pub section_type: String,
    pub sort_order: i32,
    pub entries: Vec<TilesetEntryRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TilesetStorageRecord {
    pub name: String,
    pub source_file: String,
    pub sections: Vec<TilesetSectionRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushStorageRecord {
    pub brush: BrushRecord,
    pub items: Vec<BrushItemRecord>,
    pub borders: Vec<GroundBrushBorderRecord>,
    pub links: Vec<BrushLinkRecord>,
    pub wall_parts: Vec<WallPartRecord>,
    pub carpet_nodes: Vec<CarpetNodeRecord>,
    pub table_nodes: Vec<TableNodeRecord>,
    pub doodad_alternatives: Vec<DoodadAlternativeRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushTypeCountRecord {
    pub brush_type: String,
    pub count: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MaterialsDatabaseAuditReport {
    pub brush_count: i32,
    pub border_set_count: i32,
    pub tileset_count: i32,
    pub tileset_section_count: i32,
    pub tileset_entry_count: i32,
    pub unresolved_ground_targets: i32,
    pub unresolved_brush_links: i32,
    pub unresolved_tileset_entries: i32,
    pub brush_type_counts: Vec<BrushTypeCountRecord>,
}

// ---------------------------------------------------------------------------
// Internal error plumbing. The original distinguishes prepare failures
// ("Failed to prepare SQLite statement: <errmsg>") from step failures
// ("<prefix>: <errmsg>"); `DbError` carries that distinction out of the
// scoped statement borrows so `last_error` can be updated afterwards.

enum DbError {
    Prepare(rusqlite::Error),
    Op(&'static str, rusqlite::Error),
}

type DbResult<T> = std::result::Result<T, DbError>;

/// `(align, sort_order, [(item_id, chance, sort_order)])`: the shared
/// shape of carpet and table nodes.
type AlignedNode = (String, i32, Vec<(i32, i32, i32)>);

fn sqlite_message(error: &rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(_, Some(message)) => message.clone(),
        _ => error.to_string(),
    }
}

/// `BindNullableInt64`: ids `<= 0` bind NULL.
fn nullable_id(value: i64) -> Option<i64> {
    (value > 0).then_some(value)
}

/// Text as the original binds/reads it: `utf8_str()` and
/// `wxString::FromUTF8(const char*)` both stop at the first NUL.
fn cstr(text: &str) -> &str {
    match text.find('\0') {
        Some(end) => &text[..end],
        None => text,
    }
}

/// SQLite's text-to-integer conversion (`sqlite3Atoi64`): leading
/// whitespace, an optional sign, then digits until the first
/// non-digit; no digits reads as 0 and overflow clamps.
fn sqlite_atoi64(bytes: &[u8]) -> i64 {
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let negative = match bytes.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut value: i128 = 0;
    let mut any = false;
    while let Some(&digit) = bytes.get(i) {
        if !digit.is_ascii_digit() {
            break;
        }
        any = true;
        value = value * 10 + i128::from(digit - b'0');
        if value > i128::from(i64::MAX) + 1 {
            value = i128::from(i64::MAX) + 1;
        }
        i += 1;
    }
    if !any {
        return 0;
    }
    if negative {
        (-value).clamp(i128::from(i64::MIN), 0) as i64
    } else {
        value.clamp(0, i128::from(i64::MAX)) as i64
    }
}

/// SQLite's REAL-to-TEXT conversion: `%!.15g` (15 significant digits,
/// a decimal point always present, two-digit signed exponent).
fn sqlite_real_text(value: f64) -> String {
    if value == 0.0 {
        return "0.0".into();
    }
    let scientific = format!("{value:.14e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("e notation");
    let exponent: i32 = exponent.parse().expect("exponent");
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if negative { "-" } else { "" };
    if !(-4..15).contains(&exponent) {
        let fraction = digits[1..].trim_end_matches('0');
        let fraction = if fraction.is_empty() { "0" } else { fraction };
        return format!("{sign}{}.{fraction}e{exponent:+03}", &digits[..1]);
    }
    let point = exponent + 1;
    let body = if point <= 0 {
        format!("0.{}{}", "0".repeat((-point) as usize), digits)
    } else if (point as usize) >= digits.len() {
        format!("{}{}", digits, "0".repeat(point as usize - digits.len()))
    } else {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    };
    let body = match body.split_once('.') {
        Some((whole, fraction)) => {
            let fraction = fraction.trim_end_matches('0');
            format!(
                "{whole}.{}",
                if fraction.is_empty() { "0" } else { fraction }
            )
        }
        None => format!("{body}.0"),
    };
    format!("{sign}{body}")
}

// Column readers mirroring `sqlite3_column_*`, including its type
// coercion: NULL reads as ""/0, TEXT/BLOB integers parse their numeric
// prefix, REAL truncates, `column_int` wraps to 32 bits, numbers read
// as text in SQLite's own rendering, and text stops at the first NUL.
fn col_text(row: &Row<'_>, index: usize) -> rusqlite::Result<String> {
    Ok(match row.get_ref(index)? {
        ValueRef::Null => String::new(),
        ValueRef::Integer(value) => value.to_string(),
        ValueRef::Real(value) => sqlite_real_text(value),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
            let end = bytes
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        }
    })
}

fn col_int64(row: &Row<'_>, index: usize) -> rusqlite::Result<i64> {
    Ok(match row.get_ref(index)? {
        ValueRef::Null => 0,
        ValueRef::Integer(value) => value,
        // `as` saturates and maps NaN to 0, like SQLite's cast.
        ValueRef::Real(value) => value as i64,
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => sqlite_atoi64(bytes),
    })
}

fn col_int(row: &Row<'_>, index: usize) -> rusqlite::Result<i32> {
    Ok(col_int64(row, index)? as i32)
}

fn col_bool(row: &Row<'_>, index: usize) -> rusqlite::Result<bool> {
    Ok(col_int(row, index)? != 0)
}

fn read_brush_record(row: &Row<'_>) -> rusqlite::Result<BrushRecord> {
    Ok(BrushRecord {
        id: col_int64(row, 0)?,
        name: col_text(row, 1)?,
        brush_type: col_text(row, 2)?,
        look_id: col_int(row, 3)?,
        z_order: col_int(row, 4)?,
        source_file: col_text(row, 5)?,
        server_look_id: col_int(row, 6)?,
        draggable: col_bool(row, 7)?,
        on_blocking: col_bool(row, 8)?,
        on_duplicate: col_bool(row, 9)?,
        redo_borders: col_bool(row, 10)?,
        randomize: col_bool(row, 11)?,
        one_size: col_bool(row, 12)?,
        solo_optional: col_bool(row, 13)?,
        thickness: col_int(row, 14)?,
        thickness_ceiling: col_int(row, 15)?,
    })
}

/// `wxFileName` path reconstruction: redundant separators and `.`
/// components drop out, `..` stays (no `Normalize` call in the
/// original), and a NUL byte truncates like the C string the original
/// hands to SQLite.
fn normalized_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn truncate_at_nul(path: &Path) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        if let Some(end) = bytes.iter().position(|&byte| byte == 0) {
            return PathBuf::from(std::ffi::OsStr::from_bytes(&bytes[..end]));
        }
    }
    path.to_path_buf()
}

/// The original's `wxFileName::GetFullPath`: relative paths are made
/// absolute against the working directory.
fn full_path(path: &Path) -> PathBuf {
    let path = truncate_at_nul(path);
    if path.is_absolute() {
        normalized_path(&path)
    } else {
        normalized_path(&std::env::current_dir().unwrap_or_default().join(&path))
    }
}

// ---------------------------------------------------------------------------

/// The `BrushDatabase` facade: session, schema manager and repositories
/// in one struct, as the original composes them.
pub struct BrushDatabase {
    connection: Option<Connection>,
    database_path: PathBuf,
    last_error: String,
    read_only: bool,
    transaction_depth: i32,
    next_savepoint_id: i32,
    savepoint_ids: Vec<i32>,
    /// Last `sqlite3_errmsg` text, for the original's nested-failure
    /// paths that re-prefix an already formatted error (see
    /// `append_db_message`).
    last_sqlite_message: String,
}

impl Default for BrushDatabase {
    fn default() -> Self {
        Self::new()
    }
}

impl BrushDatabase {
    pub fn new() -> Self {
        Self {
            connection: None,
            database_path: PathBuf::new(),
            last_error: String::new(),
            read_only: false,
            transaction_depth: 0,
            next_savepoint_id: 0,
            savepoint_ids: Vec::new(),
            last_sqlite_message: String::new(),
        }
    }

    // -- session ---------------------------------------------------------

    /// Open read-write (creating parent directories) and initialise the
    /// schema, migrating as needed.
    pub fn initialize(&mut self, database_path: impl AsRef<Path>) -> Result<(), String> {
        self.open(database_path)?;
        self.initialize_schema()
    }

    pub fn open_read_only(&mut self, database_path: impl AsRef<Path>) -> Result<(), String> {
        self.open_internal(database_path.as_ref(), true)
    }

    pub fn open(&mut self, database_path: impl AsRef<Path>) -> Result<(), String> {
        self.open_internal(database_path.as_ref(), false)
    }

    fn open_internal(&mut self, database_path: &Path, read_only: bool) -> Result<(), String> {
        let full = full_path(database_path);
        // The original compares the stored absolute path against the
        // raw argument, so reopening the same relative path closes
        // and reopens instead of being a no-op.
        if self.connection.is_some()
            && self.database_path.as_os_str() == database_path.as_os_str()
            && self.read_only == read_only
        {
            return Ok(());
        }
        if self.connection.is_some() {
            self.close();
        }

        if !read_only {
            if let Some(parent) = full.parent() {
                if !parent.as_os_str().is_empty() && !parent.is_dir() {
                    let mut builder = std::fs::DirBuilder::new();
                    builder.recursive(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::DirBuilderExt;
                        builder.mode(0o755);
                    }
                    if builder.create(parent).is_err() {
                        let shown = truncate_at_nul(database_path)
                            .parent()
                            .map(|parent| normalized_path(parent).display().to_string())
                            .unwrap_or_default();
                        return Err(
                            self.set_error(format!("Failed to create SQLite directory: {shown}"))
                        );
                    }
                }
            }
        }

        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        };
        let connection = match Connection::open_with_flags(&full, flags) {
            Ok(connection) => connection,
            Err(error) => {
                // rusqlite appends ": <path>" to CANTOPEN messages;
                // `sqlite3_errmsg` in the original does not.
                let raw = sqlite_message(&error);
                let suffix = format!(": {}", full.display());
                let message = raw.strip_suffix(&suffix).unwrap_or(&raw).to_string();
                self.last_sqlite_message = message.clone();
                return Err(self.set_error(format!("Failed to open SQLite database: {message}")));
            }
        };

        self.connection = Some(connection);
        self.database_path = full;
        self.last_error.clear();
        self.read_only = read_only;

        let pragmas: &[&str] = if read_only {
            &[
                "PRAGMA foreign_keys = ON;",
                "PRAGMA busy_timeout = 3000;",
                "PRAGMA query_only = ON;",
            ]
        } else {
            &[
                "PRAGMA foreign_keys = ON;",
                "PRAGMA busy_timeout = 3000;",
                "PRAGMA journal_mode = WAL;",
            ]
        };
        for pragma in pragmas {
            if let Err(error) = self.execute_sql(pragma) {
                self.close();
                self.last_error = error.clone();
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.connection = None;
        self.database_path.clear();
        self.read_only = false;
        self.transaction_depth = 0;
        self.next_savepoint_id = 0;
        self.savepoint_ids.clear();
    }

    pub fn is_open(&self) -> bool {
        self.connection.is_some()
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Full (absolute) path of the open database; empty when closed.
    pub fn database_path(&self) -> &Path {
        &self.database_path
    }

    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    pub fn test_database_connection(&mut self) -> Result<(), String> {
        self.check_open()?;
        match self.query_optional("SELECT 1;", &[], "SQLite connection test failed", |row| {
            col_int(row, 0)
        })? {
            Some(_) => Ok(()),
            None => {
                self.last_sqlite_message = "not an error".into();
                Err(self.set_error("SQLite connection test failed: not an error".into()))
            }
        }
    }

    pub fn expected_schema_version(&self) -> i32 {
        EXPECTED_SCHEMA_VERSION
    }

    /// Run `operation` in a transaction; nested calls use savepoints
    /// (`brushdb_sp_N`), exactly like the original. An `Err` from the
    /// operation rolls back (to the savepoint when nested) and is
    /// returned unchanged.
    pub fn run_in_transaction<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        self.in_transaction(operation)
    }

    fn in_transaction<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        self.begin_transaction()?;
        let prior_error = self.last_error.clone();
        match operation(self) {
            Ok(value) => match self.commit_transaction() {
                Ok(()) => Ok(value),
                Err(error) => match self.rollback_transaction() {
                    // A failed rollback overwrites the error, as in
                    // the original's cleanup paths.
                    Err(rollback_error) => Err(rollback_error),
                    Ok(()) => {
                        self.last_error = error.clone();
                        Err(error)
                    }
                },
            },
            Err(error) => match self.rollback_transaction() {
                Err(rollback_error) => Err(rollback_error),
                Ok(()) => {
                    // An operation error that no database method set
                    // leaves the previous `last_error` standing, like
                    // a `false` return without `setError`.
                    if self.last_error != error {
                        self.last_error = prior_error;
                    }
                    Err(error)
                }
            },
        }
    }

    fn begin_transaction(&mut self) -> Result<(), String> {
        if self.read_only {
            return Err(
                self.set_error("SQLite transaction requires a read-write connection.".into())
            );
        }
        if self.transaction_depth == 0 {
            self.execute_sql("BEGIN IMMEDIATE TRANSACTION;")?;
            self.transaction_depth = 1;
            self.savepoint_ids.clear();
            return Ok(());
        }
        let savepoint_id = self.next_savepoint_id;
        self.next_savepoint_id += 1;
        self.execute_sql(&format!("SAVEPOINT brushdb_sp_{savepoint_id};"))?;
        self.savepoint_ids.push(savepoint_id);
        self.transaction_depth += 1;
        Ok(())
    }

    fn commit_transaction(&mut self) -> Result<(), String> {
        if self.read_only {
            return Err(
                self.set_error("SQLite transaction requires a read-write connection.".into())
            );
        }
        if self.transaction_depth <= 0 {
            return Err(
                self.set_error("SQLite commit requested without an active transaction.".into())
            );
        }
        if self.transaction_depth == 1 {
            self.execute_sql("COMMIT;")?;
            self.transaction_depth = 0;
            self.savepoint_ids.clear();
            return Ok(());
        }
        let savepoint_id = *self.savepoint_ids.last().unwrap_or(&0);
        self.execute_sql(&format!("RELEASE SAVEPOINT brushdb_sp_{savepoint_id};"))?;
        self.savepoint_ids.pop();
        self.transaction_depth -= 1;
        Ok(())
    }

    fn rollback_transaction(&mut self) -> Result<(), String> {
        if self.read_only {
            return Err(
                self.set_error("SQLite transaction requires a read-write connection.".into())
            );
        }
        if self.transaction_depth <= 0 {
            return Err(
                self.set_error("SQLite rollback requested without an active transaction.".into())
            );
        }
        if self.transaction_depth == 1 {
            self.execute_sql("ROLLBACK;")?;
            self.transaction_depth = 0;
            self.savepoint_ids.clear();
            return Ok(());
        }
        let savepoint_id = *self.savepoint_ids.last().unwrap_or(&0);
        self.execute_sql(&format!("ROLLBACK TO SAVEPOINT brushdb_sp_{savepoint_id};"))?;
        self.execute_sql(&format!("RELEASE SAVEPOINT brushdb_sp_{savepoint_id};"))?;
        self.savepoint_ids.pop();
        self.transaction_depth -= 1;
        Ok(())
    }

    // -- error helpers ---------------------------------------------------

    fn set_error(&mut self, message: String) -> String {
        self.last_error = message.clone();
        message
    }

    fn set_error_from_database(&mut self, prefix: &str) -> String {
        let detail = if self.connection.is_some() {
            self.last_sqlite_message.clone()
        } else {
            "No SQLite connection".to_string()
        };
        self.set_error(format!("{prefix}: {detail}"))
    }

    /// Several original call sites pass the already formatted
    /// `lastError_` back through `setErrorFromDatabase`, producing
    /// `"<prefix>: <errmsg>: <errmsg>"`. Preserved for faithfulness.
    fn append_db_message(&mut self, error: String) -> String {
        if error.starts_with("Failed to prepare SQLite statement") {
            return self.set_error(error);
        }
        let detail = self.last_sqlite_message.clone();
        self.set_error(format!("{error}: {detail}"))
    }

    fn convert_db_error(&mut self, error: DbError) -> String {
        match error {
            DbError::Prepare(error) => {
                self.last_sqlite_message = sqlite_message(&error);
                self.set_error_from_database("Failed to prepare SQLite statement")
            }
            DbError::Op(prefix, error) => {
                self.last_sqlite_message = sqlite_message(&error);
                self.set_error_from_database(prefix)
            }
        }
    }

    fn check_open(&mut self) -> Result<(), String> {
        if self.connection.is_none() {
            return Err(self.set_error("SQLite database is not open.".into()));
        }
        Ok(())
    }

    /// `sqlite3_exec` equivalent: multi-statement SQL, error text
    /// `"SQLite exec failed: <detail>"`.
    fn execute_sql(&mut self, sql: &str) -> Result<(), String> {
        let result = match &self.connection {
            Some(connection) => connection.execute_batch(sql),
            None => {
                self.last_sqlite_message = "library routine called out of sequence".into();
                return Err(
                    self.set_error(format!("SQLite exec failed: {}", self.last_sqlite_message))
                );
            }
        };
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                let detail = sqlite_message(&error);
                self.last_sqlite_message = detail.clone();
                Err(self.set_error(format!("SQLite exec failed: {detail}")))
            }
        }
    }

    fn execute_params(
        &mut self,
        sql: &str,
        params: &[&dyn ToSql],
        prefix: &'static str,
    ) -> Result<usize, String> {
        let result: DbResult<usize> = (|| {
            let connection = self.connection.as_ref().expect("checked open");
            let mut stmt = connection.prepare(sql).map_err(DbError::Prepare)?;
            stmt.execute(params)
                .map_err(|error| DbError::Op(prefix, error))
        })();
        result.map_err(|error| self.convert_db_error(error))
    }

    fn insert_params(
        &mut self,
        sql: &str,
        params: &[&dyn ToSql],
        prefix: &'static str,
    ) -> Result<i64, String> {
        let result: DbResult<i64> = (|| {
            let connection = self.connection.as_ref().expect("checked open");
            let mut stmt = connection.prepare(sql).map_err(DbError::Prepare)?;
            stmt.execute(params)
                .map_err(|error| DbError::Op(prefix, error))?;
            Ok(connection.last_insert_rowid())
        })();
        result.map_err(|error| self.convert_db_error(error))
    }

    fn query_all<T>(
        &mut self,
        sql: &str,
        params: &[&dyn ToSql],
        prefix: &'static str,
        mut map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, String> {
        let result: DbResult<Vec<T>> = (|| {
            let connection = self.connection.as_ref().expect("checked open");
            let mut stmt = connection.prepare(sql).map_err(DbError::Prepare)?;
            let mut rows = stmt
                .query(params)
                .map_err(|error| DbError::Op(prefix, error))?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().map_err(|error| DbError::Op(prefix, error))? {
                out.push(map(row).map_err(|error| DbError::Op(prefix, error))?);
            }
            Ok(out)
        })();
        result.map_err(|error| self.convert_db_error(error))
    }

    fn query_optional<T>(
        &mut self,
        sql: &str,
        params: &[&dyn ToSql],
        prefix: &'static str,
        map: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Option<T>, String> {
        let result: DbResult<Option<T>> = (|| {
            let connection = self.connection.as_ref().expect("checked open");
            let mut stmt = connection.prepare(sql).map_err(DbError::Prepare)?;
            let mut rows = stmt
                .query(params)
                .map_err(|error| DbError::Op(prefix, error))?;
            match rows.next().map_err(|error| DbError::Op(prefix, error))? {
                Some(row) => Ok(Some(map(row).map_err(|error| DbError::Op(prefix, error))?)),
                None => Ok(None),
            }
        })();
        result.map_err(|error| self.convert_db_error(error))
    }

    /// The original prepares every statement of a multi-statement
    /// operation up front, so a missing child table fails even when
    /// there is nothing to write/read. Mirror that with a prepare-only
    /// pass in the same order.
    fn prepare_all(&mut self, sqls: &[&str]) -> Result<(), String> {
        for sql in sqls {
            let prepared = self
                .connection
                .as_ref()
                .expect("checked open")
                .prepare(sql)
                .map(|_| ());
            if let Err(error) = prepared {
                return Err(self.convert_db_error(DbError::Prepare(error)));
            }
        }
        Ok(())
    }

    // -- schema manager --------------------------------------------------

    pub fn initialize_schema(&mut self) -> Result<(), String> {
        self.check_open()?;
        if self.read_only {
            return Err(self.set_error(
                "SQLite schema initialization requires a read-write connection.".into(),
            ));
        }
        self.in_transaction(|db| {
            db.ensure_schema_version_table()?;
            let mut version = db.current_schema_version()?;
            if version > EXPECTED_SCHEMA_VERSION {
                return Err(db.set_error(format!(
                    "SQLite schema version {version} is newer than supported version \
                     {EXPECTED_SCHEMA_VERSION}."
                )));
            }
            db.apply_migration_step(&mut version, 1, Self::migrate_to_version1)?;
            db.apply_migration_step(&mut version, 2, Self::migrate_to_version2)?;
            db.apply_migration_step(&mut version, 3, Self::migrate_to_version3)?;
            db.apply_migration_step(&mut version, 4, Self::migrate_to_version4)?;
            db.apply_migration_step(&mut version, 5, Self::migrate_to_version5)?;
            db.apply_migration_step(&mut version, 6, Self::migrate_to_version6)?;
            Ok(())
        })
    }

    fn apply_migration_step(
        &mut self,
        version: &mut i32,
        target_version: i32,
        migration: fn(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if *version >= target_version {
            return Ok(());
        }
        migration(self)?;
        self.set_schema_version(target_version)?;
        *version = target_version;
        Ok(())
    }

    fn ensure_schema_version_table(&mut self) -> Result<(), String> {
        self.execute_sql("CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL);")?;
        self.execute_sql(
            "INSERT INTO schema_version(version) \
             SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM schema_version);",
        )
    }

    fn current_schema_version(&mut self) -> Result<i32, String> {
        match self.query_optional(
            "SELECT version FROM schema_version LIMIT 1;",
            &[],
            "Failed to query SQLite schema version",
            |row| col_int(row, 0),
        )? {
            Some(version) => Ok(version),
            None => Err(self.set_error("SQLite schema version row was not found.".into())),
        }
    }

    fn set_schema_version(&mut self, version: i32) -> Result<(), String> {
        self.execute_params(
            "UPDATE schema_version SET version = ?;",
            &[&version],
            "Failed to update SQLite schema version",
        )?;
        Ok(())
    }

    fn column_exists(&mut self, table_name: &str, column_name: &str) -> Result<bool, String> {
        let names = self.query_all(
            &format!("PRAGMA table_info({table_name});"),
            &[],
            "Failed to inspect SQLite table info",
            |row| col_text(row, 1),
        )?;
        Ok(names.iter().any(|name| name == column_name))
    }

    fn add_column_if_missing(
        &mut self,
        table_name: &str,
        column_name: &str,
        definition: &str,
    ) -> Result<(), String> {
        if self.column_exists(table_name, column_name)? {
            return Ok(());
        }
        self.execute_sql(&format!(
            "ALTER TABLE {table_name} ADD COLUMN {definition};"
        ))
    }

    fn execute_statements(&mut self, statements: &[&str]) -> Result<(), String> {
        for statement in statements {
            self.execute_sql(statement)?;
        }
        Ok(())
    }

    fn migrate_to_version1(&mut self) -> Result<(), String> {
        self.execute_statements(&[
            concat!(
                "CREATE TABLE IF NOT EXISTS brushes (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "name TEXT NOT NULL,",
                "type TEXT NOT NULL,",
                "look_id INTEGER NOT NULL DEFAULT 0,",
                "z_order INTEGER NOT NULL DEFAULT 0,",
                "created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,",
                "updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP",
                ");"
            ),
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_brushes_type_name ON brushes(type, name);",
            concat!(
                "CREATE TABLE IF NOT EXISTS brush_items (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "brush_id INTEGER NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_brush_items_item_id ON brush_items(item_id);",
            "CREATE INDEX IF NOT EXISTS idx_brush_items_brush_sort ON brush_items(brush_id, sort_order);",
            concat!(
                "CREATE TABLE IF NOT EXISTS ground_borders (",
                "brush_id INTEGER NOT NULL,",
                "border_id INTEGER NOT NULL,",
                "align TEXT NOT NULL DEFAULT 'outer',",
                "to_brush_id INTEGER,",
                "PRIMARY KEY (brush_id, border_id),",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE,",
                "FOREIGN KEY (to_brush_id) REFERENCES brushes(id) ON DELETE SET NULL",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS ground_optional_borders (",
                "brush_id INTEGER NOT NULL,",
                "border_id INTEGER NOT NULL,",
                "PRIMARY KEY (brush_id, border_id),",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS brush_relationships (",
                "from_brush_id INTEGER NOT NULL,",
                "to_brush_id INTEGER NOT NULL,",
                "relationship_type TEXT NOT NULL,",
                "PRIMARY KEY (from_brush_id, to_brush_id, relationship_type),",
                "FOREIGN KEY (from_brush_id) REFERENCES brushes(id) ON DELETE CASCADE,",
                "FOREIGN KEY (to_brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_brush_relationships_to ON brush_relationships(to_brush_id, relationship_type);",
        ])
    }

    fn migrate_to_version2(&mut self) -> Result<(), String> {
        self.add_version2_brush_columns()?;
        self.create_version2_border_schema()?;
        self.create_version2_brush_detail_schema()?;
        self.create_version2_tileset_schema()
    }

    fn add_version2_brush_columns(&mut self) -> Result<(), String> {
        const COLUMNS: &[(&str, &str)] = &[
            ("source_file", "source_file TEXT NOT NULL DEFAULT ''"),
            (
                "server_look_id",
                "server_look_id INTEGER NOT NULL DEFAULT 0",
            ),
            (
                "draggable",
                "draggable INTEGER NOT NULL DEFAULT 0 CHECK(draggable IN (0, 1))",
            ),
            (
                "on_blocking",
                "on_blocking INTEGER NOT NULL DEFAULT 0 CHECK(on_blocking IN (0, 1))",
            ),
            (
                "on_duplicate",
                "on_duplicate INTEGER NOT NULL DEFAULT 0 CHECK(on_duplicate IN (0, 1))",
            ),
            (
                "redo_borders",
                "redo_borders INTEGER NOT NULL DEFAULT 0 CHECK(redo_borders IN (0, 1))",
            ),
            (
                "randomize",
                "randomize INTEGER NOT NULL DEFAULT 0 CHECK(randomize IN (0, 1))",
            ),
            (
                "one_size",
                "one_size INTEGER NOT NULL DEFAULT 0 CHECK(one_size IN (0, 1))",
            ),
            (
                "solo_optional",
                "solo_optional INTEGER NOT NULL DEFAULT 0 CHECK(solo_optional IN (0, 1))",
            ),
            ("thickness", "thickness INTEGER NOT NULL DEFAULT 0"),
            (
                "thickness_ceiling",
                "thickness_ceiling INTEGER NOT NULL DEFAULT 0",
            ),
        ];
        for (name, definition) in COLUMNS {
            self.add_column_if_missing("brushes", name, definition)?;
        }
        self.execute_statements(&["CREATE INDEX IF NOT EXISTS idx_brushes_name ON brushes(name);"])
    }

    fn create_version2_border_schema(&mut self) -> Result<(), String> {
        self.execute_statements(&[
            concat!(
                "CREATE TABLE IF NOT EXISTS border_sets (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "xml_border_id INTEGER UNIQUE,",
                "owner_brush_id INTEGER,",
                "border_scope TEXT NOT NULL DEFAULT 'global',",
                "border_type TEXT NOT NULL DEFAULT 'normal',",
                "border_group INTEGER NOT NULL DEFAULT 0,",
                "ground_equivalent INTEGER NOT NULL DEFAULT 0,",
                "source_file TEXT NOT NULL DEFAULT '',",
                "created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,",
                "updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,",
                "FOREIGN KEY (owner_brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_border_sets_owner_scope ON border_sets(owner_brush_id, border_scope);",
            concat!(
                "CREATE TABLE IF NOT EXISTS border_set_items (",
                "border_set_id INTEGER NOT NULL,",
                "edge TEXT NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "PRIMARY KEY (border_set_id, edge, item_id),",
                "FOREIGN KEY (border_set_id) REFERENCES border_sets(id) ON DELETE CASCADE",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_border_set_items_item ON border_set_items(item_id);",
            concat!(
                "CREATE TABLE IF NOT EXISTS ground_brush_borders (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "brush_id INTEGER NOT NULL,",
                "border_set_id INTEGER NOT NULL,",
                "border_role TEXT NOT NULL DEFAULT 'normal',",
                "align TEXT NOT NULL DEFAULT 'outer',",
                "target_mode TEXT NOT NULL DEFAULT 'all',",
                "target_brush_id INTEGER,",
                "target_brush_name TEXT NOT NULL DEFAULT '',",
                "super_border INTEGER NOT NULL DEFAULT 0 CHECK(super_border IN (0, 1)),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE,",
                "FOREIGN KEY (border_set_id) REFERENCES border_sets(id) ON DELETE CASCADE,",
                "FOREIGN KEY (target_brush_id) REFERENCES brushes(id) ON DELETE SET NULL",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_ground_brush_borders_brush ON ground_brush_borders(brush_id, border_role, align, sort_order);",
            "CREATE INDEX IF NOT EXISTS idx_ground_brush_borders_target ON ground_brush_borders(target_brush_name, target_mode);",
            concat!(
                "CREATE TABLE IF NOT EXISTS ground_border_cases (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "ground_brush_border_id INTEGER NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (ground_brush_border_id) REFERENCES ground_brush_borders(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS ground_border_case_conditions (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "ground_border_case_id INTEGER NOT NULL,",
                "condition_type TEXT NOT NULL,",
                "match_value INTEGER NOT NULL DEFAULT 0,",
                "edge TEXT NOT NULL DEFAULT '',",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (ground_border_case_id) REFERENCES ground_border_cases(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS ground_border_case_actions (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "ground_border_case_id INTEGER NOT NULL,",
                "action_type TEXT NOT NULL,",
                "target_value INTEGER NOT NULL DEFAULT 0,",
                "edge TEXT NOT NULL DEFAULT '',",
                "replacement_value INTEGER NOT NULL DEFAULT 0,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (ground_border_case_id) REFERENCES ground_border_cases(id) ON DELETE CASCADE",
                ");"
            ),
        ])
    }

    fn create_version2_brush_detail_schema(&mut self) -> Result<(), String> {
        self.execute_statements(&[
            concat!(
                "CREATE TABLE IF NOT EXISTS brush_links (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "brush_id INTEGER NOT NULL,",
                "target_brush_id INTEGER,",
                "target_brush_name TEXT NOT NULL DEFAULT '',",
                "relation_type TEXT NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE,",
                "FOREIGN KEY (target_brush_id) REFERENCES brushes(id) ON DELETE SET NULL",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_brush_links_type ON brush_links(brush_id, relation_type, sort_order);",
            "CREATE INDEX IF NOT EXISTS idx_brush_links_target_name ON brush_links(target_brush_name);",
            concat!(
                "CREATE TABLE IF NOT EXISTS wall_parts (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "brush_id INTEGER NOT NULL,",
                "part_type TEXT NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE,",
                "UNIQUE (brush_id, part_type)",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS wall_part_items (",
                "wall_part_id INTEGER NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "PRIMARY KEY (wall_part_id, item_id),",
                "FOREIGN KEY (wall_part_id) REFERENCES wall_parts(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS wall_part_doors (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "wall_part_id INTEGER NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "door_type TEXT NOT NULL DEFAULT 'normal',",
                "is_open INTEGER NOT NULL DEFAULT 0 CHECK(is_open IN (0, 1)),",
                "wall_hate_me INTEGER NOT NULL DEFAULT 0 CHECK(wall_hate_me IN (0, 1)),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (wall_part_id) REFERENCES wall_parts(id) ON DELETE CASCADE",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_wall_part_doors_part ON wall_part_doors(wall_part_id, sort_order);",
            concat!(
                "CREATE TABLE IF NOT EXISTS carpet_nodes (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "brush_id INTEGER NOT NULL,",
                "align TEXT NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS carpet_node_items (",
                "carpet_node_id INTEGER NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "PRIMARY KEY (carpet_node_id, item_id),",
                "FOREIGN KEY (carpet_node_id) REFERENCES carpet_nodes(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS table_nodes (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "brush_id INTEGER NOT NULL,",
                "align TEXT NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS table_node_items (",
                "table_node_id INTEGER NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "PRIMARY KEY (table_node_id, item_id),",
                "FOREIGN KEY (table_node_id) REFERENCES table_nodes(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS doodad_alternatives (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "brush_id INTEGER NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS doodad_single_items (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "doodad_alternative_id INTEGER NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (doodad_alternative_id) REFERENCES doodad_alternatives(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS doodad_composites (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "doodad_alternative_id INTEGER NOT NULL,",
                "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (doodad_alternative_id) REFERENCES doodad_alternatives(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS doodad_composite_tiles (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "doodad_composite_id INTEGER NOT NULL,",
                "offset_x INTEGER NOT NULL DEFAULT 0,",
                "offset_y INTEGER NOT NULL DEFAULT 0,",
                "offset_z INTEGER NOT NULL DEFAULT 0,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (doodad_composite_id) REFERENCES doodad_composites(id) ON DELETE CASCADE",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS doodad_composite_tile_items (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "doodad_composite_tile_id INTEGER NOT NULL,",
                "item_id INTEGER NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (doodad_composite_tile_id) REFERENCES doodad_composite_tiles(id) ON DELETE CASCADE",
                ");"
            ),
        ])
    }

    fn create_version2_tileset_schema(&mut self) -> Result<(), String> {
        self.execute_statements(&[
            concat!(
                "CREATE TABLE IF NOT EXISTS tilesets (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "name TEXT NOT NULL UNIQUE,",
                "source_file TEXT NOT NULL DEFAULT '',",
                "created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,",
                "updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS tileset_sections (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "tileset_id INTEGER NOT NULL,",
                "section_type TEXT NOT NULL,",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (tileset_id) REFERENCES tilesets(id) ON DELETE CASCADE,",
                "UNIQUE (tileset_id, section_type)",
                ");"
            ),
            concat!(
                "CREATE TABLE IF NOT EXISTS tileset_brush_entries (",
                "id INTEGER PRIMARY KEY AUTOINCREMENT,",
                "tileset_section_id INTEGER NOT NULL,",
                "brush_id INTEGER,",
                "brush_name TEXT NOT NULL DEFAULT '',",
                "after_brush_name TEXT NOT NULL DEFAULT '',",
                "sort_order INTEGER NOT NULL DEFAULT 0,",
                "FOREIGN KEY (tileset_section_id) REFERENCES tileset_sections(id) ON DELETE CASCADE,",
                "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE SET NULL",
                ");"
            ),
            "CREATE INDEX IF NOT EXISTS idx_tileset_brush_entries_section ON tileset_brush_entries(tileset_section_id, sort_order);",
            "CREATE INDEX IF NOT EXISTS idx_tileset_brush_entries_name ON tileset_brush_entries(brush_name);",
        ])
    }

    fn migrate_to_version3(&mut self) -> Result<(), String> {
        self.execute_sql(concat!(
            "DROP TABLE IF EXISTS brush_items;",
            "DROP TABLE IF EXISTS wall_part_items;",
            "DROP TABLE IF EXISTS carpet_node_items;",
            "DROP TABLE IF EXISTS table_node_items;",
            "DROP TABLE IF EXISTS doodad_single_items;",
            "DROP TABLE IF EXISTS doodad_composites;",
            "CREATE TABLE brush_items (",
            "brush_id INTEGER NOT NULL,",
            "item_id INTEGER NOT NULL,",
            "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
            "PRIMARY KEY (brush_id, item_id),",
            "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
            ");",
            "CREATE INDEX idx_brush_items_item_id ON brush_items(item_id);",
            "CREATE TABLE wall_part_items (",
            "id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "wall_part_id INTEGER NOT NULL,",
            "item_id INTEGER NOT NULL,",
            "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
            "sort_order INTEGER NOT NULL DEFAULT 0,",
            "FOREIGN KEY (wall_part_id) REFERENCES wall_parts(id) ON DELETE CASCADE",
            ");",
            "CREATE INDEX idx_wall_part_items_item ON wall_part_items(item_id);",
            "CREATE TABLE carpet_node_items (",
            "id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "carpet_node_id INTEGER NOT NULL,",
            "item_id INTEGER NOT NULL,",
            "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
            "sort_order INTEGER NOT NULL DEFAULT 0,",
            "FOREIGN KEY (carpet_node_id) REFERENCES carpet_nodes(id) ON DELETE CASCADE",
            ");",
            "CREATE TABLE table_node_items (",
            "id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "table_node_id INTEGER NOT NULL,",
            "item_id INTEGER NOT NULL,",
            "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
            "sort_order INTEGER NOT NULL DEFAULT 0,",
            "FOREIGN KEY (table_node_id) REFERENCES table_nodes(id) ON DELETE CASCADE",
            ");",
            "CREATE TABLE doodad_single_items (",
            "id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "doodad_alternative_id INTEGER NOT NULL,",
            "item_id INTEGER NOT NULL,",
            "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
            "sort_order INTEGER NOT NULL DEFAULT 0,",
            "FOREIGN KEY (doodad_alternative_id) REFERENCES doodad_alternatives(id) ON DELETE CASCADE",
            ");",
            "CREATE TABLE doodad_composites (",
            "id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "doodad_alternative_id INTEGER NOT NULL,",
            "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
            "sort_order INTEGER NOT NULL DEFAULT 0,",
            "FOREIGN KEY (doodad_alternative_id) REFERENCES doodad_alternatives(id) ON DELETE CASCADE",
            ");",
        ))
    }

    fn migrate_to_version4(&mut self) -> Result<(), String> {
        self.execute_sql(concat!(
            "DROP TABLE IF EXISTS brush_items;",
            "CREATE TABLE brush_items (",
            "id INTEGER PRIMARY KEY AUTOINCREMENT,",
            "brush_id INTEGER NOT NULL,",
            "item_id INTEGER NOT NULL,",
            "chance INTEGER NOT NULL DEFAULT 1 CHECK(chance >= 0),",
            "sort_order INTEGER NOT NULL DEFAULT 0,",
            "FOREIGN KEY (brush_id) REFERENCES brushes(id) ON DELETE CASCADE",
            ");",
            "CREATE INDEX idx_brush_items_item_id ON brush_items(item_id);",
            "CREATE INDEX idx_brush_items_brush_sort ON brush_items(brush_id, sort_order);",
        ))
    }

    fn migrate_to_version5(&mut self) -> Result<(), String> {
        self.execute_sql(RECREATE_TILESET_TABLES_SQL)
    }

    fn migrate_to_version6(&mut self) -> Result<(), String> {
        self.execute_sql(RECREATE_TILESET_TABLES_SQL)
    }

    // -- brush repository ------------------------------------------------

    pub fn test_basic_crud(&mut self) -> Result<(), String> {
        self.check_open()?;
        let brush = BrushRecord {
            name: "__sqlite_smoke_test__".into(),
            brush_type: "ground".into(),
            look_id: 100,
            z_order: 3,
            ..BrushRecord::default()
        };
        let inserted_id = self.insert_brush(&brush)?;
        let result = (|| {
            self.replace_brush_items(
                inserted_id,
                &[
                    BrushItemRecord {
                        brush_id: inserted_id,
                        item_id: 100,
                        chance: 100,
                        sort_order: 0,
                    },
                    BrushItemRecord {
                        brush_id: inserted_id,
                        item_id: 101,
                        chance: 50,
                        sort_order: 0,
                    },
                ],
            )?;
            let mut loaded = self.get_brush_by_id(inserted_id)?;
            loaded.name = "__sqlite_smoke_test_updated__".into();
            self.update_brush(&loaded)?;
            let loaded_items = self.get_brush_items(inserted_id)?;
            if loaded_items.len() != 2 {
                return Err(
                    self.set_error("SQLite smoke test failed: unexpected brush item count.".into())
                );
            }
            Ok(())
        })();
        if let Err(error) = result {
            match self.delete_brush(inserted_id) {
                Err(delete_error) if !error.starts_with("SQLite smoke test failed: unexpected") => {
                    return Err(delete_error);
                }
                _ => {
                    self.last_error = error.clone();
                    return Err(error);
                }
            }
        }
        self.delete_brush(inserted_id)
    }

    pub fn insert_brush(&mut self, brush: &BrushRecord) -> Result<i64, String> {
        self.check_open()?;
        let result: DbResult<i64> = (|| {
            let connection = self.connection.as_ref().expect("checked open");
            let mut stmt = connection
                .prepare(
                    "INSERT INTO brushes(\
                     name, type, look_id, z_order, source_file, server_look_id, \
                     draggable, on_blocking, on_duplicate, redo_borders, randomize, \
                     one_size, solo_optional, thickness, thickness_ceiling, updated_at\
                     ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP);",
                )
                .map_err(DbError::Prepare)?;
            stmt.execute(params![
                cstr(&brush.name),
                cstr(&brush.brush_type),
                brush.look_id,
                brush.z_order,
                cstr(&brush.source_file),
                brush.server_look_id,
                brush.draggable as i32,
                brush.on_blocking as i32,
                brush.on_duplicate as i32,
                brush.redo_borders as i32,
                brush.randomize as i32,
                brush.one_size as i32,
                brush.solo_optional as i32,
                brush.thickness,
                brush.thickness_ceiling,
            ])
            .map_err(|error| DbError::Op("Failed to insert brush", error))?;
            Ok(connection.last_insert_rowid())
        })();
        result.map_err(|error| self.convert_db_error(error))
    }

    pub fn upsert_brush(&mut self, brush: &BrushRecord) -> Result<i64, String> {
        // Like the original, any find failure (not just "not found")
        // falls through to the insert, which surfaces its own error.
        if let Ok(Some(existing)) = self.find_brush_by_name_and_type(&brush.name, &brush.brush_type)
        {
            let mut updated = brush.clone();
            updated.id = existing.id;
            self.update_brush(&updated)?;
            return Ok(existing.id);
        }
        self.insert_brush(brush)
    }

    pub fn get_brush_by_id(&mut self, brush_id: i64) -> Result<BrushRecord, String> {
        self.check_open()?;
        // The original maps every non-row step result, errors included,
        // to the not-found message; only prepare failures differ.
        let result: DbResult<Option<BrushRecord>> = (|| {
            let connection = self.connection.as_ref().expect("checked open");
            let mut stmt = connection
                .prepare(&format!(
                    "SELECT {BRUSH_SELECT_COLUMNS} FROM brushes WHERE id = ?;"
                ))
                .map_err(DbError::Prepare)?;
            let mut rows = stmt
                .query(params![brush_id])
                .map_err(|error| DbError::Op("Failed to query brush by id", error))?;
            match rows.next() {
                Ok(Some(row)) => Ok(read_brush_record(row).ok()),
                _ => Ok(None),
            }
        })();
        match result {
            Ok(Some(brush)) => Ok(brush),
            Ok(None) => Err(self.set_error(format!("Brush {brush_id} was not found in SQLite."))),
            Err(error) => Err(self.convert_db_error(error)),
        }
    }

    pub fn list_brushes_by_type(&mut self, brush_type: &str) -> Result<Vec<BrushRecord>, String> {
        self.check_open()?;
        self.query_all(
            &format!(
                "SELECT {BRUSH_SELECT_COLUMNS} FROM brushes \
                 WHERE type = ? ORDER BY name ASC, id ASC;"
            ),
            &[&cstr(brush_type)],
            "Failed to list brushes by type",
            read_brush_record,
        )
    }

    pub fn find_brush_by_name_and_type(
        &mut self,
        name: &str,
        brush_type: &str,
    ) -> Result<Option<BrushRecord>, String> {
        self.check_open()?;
        self.query_optional(
            &format!(
                "SELECT {BRUSH_SELECT_COLUMNS} FROM brushes \
                 WHERE name = ? AND type = ? LIMIT 1;"
            ),
            &[&cstr(name), &cstr(brush_type)],
            "Failed to query brush by name and type",
            read_brush_record,
        )
    }

    pub fn get_complete_brush_by_id(
        &mut self,
        brush_id: i64,
    ) -> Result<BrushStorageRecord, String> {
        Ok(BrushStorageRecord {
            brush: self.get_brush_by_id(brush_id)?,
            items: self.get_brush_items(brush_id)?,
            borders: self.get_ground_brush_borders(brush_id)?,
            links: self.get_brush_links(brush_id)?,
            wall_parts: self.get_wall_parts(brush_id)?,
            carpet_nodes: self.get_carpet_nodes(brush_id)?,
            table_nodes: self.get_table_nodes(brush_id)?,
            doodad_alternatives: self.get_doodad_alternatives(brush_id)?,
        })
    }

    pub fn update_brush(&mut self, brush: &BrushRecord) -> Result<(), String> {
        self.check_open()?;
        let result: DbResult<usize> = (|| {
            let connection = self.connection.as_ref().expect("checked open");
            let mut stmt = connection
                .prepare(
                    "UPDATE brushes \
                     SET name = ?, type = ?, look_id = ?, z_order = ?, source_file = ?, \
                     server_look_id = ?, draggable = ?, on_blocking = ?, on_duplicate = ?, \
                     redo_borders = ?, randomize = ?, one_size = ?, solo_optional = ?, \
                     thickness = ?, thickness_ceiling = ?, updated_at = CURRENT_TIMESTAMP \
                     WHERE id = ?;",
                )
                .map_err(DbError::Prepare)?;
            stmt.execute(params![
                cstr(&brush.name),
                cstr(&brush.brush_type),
                brush.look_id,
                brush.z_order,
                cstr(&brush.source_file),
                brush.server_look_id,
                brush.draggable as i32,
                brush.on_blocking as i32,
                brush.on_duplicate as i32,
                brush.redo_borders as i32,
                brush.randomize as i32,
                brush.one_size as i32,
                brush.solo_optional as i32,
                brush.thickness,
                brush.thickness_ceiling,
                brush.id,
            ])
            .map_err(|error| DbError::Op("Failed to update brush", error))
        })();
        let changes = result.map_err(|error| self.convert_db_error(error))?;
        if changes > 0 {
            Ok(())
        } else {
            Err(self.set_error(format!("Brush {} was not updated.", brush.id)))
        }
    }

    pub fn delete_brush(&mut self, brush_id: i64) -> Result<(), String> {
        self.check_open()?;
        self.execute_params(
            "DELETE FROM brushes WHERE id = ?;",
            &[&brush_id],
            "Failed to delete brush",
        )?;
        Ok(())
    }

    pub fn delete_brushes_by_type(&mut self, brush_type: &str) -> Result<(), String> {
        self.check_open()?;
        self.execute_params(
            "DELETE FROM brushes WHERE type = ?;",
            &[&cstr(brush_type)],
            "Failed to delete brushes by type",
        )?;
        Ok(())
    }

    pub fn replace_brush_items(
        &mut self,
        brush_id: i64,
        items: &[BrushItemRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        self.in_transaction(|db| {
            db.execute_params(
                "DELETE FROM brush_items WHERE brush_id = ?;",
                &[&brush_id],
                "Failed to clear brush items",
            )?;
            db.prepare_all(&[
                "INSERT INTO brush_items(brush_id, item_id, chance, sort_order) \
                 VALUES (?, ?, ?, ?);",
            ])?;
            // Sort order quirk: a zero sort_order falls back to the
            // running index, so explicit orders must be non-zero.
            for (index, item) in items.iter().enumerate() {
                let sort_order = if item.sort_order != 0 {
                    item.sort_order
                } else {
                    index as i32
                };
                db.execute_params(
                    "INSERT INTO brush_items(brush_id, item_id, chance, sort_order) \
                     VALUES (?, ?, ?, ?);",
                    &[&brush_id, &item.item_id, &item.chance, &sort_order],
                    "Failed to insert brush item",
                )?;
            }
            Ok(())
        })
    }

    pub fn get_brush_items(&mut self, brush_id: i64) -> Result<Vec<BrushItemRecord>, String> {
        self.check_open()?;
        self.query_all(
            "SELECT brush_id, item_id, chance, sort_order \
             FROM brush_items WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&brush_id],
            "Failed to read brush items",
            |row| {
                Ok(BrushItemRecord {
                    brush_id: col_int64(row, 0)?,
                    item_id: col_int(row, 1)?,
                    chance: col_int(row, 2)?,
                    sort_order: col_int(row, 3)?,
                })
            },
        )
    }

    pub fn upsert_border_set(&mut self, border_set: &BorderSetRecord) -> Result<i64, String> {
        self.check_open()?;
        if border_set.xml_border_id > 0 {
            if let Ok(Some(existing)) =
                self.find_border_set_by_xml_border_id(border_set.xml_border_id)
            {
                let owner = nullable_id(border_set.owner_brush_id);
                self.execute_params(
                    "UPDATE border_sets SET owner_brush_id = ?, border_scope = ?, \
                     border_type = ?, border_group = ?, ground_equivalent = ?, \
                     source_file = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?;",
                    &[
                        &owner,
                        &cstr(&border_set.border_scope),
                        &cstr(&border_set.border_type),
                        &border_set.border_group,
                        &border_set.ground_equivalent,
                        &cstr(&border_set.source_file),
                        &existing.id,
                    ],
                    "Failed to update border set",
                )?;
                return Ok(existing.id);
            }
        }
        let xml_border_id = (border_set.xml_border_id > 0).then_some(border_set.xml_border_id);
        let owner = nullable_id(border_set.owner_brush_id);
        self.insert_params(
            "INSERT INTO border_sets(xml_border_id, owner_brush_id, border_scope, border_type, \
             border_group, ground_equivalent, source_file, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP);",
            &[
                &xml_border_id,
                &owner,
                &cstr(&border_set.border_scope),
                &cstr(&border_set.border_type),
                &border_set.border_group,
                &border_set.ground_equivalent,
                &cstr(&border_set.source_file),
            ],
            "Failed to insert border set",
        )
    }

    pub fn find_border_set_by_xml_border_id(
        &mut self,
        xml_border_id: i32,
    ) -> Result<Option<BorderSetRecord>, String> {
        self.check_open()?;
        self.query_optional(
            "SELECT id, xml_border_id, owner_brush_id, border_scope, border_type, \
             border_group, ground_equivalent, source_file \
             FROM border_sets WHERE xml_border_id = ? LIMIT 1;",
            &[&xml_border_id],
            "Failed to query border set by xml id",
            |row| {
                Ok(BorderSetRecord {
                    id: col_int64(row, 0)?,
                    xml_border_id: col_int(row, 1)?,
                    owner_brush_id: col_int64(row, 2)?,
                    border_scope: col_text(row, 3)?,
                    border_type: col_text(row, 4)?,
                    border_group: col_int(row, 5)?,
                    ground_equivalent: col_int(row, 6)?,
                    source_file: col_text(row, 7)?,
                })
            },
        )
    }

    pub fn replace_border_set_items(
        &mut self,
        border_set_id: i64,
        items: &[BorderSetItemRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        self.in_transaction(|db| {
            db.execute_params(
                "DELETE FROM border_set_items WHERE border_set_id = ?;",
                &[&border_set_id],
                "Failed to clear border set items",
            )?;
            db.prepare_all(&[
                "INSERT INTO border_set_items(border_set_id, edge, item_id, sort_order) \
                 VALUES (?, ?, ?, ?);",
            ])?;
            for item in items {
                db.execute_params(
                    "INSERT INTO border_set_items(border_set_id, edge, item_id, sort_order) \
                     VALUES (?, ?, ?, ?);",
                    &[
                        &border_set_id,
                        &cstr(&item.edge),
                        &item.item_id,
                        &item.sort_order,
                    ],
                    "Failed to insert border set item",
                )?;
            }
            Ok(())
        })
    }

    pub fn delete_border_sets_by_scope(&mut self, border_scope: &str) -> Result<(), String> {
        self.check_open()?;
        self.execute_params(
            "DELETE FROM border_sets WHERE border_scope = ?;",
            &[&cstr(border_scope)],
            "Failed to delete border sets by scope",
        )?;
        Ok(())
    }

    pub fn delete_owned_border_sets_for_brush(&mut self, brush_id: i64) -> Result<(), String> {
        self.check_open()?;
        self.execute_params(
            "DELETE FROM border_sets WHERE owner_brush_id = ?;",
            &[&brush_id],
            "Failed to delete owned border sets for brush",
        )?;
        Ok(())
    }

    pub fn replace_ground_brush_borders(
        &mut self,
        brush_id: i64,
        borders: &[GroundBrushBorderRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        self.in_transaction(|db| {
            db.execute_params(
                "DELETE FROM ground_brush_borders WHERE brush_id = ?;",
                &[&brush_id],
                "Failed to clear ground brush borders",
            )?;
            db.prepare_all(&[
                "INSERT INTO ground_brush_borders(\
                 brush_id, border_set_id, border_role, align, target_mode, \
                 target_brush_id, target_brush_name, super_border, sort_order\
                 ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?);",
                "INSERT INTO ground_border_cases(ground_brush_border_id, sort_order) \
                 VALUES (?, ?);",
                "INSERT INTO ground_border_case_conditions(\
                 ground_border_case_id, condition_type, match_value, edge, sort_order) \
                 VALUES (?, ?, ?, ?, ?);",
                "INSERT INTO ground_border_case_actions(\
                 ground_border_case_id, action_type, target_value, edge, \
                 replacement_value, sort_order) VALUES (?, ?, ?, ?, ?, ?);",
            ])?;
            for border in borders {
                let target = nullable_id(border.target_brush_id);
                let super_border = border.super_border as i32;
                let border_id = db.insert_params(
                    "INSERT INTO ground_brush_borders(\
                     brush_id, border_set_id, border_role, align, target_mode, \
                     target_brush_id, target_brush_name, super_border, sort_order\
                     ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?);",
                    &[
                        &brush_id,
                        &border.border_set_id,
                        &cstr(&border.border_role),
                        &cstr(&border.align),
                        &cstr(&border.target_mode),
                        &target,
                        &cstr(&border.target_brush_name),
                        &super_border,
                        &border.sort_order,
                    ],
                    "Failed to insert ground brush border",
                )?;
                db.write_ground_border_cases(border_id, &border.cases)
                    .map_err(|error| db.append_db_message(error))?;
            }
            Ok(())
        })
    }

    fn write_ground_border_cases(
        &mut self,
        ground_brush_border_id: i64,
        cases: &[GroundBorderCaseRecord],
    ) -> Result<(), String> {
        for case in cases {
            let case_id = self.insert_params(
                "INSERT INTO ground_border_cases(ground_brush_border_id, sort_order) \
                 VALUES (?, ?);",
                &[&ground_brush_border_id, &case.sort_order],
                "Failed to insert ground border case",
            )?;
            for condition in &case.conditions {
                self.execute_params(
                    "INSERT INTO ground_border_case_conditions(\
                     ground_border_case_id, condition_type, match_value, edge, sort_order) \
                     VALUES (?, ?, ?, ?, ?);",
                    &[
                        &case_id,
                        &cstr(&condition.condition_type),
                        &condition.match_value,
                        &cstr(&condition.edge),
                        &condition.sort_order,
                    ],
                    "Failed to insert ground border condition",
                )?;
            }
            for action in &case.actions {
                self.execute_params(
                    "INSERT INTO ground_border_case_actions(\
                     ground_border_case_id, action_type, target_value, edge, \
                     replacement_value, sort_order) VALUES (?, ?, ?, ?, ?, ?);",
                    &[
                        &case_id,
                        &cstr(&action.action_type),
                        &action.target_value,
                        &cstr(&action.edge),
                        &action.replacement_value,
                        &action.sort_order,
                    ],
                    "Failed to insert ground border action",
                )?;
            }
        }
        Ok(())
    }

    pub fn get_ground_brush_borders(
        &mut self,
        brush_id: i64,
    ) -> Result<Vec<GroundBrushBorderRecord>, String> {
        self.check_open()?;
        self.prepare_all(&[
            "SELECT id, border_set_id, border_role, align, target_mode, target_brush_id, \
             target_brush_name, super_border, sort_order \
             FROM ground_brush_borders WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT id, sort_order FROM ground_border_cases \
             WHERE ground_brush_border_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT condition_type, match_value, edge, sort_order \
             FROM ground_border_case_conditions WHERE ground_border_case_id = ? \
             ORDER BY sort_order ASC, id ASC;",
            "SELECT action_type, target_value, edge, replacement_value, sort_order \
             FROM ground_border_case_actions WHERE ground_border_case_id = ? \
             ORDER BY sort_order ASC, id ASC;",
        ])?;
        let rows = self.query_all(
            "SELECT id, border_set_id, border_role, align, target_mode, target_brush_id, \
             target_brush_name, super_border, sort_order \
             FROM ground_brush_borders WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&brush_id],
            "Failed to read ground brush borders",
            |row| {
                Ok((
                    col_int64(row, 0)?,
                    GroundBrushBorderRecord {
                        border_set_id: col_int64(row, 1)?,
                        border_role: col_text(row, 2)?,
                        align: col_text(row, 3)?,
                        target_mode: col_text(row, 4)?,
                        target_brush_id: col_int64(row, 5)?,
                        target_brush_name: col_text(row, 6)?,
                        super_border: col_bool(row, 7)?,
                        sort_order: col_int(row, 8)?,
                        cases: Vec::new(),
                    },
                ))
            },
        )?;
        let mut borders = Vec::with_capacity(rows.len());
        for (border_id, mut border) in rows {
            border.cases = self
                .read_ground_border_cases(border_id)
                .map_err(|error| self.append_db_message(error))?;
            borders.push(border);
        }
        Ok(borders)
    }

    fn read_ground_border_cases(
        &mut self,
        ground_brush_border_id: i64,
    ) -> Result<Vec<GroundBorderCaseRecord>, String> {
        let case_rows = self.query_all(
            "SELECT id, sort_order FROM ground_border_cases \
             WHERE ground_brush_border_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&ground_brush_border_id],
            "Failed to read ground border cases",
            |row| Ok((col_int64(row, 0)?, col_int(row, 1)?)),
        )?;
        let mut cases = Vec::with_capacity(case_rows.len());
        for (case_id, sort_order) in case_rows {
            let conditions = self.query_all(
                "SELECT condition_type, match_value, edge, sort_order \
                 FROM ground_border_case_conditions WHERE ground_border_case_id = ? \
                 ORDER BY sort_order ASC, id ASC;",
                &[&case_id],
                "Failed to read ground border case conditions",
                |row| {
                    Ok(GroundBorderCaseConditionRecord {
                        condition_type: col_text(row, 0)?,
                        match_value: col_int(row, 1)?,
                        edge: col_text(row, 2)?,
                        sort_order: col_int(row, 3)?,
                    })
                },
            )?;
            let actions = self.query_all(
                "SELECT action_type, target_value, edge, replacement_value, sort_order \
                 FROM ground_border_case_actions WHERE ground_border_case_id = ? \
                 ORDER BY sort_order ASC, id ASC;",
                &[&case_id],
                "Failed to read ground border case actions",
                |row| {
                    Ok(GroundBorderCaseActionRecord {
                        action_type: col_text(row, 0)?,
                        target_value: col_int(row, 1)?,
                        edge: col_text(row, 2)?,
                        replacement_value: col_int(row, 3)?,
                        sort_order: col_int(row, 4)?,
                    })
                },
            )?;
            cases.push(GroundBorderCaseRecord {
                sort_order,
                conditions,
                actions,
            });
        }
        Ok(cases)
    }

    pub fn replace_brush_links(
        &mut self,
        brush_id: i64,
        links: &[BrushLinkRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        self.in_transaction(|db| {
            db.execute_params(
                "DELETE FROM brush_links WHERE brush_id = ?;",
                &[&brush_id],
                "Failed to clear brush links",
            )?;
            db.prepare_all(&["INSERT INTO brush_links(\
                 brush_id, target_brush_id, target_brush_name, relation_type, sort_order) \
                 VALUES (?, ?, ?, ?, ?);"])?;
            for link in links {
                let target = nullable_id(link.target_brush_id);
                db.execute_params(
                    "INSERT INTO brush_links(\
                     brush_id, target_brush_id, target_brush_name, relation_type, sort_order) \
                     VALUES (?, ?, ?, ?, ?);",
                    &[
                        &brush_id,
                        &target,
                        &cstr(&link.target_brush_name),
                        &cstr(&link.relation_type),
                        &link.sort_order,
                    ],
                    "Failed to insert brush link",
                )?;
            }
            Ok(())
        })
    }

    pub fn get_brush_links(&mut self, brush_id: i64) -> Result<Vec<BrushLinkRecord>, String> {
        self.check_open()?;
        self.query_all(
            "SELECT brush_id, target_brush_id, target_brush_name, relation_type, sort_order \
             FROM brush_links WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&brush_id],
            "Failed to read brush links",
            |row| {
                Ok(BrushLinkRecord {
                    brush_id: col_int64(row, 0)?,
                    target_brush_id: col_int64(row, 1)?,
                    target_brush_name: col_text(row, 2)?,
                    relation_type: col_text(row, 3)?,
                    sort_order: col_int(row, 4)?,
                })
            },
        )
    }

    pub fn replace_wall_parts(
        &mut self,
        brush_id: i64,
        parts: &[WallPartRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        self.in_transaction(|db| {
            db.execute_params(
                "DELETE FROM wall_parts WHERE brush_id = ?;",
                &[&brush_id],
                "Failed to clear wall parts",
            )?;
            db.prepare_all(&[
                "INSERT INTO wall_parts(brush_id, part_type, sort_order) VALUES (?, ?, ?);",
                "INSERT INTO wall_part_items(wall_part_id, item_id, chance, sort_order) \
                 VALUES (?, ?, ?, ?);",
                "INSERT INTO wall_part_doors(\
                 wall_part_id, item_id, door_type, is_open, wall_hate_me, sort_order) \
                 VALUES (?, ?, ?, ?, ?, ?);",
            ])?;
            for part in parts {
                let part_id = db.insert_params(
                    "INSERT INTO wall_parts(brush_id, part_type, sort_order) VALUES (?, ?, ?);",
                    &[&brush_id, &cstr(&part.part_type), &part.sort_order],
                    "Failed to insert wall part",
                )?;
                for item in &part.items {
                    db.execute_params(
                        "INSERT INTO wall_part_items(wall_part_id, item_id, chance, sort_order) \
                         VALUES (?, ?, ?, ?);",
                        &[&part_id, &item.item_id, &item.chance, &item.sort_order],
                        "Failed to insert wall part item",
                    )?;
                }
                for door in &part.doors {
                    let is_open = door.is_open as i32;
                    let wall_hate_me = door.wall_hate_me as i32;
                    db.execute_params(
                        "INSERT INTO wall_part_doors(\
                         wall_part_id, item_id, door_type, is_open, wall_hate_me, sort_order) \
                         VALUES (?, ?, ?, ?, ?, ?);",
                        &[
                            &part_id,
                            &door.item_id,
                            &cstr(&door.door_type),
                            &is_open,
                            &wall_hate_me,
                            &door.sort_order,
                        ],
                        "Failed to insert wall part door",
                    )?;
                }
            }
            Ok(())
        })
    }

    pub fn get_wall_parts(&mut self, brush_id: i64) -> Result<Vec<WallPartRecord>, String> {
        self.check_open()?;
        self.prepare_all(&[
            "SELECT id, part_type, sort_order FROM wall_parts \
             WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT item_id, chance, sort_order FROM wall_part_items \
             WHERE wall_part_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT item_id, door_type, is_open, wall_hate_me, sort_order \
             FROM wall_part_doors WHERE wall_part_id = ? ORDER BY sort_order ASC, id ASC;",
        ])?;
        let rows = self.query_all(
            "SELECT id, part_type, sort_order FROM wall_parts \
             WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&brush_id],
            "Failed to read wall parts",
            |row| {
                Ok((
                    col_int64(row, 0)?,
                    WallPartRecord {
                        part_type: col_text(row, 1)?,
                        sort_order: col_int(row, 2)?,
                        items: Vec::new(),
                        doors: Vec::new(),
                    },
                ))
            },
        )?;
        let mut parts = Vec::with_capacity(rows.len());
        for (part_id, mut part) in rows {
            part.items = self.query_all(
                "SELECT item_id, chance, sort_order FROM wall_part_items \
                 WHERE wall_part_id = ? ORDER BY sort_order ASC, id ASC;",
                &[&part_id],
                "Failed to read wall part items",
                |row| {
                    Ok(WallPartItemRecord {
                        item_id: col_int(row, 0)?,
                        chance: col_int(row, 1)?,
                        sort_order: col_int(row, 2)?,
                    })
                },
            )?;
            part.doors = self.query_all(
                "SELECT item_id, door_type, is_open, wall_hate_me, sort_order \
                 FROM wall_part_doors WHERE wall_part_id = ? ORDER BY sort_order ASC, id ASC;",
                &[&part_id],
                "Failed to read wall part doors",
                |row| {
                    Ok(WallPartDoorRecord {
                        item_id: col_int(row, 0)?,
                        door_type: col_text(row, 1)?,
                        is_open: col_bool(row, 2)?,
                        wall_hate_me: col_bool(row, 3)?,
                        sort_order: col_int(row, 4)?,
                    })
                },
            )?;
            parts.push(part);
        }
        Ok(parts)
    }

    /// Carpet/table nodes share shape and SQL modulo table names (the
    /// original's `WriteAlignedNodesWithItems` template).
    #[allow(clippy::too_many_arguments)]
    fn replace_aligned_nodes(
        &mut self,
        brush_id: i64,
        nodes: &[AlignedNode],
        delete_sql: &str,
        clear_error: &'static str,
        insert_node_sql: &str,
        insert_node_error: &'static str,
        insert_item_sql: &str,
        insert_item_error: &'static str,
    ) -> Result<(), String> {
        self.in_transaction(|db| {
            db.execute_params(delete_sql, &[&brush_id], clear_error)?;
            db.prepare_all(&[insert_node_sql, insert_item_sql])?;
            for (align, sort_order, items) in nodes {
                let node_id = db.insert_params(
                    insert_node_sql,
                    &[&brush_id, &cstr(align), sort_order],
                    insert_node_error,
                )?;
                for (item_id, chance, item_sort_order) in items {
                    db.execute_params(
                        insert_item_sql,
                        &[&node_id, item_id, chance, item_sort_order],
                        insert_item_error,
                    )?;
                }
            }
            Ok(())
        })
    }

    fn read_aligned_nodes(
        &mut self,
        brush_id: i64,
        node_sql: &str,
        read_nodes_error: &'static str,
        item_sql: &str,
        read_items_error: &'static str,
    ) -> Result<Vec<AlignedNode>, String> {
        self.prepare_all(&[node_sql, item_sql])?;
        let rows = self.query_all(node_sql, &[&brush_id], read_nodes_error, |row| {
            Ok((col_int64(row, 0)?, col_text(row, 1)?, col_int(row, 2)?))
        })?;
        let mut nodes = Vec::with_capacity(rows.len());
        for (node_id, align, sort_order) in rows {
            let items = self.query_all(item_sql, &[&node_id], read_items_error, |row| {
                Ok((col_int(row, 0)?, col_int(row, 1)?, col_int(row, 2)?))
            })?;
            nodes.push((align, sort_order, items));
        }
        Ok(nodes)
    }

    pub fn replace_carpet_nodes(
        &mut self,
        brush_id: i64,
        nodes: &[CarpetNodeRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        let nodes: Vec<_> = nodes
            .iter()
            .map(|node| {
                (
                    node.align.clone(),
                    node.sort_order,
                    node.items
                        .iter()
                        .map(|item| (item.item_id, item.chance, item.sort_order))
                        .collect(),
                )
            })
            .collect();
        self.replace_aligned_nodes(
            brush_id,
            &nodes,
            "DELETE FROM carpet_nodes WHERE brush_id = ?;",
            "Failed to clear carpet nodes",
            "INSERT INTO carpet_nodes(brush_id, align, sort_order) VALUES (?, ?, ?);",
            "Failed to insert carpet node",
            "INSERT INTO carpet_node_items(carpet_node_id, item_id, chance, sort_order) \
             VALUES (?, ?, ?, ?);",
            "Failed to insert carpet node item",
        )
    }

    pub fn get_carpet_nodes(&mut self, brush_id: i64) -> Result<Vec<CarpetNodeRecord>, String> {
        self.check_open()?;
        let nodes = self.read_aligned_nodes(
            brush_id,
            "SELECT id, align, sort_order FROM carpet_nodes \
             WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            "Failed to read carpet nodes",
            "SELECT item_id, chance, sort_order FROM carpet_node_items \
             WHERE carpet_node_id = ? ORDER BY sort_order ASC, id ASC;",
            "Failed to read carpet node items",
        )?;
        Ok(nodes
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
            .collect())
    }

    pub fn replace_table_nodes(
        &mut self,
        brush_id: i64,
        nodes: &[TableNodeRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        let nodes: Vec<_> = nodes
            .iter()
            .map(|node| {
                (
                    node.align.clone(),
                    node.sort_order,
                    node.items
                        .iter()
                        .map(|item| (item.item_id, item.chance, item.sort_order))
                        .collect(),
                )
            })
            .collect();
        self.replace_aligned_nodes(
            brush_id,
            &nodes,
            "DELETE FROM table_nodes WHERE brush_id = ?;",
            "Failed to clear table nodes",
            "INSERT INTO table_nodes(brush_id, align, sort_order) VALUES (?, ?, ?);",
            "Failed to insert table node",
            "INSERT INTO table_node_items(table_node_id, item_id, chance, sort_order) \
             VALUES (?, ?, ?, ?);",
            "Failed to insert table node item",
        )
    }

    pub fn get_table_nodes(&mut self, brush_id: i64) -> Result<Vec<TableNodeRecord>, String> {
        self.check_open()?;
        let nodes = self.read_aligned_nodes(
            brush_id,
            "SELECT id, align, sort_order FROM table_nodes \
             WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            "Failed to read table nodes",
            "SELECT item_id, chance, sort_order FROM table_node_items \
             WHERE table_node_id = ? ORDER BY sort_order ASC, id ASC;",
            "Failed to read table node items",
        )?;
        Ok(nodes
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
            .collect())
    }

    pub fn replace_doodad_alternatives(
        &mut self,
        brush_id: i64,
        alternatives: &[DoodadAlternativeRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        self.in_transaction(|db| {
            db.execute_params(
                "DELETE FROM doodad_alternatives WHERE brush_id = ?;",
                &[&brush_id],
                "Failed to clear doodad alternatives",
            )?;
            db.prepare_all(&[
                "INSERT INTO doodad_alternatives(brush_id, sort_order) VALUES (?, ?);",
                "INSERT INTO doodad_single_items(\
                 doodad_alternative_id, item_id, chance, sort_order) VALUES (?, ?, ?, ?);",
                "INSERT INTO doodad_composites(doodad_alternative_id, chance, sort_order) \
                 VALUES (?, ?, ?);",
                "INSERT INTO doodad_composite_tiles(\
                 doodad_composite_id, offset_x, offset_y, offset_z, sort_order) \
                 VALUES (?, ?, ?, ?, ?);",
                "INSERT INTO doodad_composite_tile_items(\
                 doodad_composite_tile_id, item_id, sort_order) VALUES (?, ?, ?);",
            ])?;
            for alternative in alternatives {
                let alternative_id = db.insert_params(
                    "INSERT INTO doodad_alternatives(brush_id, sort_order) VALUES (?, ?);",
                    &[&brush_id, &alternative.sort_order],
                    "Failed to insert doodad alternative",
                )?;
                db.write_doodad_alternative_children(alternative_id, alternative)
                    .map_err(|error| db.append_db_message(error))?;
            }
            Ok(())
        })
    }

    fn write_doodad_alternative_children(
        &mut self,
        alternative_id: i64,
        alternative: &DoodadAlternativeRecord,
    ) -> Result<(), String> {
        for single in &alternative.single_items {
            self.execute_params(
                "INSERT INTO doodad_single_items(\
                 doodad_alternative_id, item_id, chance, sort_order) VALUES (?, ?, ?, ?);",
                &[
                    &alternative_id,
                    &single.item_id,
                    &single.chance,
                    &single.sort_order,
                ],
                "Failed to insert doodad single item",
            )?;
        }
        for composite in &alternative.composites {
            let composite_id = self.insert_params(
                "INSERT INTO doodad_composites(doodad_alternative_id, chance, sort_order) \
                 VALUES (?, ?, ?);",
                &[&alternative_id, &composite.chance, &composite.sort_order],
                "Failed to insert doodad composite",
            )?;
            for tile in &composite.tiles {
                let tile_id = self.insert_params(
                    "INSERT INTO doodad_composite_tiles(\
                     doodad_composite_id, offset_x, offset_y, offset_z, sort_order) \
                     VALUES (?, ?, ?, ?, ?);",
                    &[
                        &composite_id,
                        &tile.offset_x,
                        &tile.offset_y,
                        &tile.offset_z,
                        &tile.sort_order,
                    ],
                    "Failed to insert doodad composite tile",
                )?;
                for item in &tile.items {
                    self.execute_params(
                        "INSERT INTO doodad_composite_tile_items(\
                         doodad_composite_tile_id, item_id, sort_order) VALUES (?, ?, ?);",
                        &[&tile_id, &item.item_id, &item.sort_order],
                        "Failed to insert doodad composite tile item",
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn get_doodad_alternatives(
        &mut self,
        brush_id: i64,
    ) -> Result<Vec<DoodadAlternativeRecord>, String> {
        self.check_open()?;
        self.prepare_all(&[
            "SELECT id, sort_order FROM doodad_alternatives \
             WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT item_id, chance, sort_order FROM doodad_single_items \
             WHERE doodad_alternative_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT id, chance, sort_order FROM doodad_composites \
             WHERE doodad_alternative_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT id, offset_x, offset_y, offset_z, sort_order \
             FROM doodad_composite_tiles \
             WHERE doodad_composite_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT item_id, sort_order FROM doodad_composite_tile_items \
             WHERE doodad_composite_tile_id = ? ORDER BY sort_order ASC, id ASC;",
        ])?;
        let rows = self.query_all(
            "SELECT id, sort_order FROM doodad_alternatives \
             WHERE brush_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&brush_id],
            "Failed to read doodad alternatives",
            |row| Ok((col_int64(row, 0)?, col_int(row, 1)?)),
        )?;
        let mut alternatives = Vec::with_capacity(rows.len());
        for (alternative_id, sort_order) in rows {
            let (single_items, composites) = self
                .read_doodad_alternative_children(alternative_id)
                .map_err(|error| self.append_db_message(error))?;
            alternatives.push(DoodadAlternativeRecord {
                sort_order,
                single_items,
                composites,
            });
        }
        Ok(alternatives)
    }

    fn read_doodad_alternative_children(
        &mut self,
        alternative_id: i64,
    ) -> Result<(Vec<DoodadSingleItemRecord>, Vec<DoodadCompositeRecord>), String> {
        let single_items = self.query_all(
            "SELECT item_id, chance, sort_order FROM doodad_single_items \
             WHERE doodad_alternative_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&alternative_id],
            "Failed to read doodad single items",
            |row| {
                Ok(DoodadSingleItemRecord {
                    item_id: col_int(row, 0)?,
                    chance: col_int(row, 1)?,
                    sort_order: col_int(row, 2)?,
                })
            },
        )?;
        let composite_rows = self.query_all(
            "SELECT id, chance, sort_order FROM doodad_composites \
             WHERE doodad_alternative_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&alternative_id],
            "Failed to read doodad composites",
            |row| Ok((col_int64(row, 0)?, col_int(row, 1)?, col_int(row, 2)?)),
        )?;
        let mut composites = Vec::with_capacity(composite_rows.len());
        for (composite_id, chance, sort_order) in composite_rows {
            let tile_rows = self.query_all(
                "SELECT id, offset_x, offset_y, offset_z, sort_order \
                 FROM doodad_composite_tiles \
                 WHERE doodad_composite_id = ? ORDER BY sort_order ASC, id ASC;",
                &[&composite_id],
                "Failed to read doodad composite tiles",
                |row| {
                    Ok((
                        col_int64(row, 0)?,
                        col_int(row, 1)?,
                        col_int(row, 2)?,
                        col_int(row, 3)?,
                        col_int(row, 4)?,
                    ))
                },
            )?;
            let mut tiles = Vec::with_capacity(tile_rows.len());
            for (tile_id, offset_x, offset_y, offset_z, tile_sort_order) in tile_rows {
                let items = self.query_all(
                    "SELECT item_id, sort_order FROM doodad_composite_tile_items \
                     WHERE doodad_composite_tile_id = ? ORDER BY sort_order ASC, id ASC;",
                    &[&tile_id],
                    "Failed to read doodad composite tile items",
                    |row| {
                        Ok(DoodadCompositeTileItemRecord {
                            item_id: col_int(row, 0)?,
                            sort_order: col_int(row, 1)?,
                        })
                    },
                )?;
                tiles.push(DoodadCompositeTileRecord {
                    offset_x,
                    offset_y,
                    offset_z,
                    sort_order: tile_sort_order,
                    items,
                });
            }
            composites.push(DoodadCompositeRecord {
                chance,
                sort_order,
                tiles,
            });
        }
        Ok((single_items, composites))
    }

    pub fn resolve_ground_reference_names(&mut self) -> Result<(), String> {
        self.check_open()?;
        self.execute_sql(
            "UPDATE ground_brush_borders \
             SET target_brush_id = (\
             SELECT id FROM brushes b \
             WHERE b.name = ground_brush_borders.target_brush_name AND b.type = 'ground' \
             LIMIT 1\
             ) \
             WHERE target_brush_name <> '' AND target_mode = 'brush';",
        )?;
        self.execute_sql(
            "UPDATE brush_links \
             SET target_brush_id = (\
             SELECT id FROM brushes b \
             WHERE b.name = brush_links.target_brush_name \
             LIMIT 1\
             ) \
             WHERE target_brush_name <> '' AND target_brush_name <> 'all';",
        )
    }

    // -- catalog repository ----------------------------------------------

    pub fn replace_all_tilesets(
        &mut self,
        tilesets: &[TilesetStorageRecord],
    ) -> Result<(), String> {
        self.check_open()?;
        self.in_transaction(|db| {
            db.execute_sql("DELETE FROM tilesets;")?;
            db.prepare_all(&[
                "INSERT INTO tilesets(name, source_file) VALUES (?, ?);",
                "INSERT INTO tileset_sections(tileset_id, section_type, sort_order) \
                 VALUES (?, ?, ?);",
                "INSERT INTO tileset_brush_entries(\
                 tileset_section_id, entry_kind, brush_id, brush_name, item_id, \
                 from_item_id, to_item_id, after_brush_name, after_item_id, sort_order) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?);",
                "SELECT id FROM brushes WHERE name = ? LIMIT 2;",
            ])?;
            for tileset in tilesets {
                let tileset_id = db.insert_params(
                    "INSERT INTO tilesets(name, source_file) VALUES (?, ?);",
                    &[&cstr(&tileset.name), &cstr(&tileset.source_file)],
                    "Failed to insert tileset",
                )?;
                for section in &tileset.sections {
                    let section_id = db.insert_params(
                        "INSERT INTO tileset_sections(tileset_id, section_type, sort_order) \
                         VALUES (?, ?, ?);",
                        &[
                            &tileset_id,
                            &cstr(&section.section_type),
                            &section.sort_order,
                        ],
                        "Failed to insert tileset section",
                    )?;
                    db.write_tileset_entries(section_id, &section.entries)
                        .map_err(|error| db.append_db_message(error))?;
                }
            }
            Ok(())
        })
    }

    fn write_tileset_entries(
        &mut self,
        section_id: i64,
        entries: &[TilesetEntryRecord],
    ) -> Result<(), String> {
        for entry in entries {
            let resolved = self.resolve_tileset_brush_reference(entry)?;
            // Unlike `BindNullableInt64`, a non-zero (even negative)
            // resolved id binds as-is; only 0 binds NULL.
            let brush_id = (resolved != 0).then_some(resolved);
            self.execute_params(
                "INSERT INTO tileset_brush_entries(\
                 tileset_section_id, entry_kind, brush_id, brush_name, item_id, \
                 from_item_id, to_item_id, after_brush_name, after_item_id, sort_order) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?);",
                &[
                    &section_id,
                    &cstr(&entry.entry_kind),
                    &brush_id,
                    &cstr(&entry.brush_name),
                    &entry.item_id,
                    &entry.from_item_id,
                    &entry.to_item_id,
                    &cstr(&entry.after_brush_name),
                    &entry.after_item_id,
                    &entry.sort_order,
                ],
                "Failed to insert tileset entry",
            )?;
        }
        Ok(())
    }

    /// An entry with no brush id resolves by name only when exactly one
    /// brush has that name; zero or ambiguous matches stay unresolved.
    fn resolve_tileset_brush_reference(
        &mut self,
        entry: &TilesetEntryRecord,
    ) -> Result<i64, String> {
        if entry.brush_id != 0 || entry.brush_name.is_empty() {
            return Ok(entry.brush_id);
        }
        let ids = self.query_all(
            "SELECT id FROM brushes WHERE name = ? LIMIT 2;",
            &[&cstr(&entry.brush_name)],
            "Failed to resolve tileset brush reference",
            |row| col_int64(row, 0),
        )?;
        Ok(if ids.len() == 1 { ids[0] } else { 0 })
    }

    pub fn get_tileset_by_name(&mut self, name: &str) -> Result<TilesetStorageRecord, String> {
        self.check_open()?;
        let found = self.query_optional(
            "SELECT id, name, source_file FROM tilesets WHERE name = ? LIMIT 1;",
            &[&cstr(name)],
            "Failed to query tileset by name",
            |row| Ok((col_int64(row, 0)?, col_text(row, 1)?, col_text(row, 2)?)),
        )?;
        let Some((tileset_id, tileset_name, source_file)) = found else {
            return Err(self.set_error(format!("Tileset '{name}' was not found in SQLite.")));
        };
        self.prepare_all(&[
            "SELECT id, section_type, sort_order FROM tileset_sections \
             WHERE tileset_id = ? ORDER BY sort_order ASC, id ASC;",
            "SELECT entry_kind, brush_id, brush_name, item_id, from_item_id, to_item_id, \
             after_brush_name, after_item_id, sort_order \
             FROM tileset_brush_entries WHERE tileset_section_id = ? \
             ORDER BY sort_order ASC, id ASC;",
        ])?;
        let section_rows = self.query_all(
            "SELECT id, section_type, sort_order FROM tileset_sections \
             WHERE tileset_id = ? ORDER BY sort_order ASC, id ASC;",
            &[&tileset_id],
            "Failed to read tileset sections",
            |row| Ok((col_int64(row, 0)?, col_text(row, 1)?, col_int(row, 2)?)),
        )?;
        let mut sections = Vec::with_capacity(section_rows.len());
        for (section_id, section_type, sort_order) in section_rows {
            let entries = self.query_all(
                "SELECT entry_kind, brush_id, brush_name, item_id, from_item_id, to_item_id, \
                 after_brush_name, after_item_id, sort_order \
                 FROM tileset_brush_entries WHERE tileset_section_id = ? \
                 ORDER BY sort_order ASC, id ASC;",
                &[&section_id],
                "Failed to read tileset entries",
                |row| {
                    Ok(TilesetEntryRecord {
                        entry_kind: col_text(row, 0)?,
                        brush_id: col_int64(row, 1)?,
                        brush_name: col_text(row, 2)?,
                        item_id: col_int(row, 3)?,
                        from_item_id: col_int(row, 4)?,
                        to_item_id: col_int(row, 5)?,
                        after_brush_name: col_text(row, 6)?,
                        after_item_id: col_int(row, 7)?,
                        sort_order: col_int(row, 8)?,
                    })
                },
            )?;
            sections.push(TilesetSectionRecord {
                section_type,
                sort_order,
                entries,
            });
        }
        Ok(TilesetStorageRecord {
            name: tileset_name,
            source_file,
            sections,
        })
    }

    pub fn get_all_tilesets(&mut self) -> Result<Vec<TilesetStorageRecord>, String> {
        self.check_open()?;
        let names = self.query_all(
            "SELECT name FROM tilesets ORDER BY name ASC, id ASC;",
            &[],
            "Failed to list tilesets",
            |row| col_text(row, 0),
        )?;
        let mut tilesets = Vec::with_capacity(names.len());
        for name in &names {
            tilesets.push(self.get_tileset_by_name(name)?);
        }
        Ok(tilesets)
    }

    pub fn generate_audit_report(&mut self) -> Result<MaterialsDatabaseAuditReport, String> {
        self.check_open()?;
        let counts = self.query_optional(
            "SELECT \
             (SELECT COUNT(*) FROM brushes), \
             (SELECT COUNT(*) FROM border_sets), \
             (SELECT COUNT(*) FROM tilesets), \
             (SELECT COUNT(*) FROM tileset_sections), \
             (SELECT COUNT(*) FROM tileset_brush_entries), \
             (SELECT COUNT(*) FROM ground_brush_borders WHERE target_mode = 'brush' AND target_brush_name <> '' AND target_brush_id IS NULL), \
             (SELECT COUNT(*) FROM brush_links WHERE target_brush_name <> '' AND target_brush_name <> 'all' AND target_brush_id IS NULL), \
             (SELECT COUNT(*) FROM tileset_brush_entries WHERE brush_name <> '' AND brush_id IS NULL);",
            &[],
            "Failed to build SQLite audit report",
            |row| {
                Ok(MaterialsDatabaseAuditReport {
                    brush_count: col_int(row, 0)?,
                    border_set_count: col_int(row, 1)?,
                    tileset_count: col_int(row, 2)?,
                    tileset_section_count: col_int(row, 3)?,
                    tileset_entry_count: col_int(row, 4)?,
                    unresolved_ground_targets: col_int(row, 5)?,
                    unresolved_brush_links: col_int(row, 6)?,
                    unresolved_tileset_entries: col_int(row, 7)?,
                    brush_type_counts: Vec::new(),
                })
            },
        )?;
        let Some(mut report) = counts else {
            self.last_sqlite_message = "not an error".into();
            return Err(self.set_error_from_database("Failed to build SQLite audit report"));
        };
        report.brush_type_counts = self.query_all(
            "SELECT type, COUNT(*) FROM brushes GROUP BY type ORDER BY type ASC;",
            &[],
            "Failed to group brushes by type",
            |row| {
                Ok(BrushTypeCountRecord {
                    brush_type: col_text(row, 0)?,
                    count: col_int(row, 1)?,
                })
            },
        )?;
        Ok(report)
    }

    pub fn has_complete_import_for_current_schema(&mut self) -> Result<bool, String> {
        self.check_open()?;
        if self.current_schema_version()? != EXPECTED_SCHEMA_VERSION {
            return Ok(false);
        }
        let report = self.generate_audit_report()?;
        let has_type = |brush_type: &str| {
            report
                .brush_type_counts
                .iter()
                .any(|count| count.brush_type == brush_type && count.count > 0)
        };
        Ok(has_type("ground")
            && has_type("wall")
            && has_type("doodad")
            && has_type("carpet")
            && has_type("table")
            && report.border_set_count > 0
            && report.tileset_count > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_db_path(name: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "rme-brush-db-{name}-{}-{unique}.sqlite",
            std::process::id()
        ))
    }

    fn cleanup(path: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let mut candidate = path.as_os_str().to_owned();
            candidate.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(candidate));
        }
    }

    fn initialized(name: &str) -> (BrushDatabase, PathBuf) {
        let path = temp_db_path(name);
        cleanup(&path);
        let mut db = BrushDatabase::new();
        db.initialize(&path).unwrap();
        (db, path)
    }

    fn brush(name: &str, brush_type: &str) -> BrushRecord {
        BrushRecord {
            name: name.into(),
            brush_type: brush_type.into(),
            ..BrushRecord::default()
        }
    }

    #[test]
    fn initialize_creates_schema_v6_and_passes_smoke_tests() {
        let (mut db, path) = initialized("init");
        assert!(db.is_open());
        assert!(!db.is_read_only());
        assert_eq!(db.expected_schema_version(), 6);
        assert_eq!(db.current_schema_version().unwrap(), 6);
        assert_eq!(db.database_path(), path.as_path());
        db.test_database_connection().unwrap();
        db.test_basic_crud().unwrap();
        // The smoke test cleans up after itself.
        assert!(db.list_brushes_by_type("ground").unwrap().is_empty());
        // Re-initialising an up-to-date database is a no-op migration.
        db.initialize(&path).unwrap();
        assert_eq!(db.current_schema_version().unwrap(), 6);
        db.close();
        assert!(!db.is_open());
        assert_eq!(db.database_path(), Path::new(""));
        cleanup(&path);
    }

    #[test]
    fn initialize_creates_parent_directories() {
        let dir = temp_db_path("nested-dir");
        let path = dir.join("deeper").join("brushes.sqlite");
        let mut db = BrushDatabase::new();
        db.initialize(&path).unwrap();
        assert!(path.exists());
        db.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closed_database_reports_not_open() {
        let mut db = BrushDatabase::new();
        let error = db.list_brushes_by_type("ground").unwrap_err();
        assert_eq!(error, "SQLite database is not open.");
        assert_eq!(db.last_error(), "SQLite database is not open.");
        assert_eq!(
            db.test_database_connection().unwrap_err(),
            "SQLite database is not open."
        );
        assert_eq!(
            db.initialize_schema().unwrap_err(),
            "SQLite database is not open."
        );
    }

    #[test]
    fn brush_upsert_keeps_id_and_lists_by_name() {
        let (mut db, path) = initialized("upsert");
        let mut zebra = brush("zebra", "ground");
        zebra.look_id = 10;
        let zebra_id = db.upsert_brush(&zebra).unwrap();
        let alpha_id = db.upsert_brush(&brush("alpha", "ground")).unwrap();
        db.upsert_brush(&brush("alpha", "wall")).unwrap();

        zebra.look_id = 42;
        zebra.draggable = true;
        assert_eq!(db.upsert_brush(&zebra).unwrap(), zebra_id);
        let loaded = db.get_brush_by_id(zebra_id).unwrap();
        assert_eq!(loaded.look_id, 42);
        assert!(loaded.draggable);

        let grounds = db.list_brushes_by_type("ground").unwrap();
        assert_eq!(
            grounds.iter().map(|b| b.id).collect::<Vec<_>>(),
            vec![alpha_id, zebra_id]
        );
        assert_eq!(
            db.find_brush_by_name_and_type("alpha", "ground")
                .unwrap()
                .unwrap()
                .id,
            alpha_id
        );
        assert!(db
            .find_brush_by_name_and_type("missing", "ground")
            .unwrap()
            .is_none());
        let error = db.get_brush_by_id(9999).unwrap_err();
        assert_eq!(error, "Brush 9999 was not found in SQLite.");
        assert_eq!(db.last_error(), error);
        db.close();
        cleanup(&path);
    }

    #[test]
    fn complete_brush_roundtrip() {
        let (mut db, path) = initialized("complete");
        let target_id = db.upsert_brush(&brush("sand", "ground")).unwrap();
        let mut ground = brush("grass", "ground");
        ground.look_id = 4526;
        ground.randomize = true;
        let ground_id = db.upsert_brush(&ground).unwrap();
        let border_set_id = db
            .upsert_border_set(&BorderSetRecord {
                xml_border_id: 7,
                border_scope: "global".into(),
                border_type: "normal".into(),
                ..BorderSetRecord::default()
            })
            .unwrap();

        // Zero sort_orders fall back to the running index.
        db.replace_brush_items(
            ground_id,
            &[
                BrushItemRecord {
                    item_id: 4526,
                    chance: 100,
                    ..BrushItemRecord::default()
                },
                BrushItemRecord {
                    item_id: 4527,
                    chance: 50,
                    sort_order: 5,
                    ..BrushItemRecord::default()
                },
                BrushItemRecord {
                    item_id: 4528,
                    chance: 25,
                    ..BrushItemRecord::default()
                },
            ],
        )
        .unwrap();

        let borders = vec![GroundBrushBorderRecord {
            border_set_id,
            border_role: "normal".into(),
            align: "outer".into(),
            target_mode: "brush".into(),
            target_brush_id: 0,
            target_brush_name: "sand".into(),
            super_border: true,
            sort_order: 1,
            cases: vec![GroundBorderCaseRecord {
                sort_order: 2,
                conditions: vec![GroundBorderCaseConditionRecord {
                    condition_type: "match".into(),
                    match_value: 3,
                    edge: "n".into(),
                    sort_order: 1,
                }],
                actions: vec![GroundBorderCaseActionRecord {
                    action_type: "replace".into(),
                    target_value: 4,
                    edge: "s".into(),
                    replacement_value: 5,
                    sort_order: 1,
                }],
            }],
        }];
        db.replace_ground_brush_borders(ground_id, &borders)
            .unwrap();
        db.replace_brush_links(
            ground_id,
            &[BrushLinkRecord {
                target_brush_id: 0,
                target_brush_name: "sand".into(),
                relation_type: "friend".into(),
                sort_order: 1,
                ..BrushLinkRecord::default()
            }],
        )
        .unwrap();
        db.replace_wall_parts(
            ground_id,
            &[WallPartRecord {
                part_type: "horizontal".into(),
                sort_order: 1,
                items: vec![WallPartItemRecord {
                    item_id: 100,
                    chance: 10,
                    sort_order: 1,
                }],
                doors: vec![WallPartDoorRecord {
                    item_id: 200,
                    door_type: "normal".into(),
                    is_open: true,
                    wall_hate_me: true,
                    sort_order: 1,
                }],
            }],
        )
        .unwrap();
        db.replace_carpet_nodes(
            ground_id,
            &[CarpetNodeRecord {
                align: "center".into(),
                sort_order: 1,
                items: vec![CarpetNodeItemRecord {
                    item_id: 300,
                    chance: 10,
                    sort_order: 1,
                }],
            }],
        )
        .unwrap();
        db.replace_table_nodes(
            ground_id,
            &[TableNodeRecord {
                align: "north".into(),
                sort_order: 1,
                items: vec![TableNodeItemRecord {
                    item_id: 400,
                    chance: 10,
                    sort_order: 1,
                }],
            }],
        )
        .unwrap();
        let alternatives = vec![DoodadAlternativeRecord {
            sort_order: 1,
            single_items: vec![DoodadSingleItemRecord {
                item_id: 500,
                chance: 10,
                sort_order: 1,
            }],
            composites: vec![DoodadCompositeRecord {
                chance: 20,
                sort_order: 1,
                tiles: vec![DoodadCompositeTileRecord {
                    offset_x: 1,
                    offset_y: -1,
                    offset_z: 0,
                    sort_order: 1,
                    items: vec![DoodadCompositeTileItemRecord {
                        item_id: 600,
                        sort_order: 1,
                    }],
                }],
            }],
        }];
        db.replace_doodad_alternatives(ground_id, &alternatives)
            .unwrap();

        let complete = db.get_complete_brush_by_id(ground_id).unwrap();
        assert_eq!(complete.brush.name, "grass");
        assert!(complete.brush.randomize);
        assert_eq!(
            complete
                .items
                .iter()
                .map(|item| (item.item_id, item.sort_order))
                .collect::<Vec<_>>(),
            vec![(4526, 0), (4528, 2), (4527, 5)]
        );
        assert_eq!(complete.borders, borders);
        assert_eq!(complete.links.len(), 1);
        assert_eq!(complete.links[0].brush_id, ground_id);
        assert_eq!(complete.links[0].target_brush_id, 0);
        assert_eq!(complete.wall_parts[0].doors[0].item_id, 200);
        assert!(complete.wall_parts[0].doors[0].wall_hate_me);
        assert_eq!(complete.carpet_nodes[0].items[0].item_id, 300);
        assert_eq!(complete.table_nodes[0].align, "north");
        assert_eq!(complete.doodad_alternatives, alternatives);

        // Name resolution fills in the target ids.
        db.resolve_ground_reference_names().unwrap();
        let complete = db.get_complete_brush_by_id(ground_id).unwrap();
        assert_eq!(complete.borders[0].target_brush_id, target_id);
        assert_eq!(complete.links[0].target_brush_id, target_id);
        db.close();
        cleanup(&path);
    }

    #[test]
    fn border_set_upsert_items_and_deletes() {
        let (mut db, path) = initialized("border-sets");
        let owner_id = db.upsert_brush(&brush("grass", "ground")).unwrap();
        let mut set = BorderSetRecord {
            xml_border_id: 11,
            border_scope: "global".into(),
            border_type: "normal".into(),
            border_group: 1,
            ..BorderSetRecord::default()
        };
        let set_id = db.upsert_border_set(&set).unwrap();
        set.border_group = 9;
        assert_eq!(db.upsert_border_set(&set).unwrap(), set_id);
        let found = db.find_border_set_by_xml_border_id(11).unwrap().unwrap();
        assert_eq!(found.border_group, 9);
        assert_eq!(found.owner_brush_id, 0);
        assert!(db.find_border_set_by_xml_border_id(12).unwrap().is_none());

        db.replace_border_set_items(
            set_id,
            &[
                BorderSetItemRecord {
                    edge: "n".into(),
                    item_id: 100,
                    sort_order: 1,
                    ..BorderSetItemRecord::default()
                },
                BorderSetItemRecord {
                    edge: "s".into(),
                    item_id: 101,
                    sort_order: 2,
                    ..BorderSetItemRecord::default()
                },
            ],
        )
        .unwrap();
        let count: Vec<i32> = db
            .query_all(
                "SELECT COUNT(*) FROM border_set_items WHERE border_set_id = ?;",
                &[&set_id],
                "count",
                |row| col_int(row, 0),
            )
            .unwrap();
        assert_eq!(count, vec![2]);

        let owned = BorderSetRecord {
            owner_brush_id: owner_id,
            border_scope: "owned".into(),
            ..BorderSetRecord::default()
        };
        let owned_id = db.upsert_border_set(&owned).unwrap();
        assert_ne!(owned_id, set_id);
        db.delete_owned_border_sets_for_brush(owner_id).unwrap();
        assert_eq!(db.generate_audit_report().unwrap().border_set_count, 1);
        db.delete_border_sets_by_scope("global").unwrap();
        assert_eq!(db.generate_audit_report().unwrap().border_set_count, 0);
        db.close();
        cleanup(&path);
    }

    #[test]
    fn tilesets_roundtrip_with_brush_resolution() {
        let (mut db, path) = initialized("tilesets");
        let unique_id = db.upsert_brush(&brush("unique", "ground")).unwrap();
        db.upsert_brush(&brush("shared", "ground")).unwrap();
        db.upsert_brush(&brush("shared", "wall")).unwrap();

        let entry = |name: &str, sort_order: i32| TilesetEntryRecord {
            entry_kind: "brush".into(),
            brush_name: name.into(),
            sort_order,
            ..TilesetEntryRecord::default()
        };
        db.replace_all_tilesets(&[
            TilesetStorageRecord {
                name: "Terrain".into(),
                source_file: "tilesets.xml".into(),
                sections: vec![TilesetSectionRecord {
                    section_type: "ground".into(),
                    sort_order: 1,
                    entries: vec![entry("unique", 1), entry("shared", 2), entry("ghost", 3)],
                }],
            },
            TilesetStorageRecord {
                name: "Empty".into(),
                ..TilesetStorageRecord::default()
            },
        ])
        .unwrap();

        let all = db.get_all_tilesets().unwrap();
        assert_eq!(
            all.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            vec!["Empty", "Terrain"]
        );
        let terrain = db.get_tileset_by_name("Terrain").unwrap();
        let entries = &terrain.sections[0].entries;
        assert_eq!(entries[0].brush_id, unique_id);
        // Ambiguous and unknown names stay unresolved.
        assert_eq!(entries[1].brush_id, 0);
        assert_eq!(entries[2].brush_id, 0);
        assert_eq!(
            db.get_tileset_by_name("Nope").unwrap_err(),
            "Tileset 'Nope' was not found in SQLite."
        );

        // Replacing with nothing clears the catalog.
        db.replace_all_tilesets(&[]).unwrap();
        assert!(db.get_all_tilesets().unwrap().is_empty());
        db.close();
        cleanup(&path);
    }

    #[test]
    fn audit_report_and_complete_import() {
        let (mut db, path) = initialized("audit");
        assert!(!db.has_complete_import_for_current_schema().unwrap());
        let report = db.generate_audit_report().unwrap();
        assert_eq!(report, MaterialsDatabaseAuditReport::default());

        for brush_type in ["ground", "wall", "doodad", "carpet", "table"] {
            db.upsert_brush(&brush(&format!("{brush_type}-brush"), brush_type))
                .unwrap();
        }
        let ground_id = db
            .find_brush_by_name_and_type("ground-brush", "ground")
            .unwrap()
            .unwrap()
            .id;
        let border_set_id = db
            .upsert_border_set(&BorderSetRecord {
                xml_border_id: 1,
                border_scope: "global".into(),
                ..BorderSetRecord::default()
            })
            .unwrap();
        db.replace_ground_brush_borders(
            ground_id,
            &[GroundBrushBorderRecord {
                border_set_id,
                target_mode: "brush".into(),
                target_brush_name: "nowhere".into(),
                ..GroundBrushBorderRecord::default()
            }],
        )
        .unwrap();
        db.replace_brush_links(
            ground_id,
            &[
                BrushLinkRecord {
                    target_brush_name: "nowhere".into(),
                    relation_type: "friend".into(),
                    ..BrushLinkRecord::default()
                },
                BrushLinkRecord {
                    target_brush_name: "all".into(),
                    relation_type: "friend".into(),
                    sort_order: 1,
                    ..BrushLinkRecord::default()
                },
            ],
        )
        .unwrap();
        db.replace_all_tilesets(&[TilesetStorageRecord {
            name: "Terrain".into(),
            sections: vec![TilesetSectionRecord {
                section_type: "ground".into(),
                entries: vec![TilesetEntryRecord {
                    entry_kind: "brush".into(),
                    brush_name: "nowhere".into(),
                    ..TilesetEntryRecord::default()
                }],
                ..TilesetSectionRecord::default()
            }],
            ..TilesetStorageRecord::default()
        }])
        .unwrap();

        let report = db.generate_audit_report().unwrap();
        assert_eq!(report.brush_count, 5);
        assert_eq!(report.border_set_count, 1);
        assert_eq!(report.tileset_count, 1);
        assert_eq!(report.tileset_section_count, 1);
        assert_eq!(report.tileset_entry_count, 1);
        assert_eq!(report.unresolved_ground_targets, 1);
        // The "all" link does not count as unresolved.
        assert_eq!(report.unresolved_brush_links, 1);
        assert_eq!(report.unresolved_tileset_entries, 1);
        assert_eq!(report.brush_type_counts.len(), 5);
        assert!(db.has_complete_import_for_current_schema().unwrap());
        db.close();
        cleanup(&path);
    }

    #[test]
    fn nested_transactions_roll_back_to_savepoints() {
        let (mut db, path) = initialized("transactions");
        db.run_in_transaction(|db| {
            db.insert_brush(&brush("outer", "ground"))?;
            let inner = db.run_in_transaction(|db| {
                db.insert_brush(&brush("inner", "ground"))?;
                Err::<(), String>("boom".into())
            });
            assert_eq!(inner.unwrap_err(), "boom");
            db.insert_brush(&brush("after", "ground"))?;
            Ok(())
        })
        .unwrap();
        let names: Vec<_> = db
            .list_brushes_by_type("ground")
            .unwrap()
            .into_iter()
            .map(|b| b.name)
            .collect();
        assert_eq!(names, vec!["after", "outer"]);

        // An outer rollback discards everything, inner commits included.
        let result = db.run_in_transaction(|db| {
            db.insert_brush(&brush("discarded", "ground"))?;
            db.run_in_transaction(|db| {
                db.insert_brush(&brush("also-discarded", "ground"))?;
                Ok(())
            })?;
            Err::<(), String>("nope".into())
        });
        assert_eq!(result.unwrap_err(), "nope");
        assert_eq!(db.list_brushes_by_type("ground").unwrap().len(), 2);
        db.close();
        cleanup(&path);
    }

    #[test]
    fn read_only_open_rejects_writes_and_schema_init() {
        let (mut db, path) = initialized("read-only");
        db.upsert_brush(&brush("grass", "ground")).unwrap();
        db.close();

        db.open_read_only(&path).unwrap();
        assert!(db.is_read_only());
        assert_eq!(db.list_brushes_by_type("ground").unwrap().len(), 1);
        assert_eq!(
            db.initialize_schema().unwrap_err(),
            "SQLite schema initialization requires a read-write connection."
        );
        let error = db.upsert_brush(&brush("sand", "ground")).unwrap_err();
        assert!(
            error.starts_with("Failed to insert brush: "),
            "unexpected error: {error}"
        );
        assert_eq!(db.last_error(), error);
        assert_eq!(
            db.run_in_transaction(|_| Ok::<(), String>(())).unwrap_err(),
            "SQLite transaction requires a read-write connection."
        );

        // Reopening the same path read-write switches modes.
        db.open(&path).unwrap();
        assert!(!db.is_read_only());
        db.upsert_brush(&brush("sand", "ground")).unwrap();
        assert_eq!(db.list_brushes_by_type("ground").unwrap().len(), 2);
        db.close();
        cleanup(&path);
    }

    #[test]
    fn reopening_same_path_and_mode_is_noop() {
        let (mut db, path) = initialized("reopen");
        db.upsert_brush(&brush("grass", "ground")).unwrap();
        db.open(&path).unwrap();
        assert_eq!(db.list_brushes_by_type("ground").unwrap().len(), 1);
        db.open_read_only(&path).unwrap();
        db.open_read_only(&path).unwrap();
        assert!(db.is_read_only());
        assert_eq!(db.list_brushes_by_type("ground").unwrap().len(), 1);
        db.close();
        cleanup(&path);
    }

    #[test]
    fn newer_schema_version_is_rejected() {
        let (mut db, path) = initialized("newer");
        db.execute_sql("UPDATE schema_version SET version = 99;")
            .unwrap();
        let error = db.initialize_schema().unwrap_err();
        assert_eq!(
            error,
            "SQLite schema version 99 is newer than supported version 6."
        );
        assert_eq!(db.last_error(), error);
        // The failed initialisation rolled back; version is untouched.
        assert_eq!(db.current_schema_version().unwrap(), 99);
        assert!(!db.has_complete_import_for_current_schema().unwrap());
        db.close();
        cleanup(&path);
    }

    #[test]
    fn audit_quirks() {
        // sqlite3_column_* coercion on foreign-typed values.
        assert_eq!(sqlite_real_text(1.0), "1.0");
        assert_eq!(sqlite_real_text(1.9), "1.9");
        assert_eq!(sqlite_real_text(0.00001), "1.0e-05");
        assert_eq!(sqlite_real_text(0.0001), "0.0001");
        assert_eq!(sqlite_real_text(1e20), "1.0e+20");
        assert_eq!(sqlite_real_text(-0.0), "0.0");
        assert_eq!(sqlite_real_text(1234567890123456.0), "1.23456789012346e+15");
        let (mut db, path) = initialized("quirks");
        let id = db.insert_brush(&brush("coerce", "ground")).unwrap();
        db.execute_sql(&format!(
            "UPDATE brushes SET look_id = '12x', z_order = 3000000000, \
             thickness = 1.9, thickness_ceiling = 'abc', \
             source_file = x'61006263' WHERE id = {id};"
        ))
        .unwrap();
        let loaded = db.get_brush_by_id(id).unwrap();
        assert_eq!(loaded.look_id, 12);
        assert_eq!(loaded.z_order, -1294967296);
        assert_eq!(loaded.thickness, 1);
        assert_eq!(loaded.thickness_ceiling, 0);
        assert_eq!(loaded.source_file, "a");
        // Text binds truncate at the first NUL, lookups included.
        let nul_id = db.insert_brush(&brush("a\0b", "ground")).unwrap();
        assert_eq!(db.get_brush_by_id(nul_id).unwrap().name, "a");
        assert_eq!(
            db.find_brush_by_name_and_type("a\0zzz", "ground")
                .unwrap()
                .unwrap()
                .id,
            nul_id
        );
        // Up-front prepare: empty replace/get still fail on a missing
        // child table, and the replace rolls its DELETE back.
        db.replace_wall_parts(
            id,
            &[WallPartRecord {
                part_type: "horizontal".into(),
                ..WallPartRecord::default()
            }],
        )
        .unwrap();
        db.execute_sql("DROP TABLE wall_part_items;").unwrap();
        let error = db.replace_wall_parts(id, &[]).unwrap_err();
        assert!(
            error.starts_with("Failed to prepare SQLite statement: "),
            "{error}"
        );
        assert!(!error[38..].contains(": no such table"), "{error}");
        assert!(db.get_wall_parts(id).is_err());
        db.execute_sql(
            "CREATE TABLE wall_part_items (id INTEGER PRIMARY KEY AUTOINCREMENT, \
             wall_part_id INTEGER NOT NULL, item_id INTEGER NOT NULL DEFAULT 0, \
             chance INTEGER NOT NULL DEFAULT 0, sort_order INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
        assert_eq!(db.get_wall_parts(id).unwrap().len(), 1);
        db.execute_sql("DROP TABLE doodad_single_items;").unwrap();
        assert!(db.get_doodad_alternatives(id).is_err());
        assert!(db.replace_doodad_alternatives(id, &[]).is_err());
        // An operation error no database method set leaves last_error.
        let prior = db.get_brush_by_id(999999).unwrap_err();
        let error = db
            .run_in_transaction(|_| Err::<(), String>("boom".into()))
            .unwrap_err();
        assert_eq!(error, "boom");
        assert_eq!(db.last_error(), prior);
        db.close();
        cleanup(&path);

        // Open failures carry no rusqlite path suffix.
        let missing = temp_db_path("missing-ro");
        cleanup(&missing);
        let mut db = BrushDatabase::new();
        assert_eq!(
            db.open_read_only(&missing).unwrap_err(),
            "Failed to open SQLite database: unable to open database file"
        );
        // A parent that is a plain file is a directory-creation error.
        let file_parent = temp_db_path("file-parent");
        std::fs::write(&file_parent, b"x").unwrap();
        assert_eq!(
            db.initialize(file_parent.join("sub.db")).unwrap_err(),
            format!(
                "Failed to create SQLite directory: {}",
                file_parent.display()
            )
        );
        cleanup(&file_parent);

        // Reopening the same relative path reopens (the original
        // compares the stored absolute path with the raw argument),
        // clearing last_error; the absolute path is a no-op.
        let relative = PathBuf::from(format!(
            "rme-brush-db-relative-{}-{}.sqlite",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        cleanup(&relative);
        let mut db = BrushDatabase::new();
        db.initialize(&relative).unwrap();
        let absolute = db.database_path().to_path_buf();
        db.get_brush_by_id(999999).unwrap_err();
        db.open(&absolute).unwrap();
        assert!(!db.last_error().is_empty());
        db.open(&relative).unwrap();
        assert!(db.last_error().is_empty());
        assert!(db.is_open());
        db.close();
        cleanup(&relative);
    }
}
