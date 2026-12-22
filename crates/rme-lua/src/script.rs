//! Port of `source/lua/lua_script.{h,cpp}` (`LuaScript`) plus the
//! directory scan from `LuaScriptManager::scanDirectory` /
//! `discoverScripts` (package directories first, then standalone
//! `.lua` files not starting with `_`, sorted by display name).
//!
//! Metadata parsing is deliberately bug-compatible with the original:
//! header comments are only read from the first 20 lines and only
//! while they are comments, manifest values are scraped with four
//! literal patterns (no Lua evaluation), and the manifest `autorun`
//! scan keeps the original's inverted word-boundary check (a plain
//! `autorun = true` line does *not* count; see `is_autorun_true`).

use std::path::Path;

/// One discovered Lua script: a standalone `.lua` file or a package
/// directory with `manifest.lua`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaScript {
    filepath: String,
    directory: String,
    filename: String,
    display_name: String,
    description: String,
    author: String,
    version: String,
    shortcut: String,
    enabled: bool,
    autorun: bool,
    is_package: bool,
}

impl LuaScript {
    /// Standalone `.lua` file (original single-argument constructor).
    pub fn from_file(filepath: &str) -> Self {
        let (filename, directory) = match filepath.rfind(['/', '\\']) {
            Some(slash) => (
                filepath[slash + 1..].to_owned(),
                filepath[..slash].to_owned(),
            ),
            None => (filepath.to_owned(), ".".to_owned()),
        };
        let mut display_name = match filename.rfind('.') {
            Some(dot) => filename[..dot].to_owned(),
            None => filename.clone(),
        };
        display_name = display_name.replace('_', " ");
        let mut script = Self {
            filepath: filepath.to_owned(),
            directory,
            filename,
            display_name,
            description: String::new(),
            author: String::new(),
            version: String::new(),
            shortcut: String::new(),
            enabled: true,
            autorun: false,
            is_package: false,
        };
        script.parse_metadata_from_comments();
        script
    }

    /// Package directory with `manifest.lua` (original two-argument
    /// constructor; the header comment still says manifest.json, the
    /// code reads manifest.lua).
    pub fn from_package_dir(directory: &str) -> Self {
        let mut display_name = match directory.rfind(['/', '\\']) {
            Some(slash) => directory[slash + 1..].to_owned(),
            None => directory.to_owned(),
        };
        display_name = display_name.replace('_', " ");
        let mut script = Self {
            filepath: String::new(),
            directory: directory.to_owned(),
            filename: String::new(),
            display_name,
            description: String::new(),
            author: String::new(),
            version: String::new(),
            shortcut: String::new(),
            enabled: true,
            autorun: false,
            is_package: true,
        };
        script.parse_metadata_from_manifest();
        script
    }

