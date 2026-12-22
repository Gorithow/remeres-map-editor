//! OTML document tree, parser and emitter (`otml.h`, header-only in the
//! original). OTML is the indentation-based format of `.otfi` client
//! descriptor files; in this fork its only caller is the legacy
//! `GraphicManager::loadOTFI`, compiled out at `CLIENT_VERSION 1100`, so
//! this module is the format itself plus that loader's field extraction
//! ([`Otfi::parse`]) for completeness.
//!
//! The port is bug-compatible where the original's behaviour is
//! deterministic:
//!
//! * an inline list `[a, b, c]` repeats the *first* token (`*it` is never
//!   advanced in `parseNode`), so it yields `a, a, a`;
//! * [`OtmlNode::copy`] clears the target and then iterates the cleared
//!   child list, so the copy never carries children;
//! * [`OtmlNode::merge`] re-adds clones of the target's *own* children
//!   (duplicating non-unique ones, replacing unique ones) and only takes
//!   tag and source from the argument — which, through the unique-child
//!   path of [`OtmlNode::add_child`], makes a unique node that collides
//!   with a childed sibling keep the *old* value and lose its children;
//! * quoted-string values are only unquoted: every `regex_replace` in
//!   `value<std::string>` replaces a character with itself (the `\t`/`\n`
//!   patterns match the literal control characters, `\"` matches just the
//!   quote), so backslash sequences survive verbatim;
//! * the numeric casts accept `""` and `"-"` as zero, reject `.5`/`1.`
//!   doubles, and clamp/wrap like `atol`/`(int)long`.
//!
//! Deviations are limited to inputs that crash or invoke UB in the
//! original: a first line indented past depth 0, an all-newline block
//! scalar, a one-character `"\n"` value on emit, and iterator
//! invalidation in `merge` (snapshot iteration instead). Parent pointers
//! are not modelled; the parser tracks the ancestor stack itself.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// One OTML node (`OTMLNode`): tag, raw string value, children, and the
/// unique/null flags. A document is a node whose tag is `"doc"` when
/// created fresh and empty when parsed, as in the original.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OtmlNode {
    tag: String,
    value: String,
    source: String,
    unique: bool,
    null: bool,
    children: Vec<OtmlNode>,
}

impl OtmlNode {
    /// `OTMLNode::create(tag, unique)`.
    pub fn create(tag: impl Into<String>, unique: bool) -> Self {
        Self {
            tag: tag.into(),
            unique,
            ..Self::default()
        }
    }

