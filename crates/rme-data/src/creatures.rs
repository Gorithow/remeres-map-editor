//! Creature type databases: `MonsterDatabase` / `NpcDatabase`
//! (`monsters.cpp`, `npcs.cpp`), the `Outfit` struct (`outfit.h`), the
//! text-scraping `LuaParser` (`lua_parser.h`) and datapack folder
//! discovery (`creature_directories.cpp`).
//!
//! A type is just a name plus an outfit; everything else about a
//! monster/NPC lives in the server datapack. Types are keyed by
//! lowercased name, as in the original `std::map<std::string, …>`.
//! Names a map references but no datapack defines become *missing*
//! types with look type 130 (`addMissingMonsterType`), so painting and
//! saving keep working; loading a datapack afterwards fills their
//! outfit in and clears the flag.
//!
//! Deviations from the original, all documented at the call site:
//! directory walks are sorted (wx `GetAllFiles` order is OS-dependent),
//! and file extensions match case-insensitively (the Windows build's
//! behaviour). A `monsters.xml` list entry's `file` subfolder is kept
//! (`animals/rat.xml` resolves below the list file); the original's
//! `wxFileName::SetFullName` discards the directory part and looks
//! for `rat.xml` beside the list, silently skipping most of a real
//! TFS datapack. The original's `GUI::unloadMapWindow` bug — saving the
//! monster database into `npcs.xml` — is not replicated; each database
//! serializes itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rme_core::{ConfigKey, Settings};

use crate::{parse_xml, Error, Result, XmlElement};

/// `Outfit` (`outfit.h`): how a creature type looks. `look_type` is an
/// outfit id, `look_item` an item id shown instead (lookTypeEx).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outfit {
    pub name: String,
    pub look_type: i32,
    pub look_item: i32,
    pub look_mount: i32,
    pub look_addon: i32,
    pub look_head: i32,
    pub look_body: i32,
    pub look_legs: i32,
    pub look_feet: i32,
}

impl Outfit {
    /// `Outfit::getColorHash`.
    pub fn color_hash(&self) -> u32 {
        ((self.look_head as u32) << 24)
            | ((self.look_body as u32) << 16)
            | ((self.look_legs as u32) << 8)
            | (self.look_feet as u32)
    }
}

/// Which database a type belongs to; the two differ in file formats
/// (NPC XML takes the type name from the file name and has no mount,
/// `.npc` files exist only for NPCs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatureKind {
    Monster,
    Npc,
}

impl CreatureKind {
    fn label(self) -> &'static str {
        match self {
            Self::Monster => "monster",
            Self::Npc => "npc",
        }
    }

    fn create_call(self) -> &'static str {
        match self {
            Self::Monster => "Game.createMonsterType",
            Self::Npc => "Game.createNpcType",
        }
    }

    fn internal_name_var(self) -> &'static str {
        match self {
            Self::Monster => "internalMonsterName",
            Self::Npc => "internalNpcName",
        }
    }
}

/// `MonsterType` / `NpcType`. `folder` is the top-level subfolder of
/// the datapack directory the type was loaded from (monsters only in
/// the original; kept for both, empty for NPCs), lowercased.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatureType {
    pub name: String,
    pub outfit: Outfit,
    pub missing: bool,
    pub standard: bool,
    pub in_other_tileset: bool,
    pub folder: String,
}

fn lower(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// pugixml `as_int`: `strtol` prefix semantics — leading ASCII
/// whitespace and sign, then digits; 0 when there are none. A
/// non-ASCII space is not skipped, so `"\u{a0}5"` reads as 0.
fn as_int(value: &str) -> i32 {
    let value = value.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    let (sign, digits) = match value.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1i64, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut number: i64 = 0;
    let mut any = false;
    for byte in digits.bytes() {
        if !byte.is_ascii_digit() {
            break;
        }
        any = true;
        number = number
            .saturating_mul(10)
            .saturating_add(i64::from(byte - b'0'));
    }
    if any {
        (sign * number).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    } else {
        0
    }
}

/// pugixml `attribute(name)` is exact-case, unlike the shared
/// `XmlElement::attr`; creature XML relies on that (`NAME=` does not
/// name a type, `TYPE=` does not set a look).
fn attr_exact<'a>(node: &'a XmlElement, name: &str) -> Option<&'a str> {
    node.attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The `<look …/>` children of a monster/NPC XML node. The child name
/// is compared lowercased (`<LOOK>` counts), its attributes are not.
/// Every `look` child is applied in order, later attributes winning.
fn parse_look(node: &XmlElement, kind: CreatureKind, outfit: &mut Outfit) {
    for look in node.children_named("look") {
        if let Some(value) = attr_exact(look, "type") {
            outfit.look_type = as_int(value);
        }
        if let Some(value) = attr_exact(look, "item")
            .or_else(|| attr_exact(look, "lookex"))
            .or_else(|| attr_exact(look, "typeex"))
        {
            outfit.look_item = as_int(value);
        }
        if kind == CreatureKind::Monster {
            if let Some(value) = attr_exact(look, "mount") {
                outfit.look_mount = as_int(value);
            }
        }
        if let Some(value) = attr_exact(look, "addon").or_else(|| attr_exact(look, "addons")) {
            outfit.look_addon = as_int(value);
        }
        if let Some(value) = attr_exact(look, "head") {
            outfit.look_head = as_int(value);
        }
        if let Some(value) = attr_exact(look, "body") {
            outfit.look_body = as_int(value);
        }
        if let Some(value) = attr_exact(look, "legs") {
            outfit.look_legs = as_int(value);
        }
        if let Some(value) = attr_exact(look, "feet") {
            outfit.look_feet = as_int(value);
        }
    }
}

/// `MonsterType::loadFromOTXML` / `NpcType::loadFromOTXML`. For NPCs
/// the type name is the file stem and the `name` attribute only sets
/// the outfit name — spawn files reference NPCs by file name.
fn load_type_from_otxml(
    kind: CreatureKind,
    filename: &Path,
    root: &XmlElement,
    warnings: &mut Vec<String>,
) -> Option<CreatureType> {
    // pugixml `doc.child("npc")` is exact-case: `<NPC>` is not an
    // NPC file to the original.
    if root.name != kind.label() {
        warnings.push(format!("This file is not a {} file", kind.label()));
        return None;
    }
    let Some(name_attribute) = attr_exact(root, "name") else {
        warnings.push(format!("Couldn't read name tag of {} node.", kind.label()));
        return None;
    };
    let mut creature = CreatureType::default();
    match kind {
        CreatureKind::Monster => {
            creature.name = name_attribute.to_owned();
            creature.outfit.name = creature.name.clone();
        }
        CreatureKind::Npc => {
            creature.name = filename
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            creature.outfit.name = name_attribute.to_owned();
        }
    }
    parse_look(root, kind, &mut creature.outfit);
    Some(creature)
}