    pub fn file_path(&self) -> &str {
        &self.filepath
    }
    pub fn directory(&self) -> &str {
        &self.directory
    }
    pub fn file_name(&self) -> &str {
        &self.filename
    }
    pub fn display_name(&self) -> &str {
        &self.display_name
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn author(&self) -> &str {
        &self.author
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn shortcut(&self) -> &str {
        &self.shortcut
    }
    pub fn should_auto_run(&self) -> bool {
        self.autorun
    }
    pub fn is_package(&self) -> bool {
        self.is_package
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    pub fn set_enabled(&mut self, value: bool) {
        self.enabled = value;
    }

    /// `parseMetadata`: re-read the header comments or the manifest.
    /// Like the original, fields the new parse does not produce keep
    /// their old values (a comment `@AutoRun: false` never clears a
    /// previously parsed `true`; a deleted manifest only resets the
    /// entry point to `main.lua`), except the comment description,
    /// which is rebuilt from scratch whenever the file opens.
    pub fn parse_metadata(&mut self) {
        if self.is_package {
            self.parse_metadata_from_manifest();
        } else {
            self.parse_metadata_from_comments();
        }
    }

    fn parse_metadata_from_manifest(&mut self) {
        let manifest_path = format!("{}/manifest.lua", self.directory);
        // The original scrapes raw bytes; decode lossily so a
        // non-UTF-8 manifest still yields its ASCII metadata.
        let Ok(bytes) = std::fs::read(&manifest_path) else {
            self.filepath = format!("{}/main.lua", self.directory);
            self.filename = "main.lua".to_owned();
            return;
        };
        let content = String::from_utf8_lossy(&bytes);
        let val = manifest_value(&content, "name");
        if !val.is_empty() {
            self.display_name = val;
        }
        let val = manifest_value(&content, "description");
        if !val.is_empty() {
            self.description = val;
        }
        let val = manifest_value(&content, "author");
        if !val.is_empty() {
            self.author = val;
        }
        let val = manifest_value(&content, "version");
        if !val.is_empty() {
            self.version = val;
        }
        let val = manifest_value(&content, "shortcut");
        if !val.is_empty() {
            self.shortcut = val;
        }
        let val = manifest_value(&content, "autorun");
        if !val.is_empty() {
            self.autorun = val == "true";
        } else {
            self.autorun = scan_autorun_value(&content);
        }
        let mut val = manifest_value(&content, "main");
        if !val.is_empty() {
            if !val.ends_with(".lua") {
                val.push_str(".lua");
            }
            self.filepath = format!("{}/{val}", self.directory);
            self.filename = val;
        } else {
            self.filepath = format!("{}/main.lua", self.directory);
            self.filename = "main.lua".to_owned();
        }
    }

    fn parse_metadata_from_comments(&mut self) {
        // Byte-wise like the original's `std::getline`: a non-UTF-8
        // header (e.g. a Latin-1 author name) still parses, with the
        // invalid bytes decoded lossily.
        let Ok(bytes) = std::fs::read(&self.filepath) else {
            return;
        };
        let content = String::from_utf8_lossy(&bytes);
        let mut found_name = false;
        let mut description = String::new();
        // split('\n') keeps a trailing '\r' like std::getline does.
        for raw_line in content.split('\n').take(20) {
            let line = raw_line.trim_start_matches([' ', '\t']);
            if line.is_empty() {
                continue;
            }
            let Some(comment) = line.strip_prefix("--") else {
                break;
            };
            let comment = comment.trim_start_matches([' ', '\t']);
            if comment.is_empty() {
                continue;
            }
            if self.process_metadata_tag(comment, &mut found_name, &mut description) {
                continue;
            }
            if !found_name {
                self.display_name = comment.to_owned();
                found_name = true;
            } else {
                if !description.is_empty() {
                    description.push(' ');
                }
                description.push_str(comment);
            }
        }
        self.description = description;
    }

    /// `processMetadataTag`: consume one header comment if it is a
    /// `@Title:`/`@Description:`/`@Author:`/`@Version:`/`@Shortcut:`/
    /// `@AutoRun:` tag (values keep trailing whitespace; only
    /// `@AutoRun:`'s value is trimmed on both sides, and only the
    /// exact string `true` sets the flag).
    pub fn process_metadata_tag(
        &mut self,
        comment: &str,
        found_name: &mut bool,
        description: &mut String,
    ) -> bool {
        let trim_leading = |s: &str| s.trim_start_matches([' ', '\t']).to_owned();
        if let Some(rest) = comment.strip_prefix("@Title:") {
            self.display_name = trim_leading(rest);
            *found_name = true;
        } else if let Some(rest) = comment.strip_prefix("@Description:") {
            if !description.is_empty() {
                description.push(' ');
            }
            description.push_str(&trim_leading(rest));
        } else if let Some(rest) = comment.strip_prefix("@Author:") {
            self.author = trim_leading(rest);
        } else if let Some(rest) = comment.strip_prefix("@Version:") {
            self.version = trim_leading(rest);
        } else if let Some(rest) = comment.strip_prefix("@Shortcut:") {
            self.shortcut = trim_leading(rest);
        } else if let Some(rest) = comment
            .strip_prefix("@AutoRun:")
            .or_else(|| comment.strip_prefix("@Autorun:"))
        {
            if rest.trim_matches([' ', '\t']) == "true" {
                self.autorun = true;
            }
        } else {
            return false;
        }
        true
    }
}

/// `getManifestValue`: scrape `key = "value"` / `key='value'` etc.
/// with a word-boundary check before the key; first pattern that
/// matches anywhere wins, in pattern order.
fn manifest_value(content: &str, key: &str) -> String {
    let patterns = [
        format!("{key} = \""),
        format!("{key} = '"),
        format!("{key}=\""),
        format!("{key}='"),
    ];
    let quotes = ['"', '\'', '"', '\''];
    for (pattern, quote) in patterns.iter().zip(quotes) {
        let mut search_from = 0;
        while let Some(found) = content[search_from..].find(pattern.as_str()) {
            let pos = search_from + found;
            let valid_before = pos == 0
                || (!content.as_bytes()[pos - 1].is_ascii_alphanumeric()
                    && content.as_bytes()[pos - 1] != b'_');
            if valid_before {
                let value_start = content[pos..].find(quote).map(|i| pos + i + 1);
                let Some(value_start) = value_start else {
                    return String::new();
                };
                return match content[value_start..].find(quote) {
                    Some(end) => content[value_start..value_start + end].to_owned(),
                    None => String::new(),
                };
            }
            search_from = pos + 1;
        }
    }
    String::new()
}

fn strip_lua_comments(line: &str, in_block_comment: &mut bool) -> String {
    let mut line = line.to_owned();
    let bc_end = line.find("]]");
    if *in_block_comment {
        match bc_end {
            Some(end) => {
                *in_block_comment = false;
                line = line[end + 2..].to_owned();
            }
            None => return String::new(),
        }
    }
    if let Some(start) = line.find("--[[") {
        if bc_end.is_none() {
            *in_block_comment = true;
            line.truncate(start);
        }
    }
    if let Some(comment) = line.find("--") {
        line.truncate(comment);
    }
    line
}

fn is_autorun_true(line: &str) -> bool {
    let Some(pos) = line.find("autorun") else {
        return false;
    };
    let bytes = line.as_bytes();
    let valid_before =
        pos == 0 || (!bytes[pos - 1].is_ascii_alphanumeric() && bytes[pos - 1] != b'_');
    let after = pos + 7;
    let valid_after =
        after >= line.len() || (!bytes[after].is_ascii_alphanumeric() && bytes[after] != b'_');
    // Original bug, kept: a well-formed standalone `autorun` is
    // rejected here, so only an identifier-embedded one can match.
    if valid_before && valid_after {
        return false;
    }
    let rest = line[after..].trim_start_matches([' ', '\t']);
    let Some(rest) = rest.strip_prefix('=') else {
        return false;
    };
    rest.trim_start_matches([' ', '\t']).starts_with("true")
}

fn scan_autorun_value(content: &str) -> bool {
    let mut in_block_comment = false;
    content.split('\n').any(|line| {
        let line = strip_lua_comments(line, &mut in_block_comment);
        !line.is_empty() && is_autorun_true(&line)
    })
}

/// `LuaScriptManager::scanDirectory` + the display-name sort from
/// `discoverScripts` (without running autorun scripts). A missing
/// directory yields no scripts, like the original.
pub fn discover_scripts(directory: &Path) -> Vec<LuaScript> {
    let mut scripts = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return scripts;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let base = directory.to_string_lossy();
    // Package directories with manifest.lua first. `wxDir`
    // without `wxDIR_HIDDEN` skips dot-prefixed entries, files
    // and directories alike (the Windows hidden attribute is
    // not reproduced).
    for name in names.iter().filter(|name| !name.starts_with('.')) {
        let subdir = format!("{base}/{name}");
        if Path::new(&subdir).is_dir() && Path::new(&format!("{subdir}/manifest.lua")).exists() {
            scripts.push(LuaScript::from_package_dir(&subdir));
        }
    }
    // Then standalone .lua files; '_' prefixed files are skipped.
    for name in names.iter().filter(|name| !name.starts_with('.')) {
        if name.starts_with('_') || !name.ends_with(".lua") {
            continue;
        }
        let filepath = format!("{base}/{name}");
        if Path::new(&filepath).is_file() {
            scripts.push(LuaScript::from_file(&filepath));
        }
    }
    scripts.sort_by(|a, b| a.display_name.cmp(&b.display_name));
    scripts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rme-lua-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn header_comment_metadata() {
        let dir = temp_dir("header");
        let path = dir.join("cave_generator.lua");
        std::fs::write(
            &path,
            "-- @Title: Cave Generator\n-- @Description: Generates a cave\n\
             -- @Description: with automata\n-- @Author: VLL Systems\n\
             -- @Version: 1.0.0\n-- @AutoRun: true\nprint('x')\n",
        )
        .unwrap();
        let script = LuaScript::from_file(path.to_str().unwrap());
        assert_eq!(script.display_name(), "Cave Generator");
        assert_eq!(script.description(), "Generates a cave with automata");
        assert_eq!(script.author(), "VLL Systems");
        assert_eq!(script.version(), "1.0.0");
        assert!(script.should_auto_run());
        assert_eq!(script.file_name(), "cave_generator.lua");
        assert!(!script.is_package());
    }

    #[test]
    fn untagged_header_becomes_name_and_description() {
        let dir = temp_dir("untagged");
        let path = dir.join("hello_world.lua");
        std::fs::write(&path, "-- Hello there\n-- does things\nprint(1)\n").unwrap();
        let script = LuaScript::from_file(path.to_str().unwrap());
        assert_eq!(script.display_name(), "Hello there");
        assert_eq!(script.description(), "does things");
        // No header at all: filename without extension, '_' -> ' '.
        let bare = dir.join("my_script.lua");
        std::fs::write(&bare, "print(1)\n-- @Title: Too Late\n").unwrap();
        assert_eq!(
            LuaScript::from_file(bare.to_str().unwrap()).display_name(),
            "my script"
        );
    }

    #[test]
    fn manifest_metadata_and_main() {
        let dir = temp_dir("pkg");
        let pkg = dir.join("my_package");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("manifest.lua"),
            "return {\n name = \"My Package\",\n author='Me',\n main = \"entry\",\n autorun = \"true\",\n}\n",
        )
        .unwrap();
        let script = LuaScript::from_package_dir(pkg.to_str().unwrap());
        assert_eq!(script.display_name(), "My Package");
        assert_eq!(script.author(), "Me");
        assert!(script.should_auto_run());
        assert_eq!(script.file_name(), "entry.lua");
        assert!(script.is_package());
        // No manifest: defaults to main.lua, folder name as title.
        let bare = dir.join("bare_pkg");
        std::fs::create_dir_all(&bare).unwrap();
        let script = LuaScript::from_package_dir(bare.to_str().unwrap());
        assert_eq!(script.display_name(), "bare pkg");
        assert_eq!(script.file_name(), "main.lua");
    }

    #[test]
    fn manifest_autorun_scan_keeps_original_bug() {
        // Well-formed `autorun = true` is rejected by the inverted
        // boundary check; identifier-embedded `xautorun = true` is not.
        assert!(!scan_autorun_value("autorun = true\n"));
        assert!(scan_autorun_value("xautorun = true\n"));
        assert!(!scan_autorun_value("-- xautorun = true\n"));
        assert!(!scan_autorun_value("--[[\nxautorun = true\n]]\n"));
    }

    #[test]
    fn discovery_skips_underscore_and_sorts() {
        let dir = temp_dir("discover");
        std::fs::write(dir.join("zeta.lua"), "-- @Title: Zeta\n").unwrap();
        std::fs::write(dir.join("alpha.lua"), "-- @Title: Alpha\n").unwrap();
        std::fs::write(dir.join("_hidden.lua"), "-- @Title: Hidden\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::write(dir.join(".dot.lua"), "-- @Title: Dot\n").unwrap();
        let dot_pkg = dir.join(".dot_pkg");
        std::fs::create_dir_all(&dot_pkg).unwrap();
        std::fs::write(
            dot_pkg.join("manifest.lua"),
            "return { name = \"DotPkg\" }\n",
        )
        .unwrap();
        let pkg = dir.join("mid_pkg");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("manifest.lua"), "return { name = \"Mid\" }\n").unwrap();
        let scripts = discover_scripts(&dir);
        let names: Vec<&str> = scripts.iter().map(LuaScript::display_name).collect();
        assert_eq!(names, ["Alpha", "Mid", "Zeta"]);
        assert!(discover_scripts(&dir.join("missing")).is_empty());
    }

    #[test]
    fn header_quirks_crlf_cap_and_empty_description_parts() {
        let dir = temp_dir("quirks");
        // CRLF: std::getline keeps the '\r', and only leading
        // whitespace is trimmed, so it lands in the values. A bare
        // "--\r" line is a non-empty comment and becomes the name.
        let crlf = dir.join("crlf.lua");
        std::fs::write(&crlf, "-- @Title: Foo  \r\n-- @Author: Me\r\n").unwrap();
        let script = LuaScript::from_file(crlf.to_str().unwrap());
        assert_eq!(script.display_name(), "Foo  \r");
        assert_eq!(script.author(), "Me\r");
        let bare = dir.join("bare.lua");
        std::fs::write(&bare, "--\r\nprint(1)\n").unwrap();
        assert_eq!(
            LuaScript::from_file(bare.to_str().unwrap()).display_name(),
            "\r"
        );
        // The 20-line cap counts blank lines; blanks don't break the
        // header, a code line does.
        let capped = dir.join("capped.lua");
        std::fs::write(&capped, format!("{}-- @Title: Late\n", "\n".repeat(20))).unwrap();
        assert_eq!(
            LuaScript::from_file(capped.to_str().unwrap()).display_name(),
            "capped"
        );
        let blanks = dir.join("blanks.lua");
        std::fs::write(&blanks, "\n  \t\n-- @Title: After Blanks\n").unwrap();
        assert_eq!(
            LuaScript::from_file(blanks.to_str().unwrap()).display_name(),
            "After Blanks"
        );
        // An empty first @Description: leaves the builder empty, so
        // the next part gets no leading space (tellp() quirk).
        let desc = dir.join("desc.lua");
        std::fs::write(
            &desc,
            "-- @Title: T\n-- @Description:\n-- @Description: second\n",
        )
        .unwrap();
        assert_eq!(
            LuaScript::from_file(desc.to_str().unwrap()).description(),
            "second"
        );
    }

    #[test]
    fn non_utf8_header_and_manifest_still_parse() {
        let dir = temp_dir("latin1");
        let path = dir.join("latin.lua");
        // Latin-1 'é' in the author line: the original reads bytes.
        std::fs::write(&path, b"-- @Title: Caf\xe9\n-- @Author: Ren\xe9\n").unwrap();
        let script = LuaScript::from_file(path.to_str().unwrap());
        assert!(script.display_name().starts_with("Caf"));
        assert!(script.author().starts_with("Ren"));
        let pkg = dir.join("pkg");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("manifest.lua"),
            b"return { name = \"Pkg\", author = \"Ren\xe9\", main = \"entry\" }\n",
        )
        .unwrap();
        let script = LuaScript::from_package_dir(pkg.to_str().unwrap());
        assert_eq!(script.display_name(), "Pkg");
        assert_eq!(script.file_name(), "entry.lua");
    }

    #[test]
    fn manifest_pattern_order_and_embedded_keys() {
        // Pattern order beats position: `name = "` is tried before
        // `name='`, so the later double-quoted value wins.
        assert_eq!(manifest_value("name='a' name = \"b\"", "name"), "b");
        // A key embedded in a longer identifier is skipped, the
        // standalone one after it matches.
        assert_eq!(manifest_value("surname = \"x\" name = \"y\"", "name"), "y");
        // `key= "v"` matches no pattern; an unterminated value is "".
        assert_eq!(manifest_value("name= \"v\"", "name"), "");
        assert_eq!(manifest_value("name = \"v", "name"), "");
    }

    #[test]
    fn reparse_keeps_stale_fields_like_the_original() {
        let dir = temp_dir("reparse");
        let path = dir.join("s.lua");
        std::fs::write(&path, "-- @Title: One\n-- @AutoRun: true\n-- first\n").unwrap();
        let mut script = LuaScript::from_file(path.to_str().unwrap());
        assert!(script.should_auto_run());
        // New header without autorun: flag stays, description is
        // rebuilt, title overwritten.
        std::fs::write(&path, "-- @Title: Two\n-- @AutoRun: false\n").unwrap();
        script.parse_metadata();
        assert_eq!(script.display_name(), "Two");
        assert!(script.should_auto_run());
        assert_eq!(script.description(), "");
        // File gone: parse is a no-op, everything stale.
        std::fs::remove_file(&path).unwrap();
        script.parse_metadata();
        assert_eq!(script.display_name(), "Two");

        // Package: deleting the manifest resets only the entry
        // point; name/autorun from the old manifest survive.
        let pkg = dir.join("pkg");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("manifest.lua"),
            "return { name = \"P\", main = \"entry\", autorun = \"true\" }\n",
        )
        .unwrap();
        let mut script = LuaScript::from_package_dir(pkg.to_str().unwrap());
        assert_eq!(script.file_name(), "entry.lua");
        std::fs::remove_file(pkg.join("manifest.lua")).unwrap();
        script.parse_metadata();
        assert_eq!(script.file_name(), "main.lua");
        assert_eq!(script.display_name(), "P");
        assert!(script.should_auto_run());
    }

    #[test]
    fn constructor_path_edges() {
        // No slash: directory is "."; a leading-dot filename has an
        // empty display name (dot at index 0).
        let script = LuaScript::from_file("rme_no_such_script_xyz.lua");
        assert_eq!(script.directory(), ".");
        assert_eq!(script.display_name(), "rme no such script xyz");
        let dir = temp_dir("edges");
        let hidden = dir.join(".lua");
        std::fs::write(&hidden, "print(1)\n").unwrap();
        assert_eq!(
            LuaScript::from_file(hidden.to_str().unwrap()).display_name(),
            ""
        );
        // Trailing slash on a package dir: empty display name and a
        // doubled slash in the default entry point, as in C++.
        let script = LuaScript::from_package_dir(&format!("{}/", dir.display()));
        assert_eq!(script.display_name(), "");
        assert!(script.file_path().ends_with("//main.lua"));
    }
}