    /// `OTMLNode::create(tag, value)` — always unique.
    pub fn create_value(tag: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            tag: tag.into(),
            value: value.into(),
            unique: true,
            ..Self::default()
        }
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    /// Child count including null children (`size()`).
    pub fn size(&self) -> usize {
        self.children.len()
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn raw_value(&self) -> &str {
        &self.value
    }

    pub fn is_unique(&self) -> bool {
        self.unique
    }

    pub fn is_null(&self) -> bool {
        self.null
    }

    pub fn has_tag(&self) -> bool {
        !self.tag.is_empty()
    }

    pub fn has_value(&self) -> bool {
        !self.value.is_empty()
    }

    /// True when at least one child is not null.
    pub fn has_children(&self) -> bool {
        self.children.iter().any(|child| !child.null)
    }

    pub fn has_child_at(&self, child_tag: &str) -> bool {
        self.get(child_tag).is_some()
    }

    pub fn has_child_at_index(&self, child_index: usize) -> bool {
        self.get_index(child_index).is_some()
    }

    pub fn set_tag(&mut self, tag: impl Into<String>) {
        self.tag = tag.into();
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
    }

    pub fn set_null(&mut self, null: bool) {
        self.null = null;
    }

    pub fn set_unique(&mut self, unique: bool) {
        self.unique = unique;
    }

    pub fn set_source(&mut self, source: impl Into<String>) {
        self.source = source.into();
    }

    /// First non-null child with `child_tag` (`get`).
    pub fn get(&self, child_tag: &str) -> Option<&OtmlNode> {
        self.children
            .iter()
            .find(|child| child.tag == child_tag && !child.null)
    }

    /// Child by position, null children included (`getIndex`).
    pub fn get_index(&self, child_index: usize) -> Option<&OtmlNode> {
        self.children.get(child_index)
    }

    /// `at`: like [`Self::get`] but an error when missing.
    pub fn at(&self, child_tag: &str) -> Result<&OtmlNode> {
        self.get(child_tag)
            .ok_or_else(|| self.error(format!("child node with tag '{child_tag}' not found")))
    }

    /// `atIndex`: like [`Self::get_index`] but an error when missing.
    pub fn at_index(&self, child_index: usize) -> Result<&OtmlNode> {
        self.get_index(child_index)
            .ok_or_else(|| self.error(format!("child node with index '{child_index}' not found")))
    }

    /// `addChild`: a tagged child colliding with a same-tag sibling where
    /// either side is unique replaces the first such sibling (merging
    /// through the buggy copy/merge when both sides have children) and
    /// removes every other same-tag sibling.
    pub fn add_child(&mut self, mut new_child: OtmlNode) {
        self.add_child_inner(&mut new_child, None);
    }

    /// Shared addChild core. `parsed_list_children` is `Some(count)` when
    /// the parser attaches a node whose subtree was parsed after the node
    /// itself: in the original the node entered its parent immediately,
    /// when only its inline-list children existed, so the both-have-
    /// children merge branch must see that earlier state and drop those
    /// list children again, keeping the later-parsed ones.
    fn add_child_inner(&mut self, new_child: &mut OtmlNode, parsed_list_children: Option<usize>) {
        if new_child.has_tag() {
            if let Some(index) = self
                .children
                .iter()
                .position(|node| node.tag == new_child.tag && (node.unique || new_child.unique))
            {
                new_child.unique = true;
                let new_had_children = match parsed_list_children {
                    Some(count) => count > 0,
                    None => new_child.has_children(),
                };
                if self.children[index].has_children() && new_had_children {
                    // tmp = old.clone(); tmp.merge(new); new.copy(tmp),
                    // with the original copy/merge bugs: the result takes
                    // the old value/unique/null, the new tag/source, and
                    // no children (plus, for the parser, the children
                    // parsed after the node itself).
                    let old = self.children[index].clone();
                    let mut merged = old.clone();
                    merged.merge(new_child);
                    let parsed_children: Vec<OtmlNode> = match parsed_list_children {
                        Some(count) => new_child.children.drain(count..).collect(),
                        None => Vec::new(),
                    };
                    new_child.copy(&merged);
                    new_child.children = parsed_children;
                }
                let node = std::mem::take(new_child);
                self.children[index] = node;
                let tag = self.children[index].tag.clone();
                let mut position = 0;
                self.children.retain(|child| {
                    let keep = position == index || child.tag != tag;
                    position += 1;
                    keep
                });
                return;
            }
        }
        self.children.push(std::mem::take(new_child));
    }

    /// `removeChild` by position (the original removes by identity).
    pub fn remove_child_at(&mut self, child_index: usize) -> bool {
        if child_index < self.children.len() {
            self.children.remove(child_index);
            true
        } else {
            false
        }
    }

    /// `replaceChild` by position.
    pub fn replace_child_at(&mut self, child_index: usize, new_child: OtmlNode) -> bool {
        if child_index < self.children.len() {
            self.children[child_index] = new_child;
            true
        } else {
            false
        }
    }

    /// `copy`, bug included: fields are taken from `node`, children are
    /// cleared and never restored (the original iterates its own cleared
    /// list instead of the argument's).
    pub fn copy(&mut self, node: &OtmlNode) {
        self.tag = node.tag.clone();
        self.value = node.value.clone();
        self.unique = node.unique;
        self.null = node.null;
        self.source = node.source.clone();
        self.clear();
    }

    /// `merge`, bug included: clones of this node's own children are
    /// re-added (non-unique ones duplicate, unique ones replace
    /// themselves), then tag and source come from `node`. Value, unique
    /// and null are untouched.
    pub fn merge(&mut self, node: &OtmlNode) {
        let own: Vec<OtmlNode> = self.children.iter().map(OtmlNode::clone_node).collect();
        for child in own {
            self.add_child(child);
        }
        self.tag = node.tag.clone();
        self.source = node.source.clone();
    }

    pub fn clear(&mut self) {
        self.children.clear();
    }

    /// Non-null children (`children()`).
    pub fn children(&self) -> Vec<&OtmlNode> {
        self.children.iter().filter(|child| !child.null).collect()
    }

    /// All children including null ones, in order.
    pub fn all_children(&self) -> &[OtmlNode] {
        &self.children
    }

    /// `clone`: children are re-added through `addChild`, so duplicate
    /// unique siblings collapse exactly as in the original.
    pub fn clone_node(&self) -> OtmlNode {
        let mut clone = OtmlNode {
            tag: self.tag.clone(),
            value: self.value.clone(),
            source: self.source.clone(),
            unique: self.unique,
            null: self.null,
            children: Vec::new(),
        };
        for child in &self.children {
            clone.add_child(child.clone_node());
        }
        clone
    }

    /// `emit()` on a node: the node at depth 0 with its subtree.
    pub fn emit(&self) -> String {
        emit_node(self, 0)
    }

    fn error(&self, message: String) -> Error {
        if self.source.is_empty() {
            Error::Message(format!("OTML error: {message}"))
        } else {
            Error::Message(format!("OTML error in '{}': {message}", self.source))
        }
    }

    fn cast_error(&self) -> Error {
        self.error("failed to cast node value".to_owned())
    }

    /// `value<std::string>`: strips surrounding quotes. The original's
    /// five `regex_replace` calls are all identities (`\\\\` -> `\\`,
    /// `\\"` matches only the quote, `\\t`/`\\n`/`\\'` match the literal
    /// control characters), so no escape sequence is ever rewritten.
    pub fn value_string(&self) -> String {
        let value = self.value.as_str();
        if value.starts_with('"') && value.ends_with('"') {
            // substr(1, length - 2); a lone quote yields "".
            return if value.len() >= 2 {
                value[1..value.len() - 1].to_owned()
            } else {
                String::new()
            };
        }
        value.to_owned()
    }

    pub fn value_bool(&self) -> Result<bool> {
        cast_bool(&self.value).ok_or_else(|| self.cast_error())
    }

    pub fn value_char(&self) -> Result<u8> {
        cast_char(&self.value).ok_or_else(|| self.cast_error())
    }

    pub fn value_i64(&self) -> Result<i64> {
        cast_long(&self.value).ok_or_else(|| self.cast_error())
    }

    pub fn value_i32(&self) -> Result<i32> {
        cast_int(&self.value).ok_or_else(|| self.cast_error())
    }

    pub fn value_f64(&self) -> Result<f64> {
        cast_double(&self.value).ok_or_else(|| self.cast_error())
    }

    /// `valueAt<T>(tag)` for the string/bool/int/double casts.
    pub fn value_at_string(&self, child_tag: &str) -> Result<String> {
        Ok(self.at(child_tag)?.value_string())
    }

    pub fn value_at_bool(&self, child_tag: &str) -> Result<bool> {
        self.at(child_tag)?.value_bool()
    }

    pub fn value_at_i32(&self, child_tag: &str) -> Result<i32> {
        self.at(child_tag)?.value_i32()
    }

    pub fn value_at_f64(&self, child_tag: &str) -> Result<f64> {
        self.at(child_tag)?.value_f64()
    }

    pub fn value_at_index_string(&self, child_index: usize) -> Result<String> {
        Ok(self.at_index(child_index)?.value_string())
    }

    pub fn value_at_index_i32(&self, child_index: usize) -> Result<i32> {
        self.at_index(child_index)?.value_i32()
    }

    /// `valueAt<T>(tag, def)`: the default applies only when the child is
    /// missing or null; a present child with an uncastable value errors.
    pub fn value_at_string_or(&self, child_tag: &str, default: &str) -> String {
        match self.get(child_tag) {
            Some(node) if !node.null => node.value_string(),
            _ => default.to_owned(),
        }
    }

    pub fn value_at_bool_or(&self, child_tag: &str, default: bool) -> Result<bool> {
        match self.get(child_tag) {
            Some(node) if !node.null => node.value_bool(),
            _ => Ok(default),
        }
    }

    pub fn value_at_i32_or(&self, child_tag: &str, default: i32) -> Result<i32> {
        match self.get(child_tag) {
            Some(node) if !node.null => node.value_i32(),
            _ => Ok(default),
        }
    }

    /// `valueAtIndex<T>(index, def)`: unlike the tag form, a null child
    /// still counts as present.
    pub fn value_at_index_string_or(&self, child_index: usize, default: &str) -> String {
        match self.get_index(child_index) {
            Some(node) => node.value_string(),
            None => default.to_owned(),
        }
    }

    pub fn value_at_index_i32_or(&self, child_index: usize, default: i32) -> Result<i32> {
        match self.get_index(child_index) {
            Some(node) => node.value_i32(),
            None => Ok(default),
        }
    }

    /// `write<T>`: values are stored through the string cast
    /// (`true`/`false` for bool, stream formatting for numbers).
    pub fn write_string(&mut self, value: &str) {
        self.value = value.to_owned();
    }

    pub fn write_bool(&mut self, value: bool) {
        self.value = if value { "true" } else { "false" }.to_owned();
    }

    pub fn write_i64(&mut self, value: i64) {
        self.value = value.to_string();
    }

    pub fn write_f64(&mut self, value: f64) {
        self.value = format_stream_double(value);
    }

    pub fn write_char(&mut self, value: u8) {
        self.value = (value as char).to_string();
    }

    /// `writeAt<T>`: a fresh unique child, merged through `addChild`.
    pub fn write_at_string(&mut self, child_tag: &str, value: &str) {
        let mut child = OtmlNode::create(child_tag, true);
        child.write_string(value);
        self.add_child(child);
    }

    pub fn write_at_bool(&mut self, child_tag: &str, value: bool) {
        let mut child = OtmlNode::create(child_tag, true);
        child.write_bool(value);
        self.add_child(child);
    }

    pub fn write_at_i64(&mut self, child_tag: &str, value: i64) {
        let mut child = OtmlNode::create(child_tag, true);
        child.write_i64(value);
        self.add_child(child);
    }

    pub fn write_at_f64(&mut self, child_tag: &str, value: f64) {
        let mut child = OtmlNode::create(child_tag, true);
        child.write_f64(value);
        self.add_child(child);
    }

    /// `writeIn<T>`: an untagged list child.
    pub fn write_in_string(&mut self, value: &str) {
        let mut child = OtmlNode::create("", false);
        child.write_string(value);
        self.add_child(child);
    }

    pub fn write_in_i64(&mut self, value: i64) {
        let mut child = OtmlNode::create("", false);
        child.write_i64(value);
        self.add_child(child);
    }
}

/// `OTMLDocument::create`: an empty document tagged `"doc"`.
pub fn create_document() -> OtmlNode {
    OtmlNode::create("doc", false)
}

/// `OTMLDocument::parse(fileName)`.
pub fn parse_file(path: &Path) -> Result<OtmlNode> {
    let bytes = std::fs::read(path)
        .map_err(|_| Error::Message(format!("failed to open file {}", path.display())))?;
    // The original reads bytes; decode Latin-1 so every byte survives.
    let text: String = bytes.iter().map(|&byte| byte as char).collect();
    parse(&text, &path.display().to_string())
}

/// `OTMLDocument::parse(stream, source)`.
pub fn parse(text: &str, source: &str) -> Result<OtmlNode> {
    let mut parser = Parser {
        lines: text.split('\n').collect(),
        next: 0,
        current_line: 0,
        current_depth: 0,
        source: source.to_owned(),
        stack: Vec::new(),
        list_children: Vec::new(),
        started: false,
    };
    parser.parse()
}

/// `OTMLDocument::emit`: children at depth 0 plus a trailing newline.
pub fn emit_document(document: &OtmlNode) -> String {
    format!("{}\n", emit_node(document, -1))
}

/// `OTMLDocument::save`: writes [`emit_document`], returns success.
/// The source is set even when the write fails, as in the original.
/// Code points up to U+00FF are written as single bytes, mirroring
/// [`parse_file`]'s Latin-1 decode so a parse/save roundtrip is
/// byte-exact for the original's byte strings; anything above is
/// written as UTF-8.
pub fn save_document(document: &mut OtmlNode, path: &Path) -> bool {
    document.set_source(path.display().to_string());
    let text = emit_document(document);
    let mut bytes = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if (ch as u32) <= 0xFF {
            bytes.push(ch as u8);
        } else {
            let mut buffer = [0u8; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
        }
    }
    std::fs::write(path, bytes).is_ok()
}

/// `OTMLEmitter::emitNode`.
fn emit_node(node: &OtmlNode, current_depth: i32) -> String {
    let mut out = String::new();
    if current_depth >= 0 {
        for _ in 0..current_depth {
            out.push_str("  ");
        }
        if node.has_tag() {
            out.push_str(&node.tag);
            if node.has_value() || node.unique || node.null {
                out.push(':');
            }
        } else {
            out.push('-');
        }
        if node.null {
            out.push_str(" ~");
        } else if node.has_value() {
            out.push(' ');
            let value = &node.value;
            if value.contains('\n') {
                if value.ends_with("\n\n") {
                    out.push_str("|+");
                } else if value.ends_with('\n') {
                    out.push('|');
                } else {
                    out.push_str("|-");
                }
                // One indented line per segment, as the original's
                // pos loop: a trailing newline adds no extra segment.
                let mut segments = value.split('\n').peekable();
                while let Some(segment) = segments.next() {
                    if segment.is_empty() && segments.peek().is_none() {
                        break;
                    }
                    out.push('\n');
                    for _ in 0..=current_depth {
                        out.push_str("  ");
                    }
                    out.push_str(segment);
                }
            } else {
                out.push_str(value);
            }
        }
    }
    for (index, child) in node.children.iter().enumerate() {
        if current_depth >= 0 || index != 0 {
            out.push('\n');
        }
        out.push_str(&emit_node(child, current_depth + 1));
    }
    out
}

struct Parser<'a> {
    lines: Vec<&'a str>,
    next: usize,
    current_line: i32,
    current_depth: i32,
    source: String,
    /// Pending ancestors: `stack[0]` is the document, `stack[d + 1]` the
    /// last node seen at depth `d`, attached to its parent only when its
    /// subtree ends (see `add_child_inner` for the timing equivalence).
    stack: Vec<OtmlNode>,
    /// Inline-list child count per stack entry, parallel to `stack`.
    list_children: Vec<usize>,
    started: bool,
}