// ---------------------------------------------------------------------------
// LuaParser (lua_parser.h): deliberately naive text scraping, ported as-is.

/// `LuaParser::parseCreateCall`: `Game.createMonsterType("Rat")`.
pub fn parse_create_call(content: &str, func_name: &str) -> Option<String> {
    let mut pos = content.find(func_name)? + func_name.len();
    let bytes = content.as_bytes();
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'(') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r') {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'"') {
        return None;
    }
    pos += 1;
    let start = pos;
    while pos < bytes.len() && bytes[pos] != b'"' {
        pos += 1;
    }
    if pos >= bytes.len() {
        return None;
    }
    Some(content[start..pos].to_owned())
}

/// `LuaParser::parseLocalString`: `local internalMonsterName = "Rat"`.
pub fn parse_local_string(content: &str, var_name: &str) -> Option<String> {
    let pattern = format!("local {var_name}");
    let mut pos = content.find(&pattern)? + pattern.len();
    let bytes = content.as_bytes();
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'=') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'"') {
        return None;
    }
    pos += 1;
    let start = pos;
    while pos < bytes.len() && bytes[pos] != b'"' {
        pos += 1;
    }
    if pos >= bytes.len() {
        return None;
    }
    Some(content[start..pos].to_owned())
}

/// `LuaParser::parseField`: first `key = <digits>` in the block, or
/// -1 when there is none. Like the original it does not check the
/// character before the key, only that the key is not immediately
/// followed by an identifier character (so `lookType` does not match
/// inside `lookTypeEx`, but does match inside `xlookType`). The digit
/// run accumulates in a wrapping `int`, so an overlong value can come
/// back negative and is then rejected by `parseOutfit`'s `>= 0` check.
fn parse_field(block: &str, key: &str) -> i32 {
    let bytes = block.as_bytes();
    let mut search_from = 0;
    while search_from < block.len() {
        let Some(pos) = block[search_from..].find(key).map(|at| at + search_from) else {
            return -1;
        };
        let after_key = pos + key.len();
        if after_key < bytes.len()
            && (bytes[after_key].is_ascii_alphanumeric() || bytes[after_key] == b'_')
        {
            search_from = after_key;
            continue;
        }
        let mut pos = after_key;
        while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
            pos += 1;
        }
        if bytes.get(pos) != Some(&b'=') {
            search_from = pos;
            continue;
        }
        pos += 1;
        while pos < bytes.len() && (bytes[pos] == b' ' || bytes[pos] == b'\t') {
            pos += 1;
        }
        let mut value: i32 = 0;
        let mut found = false;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            value = value
                .wrapping_mul(10)
                .wrapping_add(i32::from(bytes[pos] - b'0'));
            found = true;
            pos += 1;
        }
        if found {
            return value;
        }
        search_from = pos;
    }
    -1
}

/// `LuaParser::parseOutfit`: the first `.outfit = { … }` (or
/// `:outfit({ … })`) table. Returns false unless a base look
/// (`lookType` or `lookTypeEx`) was found; fields that are present are
/// applied either way, as in the original.
pub fn parse_lua_outfit(content: &str, outfit: &mut Outfit) -> bool {
    let Some(outfit_pos) = content.find(".outfit").or_else(|| content.find(":outfit(")) else {
        return false;
    };
    let Some(brace_start) = content[outfit_pos..].find('{').map(|at| outfit_pos + at) else {
        return false;
    };
    let bytes = content.as_bytes();
    let mut depth = 1i32;
    let mut brace_end = brace_start + 1;
    while brace_end < bytes.len() && depth > 0 {
        match bytes[brace_end] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        brace_end += 1;
    }
    if depth != 0 {
        return false;
    }
    let block = &content[brace_start..brace_end];
    let mut has_base_look = false;
    let value = parse_field(block, "lookType");
    if value >= 0 {
        outfit.look_type = value;
        has_base_look = true;
    }
    let value = parse_field(block, "lookTypeEx");
    if value >= 0 {
        outfit.look_item = value;
        has_base_look = true;
    }
    let value = parse_field(block, "lookHead");
    if value >= 0 {
        outfit.look_head = value;
    }
    let value = parse_field(block, "lookBody");
    if value >= 0 {
        outfit.look_body = value;
    }
    let value = parse_field(block, "lookLegs");
    if value >= 0 {
        outfit.look_legs = value;
    }
    let value = parse_field(block, "lookFeet");
    if value >= 0 {
        outfit.look_feet = value;
    }
    let value = parse_field(block, "lookAddons");
    if value >= 0 {
        outfit.look_addon = value;
    }
    let value = parse_field(block, "lookMount");
    if value >= 0 {
        outfit.look_mount = value;
    }
    has_base_look
}