impl Parser<'_> {
    fn error(&self, message: &str, line: i32) -> Error {
        if self.source.is_empty() {
            Error::Message(format!("OTML error: {message}"))
        } else if line >= 0 {
            Error::Message(format!(
                "OTML error in '{}' at line {line}: {message}",
                self.source
            ))
        } else {
            Error::Message(format!("OTML error in '{}': {message}", self.source))
        }
    }

    fn eof(&self) -> bool {
        self.next >= self.lines.len()
    }

    fn get_next_line(&mut self) -> String {
        self.current_line += 1;
        if self.eof() {
            String::new()
        } else {
            let line = self.lines[self.next].to_owned();
            self.next += 1;
            line
        }
    }

    fn get_line_depth(&self, line: &str, multilining: bool) -> Result<i32> {
        let bytes = line.as_bytes();
        let mut spaces = 0;
        while spaces < bytes.len() && bytes[spaces] == b' ' {
            spaces += 1;
        }
        let depth = (spaces / 2) as i32;
        if !multilining || depth <= self.current_depth {
            if bytes.get(spaces) == Some(&b'\t') {
                return Err(self.error("indentation with tabs are not allowed", self.current_line));
            }
            if spaces % 2 != 0 {
                return Err(self.error("must indent every 2 spaces", self.current_line));
            }
        }
        Ok(depth)
    }

    fn parse(&mut self) -> Result<OtmlNode> {
        let mut document = OtmlNode::default();
        document.set_source(self.source.clone());
        self.stack.push(document);
        self.list_children.push(0);
        while !self.eof() {
            let line = self.get_next_line();
            self.parse_line(&line)?;
        }
        // Attach every pending node, deepest first.
        while self.stack.len() > 1 {
            self.finish_top();
        }
        Ok(self.stack.pop().unwrap_or_default())
    }

    fn finish_top(&mut self) {
        let mut node = self.stack.pop().unwrap_or_default();
        let list_count = self.list_children.pop().unwrap_or(0);
        if let Some(parent) = self.stack.last_mut() {
            parent.add_child_inner(&mut node, Some(list_count));
        }
    }

    fn parse_line(&mut self, line: &str) -> Result<()> {
        let depth = self.get_line_depth(line, false)?;
        let trimmed = trim(line);
        if trimmed.is_empty() || trimmed.starts_with("//") {
            return Ok(());
        }
        if !self.started && depth != 0 {
            // The original dereferences a null previousNode here.
            return Err(self.error(
                "invalid indentation depth, are you indenting correctly?",
                self.current_line,
            ));
        }
        if depth == self.current_depth + 1 && self.started {
            // Children of the previous node: it stays on the stack.
        } else if depth < self.current_depth || (depth == self.current_depth && self.started) {
            // Finish pending nodes at depth >= this line's depth; the
            // document (stack[0]) always stays.
            while self.stack.len() > depth as usize + 1 {
                self.finish_top();
            }
        } else if depth != self.current_depth {
            return Err(self.error(
                "invalid indentation depth, are you indenting correctly?",
                self.current_line,
            ));
        }
        self.current_depth = depth;
        self.started = true;
        self.parse_node(trimmed)
    }

    fn parse_node(&mut self, data: &str) -> Result<()> {
        let node_line = self.current_line;
        let dots_pos = data.find(':');
        let (mut tag, mut value) = if let Some(rest) = data.strip_prefix('-') {
            (String::new(), trim(rest).to_owned())
        } else if let Some(pos) = dots_pos {
            (
                trim(&data[..pos]).to_owned(),
                if data.len() > pos + 1 {
                    trim(&data[pos + 1..]).to_owned()
                } else {
                    String::new()
                },
            )
        } else {
            (trim(data).to_owned(), String::new())
        };
        if value == "|" || value == "|-" || value == "|+" {
            value = self.parse_multiline(&value)?;
        }
        let mut node = OtmlNode::create(std::mem::take(&mut tag), dots_pos.is_some());
        node.set_source(format!("{}:{node_line}", self.source));
        let mut list_count = 0;
        if value == "~" {
            node.set_null(true);
        } else if value.starts_with('[') && value.ends_with(']') && value.len() >= 2 {
            let inner = &value[1..value.len() - 1];
            let tokens: Vec<&str> = inner.split(',').collect();
            // Bug-compatible: every entry is the first token.
            let first = trim(tokens.first().copied().unwrap_or("")).to_owned();
            for _ in &tokens {
                node.write_in_string(&first);
                list_count += 1;
            }
        } else {
            node.set_value(value);
        }
        self.stack.push(node);
        self.list_children.push(list_count);
        Ok(())
    }

    fn parse_multiline(&mut self, marker: &str) -> Result<String> {
        let mut data = String::new();
        loop {
            let saved_next = self.next;
            let line = self.get_next_line();
            let depth = self.get_line_depth(&line, true)?;
            if depth > self.current_depth {
                let cut = (self.current_depth as usize + 1) * 2;
                data.push_str(&line[cut.min(line.len())..]);
            } else if !trim(&line).is_empty() {
                // Seek back: the line is reprocessed as a normal line.
                self.next = saved_next;
                self.current_line -= 1;
                break;
            }
            data.push('\n');
            if self.eof() {
                break;
            }
        }
        if marker == "|" || marker == "|-" {
            while data.ends_with('\n') {
                data.pop();
            }
            if marker == "|" {
                data.push('\n');
            }
        }
        Ok(data)
    }
}

/// `trim` from `common.cpp` (all `isspace` characters).
fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_ascii_whitespace())
}

fn cast_bool(value: &str) -> Option<bool> {
    match value {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn cast_char(value: &str) -> Option<u8> {
    if value.len() == 1 {
        Some(value.as_bytes()[0])
    } else {
        None
    }
}

fn cast_long(value: &str) -> Option<i64> {
    if value
        .bytes()
        .any(|byte| !matches!(byte, b'-' | b'0'..=b'9'))
    {
        return None;
    }
    if let Some(pos) = value.rfind('-') {
        if pos != 0 {
            return None;
        }
    }
    // atol: no digits reads as 0, overflow clamps (glibc strtol).
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() {
        return Some(0);
    }
    let magnitude: i128 = digits.parse().unwrap_or(i128::MAX);
    let signed = if value.starts_with('-') {
        -magnitude
    } else {
        magnitude
    };
    Some(signed.clamp(i64::MIN as i128, i64::MAX as i128) as i64)
}

fn cast_int(value: &str) -> Option<i32> {
    // (int)long truncation.
    cast_long(value).map(|long| long as i32)
}

fn cast_double(value: &str) -> Option<f64> {
    if value
        .bytes()
        .any(|byte| !matches!(byte, b'-' | b'0'..=b'9' | b'.'))
    {
        return None;
    }
    if let Some(pos) = value.rfind('-') {
        if pos != 0 {
            return None;
        }
    }
    if let Some(pos) = value.find('.') {
        if pos == 0 || pos == value.len() - 1 || value[pos + 1..].contains('.') {
            return None;
        }
    }
    // atof: "", "-" read as 0.
    Some(value.parse().unwrap_or(0.0))
}

/// `std::stringstream << double`: default formatting, 6 significant
/// digits, `%g`-style with trailing zeros removed.
fn format_stream_double(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0".to_owned()
        } else {
            "0".to_owned()
        };
    }
    if !value.is_finite() {
        return if value.is_nan() {
            if value.is_sign_negative() {
                "-nan".to_owned()
            } else {
                "nan".to_owned()
            }
        } else if value > 0.0 {
            "inf".to_owned()
        } else {
            "-inf".to_owned()
        };
    }
    // Round to 6 significant digits through scientific notation, then
    // choose fixed vs scientific like %g (exponent < -4 or >= 6).
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..6).contains(&exponent) {
        let decimals = (5 - exponent).max(0) as usize;
        let fixed = format!("{value:.decimals$}");
        trim_g_zeros(&fixed)
    } else {
        let mantissa = trim_g_zeros(mantissa);
        format!("{mantissa}e{exponent:+03}")
    }
}