/// The 7.x `.npc` file header (`parseNpcFile` in npcs.cpp):
/// `Name = "Adrenius"` and `Outfit = (9,0-0-0-0)`; `(0,3031)` is an
/// item look. Scanning stops once both are found.
fn parse_npc_file(content: &str) -> Option<(String, Outfit)> {
    let mut name = String::new();
    let mut outfit = Outfit::default();
    let mut has_outfit = false;
    for line in content.lines() {
        if !name.is_empty() && has_outfit {
            break;
        }
        let Some(equals) = line.find('=') else {
            continue;
        };
        let key = line[..equals].trim_matches(|c: char| c.is_ascii_whitespace());
        let value = &line[equals + 1..];
        match key {
            "Name" => {
                if let (Some(open), Some(close)) = (value.find('"'), value.rfind('"')) {
                    if close > open {
                        name = value[open + 1..close].to_owned();
                    }
                }
            }
            "Outfit" => {
                // sscanf(" ( %d , %d - %d - %d - %d - %d"): whitespace
                // in the format skips any amount, literals must match.
                let numbers = scan_npc_outfit(value);
                match numbers.len() {
                    2 => {
                        outfit.look_item = numbers[1];
                        has_outfit = true;
                    }
                    5.. => {
                        outfit.look_type = numbers[0];
                        outfit.look_head = numbers[1];
                        outfit.look_body = numbers[2];
                        outfit.look_legs = numbers[3];
                        outfit.look_feet = numbers[4];
                        outfit.look_addon = numbers.get(5).copied().unwrap_or(0);
                        has_outfit = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    (!name.is_empty() && has_outfit).then_some((name, outfit))
}

/// The integers `sscanf` would convert for the `.npc` outfit pattern;
/// conversion stops at the first literal that does not match.
fn scan_npc_outfit(value: &str) -> Vec<i32> {
    let bytes = value.as_bytes();
    let mut pos = 0;
    let mut numbers = Vec::new();
    let skip_space = |pos: &mut usize| {
        while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
    };
    let scan_int = |pos: &mut usize| -> Option<i32> {
        skip_space(pos);
        let start = *pos;
        if bytes.get(*pos) == Some(&b'-') || bytes.get(*pos) == Some(&b'+') {
            *pos += 1;
        }
        let digits_start = *pos;
        while *pos < bytes.len() && bytes[*pos].is_ascii_digit() {
            *pos += 1;
        }
        if *pos == digits_start {
            *pos = start;
            return None;
        }
        // sscanf %d on an overlong value wraps the 32-bit int, like
        // the Lua field parser.
        let negative = value[start..].starts_with('-');
        let mut number: i32 = 0;
        for byte in value[digits_start..*pos].bytes() {
            number = number.wrapping_mul(10).wrapping_add(i32::from(byte - b'0'));
        }
        Some(if negative {
            number.wrapping_neg()
        } else {
            number
        })
    };
    skip_space(&mut pos);
    if bytes.get(pos) != Some(&b'(') {
        return numbers;
    }
    pos += 1;
    let Some(first) = scan_int(&mut pos) else {
        return numbers;
    };
    numbers.push(first);
    skip_space(&mut pos);
    if bytes.get(pos) != Some(&b',') {
        return numbers;
    }
    pos += 1;
    let Some(second) = scan_int(&mut pos) else {
        return numbers;
    };
    numbers.push(second);
    for _ in 0..4 {
        skip_space(&mut pos);
        if bytes.get(pos) != Some(&b'-') {
            break;
        }
        pos += 1;
        let Some(number) = scan_int(&mut pos) else {
            break;
        };
        numbers.push(number);
    }
    numbers
}

// ---------------------------------------------------------------------------

/// All files under `directory` (recursively, hidden included) with the
/// given extension, sorted for determinism.
fn collect_files(directory: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![directory.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case(extension))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn read_text_lossy(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// `extractTopFolder`: first path component below `directory`,
/// lowercased (the original lowercases both paths first, with
/// wxString's Unicode-aware `Lower`, unlike the byte-wise
/// `as_lower_str` used for type-name keys).
fn extract_top_folder(file_path: &Path, directory: &Path) -> String {
    let Ok(relative) = file_path.strip_prefix(directory) else {
        return String::new();
    };
    relative
        .parent()
        .and_then(|parent| parent.components().next())
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Outcome of one `importXMLFromOT` call, for the caller's
/// `ListDialog("Monster loader errors", warnings)` (the original
/// shows that title for NPC imports too) and status reporting.
/// `added` types are the ones the original would also register a
/// brush for in the "Monsters"/"NPCs" tileset; `replaced` types
/// (including missing placeholders and repeats within one list
/// file) only overwrite the existing type, as in the original.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatureImportReport {
    pub added: Vec<String>,
    pub replaced: Vec<String>,
    pub warnings: Vec<String>,
}

/// One creature database (`MonsterDatabase` or `NpcDatabase`).
#[derive(Debug, Clone)]
pub struct CreatureDatabase {
    pub kind: CreatureKind,
    types: BTreeMap<String, CreatureType>,
    pub warnings: Vec<String>,
}

impl CreatureDatabase {
    pub fn new(kind: CreatureKind) -> Self {
        Self {
            kind,
            types: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    pub fn clear(&mut self) {
        self.types.clear();
    }

    /// `operator[]`: case-insensitive, `None` for unknown (and, for
    /// monsters, empty) names.
    pub fn get(&self, name: &str) -> Option<&CreatureType> {
        if name.is_empty() && self.kind == CreatureKind::Monster {
            return None;
        }
        self.types.get(&lower(name))
    }

    /// Mutable `operator[]`, for the palette bookkeeping the
    /// original does on the type (`in_other_tileset`, folder).
    pub fn get_mut(&mut self, name: &str) -> Option<&mut CreatureType> {
        if name.is_empty() && self.kind == CreatureKind::Monster {
            return None;
        }
        self.types.get_mut(&lower(name))
    }

    pub fn iter(&self) -> impl Iterator<Item = &CreatureType> {
        self.types.values()
    }

    /// `addMissingMonsterType` / `addMissingNpcType`. The original
    /// asserts the name is new; here an existing type is returned
    /// unchanged instead.
    pub fn add_missing(&mut self, name: &str) -> &CreatureType {
        self.types
            .entry(lower(name))
            .or_insert_with(|| CreatureType {
                name: name.to_owned(),
                outfit: Outfit {
                    look_type: 130,
                    ..Outfit::default()
                },
                missing: true,
                ..CreatureType::default()
            })
    }

    /// `addMonsterType` / `addNpcType` (same existing-name note).
    pub fn add_type(&mut self, name: &str, outfit: Outfit) -> &CreatureType {
        self.types
            .entry(lower(name))
            .or_insert_with(|| CreatureType {
                name: name.to_owned(),
                outfit,
                ..CreatureType::default()
            })
    }

    pub fn has_missing(&self) -> bool {
        self.types.values().any(|creature| creature.missing)
    }

    pub fn missing_names(&self) -> Vec<String> {
        self.types
            .values()
            .filter(|creature| creature.missing)
            .map(|creature| creature.name.clone())
            .collect()
    }

    /// Merge a type loaded from a datapack directory: a missing type
    /// gets the loaded outfit and stops being missing, a known type
    /// only gains a folder it did not have. This is the shared tail of
    /// `loadFromLuaDir`/`loadFromXmlDir`/`addLoadedNpc`.
    fn merge_loaded(&mut self, loaded: CreatureType) {
        match self.types.get_mut(&lower(&loaded.name)) {
            None => {
                self.types.insert(lower(&loaded.name), loaded);
            }
            Some(existing) => {
                if existing.folder.is_empty() {
                    existing.folder = loaded.folder;
                }
                if existing.missing {
                    existing.outfit = loaded.outfit;
                    existing.missing = false;
                }
            }
        }
    }

    /// `importXMLFromOT`: for monsters either a `monsters.xml` list
    /// (each `file` attribute resolved next to it) or a single monster
    /// file; for NPCs a single NPC file. An already-known type is
    /// replaced wholesale, as in the original.
    pub fn import_xml_from_ot(&mut self, filename: &Path) -> Result<()> {
        self.import_xml_from_ot_report(filename).map(|_| ())
    }

    /// `import_xml_from_ot` plus the per-file report the menu
    /// handlers need (the original's `error`/`warnings` out-params
    /// and which types were new). Warnings also accumulate in
    /// `self.warnings`, as before.
    pub fn import_xml_from_ot_report(&mut self, filename: &Path) -> Result<CreatureImportReport> {
        let open_error = || {
            Error::Message(format!(
                "Couldn't open file \"{}\", invalid format?",
                filename
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ))
        };
        let bytes = std::fs::read(filename).map_err(|_| open_error())?;
        let root = parse_xml(&bytes).map_err(|_| open_error())?;
        let mut report = CreatureImportReport::default();
        match self.kind {
            CreatureKind::Monster if root.name == "monsters" => {
                let dir = filename.parent().unwrap_or_else(|| Path::new("."));
                for monster_node in root.children_named("monster") {
                    let Some(file) = attr_exact(monster_node, "file") else {
                        continue;
                    };
                    let monster_file = dir.join(file);
                    let Ok(monster_bytes) = std::fs::read(&monster_file) else {
                        continue;
                    };
                    let Ok(monster_root) = parse_xml(&monster_bytes) else {
                        continue;
                    };
                    if let Some(loaded) = load_type_from_otxml(
                        self.kind,
                        &monster_file,
                        &monster_root,
                        &mut report.warnings,
                    ) {
                        self.insert_imported(loaded, &mut report);
                    }
                }
            }
            _ if root.name == self.kind.label() => {
                if let Some(loaded) =
                    load_type_from_otxml(self.kind, filename, &root, &mut report.warnings)
                {
                    self.insert_imported(loaded, &mut report);
                }
            }
            _ => {
                self.warnings.extend(report.warnings);
                return Err(Error::Message(format!(
                    "This is not valid OT {} data file.",
                    self.kind.label()
                )));
            }
        }
        self.warnings.extend(report.warnings.iter().cloned());
        Ok(report)
    }

    fn insert_imported(&mut self, loaded: CreatureType, report: &mut CreatureImportReport) {
        // `operator[]` returns null for an empty monster name even
        // when such a type is already in the map, so importing one
        // always takes the "new type" branch (brush + tileset
        // registration included) and overwrites the map entry.
        let known = !loaded.name.is_empty() && self.types.contains_key(&lower(&loaded.name));
        if known {
            report.replaced.push(loaded.name.clone());
        } else {
            report.added.push(loaded.name.clone());
        }
        self.types.insert(lower(&loaded.name), loaded);
    }

    /// `loadFromLuaDir`: Canary-style Lua definitions. An empty
    /// directory path is a no-op; a nonexistent one is an error.
    pub fn load_from_lua_dir(&mut self, directory: &Path) -> Result<()> {
        if directory.as_os_str().is_empty() {
            return Ok(());
        }
        if !directory.is_dir() {
            return Err(Error::Message(format!(
                "{}s Lua directory does not exist: {}",
                match self.kind {
                    CreatureKind::Monster => "Monster",
                    CreatureKind::Npc => "NPC",
                },
                directory.display()
            )));
        }
        for file_path in collect_files(directory, "lua") {
            let Some(content) = read_text_lossy(&file_path).filter(|c| !c.is_empty()) else {
                self.warnings
                    .push(format!("Could not open: {}", file_path.display()));
                continue;
            };
            let Some(name) = parse_create_call(&content, self.kind.create_call())
                .filter(|name| !name.is_empty())
                .or_else(|| {
                    parse_local_string(&content, self.kind.internal_name_var())
                        .filter(|name| !name.is_empty())
                })
            else {
                continue;
            };
            if let Some(existing) = self.types.get_mut(&lower(&name)) {
                if self.kind == CreatureKind::Monster && existing.folder.is_empty() {
                    existing.folder = extract_top_folder(&file_path, directory);
                }
                if existing.missing {
                    // Monsters parse into a fresh outfit named after the
                    // type and only adopt it on success; NPCs parse
                    // over the existing outfit in place, so fields from
                    // a base-less table stick even though the type
                    // stays missing.
                    match self.kind {
                        CreatureKind::Monster => {
                            let mut outfit = Outfit {
                                name: existing.name.clone(),
                                ..Outfit::default()
                            };
                            if parse_lua_outfit(&content, &mut outfit) {
                                existing.outfit = outfit;
                                existing.missing = false;
                            }
                        }
                        CreatureKind::Npc => {
                            if parse_lua_outfit(&content, &mut existing.outfit) {
                                existing.missing = false;
                            }
                        }
                    }
                }
                continue;
            }
            let mut creature = CreatureType {
                name: name.clone(),
                outfit: Outfit {
                    name,
                    ..Outfit::default()
                },
                ..CreatureType::default()
            };
            if self.kind == CreatureKind::Monster {
                creature.folder = extract_top_folder(&file_path, directory);
            }
            if parse_lua_outfit(&content, &mut creature.outfit) {
                self.types.insert(lower(&creature.name), creature);
            }
        }
        Ok(())
    }

    /// `loadFromXmlDir`: TFS-style one-XML-per-creature directories.
    /// Files whose root is not a creature node are skipped silently
    /// (that includes the `monsters.xml` index).
    pub fn load_from_xml_dir(&mut self, directory: &Path) {
        for file_path in collect_files(directory, "xml") {
            let Ok(bytes) = std::fs::read(&file_path) else {
                continue;
            };
            let Ok(root) = parse_xml(&bytes) else {
                continue;
            };
            if root.name != self.kind.label() {
                continue;
            }
            let mut warnings = Vec::new();
            if let Some(mut loaded) =
                load_type_from_otxml(self.kind, &file_path, &root, &mut warnings)
            {
                loaded.standard = false;
                if self.kind == CreatureKind::Monster {
                    loaded.folder = extract_top_folder(&file_path, directory);
                }
                self.merge_loaded(loaded);
            }
            self.warnings.extend(warnings);
        }
    }

    /// `loadFromNpcFiles`: 7.x `.npc` definitions (NPC database only;
    /// a no-op for monsters, which have no such loader).
    pub fn load_from_npc_files(&mut self, directory: &Path) {
        if self.kind != CreatureKind::Npc {
            return;
        }
        for file_path in collect_files(directory, "npc") {
            let content = read_text_lossy(&file_path).unwrap_or_default();
            match parse_npc_file(&content) {
                Some((name, mut outfit)) => {
                    outfit.name = name.clone();
                    self.merge_loaded(CreatureType {
                        name,
                        outfit,
                        ..CreatureType::default()
                    });
                }
                None => self
                    .warnings
                    .push(format!("Could not read npc: {}", file_path.display())),
            }
        }
    }

    /// `loadFromDirectory`: whichever format the server version keeps
    /// its creatures in — all loaders run, first definition wins
    /// (except missing types, which any loader can fill in).
    pub fn load_from_directory(&mut self, directory: &Path) -> Result<()> {
        self.load_from_lua_dir(directory)?;
        self.load_from_xml_dir(directory);
        self.load_from_npc_files(directory);
        Ok(())
    }

    /// `saveToXML`: the editor's own `monsters.xml`/`npcs.xml` cache
    /// of non-standard types, in pugixml's tab-indented format. Note
    /// the original does not write `lookmount`.
    pub fn save_to_xml(&self) -> String {
        let root_name = match self.kind {
            CreatureKind::Monster => "monsters",
            CreatureKind::Npc => "npcs",
        };
        let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        if !self.types.values().any(|creature| !creature.standard) {
            // pugixml writes a childless root self-closing.
            xml.push_str(&format!("<{root_name} />\n"));
            return xml;
        }
        xml.push_str(&format!("<{root_name}>\n"));
        for creature in self.types.values() {
            if creature.standard {
                continue;
            }
            let outfit = &creature.outfit;
            xml.push_str(&format!(
                "\t<{} name=\"{}\" type=\"{}\" looktype=\"{}\" lookitem=\"{}\" \
                 lookaddon=\"{}\" lookhead=\"{}\" lookbody=\"{}\" looklegs=\"{}\" \
                 lookfeet=\"{}\" />\n",
                self.kind.label(),
                escape_attr(&creature.name),
                self.kind.label(),
                outfit.look_type,
                outfit.look_item,
                outfit.look_addon,
                outfit.look_head,
                outfit.look_body,
                outfit.look_legs,
                outfit.look_feet,
            ));
        }
        xml.push_str(&format!("</{root_name}>\n"));
        xml
    }
}

/// pugixml attribute escaping on save: `&<>"` as entities and
/// tab/newline/carriage-return as character references (a literal
/// one would be normalised to a space when re-parsed).
fn escape_attr(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\t' => escaped.push_str("&#x9;"),
            '\n' => escaped.push_str("&#xA;"),
            '\r' => escaped.push_str("&#xD;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

// ---------------------------------------------------------------------------
// creature_directories.cpp

/// `CreatureDirectories`: the datapack folders a map belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatureDirectories {
    pub monsters: Option<PathBuf>,
    pub npcs: Option<PathBuf>,
}

fn folder_has_file(folder: &Path, extensions: &[&str]) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry.path().is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|ext| extensions.iter().any(|want| ext.eq_ignore_ascii_case(want)))
    })
}

fn find_creature_folder(parent: &Path, relative: &str, extensions: &[&str]) -> Option<PathBuf> {
    let folder = parent.join(relative);
    (folder.is_dir() && folder_has_file(&folder, extensions)).then_some(folder)
}

/// `searchDatapack`: Canary keeps Lua in `monster`/`npc`, TFS forks
/// keep XML there, 7.x servers keep `.npc` files; folder names vary.
fn search_datapack(datapack: &Path, found: &mut CreatureDirectories) {
    for name in ["monster", "monsters", "scripts/monsters"] {
        if found.monsters.is_none() {
            found.monsters = find_creature_folder(datapack, name, &["lua", "xml"]);
        }
    }
    for name in ["npc", "npcs"] {
        if found.npcs.is_none() {
            found.npcs = find_creature_folder(datapack, name, &["lua", "xml", "npc"]);
        }
    }
}

/// `readActiveDatapack`: `dataPackDirectory = "data-canary"` in the
/// server's `config.lua`.
fn read_active_datapack(server_folder: &Path) -> Option<String> {
    let content = read_text_lossy(&server_folder.join("config.lua"))?;
    for line in content.lines() {
        let start = line.len() - line.trim_start_matches([' ', '\t']).len();
        if !line[start..].starts_with("dataPackDirectory") {
            continue;
        }
        let open = line[start..].find('"').map(|at| start + at)?;
        let close = line[open + 1..].find('"').map(|at| open + 1 + at)?;
        return Some(line[open + 1..close].to_owned());
    }
    None
}

fn search_server_folder(server_folder: &Path, found: &mut CreatureDirectories) {
    // The active datapack comes first; a server folder can hold several.
    if let Some(active) = read_active_datapack(server_folder) {
        search_datapack(&server_folder.join(active), found);
    }
    search_datapack(&server_folder.join("data"), found);
    if let Ok(entries) = std::fs::read_dir(server_folder) {
        let mut data_dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_dir()
                    && path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with("data-"))
            })
            .collect();
        data_dirs.sort();
        for dir in data_dirs {
            search_datapack(&dir, found);
        }
    }
}

/// `findCreatureDirectories`: walk up to 8 parent folders from the map
/// (a map can be deep inside its datapack, like
/// `world/quest/<quest>/<map>.otbm`).
pub fn find_creature_directories(map_file: &Path) -> CreatureDirectories {
    let mut found = CreatureDirectories::default();
    let Some(mut folder) = map_file.parent().map(|parent| {
        if parent.is_absolute() {
            parent.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(parent))
                .unwrap_or_else(|_| parent.to_path_buf())
        }
    }) else {
        return found;
    };
    for _ in 0..=8 {
        search_datapack(&folder, &mut found);
        search_server_folder(&folder, &mut found);
        if (found.monsters.is_some() && found.npcs.is_some()) || !folder.pop() {
            break;
        }
    }
    found
}

/// `adoptDirectory`: store a found folder in its setting only
/// while that setting does not point to a valid folder yet (empty
/// or no longer an existing directory — a plain file counts as
/// invalid, as `wxDir::Exists` is false for it).
fn adopt_directory(settings: &mut Settings, key: ConfigKey, directory: Option<&Path>) -> bool {
    let Some(directory) = directory.filter(|dir| !dir.as_os_str().is_empty()) else {
        return false;
    };
    let current = settings.get_string(key);
    if current.is_empty() || !Path::new(current).is_dir() {
        settings.set_string(key, directory.display().to_string());
        true
    } else {
        false
    }
}

/// `adoptCreatureDirectories`: the datapack folders found near a
/// map become the configured Lua directories wherever those are
/// unset or stale; a still-valid configured folder (possibly
/// another datapack's) is kept. Returns whether any setting
/// changed, so the caller can persist.
pub fn adopt_creature_directories(
    settings: &mut Settings,
    directories: &CreatureDirectories,
) -> bool {
    let monsters = adopt_directory(
        settings,
        ConfigKey::MonstersLuaDirectory,
        directories.monsters.as_deref(),
    );
    let npcs = adopt_directory(
        settings,
        ConfigKey::NpcsLuaDirectory,
        directories.npcs.as_deref(),
    );
    monsters || npcs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rme-creatures-{}-{tag}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lua_parser_scrapes_name_and_outfit() {
        let content = r#"
            local internalMonsterName = "Cave Rat"
            local monsterType = Game.createMonsterType(internalMonsterName)
            monsterType.outfit = {
                lookType = 21,
                lookTypeEx = 0,
                lookHead = 10, lookBody = 20, lookLegs = 30, lookFeet = 40,
                lookAddons = 3, lookMount = 5,
            }
        "#;
        assert_eq!(
            parse_local_string(content, "internalMonsterName").as_deref(),
            Some("Cave Rat")
        );
        // The create call takes a variable here, so it yields nothing.
        assert_eq!(parse_create_call(content, "Game.createMonsterType"), None);
        assert_eq!(
            parse_create_call(
                "Game.createMonsterType( \"Rat\" )",
                "Game.createMonsterType"
            )
            .as_deref(),
            Some("Rat")
        );
        let mut outfit = Outfit::default();
        assert!(parse_lua_outfit(content, &mut outfit));
        assert_eq!(
            outfit,
            Outfit {
                look_type: 21,
                look_item: 0,
                look_mount: 5,
                look_addon: 3,
                look_head: 10,
                look_body: 20,
                look_legs: 30,
                look_feet: 40,
                ..Outfit::default()
            }
        );
        assert_eq!(outfit.color_hash(), 0x0a14_1e28);
        // No base look -> false, and lookType must not match lookTypeEx.
        let mut outfit = Outfit::default();
        assert!(!parse_lua_outfit(
            "x.outfit = { lookHead = 1 }",
            &mut outfit
        ));
        assert_eq!(outfit.look_head, 1);
        let mut outfit = Outfit::default();
        assert!(parse_lua_outfit(
            "npcType:outfit({ lookTypeEx = 3031 })",
            &mut outfit
        ));
        assert_eq!((outfit.look_type, outfit.look_item), (0, 3031));

        // Quirks: only spaces/tabs may precede the create call's `(`,
        // an empty name comes back as Some("") for the caller to
        // reject, and `.outfit` is searched before `:outfit(` wherever
        // each appears.
        assert_eq!(
            parse_create_call(
                "Game.createMonsterType\n(\"Rat\")",
                "Game.createMonsterType"
            ),
            None
        );
        assert_eq!(
            parse_create_call("Game.createMonsterType(\"\")", "Game.createMonsterType").as_deref(),
            Some("")
        );
        let mut outfit = Outfit::default();
        assert!(parse_lua_outfit(
            "a:outfit({ lookType = 1 }) b.outfit = { lookType = 2 }",
            &mut outfit
        ));
        assert_eq!(outfit.look_type, 2);
        // No check on the character before the key, and a key without
        // `=` is skipped for the next occurrence.
        let mut outfit = Outfit::default();
        assert!(parse_lua_outfit(
            "x.outfit = { lookType, xlookType = 7 }",
            &mut outfit
        ));
        assert_eq!(outfit.look_type, 7);
        // The digit run wraps a 32-bit int: 3000000000 comes back
        // negative and is rejected, 9999999999 wraps positive.
        let mut outfit = Outfit::default();
        assert!(!parse_lua_outfit(
            "x.outfit = { lookType = 3000000000, lookHead = 9999999999 }",
            &mut outfit
        ));
        assert_eq!(outfit.look_type, 0);
        assert_eq!(outfit.look_head, 1_410_065_407);
    }

    #[test]
    fn loads_lua_xml_and_npc_directories_and_fills_missing() {
        let dir = temp_dir("dirs");
        let monsters = dir.join("monster");
        std::fs::create_dir_all(monsters.join("animals")).unwrap();
        std::fs::write(
            monsters.join("animals/rat.lua"),
            "Game.createMonsterType(\"Rat\")\n\
             local m = {}\nm.outfit = { lookType = 21, lookHead = 1 }\n",
        )
        .unwrap();
        // No outfit table: skipped, like the original.
        std::fs::write(
            monsters.join("broken.lua"),
            "Game.createMonsterType(\"Broken\")\n",
        )
        .unwrap();
        std::fs::write(
            monsters.join("animals/dragon.xml"),
            "<monster name=\"Dragon\"><look type=\"34\" head=\"2\" mount=\"7\"/></monster>",
        )
        .unwrap();
        std::fs::write(
            monsters.join("monsters.xml"),
            "<monsters><monster name=\"Rat\" file=\"animals/rat.xml\"/></monsters>",
        )
        .unwrap();

        let mut database = CreatureDatabase::new(CreatureKind::Monster);
        database.add_missing("dragon");
        assert!(database.has_missing());
        assert_eq!(database.get("DRAGON").unwrap().outfit.look_type, 130);
        database.load_from_directory(&monsters).unwrap();
        assert_eq!(database.len(), 2);
        let rat = database.get("rat").unwrap();
        assert_eq!(rat.outfit.look_type, 21);
        assert_eq!(rat.folder, "animals");
        let dragon = database.get("Dragon").unwrap();
        assert!(!dragon.missing);
        assert_eq!((dragon.outfit.look_type, dragon.outfit.look_mount), (34, 7));
        assert_eq!(dragon.folder, "animals");
        assert!(!database.has_missing());

        let npcs = dir.join("npc");
        std::fs::create_dir_all(&npcs).unwrap();
        std::fs::write(
            npcs.join("cipfried.xml"),
            "<npc name=\"Cipfried the NPC\"><look type=\"130\" addon=\"1\"/></npc>",
        )
        .unwrap();
        std::fs::write(
            npcs.join("adrenius.npc"),
            "Name = \"Adrenius\"\nOutfit = (9,10-20-30-40-2)\n",
        )
        .unwrap();
        std::fs::write(
            npcs.join("sign.npc"),
            "Name = \"Sign\"\nOutfit = (0,3031)\n",
        )
        .unwrap();
        std::fs::write(npcs.join("junk.npc"), "nothing here\n").unwrap();

        let mut database = CreatureDatabase::new(CreatureKind::Npc);
        database.load_from_directory(&npcs).unwrap();
        assert_eq!(database.len(), 3);
        // NPC type name comes from the file stem, outfit name from XML.
        let cipfried = database.get("cipfried").unwrap();
        assert_eq!(cipfried.outfit.name, "Cipfried the NPC");
        assert_eq!(
            (cipfried.outfit.look_type, cipfried.outfit.look_addon),
            (130, 1)
        );
        let adrenius = database.get("Adrenius").unwrap();
        assert_eq!(
            (
                adrenius.outfit.look_type,
                adrenius.outfit.look_head,
                adrenius.outfit.look_addon
            ),
            (9, 10, 2)
        );
        assert_eq!(database.get("Sign").unwrap().outfit.look_item, 3031);
        assert_eq!(database.warnings.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn import_ot_list_and_save_xml() {
        let dir = temp_dir("import");
        std::fs::create_dir_all(dir.join("animals")).unwrap();
        std::fs::write(
            dir.join("animals/rat.xml"),
            "<monster name=\"Rat &amp; Co\"><look item=\"3031\"/></monster>",
        )
        .unwrap();
        std::fs::write(
            dir.join("monsters.xml"),
            "<monsters><monster name=\"Rat\" file=\"animals/rat.xml\"/>\
             <monster name=\"Ghost\" file=\"missing.xml\"/></monsters>",
        )
        .unwrap();
        let mut database = CreatureDatabase::new(CreatureKind::Monster);
        database.add_missing("Rat & Co");
        database
            .import_xml_from_ot(&dir.join("monsters.xml"))
            .unwrap();
        assert_eq!(database.len(), 1);
        let rat = database.get("rat & co").unwrap();
        assert!(!rat.missing);
        assert_eq!(rat.outfit.look_item, 3031);

        database.add_type(
            "Standard",
            Outfit {
                look_type: 1,
                ..Outfit::default()
            },
        );
        database.types.get_mut("standard").unwrap().standard = true;
        let xml = database.save_to_xml();
        assert!(
            xml.contains("name=\"Rat &amp; Co\" type=\"monster\" looktype=\"0\" lookitem=\"3031\"")
        );
        assert!(!xml.contains("Standard"));
        // Single-file import and the invalid-file error.
        database
            .import_xml_from_ot(&dir.join("animals/rat.xml"))
            .unwrap();
        assert!(database.import_xml_from_ot(&dir.join("nope.xml")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn import_report_tracks_added_replaced_and_warnings() {
        let dir = temp_dir("import-report");
        std::fs::write(
            dir.join("rat.xml"),
            "<monster name=\"Rat\"><look type=\"21\"/></monster>",
        )
        .unwrap();
        std::fs::write(
            dir.join("monsters.xml"),
            "<monsters><monster file=\"rat.xml\"/><monster file=\"rat.xml\"/>\
             <monster/><other file=\"rat.xml\"/></monsters>",
        )
        .unwrap();
        let mut database = CreatureDatabase::new(CreatureKind::Monster);
        database.add_missing("Ghost");
        let report = database
            .import_xml_from_ot_report(&dir.join("monsters.xml"))
            .unwrap();
        // First sighting is new (the original registers a brush),
        // the repeat within the same list only replaces it.
        assert_eq!(report.added, ["Rat"]);
        assert_eq!(report.replaced, ["Rat"]);
        assert!(report.warnings.is_empty());
        // A missing placeholder counts as replaced, not added.
        std::fs::write(
            dir.join("ghost.xml"),
            "<monster name=\"Ghost\"><look type=\"48\"/></monster>",
        )
        .unwrap();
        let report = database
            .import_xml_from_ot_report(&dir.join("ghost.xml"))
            .unwrap();
        assert!(report.added.is_empty());
        assert_eq!(report.replaced, ["Ghost"]);
        assert!(!database.get("ghost").unwrap().missing);
        // Nameless single file: ok, no type, one warning, also
        // accumulated on the database.
        std::fs::write(dir.join("nameless.xml"), "<monster/>").unwrap();
        let report = database
            .import_xml_from_ot_report(&dir.join("nameless.xml"))
            .unwrap();
        assert!(report.added.is_empty() && report.replaced.is_empty());
        assert_eq!(report.warnings, ["Couldn't read name tag of monster node."]);
        assert_eq!(database.warnings, report.warnings);
        // Wrong root and unreadable file keep the original errors.
        std::fs::write(dir.join("npc.xml"), "<npc name=\"Cip\"/>").unwrap();
        assert_eq!(
            database
                .import_xml_from_ot_report(&dir.join("npc.xml"))
                .unwrap_err()
                .to_string(),
            "This is not valid OT monster data file."
        );
        assert_eq!(
            database
                .import_xml_from_ot_report(&dir.join("nope.xml"))
                .unwrap_err()
                .to_string(),
            "Couldn't open file \"nope.xml\", invalid format?"
        );
        // NPCs: single file only, type name from the file stem; a
        // monsters-style list is invalid OT npc data.
        let mut npcs = CreatureDatabase::new(CreatureKind::Npc);
        let report = npcs
            .import_xml_from_ot_report(&dir.join("npc.xml"))
            .unwrap();
        assert_eq!(report.added, ["npc"]);
        assert_eq!(npcs.get("npc").unwrap().outfit.name, "Cip");
        assert_eq!(
            npcs.import_xml_from_ot_report(&dir.join("monsters.xml"))
                .unwrap_err()
                .to_string(),
            "This is not valid OT npc data file."
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finds_datapack_directories_from_map_path() {
        let dir = temp_dir("datapack");
        let world = dir.join("data-canary/world/quest");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::create_dir_all(dir.join("data-canary/monster")).unwrap();
        std::fs::write(dir.join("data-canary/monster/rat.lua"), "-- rat").unwrap();
        std::fs::create_dir_all(dir.join("data/npc")).unwrap();
        std::fs::write(dir.join("data/npc/cipfried.xml"), "<npc/>").unwrap();
        std::fs::write(
            dir.join("config.lua"),
            "dataPackDirectory = \"data-canary\"\n",
        )
        .unwrap();
        let found = find_creature_directories(&world.join("map.otbm"));
        assert_eq!(found.monsters, Some(dir.join("data-canary/monster")));
        assert_eq!(found.npcs, Some(dir.join("data/npc")));
        // A folder with the right name but no creature files is not it.
        let empty = temp_dir("empty");
        std::fs::create_dir_all(empty.join("monster")).unwrap();
        let found = find_creature_directories(&empty.join("map.otbm"));
        assert_eq!(found.monsters, None);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&empty).unwrap();
    }

    #[test]
    fn adopts_found_directories_into_unset_or_stale_settings() {
        let dir = temp_dir("adopt");
        let monsters = dir.join("monster");
        let npcs = dir.join("npc");
        let other = dir.join("other-monsters");
        for folder in [&monsters, &npcs, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let found = CreatureDirectories {
            monsters: Some(monsters.clone()),
            npcs: Some(npcs.clone()),
        };
        // Unset settings adopt both folders.
        let mut settings = Settings::default();
        assert!(adopt_creature_directories(&mut settings, &found));
        assert_eq!(
            settings.get_string(ConfigKey::MonstersLuaDirectory),
            monsters.display().to_string()
        );
        assert_eq!(
            settings.get_string(ConfigKey::NpcsLuaDirectory),
            npcs.display().to_string()
        );
        // A still-valid configured folder is kept, and nothing
        // changes on a second adoption of the same folders.
        settings.set_string(ConfigKey::MonstersLuaDirectory, other.display().to_string());
        assert!(!adopt_creature_directories(&mut settings, &found));
        assert_eq!(
            settings.get_string(ConfigKey::MonstersLuaDirectory),
            other.display().to_string()
        );
        // A stale (missing) folder and a plain file are replaced;
        // finding nothing leaves the settings alone.
        settings.set_string(
            ConfigKey::MonstersLuaDirectory,
            dir.join("gone").display().to_string(),
        );
        let file = dir.join("not-a-dir");
        std::fs::write(&file, "x").unwrap();
        settings.set_string(ConfigKey::NpcsLuaDirectory, file.display().to_string());
        assert!(adopt_creature_directories(&mut settings, &found));
        assert_eq!(
            settings.get_string(ConfigKey::MonstersLuaDirectory),
            monsters.display().to_string()
        );
        assert_eq!(
            settings.get_string(ConfigKey::NpcsLuaDirectory),
            npcs.display().to_string()
        );
        assert!(!adopt_creature_directories(
            &mut settings,
            &CreatureDirectories::default()
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn npc_database_exact_case_partial_lua_and_npc_file_quirks() {
        let dir = temp_dir("npc-quirks");
        // pugixml child/attribute lookup is exact-case; only the
        // `look` child name is lowercased before comparing.
        std::fs::write(dir.join("upper.xml"), "<NPC name=\"Upper\"/>").unwrap();
        std::fs::write(dir.join("attr.xml"), "<npc NAME=\"Attr\"/>").unwrap();
        std::fs::write(
            dir.join("cip.xml"),
            "<npc name=\"Cip\"><LOOK TYPE=\"5\" type=\"7\" head=\"1\"/></npc>",
        )
        .unwrap();
        let mut npcs = CreatureDatabase::new(CreatureKind::Npc);
        assert_eq!(
            npcs.import_xml_from_ot_report(&dir.join("upper.xml"))
                .unwrap_err()
                .to_string(),
            "This is not valid OT npc data file."
        );
        let report = npcs
            .import_xml_from_ot_report(&dir.join("attr.xml"))
            .unwrap();
        assert!(report.added.is_empty());
        assert_eq!(report.warnings, ["Couldn't read name tag of npc node."]);
        npcs.import_xml_from_ot(&dir.join("cip.xml")).unwrap();
        let cip = npcs.get("cip").unwrap();
        assert_eq!((cip.outfit.look_type, cip.outfit.look_head), (7, 1));
        // The XML directory loader skips the uppercase root silently.
        let mut from_dir = CreatureDatabase::new(CreatureKind::Npc);
        from_dir.load_from_xml_dir(&dir);
        assert_eq!(from_dir.len(), 1);
        assert!(from_dir.get("cip").is_some());

        // A base-less Lua outfit still mutates a missing NPC type
        // (parsed in place) but not a missing monster (fresh outfit).
        let lua = dir.join("lua");
        std::fs::create_dir_all(&lua).unwrap();
        std::fs::write(
            lua.join("ghost.lua"),
            "Game.createNpcType(\"Ghost\")\nx.outfit = { lookHead = 5 }\n",
        )
        .unwrap();
        let mut npcs = CreatureDatabase::new(CreatureKind::Npc);
        npcs.add_missing("Ghost");
        npcs.load_from_lua_dir(&lua).unwrap();
        let ghost = npcs.get("ghost").unwrap();
        assert!(ghost.missing);
        assert_eq!((ghost.outfit.look_type, ghost.outfit.look_head), (130, 5));

        // .npc sscanf quirks: a 3-number outfit is no outfit, a later
        // Name overwrites while the outfit is missing, an overlong
        // number wraps, and scanning stops once both are found.
        assert!(parse_npc_file("Name = \"A\"\nOutfit = (9,1-2)\n").is_none());
        let (name, outfit) = parse_npc_file(
            "Name = \"First\"\nName = \"Second\"\nOutfit = (9999999999,1-2-3-4)\nName = \"Third\"\n",
        )
        .unwrap();
        assert_eq!(name, "Second");
        assert_eq!(outfit.look_type, 1_410_065_407);
        assert_eq!(outfit.look_addon, 0);

        // An empty database saves a self-closing root, as pugixml does.
        let empty = CreatureDatabase::new(CreatureKind::Npc);
        assert_eq!(
            empty.save_to_xml(),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<npcs />\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn monster_database_look_empty_name_folder_and_save_quirks() {
        let dir = temp_dir("monster-quirks");
        // Every look attribute is exact-case, `item` included: an
        // `ITEM=` is ignored, so the `lookex` fallback wins; the
        // mount is read (monsters only). `as_int` skips ASCII
        // whitespace only, so a NBSP-prefixed type reads as 0
        // while a space-prefixed head parses.
        std::fs::write(
            dir.join("rat.xml"),
            "<monster name=\"Rat\"><look type=\"\u{a0}21\" ITEM=\"111\" \
             lookex=\"3031\" mount=\"7\" head=\" 5\"/></monster>",
        )
        .unwrap();
        let mut monsters = CreatureDatabase::new(CreatureKind::Monster);
        monsters.import_xml_from_ot(&dir.join("rat.xml")).unwrap();
        let rat = monsters.get("rat").unwrap();
        assert_eq!(
            (
                rat.outfit.look_type,
                rat.outfit.look_item,
                rat.outfit.look_mount,
                rat.outfit.look_head
            ),
            (0, 3031, 7, 5)
        );

        // An empty name always imports as new (`operator[]` is
        // null for it), overwriting the previous empty type;
        // `get("")` stays None either way.
        std::fs::write(
            dir.join("empty.xml"),
            "<monster name=\"\"><look type=\"9\"/></monster>",
        )
        .unwrap();
        for _ in 0..2 {
            let report = monsters
                .import_xml_from_ot_report(&dir.join("empty.xml"))
                .unwrap();
            assert_eq!(report.added, [""]);
            assert!(report.replaced.is_empty());
        }
        assert_eq!(monsters.len(), 2);
        assert!(monsters.get("").is_none());
        assert_eq!(
            monsters
                .iter()
                .find(|creature| creature.name.is_empty())
                .unwrap()
                .outfit
                .look_type,
            9
        );

        // The datapack folder is wx-Lowercased (Unicode), unlike
        // the ASCII-lowercased type-name keys.
        let lua = dir.join("lua");
        std::fs::create_dir_all(lua.join("Änimals")).unwrap();
        std::fs::write(
            lua.join("Änimals/bear.lua"),
            "Game.createMonsterType(\"Bear\")\nx.outfit = { lookType = 16 }\n",
        )
        .unwrap();
        monsters.load_from_lua_dir(&lua).unwrap();
        assert_eq!(monsters.get("bear").unwrap().folder, "änimals");

        // saveToXML escapes tab/newline/CR in names as character
        // references, like pugixml.
        monsters.add_type("A\tB\nC\rD", Outfit::default());
        assert!(monsters
            .save_to_xml()
            .contains("name=\"A&#x9;B&#xA;C&#xD;D\""));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