fn trim_g_zeros(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text.to_owned()
    }
}

/// The `.otfi` fields `GraphicManager::loadOTFI` reads from the `DatSpr`
/// node (legacy clients only; defaults name `Tibia.dat`/`Tibia.spr`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Otfi {
    pub extended: bool,
    pub transparency: bool,
    pub frame_durations: bool,
    pub frame_groups: bool,
    pub metadata_file: String,
    pub sprites_file: String,
}

impl Default for Otfi {
    fn default() -> Self {
        Self {
            extended: false,
            transparency: false,
            frame_durations: false,
            frame_groups: false,
            metadata_file: "Tibia.dat".to_owned(),
            sprites_file: "Tibia.spr".to_owned(),
        }
    }
}

impl Otfi {
    /// Extract from a parsed `.otfi` document. The original errors with
    /// `'DatSpr' tag not found` when the document is empty or lacks the
    /// node, and the four bool fields are required (`valueAt<bool>`
    /// throws when missing or uncastable).
    pub fn from_document(document: &OtmlNode) -> Result<Self> {
        if document.size() == 0 || !document.has_child_at("DatSpr") {
            return Err(Error::Message("'DatSpr' tag not found".to_owned()));
        }
        let node = document.at("DatSpr")?;
        Ok(Self {
            extended: node.value_at_bool("extended")?,
            transparency: node.value_at_bool("transparency")?,
            frame_durations: node.value_at_bool("frame-durations")?,
            frame_groups: node.value_at_bool("frame-groups")?,
            metadata_file: node.value_at_string_or("metadata-file", "Tibia.dat"),
            sprites_file: node.value_at_string_or("sprites-file", "Tibia.spr"),
        })
    }

    /// `loadOTFI` over a client directory: the first `*.otfi` file wins;
    /// without one, the defaults apply. File names are resolved against
    /// the directory.
    pub fn load_from_dir(directory: &Path) -> Result<(Self, PathBuf, PathBuf)> {
        let mut otfi = Self::default();
        if let Ok(entries) = std::fs::read_dir(directory) {
            let mut names: Vec<PathBuf> = entries
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                // wxDir's "*.otfi" also matches a file named just
                // ".otfi", which Path::extension reports as none.
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy().ends_with(".otfi"))
                        && path.is_file()
                })
                .collect();
            names.sort();
            if let Some(path) = names.first() {
                otfi = Self::from_document(&parse_file(path)?)?;
            }
        }
        let metadata = directory.join(&otfi.metadata_file);
        let sprites = directory.join(&otfi.sprites_file);
        Ok((otfi, metadata, sprites))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
// comment
DatSpr
  extended: true
  transparency: false
  frame-durations: true
  frame-groups: false
  metadata-file: Tibia.dat
  sprites-file: custom.spr
Empty:
Null: ~
List
  - one
  - two
Inline: [a, b, c]
";

    #[test]
    fn parse_and_emit_roundtrip() {
        let doc = parse(SAMPLE, "test.otfi").unwrap();
        let dat_spr = doc.at("DatSpr").unwrap();
        assert!(!dat_spr.is_unique());
        assert!(dat_spr.value_at_bool("extended").unwrap());
        assert!(!dat_spr.value_at_bool("transparency").unwrap());
        assert_eq!(
            dat_spr.value_at_string("sprites-file").unwrap(),
            "custom.spr"
        );
        assert_eq!(dat_spr.source(), "test.otfi:2");
        assert_eq!(dat_spr.at("extended").unwrap().source(), "test.otfi:3");
        assert!(doc.at("Empty").unwrap().is_unique());
        assert_eq!(doc.at("Empty").unwrap().raw_value(), "");
        // Null children are invisible to get/at but counted in size.
        assert!(doc.get("Null").is_none());
        assert_eq!(doc.size(), 5);
        assert_eq!(doc.children().len(), 4);
        let list = doc.at("List").unwrap();
        assert_eq!(list.children().len(), 2);
        assert_eq!(list.value_at_index_string(1).unwrap(), "two");
        // Inline list bug: the first token repeats.
        let inline = doc.at("Inline").unwrap();
        let values: Vec<String> = inline
            .children()
            .iter()
            .map(|child| child.value_string())
            .collect();
        assert_eq!(values, ["a", "a", "a"]);

        let emitted = emit_document(&doc);
        assert_eq!(
            emitted,
            "DatSpr\n  extended: true\n  transparency: false\n  \
             frame-durations: true\n  frame-groups: false\n  \
             metadata-file: Tibia.dat\n  sprites-file: custom.spr\n\
             Empty:\nNull: ~\nList\n  - one\n  - two\nInline:\n  - a\n  - a\n  - a\n"
        );
        // Emitted form parses back to the same tree shape.
        let reparsed = parse(&emitted, "test.otfi").unwrap();
        assert_eq!(emit_document(&reparsed), emitted);
    }

    #[test]
    fn otfi_extraction_and_defaults() {
        let doc = parse(SAMPLE, "test.otfi").unwrap();
        let otfi = Otfi::from_document(&doc).unwrap();
        assert!(otfi.extended && otfi.frame_durations);
        assert_eq!(otfi.sprites_file, "custom.spr");

        let missing = parse("Other\n  x: 1\n", "x.otfi").unwrap();
        assert_eq!(
            Otfi::from_document(&missing).unwrap_err().to_string(),
            "'DatSpr' tag not found"
        );
        // Required bool missing: at() error carries the node source.
        let partial = parse("DatSpr\n  extended: true\n", "x.otfi").unwrap();
        let error = Otfi::from_document(&partial).unwrap_err().to_string();
        assert!(
            error.contains("child node with tag 'transparency' not found"),
            "{error}"
        );
        assert!(error.starts_with("OTML error in 'x.otfi:1':"), "{error}");

        let dir = std::env::temp_dir().join(format!("rme-otml-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (otfi, metadata, sprites) = Otfi::load_from_dir(&dir).unwrap();
        assert_eq!(otfi, Otfi::default());
        assert_eq!(metadata, dir.join("Tibia.dat"));
        assert_eq!(sprites, dir.join("Tibia.spr"));
        std::fs::write(dir.join("client.otfi"), SAMPLE).unwrap();
        let (otfi, _, sprites) = Otfi::load_from_dir(&dir).unwrap();
        assert!(otfi.extended);
        assert_eq!(sprites, dir.join("custom.spr"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn multiline_block_scalars() {
        let doc = parse(
            "Keep: |\n  line one\n  line two\nStrip: |-\n  a\n\n  b\nNext: 1\n",
            "m",
        )
        .unwrap();
        assert_eq!(doc.at("Keep").unwrap().raw_value(), "line one\nline two\n");
        assert_eq!(doc.at("Strip").unwrap().raw_value(), "a\n\nb");
        assert_eq!(doc.at("Next").unwrap().raw_value(), "1");
        let emitted = emit_document(&doc);
        assert_eq!(
            emitted,
            "Keep: |\n  line one\n  line two\nStrip: |-\n  a\n  \n  b\nNext: 1\n"
        );
        let reparsed = parse(&emitted, "m").unwrap();
        assert_eq!(
            reparsed.at("Keep").unwrap().raw_value(),
            "line one\nline two\n"
        );
        assert_eq!(reparsed.at("Strip").unwrap().raw_value(), "a\n\nb");

        // |+ keeps every trailing newline; deeper indent is content.
        let doc = parse("Deep: |+\n    indented\n  x\n\n\nAfter: 2\n", "m").unwrap();
        assert_eq!(doc.at("Deep").unwrap().raw_value(), "  indented\nx\n\n\n");
        assert_eq!(doc.at("After").unwrap().raw_value(), "2");
        let emitted = emit_document(&doc);
        let reparsed = parse(&emitted, "m").unwrap();
        assert_eq!(
            reparsed.at("Deep").unwrap().raw_value(),
            "  indented\nx\n\n\n"
        );
    }

    #[test]
    fn indentation_errors() {
        assert_eq!(
            parse("\ttag: 1\n", "f").unwrap_err().to_string(),
            "OTML error in 'f' at line 1: indentation with tabs are not allowed"
        );
        assert_eq!(
            parse(" tag: 1\n", "f").unwrap_err().to_string(),
            "OTML error in 'f' at line 1: must indent every 2 spaces"
        );
        assert_eq!(
            parse("a\n    b: 1\n", "f").unwrap_err().to_string(),
            "OTML error in 'f' at line 2: invalid indentation depth, are you indenting correctly?"
        );
        // Blank and comment lines still validate indentation.
        assert!(parse("   \na: 1\n", "f").is_err());
        assert!(parse("\t// comment\na: 1\n", "f").is_err());
        // First line indented: original crashes, we error.
        assert!(parse("  a: 1\n", "f").is_err());
        // Empty document emits just a newline.
        let doc = parse("", "f").unwrap();
        assert_eq!(doc.size(), 0);
        assert_eq!(emit_document(&doc), "\n");
        assert_eq!(create_document().tag(), "doc");
    }

    #[test]
    fn unique_collision_copy_merge_bugs() {
        // Later unique sibling replaces earlier ones and removes the rest.
        let doc = parse("a: 1\na: 2\nb: 3\na: 4\n", "f").unwrap();
        let tags: Vec<&str> = doc.children().iter().map(|c| c.tag()).collect();
        assert_eq!(tags, ["a", "b"]);
        assert_eq!(doc.at("a").unwrap().raw_value(), "4");

        // Non-unique duplicates coexist until a unique one arrives.
        let doc = parse("a\n  x: 1\na\n  y: 2\na: 3\n", "f").unwrap();
        assert_eq!(doc.size(), 1);
        assert_eq!(doc.at("a").unwrap().raw_value(), "3");
        assert_eq!(doc.at("a").unwrap().size(), 0);

        // Both childed (inline list on the new node): old value wins,
        // children are lost, later-parsed children survive.
        let doc = parse("a\n  x: 1\na: [p, q]\n  y: 2\n", "f").unwrap();
        let a = doc.at("a").unwrap();
        assert_eq!(a.raw_value(), "");
        assert_eq!(a.size(), 1);
        assert_eq!(a.at("y").unwrap().raw_value(), "2");

        // copy() never carries children; merge() duplicates non-unique
        // own children and takes only tag/source from the argument.
        let mut parent = OtmlNode::create("p", false);
        parent.add_child(OtmlNode::create("kid", false));
        parent.write_at_string("uniq", "v");
        let mut copied = OtmlNode::default();
        copied.copy(&parent);
        assert_eq!(copied.tag(), "p");
        assert_eq!(copied.size(), 0);

        let mut merged = parent.clone_node();
        merged.merge(&OtmlNode::create_value("other", "ignored"));
        assert_eq!(merged.tag(), "other");
        assert_eq!(merged.raw_value(), "");
        // kid duplicated, uniq replaced by its clone.
        let tags: Vec<&str> = merged.children().iter().map(|c| c.tag()).collect();
        assert_eq!(tags, ["kid", "uniq", "kid"]);

        // clone() collapses duplicate unique siblings via addChild.
        let mut raw = OtmlNode::create("r", false);
        raw.children.push(OtmlNode::create_value("u", "1"));
        raw.children.push(OtmlNode::create_value("u", "2"));
        let clone = raw.clone_node();
        assert_eq!(clone.size(), 1);
        assert_eq!(clone.at("u").unwrap().raw_value(), "2");
    }

    #[test]
    fn casts_and_writes() {
        let node = |value: &str| OtmlNode::create_value("t", value);
        assert!(node("true").value_bool().unwrap());
        assert!(node("yes").value_bool().is_err());
        assert_eq!(node("").value_i64().unwrap(), 0);
        assert_eq!(node("-").value_i64().unwrap(), 0);
        assert_eq!(node("-42").value_i32().unwrap(), -42);
        assert!(node("4-2").value_i64().is_err());
        assert!(node("1.5").value_i64().is_err());
        assert_eq!(node("99999999999999999999").value_i64().unwrap(), i64::MAX);
        // (int)long wrap.
        assert_eq!(node("4294967297").value_i32().unwrap(), 1);
        assert_eq!(node("1.5").value_f64().unwrap(), 1.5);
        assert_eq!(node("12").value_f64().unwrap(), 12.0);
        assert_eq!(node("").value_f64().unwrap(), 0.0);
        assert!(node(".5").value_f64().is_err());
        assert!(node("1.").value_f64().is_err());
        assert!(node("1.2.3").value_f64().is_err());
        assert_eq!(node("x").value_char().unwrap(), b'x');
        assert!(node("xy").value_char().is_err());

        // Quoted strings: the original's regex replaces are identities,
        // so backslash sequences survive unquoting verbatim.
        assert_eq!(node("\"a\\\"b\"").value_string(), "a\\\"b");
        assert_eq!(node("\"a\\tb\"").value_string(), "a\\tb");
        assert_eq!(node("\"a\\\\b\"").value_string(), "a\\\\b");
        assert_eq!(node("\"a\tb\"").value_string(), "a\tb");
        assert_eq!(node("\"").value_string(), "");
        assert_eq!(node("plain").value_string(), "plain");

        // Defaults: missing/null child vs uncastable present child.
        let doc = parse("a: ~\nb: notbool\n", "f").unwrap();
        assert!(doc.value_at_bool_or("a", true).unwrap());
        assert!(doc.value_at_bool_or("missing", true).unwrap());
        assert!(doc.value_at_bool_or("b", true).is_err());
        assert_eq!(doc.value_at_index_string_or(0, "def"), "");
        assert_eq!(doc.value_at_index_string_or(9, "def"), "def");

        // write<T> stream formatting.
        let mut node = OtmlNode::create("w", false);
        node.write_bool(true);
        assert_eq!(node.raw_value(), "true");
        node.write_f64(1.5);
        assert_eq!(node.raw_value(), "1.5");
        node.write_f64(100000.0);
        assert_eq!(node.raw_value(), "100000");
        node.write_f64(1000000.0);
        assert_eq!(node.raw_value(), "1e+06");
        node.write_f64(0.000012345678);
        assert_eq!(node.raw_value(), "1.23457e-05");
        node.write_f64(1234567.0);
        assert_eq!(node.raw_value(), "1.23457e+06");
        node.write_at_i64("count", 7);
        node.write_at_i64("count", 8);
        assert_eq!(node.value_at_i32("count").unwrap(), 8);
        assert_eq!(node.size(), 1);
    }

    #[test]
    fn audit_quirks_and_byte_roundtrip() {
        // A dash node is unique iff its line contains a colon anywhere
        // (dotsPos is computed before the dash branch).
        let doc = parse("List\n  - a: b\n  - plain\n", "f").unwrap();
        let list = doc.at("List").unwrap();
        assert!(list.get_index(0).unwrap().is_unique());
        assert_eq!(list.get_index(0).unwrap().raw_value(), "a: b");
        assert!(!list.get_index(1).unwrap().is_unique());

        // Empty inline list still yields one (empty) child; "[,]" two.
        let doc = parse("Empty: []\nPair: [,]\n", "f").unwrap();
        assert_eq!(doc.at("Empty").unwrap().size(), 1);
        assert_eq!(
            doc.at("Empty").unwrap().value_at_index_string(0).unwrap(),
            ""
        );
        assert_eq!(doc.at("Pair").unwrap().size(), 2);

        // "-.5" is a valid double (the dot is not at position 0);
        // overflow reads as infinity like atof.
        let node = |value: &str| OtmlNode::create_value("t", value);
        assert_eq!(node("-.5").value_f64().unwrap(), -0.5);
        assert!(node("-.").value_f64().is_err());
        assert_eq!(node(&"9".repeat(400)).value_f64().unwrap(), f64::INFINITY);
        assert_eq!(node("-99999999999999999999").value_i64().unwrap(), i64::MIN);

        // Stream formatting keeps the sign of NaN.
        let mut node = OtmlNode::create("w", false);
        node.write_f64(f64::NAN.copysign(-1.0));
        assert_eq!(node.raw_value(), "-nan");
        node.write_f64(f64::NEG_INFINITY);
        assert_eq!(node.raw_value(), "-inf");

        // Multiline emit preserves non-ASCII characters as code points
        // (the byte loop used to split UTF-8 into Latin-1 chars).
        let mut doc = create_document();
        let mut child = OtmlNode::create("Note", true);
        child.set_value("caf\u{e9}\nsecond");
        doc.add_child(child);
        assert_eq!(emit_document(&doc), "Note: |-\n  caf\u{e9}\n  second\n");

        // parse_file/save_document roundtrip is byte-exact for
        // non-ASCII bytes, and save sets the source even on failure.
        let dir = std::env::temp_dir().join(format!("rme-otml-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("client.otfi");
        let original: &[u8] = b"DatSpr\n  name: caf\xe9 \xc3\xa9\n";
        std::fs::write(&path, original).unwrap();
        let mut parsed = parse_file(&path).unwrap();
        let out = dir.join("out.otfi");
        assert!(save_document(&mut parsed, &out));
        assert_eq!(std::fs::read(&out).unwrap(), original);
        let missing = dir.join("no-such-dir").join("x.otfi");
        assert!(!save_document(&mut parsed, &missing));
        assert_eq!(parsed.source(), missing.display().to_string());
        std::fs::remove_dir_all(&dir).ok();
    }
}
