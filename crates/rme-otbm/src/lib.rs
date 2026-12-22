//! Lossless handling of the binary node format used by OTBM maps.
//!
//! The original C++ editor represents an OTBM file as a four-byte identifier
//! followed by a tree of nodes. A node starts with `0xFE`, contains an opaque
//! payload, optionally contains child nodes, and ends with `0xFF`. Payload
//! bytes `0xFD`, `0xFE`, and `0xFF` are escaped by prefixing them with `0xFD`.
//!
//! Keeping the payload opaque at this layer is deliberate: unknown node types
//! and attributes survive a parse/serialize cycle while the semantic map model
//! is ported incrementally above it.

use std::fmt;

pub const NODE_START: u8 = 0xFE;
pub const NODE_END: u8 = 0xFF;
pub const ESCAPE: u8 = 0xFD;
pub const OTBM_IDENTIFIER: [u8; 4] = *b"OTBM";
pub const WILDCARD_IDENTIFIER: [u8; 4] = [0, 0, 0, 0];

const MAX_DEPTH: usize = 512;

pub mod node_type {
    pub const ROOT: u8 = 0;
    pub const MAP_DATA: u8 = 2;
    pub const ITEM_DEF: u8 = 3;
    pub const TILE_AREA: u8 = 4;
    pub const TILE: u8 = 5;
    pub const ITEM: u8 = 6;
    pub const TILE_SQUARE: u8 = 7;
    pub const TILE_REF: u8 = 8;
    pub const SPAWNS: u8 = 9;
    pub const SPAWN_AREA: u8 = 10;
    pub const MONSTER: u8 = 11;
    pub const TOWNS: u8 = 12;
    pub const TOWN: u8 = 13;
    pub const HOUSE_TILE: u8 = 14;
    pub const WAYPOINTS: u8 = 15;
    pub const WAYPOINT: u8 = 16;
    pub const SPAWN_NPC_AREA: u8 = 17;
    pub const SPAWNS_NPC: u8 = 18;
    pub const TILE_ZONE: u8 = 19;
}

pub mod attribute {
    pub const DESCRIPTION: u8 = 1;
    pub const EXT_FILE: u8 = 2;
    pub const TILE_FLAGS: u8 = 3;
    pub const ACTION_ID: u8 = 4;
    pub const UNIQUE_ID: u8 = 5;
    pub const TEXT: u8 = 6;
    pub const DESC: u8 = 7;
    pub const TELE_DEST: u8 = 8;
    pub const ITEM: u8 = 9;
    pub const DEPOT_ID: u8 = 10;
    pub const EXT_SPAWN_MONSTER_FILE: u8 = 11;
    pub const RUNE_CHARGES: u8 = 12;
    pub const EXT_HOUSE_FILE: u8 = 13;
    pub const HOUSE_DOOR_ID: u8 = 14;
    pub const COUNT: u8 = 15;
    pub const DURATION: u8 = 16;
    pub const DECAYING_STATE: u8 = 17;
    pub const WRITTEN_DATE: u8 = 18;
    pub const WRITTEN_BY: u8 = 19;
    pub const SLEEPER_GUID: u8 = 20;
    pub const SLEEP_START: u8 = 21;
    pub const CHARGES: u8 = 22;
    pub const EXT_SPAWN_NPC_FILE: u8 = 23;
    pub const EXT_ZONE_FILE: u8 = 24;
    pub const ATTRIBUTE_MAP: u8 = 128;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooShort { actual: usize },
    InvalidIdentifier { actual: [u8; 4] },
    ExpectedNodeStart { offset: usize, actual: Option<u8> },
    UnexpectedByte { offset: usize, actual: u8 },
    PrematureEnd { offset: usize },
    TrailingBytes { offset: usize },
    MaxDepthExceeded { offset: usize },
    InvalidHeader(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort { actual } => {
                write!(f, "file is too short: {actual} bytes, expected at least 5")
            }
            Self::InvalidIdentifier { actual } => {
                write!(f, "invalid OTBM identifier: {actual:02X?}")
            }
            Self::ExpectedNodeStart { offset, actual } => write!(
                f,
                "expected node start 0xFE at offset {offset}, found {actual:?}"
            ),
            Self::UnexpectedByte { offset, actual } => {
                write!(f, "unexpected byte 0x{actual:02X} at offset {offset}")
            }
            Self::PrematureEnd { offset } => {
                write!(f, "unexpected end of file at offset {offset}")
            }
            Self::TrailingBytes { offset } => {
                write!(f, "trailing bytes after root node at offset {offset}")
            }
            Self::MaxDepthExceeded { offset } => {
                write!(f, "node nesting exceeds {MAX_DEPTH} at offset {offset}")
            }
            Self::InvalidHeader(message) => write!(f, "invalid OTBM header: {message}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    /// Unescaped payload. By OTBM convention, the first byte is the node type.
    pub payload: Vec<u8>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(payload: impl Into<Vec<u8>>) -> Self {
        Self {
            payload: payload.into(),
            children: Vec::new(),
        }
    }

    pub fn node_type(&self) -> Option<u8> {
        self.payload.first().copied()
    }

    pub fn cursor(&self) -> Cursor<'_> {
        Cursor::new(&self.payload)
    }

    /// Serializes this node (start byte, escaped payload, children, end
    /// byte) without a file identifier — the form the live protocol embeds
    /// tile nodes in.
    pub fn serialize_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.serialize(&mut out);
        out
    }

    fn serialize(&self, out: &mut Vec<u8>) {
        out.push(NODE_START);
        for &byte in &self.payload {
            if matches!(byte, ESCAPE | NODE_START | NODE_END) {
                out.push(ESCAPE);
            }
            out.push(byte);
        }
        for child in &self.children {
            child.serialize(out);
        }
        out.push(NODE_END);
    }

    fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Node)) {
        visit(self);
        for child in &self.children {
            child.walk(visit);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub identifier: [u8; 4],
    pub root: Node,
}

impl Document {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        Self::parse_with_identifiers(bytes, &[OTBM_IDENTIFIER, WILDCARD_IDENTIFIER])
    }

    /// Parses the same node-tree container with another four-byte identifier,
    /// e.g. `OTBI` for `items.otb` or `OTMM` for minimap files.
    pub fn parse_with_identifiers(bytes: &[u8], accepted: &[[u8; 4]]) -> Result<Self> {
        if bytes.len() < 5 {
            return Err(Error::TooShort {
                actual: bytes.len(),
            });
        }

        let identifier = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if !accepted.contains(&identifier) {
            return Err(Error::InvalidIdentifier { actual: identifier });
        }

        let mut offset = 4;
        let root = parse_node(bytes, &mut offset, 0)?;
        if offset != bytes.len() {
            return Err(Error::TrailingBytes { offset });
        }

        Ok(Self { identifier, root })
    }

    /// Serializes using canonical escaping. The decoded node tree is
    /// preserved exactly; redundant escapes in the input are normalized.
    pub fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4096);
        out.extend_from_slice(&self.identifier);
        self.root.serialize(&mut out);
        out
    }

    pub fn summary(&self) -> Result<Summary> {
        summarize(self)
    }
}

/// Streaming node reader mirroring the original's `BinaryNode`
/// over a `MemoryNodeFileReadHandle` (`filehandle.cpp`): a node's
/// payload is read only when the node is visited, children are
/// visited one at a time, and a syntax error or premature end
/// stops the traversal instead of failing it — the caller keeps
/// whatever was read so far (`IOMapOTBM::loadMap` returns true
/// with a partial map; the memory handle's `isOk()` is always
/// true, so not even a final warning is emitted). Bytes after
/// the subtree the caller stops at are never read.
///
/// This is the classified (original-shaped) load path;
/// [`Document::parse`] stays the strict whole-tree parse the
/// preservational load and the CLI verifiers use.
#[derive(Debug)]
pub struct NodeStream<'a> {
    bytes: &'a [u8],
    offset: usize,
    /// `last_was_start`: the last payload read ended at a child
    /// node's start marker (consumed) rather than its own end.
    last_was_start: bool,
    /// `error_code != FILE_NO_ERROR`: `advance()` returns null
    /// from here on, unwinding every open loop.
    failed: bool,
}

impl<'a> NodeStream<'a> {
    /// Validates the prefix the way `IOMapOTBM::loadMap` does
    /// before constructing the memory handle: at least five
    /// bytes, a known identifier, then the root node start.
    pub fn open(bytes: &'a [u8]) -> Result<([u8; 4], Self)> {
        if bytes.len() < 5 {
            return Err(Error::TooShort {
                actual: bytes.len(),
            });
        }
        let identifier = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if identifier != OTBM_IDENTIFIER && identifier != WILDCARD_IDENTIFIER {
            return Err(Error::InvalidIdentifier { actual: identifier });
        }
        if bytes[4] != NODE_START {
            return Err(Error::ExpectedNodeStart {
                offset: 4,
                actual: Some(bytes[4]),
            });
        }
        Ok((
            identifier,
            Self {
                bytes,
                // The root start marker is already consumed, as
                // in `MemoryNodeFileReadHandle::getRootNode`.
                offset: 5,
                last_was_start: true,
                failed: false,
            },
        ))
    }

    /// Whether a syntax error or premature end stopped the
    /// traversal (the original's `error_code`).
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// `BinaryNode::load` for the root node: its payload, up to
    /// the first child start or the root end.
    pub fn root_payload(&mut self) -> Vec<u8> {
        self.load_payload()
    }

    /// `BinaryNode::getChild` reduced to the child's payload:
    /// `None` when the parent node ended without children.
    /// After a premature end `last_was_start` keeps its stale
    /// value in the original, so an empty payload comes back
    /// once and the caller's type check rejects it.
    pub fn child_payload(&mut self) -> Option<Vec<u8>> {
        if !self.last_was_start {
            return None;
        }
        Some(self.load_payload())
    }

    /// The children of the node whose payload was just read, as
    /// materialised subtrees, in file order. Materialising a
    /// whole subtree before the caller processes it matches the
    /// original's visit order for everything the semantic load
    /// can observe: a syntax error or premature end inside a
    /// subtree keeps the nodes before it (the partial node
    /// included) and drops everything after, exactly as the
    /// original's `advance()` unwinding does.
    ///
    /// A premature end inside a payload leaves `last_was_start`
    /// stale-true, so the original's `getChild()` on that node
    /// hands the caller one empty child node (its own `load()`
    /// hits the same premature end) and the caller's type check
    /// rejects it with that level's "invalid type" warning.
    /// That empty node is materialised here as a childless
    /// empty-payload node, at every nesting level; whether the
    /// warning fires stays the caller's business, exactly as in
    /// the original, where loops that `continue` before
    /// `getChild()` (no base coordinate, duplicate tile,
    /// unknown node type, failed container attributes) never
    /// see it. No loop calls `getChild()` on the empty node
    /// itself — its type check fails first — so it gets no
    /// empty child of its own.
    pub fn child_subtrees(&mut self) -> Vec<Node> {
        self.collect_children(0)
    }

    fn load_payload(&mut self) -> Vec<u8> {
        let mut payload = Vec::new();
        loop {
            let Some(&byte) = self.bytes.get(self.offset) else {
                // `FILE_PREMATURE_END`; `last_was_start` is left
                // untouched, as in the original.
                self.failed = true;
                return payload;
            };
            self.offset += 1;
            match byte {
                NODE_START => {
                    self.last_was_start = true;
                    return payload;
                }
                NODE_END => {
                    self.last_was_start = false;
                    return payload;
                }
                ESCAPE => match self.bytes.get(self.offset) {
                    Some(&escaped) => {
                        payload.push(escaped);
                        self.offset += 1;
                    }
                    None => {
                        self.failed = true;
                        return payload;
                    }
                },
                _ => payload.push(byte),
            }
        }
    }

    fn subtree(&mut self, depth: usize) -> Node {
        let payload = self.load_payload();
        let children = if self.failed {
            // Premature end inside this payload (see
            // `child_subtrees`): one empty child. `load_payload`
            // is only entered past a node-start marker, so
            // `last_was_start` is stale-true here.
            vec![Node::new(Vec::new())]
        } else if depth > MAX_DEPTH {
            // The original recurses in `advance()` and would
            // overflow the stack; stop the traversal instead.
            self.failed = true;
            Vec::new()
        } else {
            self.collect_children(depth + 1)
        };
        Node { payload, children }
    }

    fn collect_children(&mut self, depth: usize) -> Vec<Node> {
        if self.failed {
            // The parent payload itself hit a premature end
            // (only reachable from `child_subtrees`): the same
            // single empty child `getChild()` would hand out.
            // A syntax error also sets `failed`, but with
            // `last_was_start` false, and never reaches here.
            return if self.last_was_start {
                vec![Node::new(Vec::new())]
            } else {
                Vec::new()
            };
        }
        if !self.last_was_start {
            return Vec::new();
        }
        let mut children = vec![self.subtree(depth)];
        loop {
            if self.failed {
                return children;
            }
            // `BinaryNode::advance`: the byte after a finished
            // child decides between the next sibling and the
            // parent's end. Running out of bytes here is not an
            // error in the original (the cache renew just fails
            // and every open loop unwinds silently).
            match self.bytes.get(self.offset) {
                Some(&NODE_START) => {
                    self.offset += 1;
                    children.push(self.subtree(depth));
                }
                Some(&NODE_END) => {
                    self.offset += 1;
                    self.last_was_start = false;
                    return children;
                }
                Some(_) => {
                    // `FILE_SYNTAX_ERROR`.
                    self.failed = true;
                    return children;
                }
                None => return children,
            }
        }
    }
}

fn parse_node(bytes: &[u8], offset: &mut usize, depth: usize) -> Result<Node> {
    if depth > MAX_DEPTH {
        return Err(Error::MaxDepthExceeded { offset: *offset });
    }

    match bytes.get(*offset) {
        Some(&NODE_START) => *offset += 1,
        actual => {
            return Err(Error::ExpectedNodeStart {
                offset: *offset,
                actual: actual.copied(),
            })
        }
    }

    let mut payload = Vec::new();
    loop {
        let Some(&byte) = bytes.get(*offset) else {
            return Err(Error::PrematureEnd { offset: *offset });
        };
        *offset += 1;

        match byte {
            ESCAPE => {
                let Some(&escaped) = bytes.get(*offset) else {
                    return Err(Error::PrematureEnd { offset: *offset });
                };
                payload.push(escaped);
                *offset += 1;
            }
            NODE_START => {
                // The start marker belongs to the first child; step back so
                // the child parser can consume it uniformly.
                *offset -= 1;
                break;
            }
            NODE_END => {
                return Ok(Node {
                    payload,
                    children: Vec::new(),
                });
            }
            _ => payload.push(byte),
        }
    }

    let mut children = Vec::new();
    loop {
        match bytes.get(*offset) {
            Some(&NODE_START) => children.push(parse_node(bytes, offset, depth + 1)?),
            Some(&NODE_END) => {
                *offset += 1;
                return Ok(Node { payload, children });
            }
            Some(&actual) => {
                return Err(Error::UnexpectedByte {
                    offset: *offset,
                    actual,
                })
            }
            None => return Err(Error::PrematureEnd { offset: *offset }),
        }
    }
}

/// Little-endian reader over one node's unescaped payload.
#[derive(Debug, Clone)]
pub struct Cursor<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.offset)
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    pub fn skip(&mut self, count: usize) -> Option<()> {
        if self.remaining() < count {
            return None;
        }
        self.offset += count;
        Some(())
    }

    pub fn u8(&mut self) -> Option<u8> {
        let value = *self.data.get(self.offset)?;
        self.offset += 1;
        Some(value)
    }

    pub fn u16(&mut self) -> Option<u16> {
        let bytes = self.take(2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub fn u32(&mut self) -> Option<u32> {
        let bytes = self.take(4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub fn u64(&mut self) -> Option<u64> {
        let bytes = self.take(8)?;
        Some(u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    pub fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        self.take(count)
    }

    /// OTBM strings are length-prefixed with a little-endian `u16`.
    /// The C++ editor treats them as byte strings; lossy UTF-8 is used here
    /// only for reporting, while the raw node payload remains untouched.
    pub fn string(&mut self) -> Option<String> {
        let bytes = self.string_bytes()?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn string_bytes(&mut self) -> Option<&'a [u8]> {
        let len = usize::from(self.u16()?);
        self.take(len)
    }

    pub fn long_string_bytes(&mut self) -> Option<&'a [u8]> {
        let len = usize::try_from(self.u32()?).ok()?;
        self.take(len)
    }

    pub fn position(&self) -> usize {
        self.offset
    }

    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.offset..]
    }

    pub fn take_rest(&mut self) -> &'a [u8] {
        let rest = self.rest();
        self.offset = self.data.len();
        rest
    }

    /// All payload bytes from `start` to the end, regardless of how far the
    /// cursor has advanced. Used to retain unparsed tails verbatim.
    pub fn slice_from(&self, start: usize) -> &'a [u8] {
        self.data.get(start..).unwrap_or(&[])
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(count)?;
        let slice = self.data.get(self.offset..end)?;
        self.offset = end;
        Some(slice)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub min_x: u32,
    pub min_y: u32,
    pub min_z: u8,
    pub max_x: u32,
    pub max_y: u32,
    pub max_z: u8,
}

impl Bounds {
    fn include(&mut self, x: u32, y: u32, z: u8) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.min_z = self.min_z.min(z);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y);
        self.max_z = self.max_z.max(z);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub otbm_version: u32,
    pub width: u16,
    pub height: u16,
    pub major_item_version: Option<u32>,
    pub minor_item_version: Option<u32>,
    pub descriptions: Vec<String>,
    pub spawn_monster_file: Option<String>,
    pub spawn_npc_file: Option<String>,
    pub house_file: Option<String>,
    pub zone_file: Option<String>,
    pub unknown_header_attributes: usize,
    pub tile_areas: usize,
    pub tiles: usize,
    pub house_tiles: usize,
    pub item_nodes: usize,
    pub towns: usize,
    pub waypoints: usize,
    pub bounds: Option<Bounds>,
}

fn summarize(document: &Document) -> Result<Summary> {
    let mut root = document.root.cursor();
    let root_type = root
        .u8()
        .ok_or(Error::InvalidHeader("root node has no type byte"))?;
    if root_type != node_type::ROOT && root_type != 1 {
        return Err(Error::InvalidHeader("root node type is not 0 or 1"));
    }

    let mut summary = Summary {
        otbm_version: root
            .u32()
            .ok_or(Error::InvalidHeader("missing OTBM version"))?,
        width: root.u16().ok_or(Error::InvalidHeader("missing width"))?,
        height: root.u16().ok_or(Error::InvalidHeader("missing height"))?,
        ..Summary::default()
    };

    if root.remaining() >= 8 {
        summary.major_item_version = root.u32();
        summary.minor_item_version = root.u32();
    }

    let map_data = document
        .root
        .children
        .iter()
        .find(|node| node.node_type() == Some(node_type::MAP_DATA))
        .ok_or(Error::InvalidHeader("missing OTBM_MAP_DATA child"))?;

    let mut header = map_data.cursor();
    let _ = header.u8();
    while let Some(attr) = header.u8() {
        match attr {
            attribute::DESCRIPTION => match header.string() {
                Some(value) => summary.descriptions.push(value),
                None => break,
            },
            attribute::EXT_SPAWN_MONSTER_FILE => summary.spawn_monster_file = header.string(),
            attribute::EXT_SPAWN_NPC_FILE => summary.spawn_npc_file = header.string(),
            attribute::EXT_HOUSE_FILE => summary.house_file = header.string(),
            attribute::EXT_ZONE_FILE => summary.zone_file = header.string(),
            _ => {
                // Unknown attributes have no self-describing length, so the
                // rest of this header cannot be decoded safely. The raw
                // payload is still preserved by Document.
                summary.unknown_header_attributes += 1;
                break;
            }
        }
    }

    document.root.walk(&mut |node| match node.node_type() {
        Some(node_type::TILE_AREA) => summary.tile_areas += 1,
        Some(node_type::TILE) => summary.tiles += 1,
        Some(node_type::HOUSE_TILE) => summary.house_tiles += 1,
        Some(node_type::ITEM) => summary.item_nodes += 1,
        Some(node_type::TOWN) => summary.towns += 1,
        Some(node_type::WAYPOINT) => summary.waypoints += 1,
        _ => {}
    });

    for area in map_data
        .children
        .iter()
        .filter(|node| node.node_type() == Some(node_type::TILE_AREA))
    {
        let mut cursor = area.cursor();
        let _ = cursor.u8();
        let (Some(base_x), Some(base_y), Some(base_z)) = (cursor.u16(), cursor.u16(), cursor.u8())
        else {
            continue;
        };

        for tile in &area.children {
            if !matches!(
                tile.node_type(),
                Some(node_type::TILE) | Some(node_type::HOUSE_TILE)
            ) {
                continue;
            }
            let mut tile_cursor = tile.cursor();
            let _ = tile_cursor.u8();
            let (Some(dx), Some(dy)) = (tile_cursor.u8(), tile_cursor.u8()) else {
                continue;
            };
            let x = u32::from(base_x) + u32::from(dx);
            let y = u32::from(base_y) + u32::from(dy);
            match &mut summary.bounds {
                Some(bounds) => bounds.include(x, y, base_z),
                None => {
                    summary.bounds = Some(Bounds {
                        min_x: x,
                        min_y: y,
                        min_z: base_z,
                        max_x: x,
                        max_y: y,
                        max_z: base_z,
                    })
                }
            }
        }
    }

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_document() -> Document {
        let mut root_payload = vec![node_type::ROOT];
        root_payload.extend_from_slice(&3u32.to_le_bytes()); // OTBM version
        root_payload.extend_from_slice(&1024u16.to_le_bytes());
        root_payload.extend_from_slice(&1024u16.to_le_bytes());
        root_payload.extend_from_slice(&4u32.to_le_bytes());
        root_payload.extend_from_slice(&4u32.to_le_bytes());

        let mut map_data_payload = vec![node_type::MAP_DATA, attribute::DESCRIPTION];
        let description = b"test \xfd\xfe\xff map";
        map_data_payload.extend_from_slice(&(description.len() as u16).to_le_bytes());
        map_data_payload.extend_from_slice(description);
        map_data_payload.push(attribute::EXT_HOUSE_FILE);
        map_data_payload.extend_from_slice(&9u16.to_le_bytes());
        map_data_payload.extend_from_slice(b"house.xml");

        let mut area_payload = vec![node_type::TILE_AREA];
        area_payload.extend_from_slice(&100u16.to_le_bytes());
        area_payload.extend_from_slice(&200u16.to_le_bytes());
        area_payload.push(7);

        let tile = Node {
            payload: vec![node_type::TILE, 1, 2, attribute::TILE_FLAGS, 1, 0, 0, 0],
            children: vec![Node::new(vec![node_type::ITEM, 0x34, 0x12])],
        };
        let house_tile = Node::new(vec![node_type::HOUSE_TILE, 3, 4, 42, 0, 0, 0]);

        let towns = Node {
            payload: vec![node_type::TOWNS],
            children: vec![Node::new(vec![node_type::TOWN, 1, 0, 0, 0])],
        };

        Document {
            identifier: OTBM_IDENTIFIER,
            root: Node {
                payload: root_payload,
                children: vec![Node {
                    payload: map_data_payload,
                    children: vec![
                        Node {
                            payload: area_payload,
                            children: vec![tile, house_tile],
                        },
                        towns,
                    ],
                }],
            },
        }
    }

    #[test]
    fn roundtrip_preserves_tree_and_escaped_bytes() {
        let document = synthetic_document();
        let bytes = document.serialize();
        assert!(bytes.windows(2).any(|pair| pair == [ESCAPE, NODE_START]));
        assert!(bytes.windows(2).any(|pair| pair == [ESCAPE, NODE_END]));
        assert_eq!(Document::parse(&bytes).unwrap(), document);
    }

    #[test]
    fn summary_reads_header_and_counts() {
        let summary = synthetic_document().summary().unwrap();
        assert_eq!(summary.otbm_version, 3);
        assert_eq!((summary.width, summary.height), (1024, 1024));
        assert_eq!(summary.house_file.as_deref(), Some("house.xml"));
        assert_eq!(summary.tile_areas, 1);
        assert_eq!(summary.tiles, 1);
        assert_eq!(summary.house_tiles, 1);
        assert_eq!(summary.item_nodes, 1);
        assert_eq!(summary.towns, 1);
        assert_eq!(
            summary.bounds,
            Some(Bounds {
                min_x: 101,
                min_y: 202,
                min_z: 7,
                max_x: 103,
                max_y: 204,
                max_z: 7,
            })
        );
    }

    #[test]
    fn rejects_wrong_identifier_and_trailing_bytes() {
        assert!(matches!(
            Document::parse(b"NOPE\xfe\x00\xff"),
            Err(Error::InvalidIdentifier { .. })
        ));

        let mut bytes = synthetic_document().serialize();
        bytes.push(0);
        assert!(matches!(
            Document::parse(&bytes),
            Err(Error::TrailingBytes { .. })
        ));
    }

    #[test]
    fn accepts_wildcard_identifier_used_by_old_maps() {
        let mut document = synthetic_document();
        document.identifier = WILDCARD_IDENTIFIER;
        assert_eq!(Document::parse(&document.serialize()).unwrap(), document);
    }

    #[test]
    fn node_stream_partial_traversal() {
        let open_node = |payload: &[u8]| {
            let mut bytes = Node::new(payload.to_vec()).serialize_bytes();
            bytes.pop();
            bytes
        };
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(&[0, 4, 0, 0, 0]));
        bytes.extend(open_node(&[node_type::MAP_DATA]));
        bytes.extend(Node::new(vec![node_type::TOWNS]).serialize_bytes());
        // Syntax error between children drops the rest.
        bytes.push(0x00);
        bytes.extend(Node::new(vec![node_type::WAYPOINTS]).serialize_bytes());
        bytes.extend_from_slice(&[NODE_END, NODE_END]);
        let (identifier, mut stream) = NodeStream::open(&bytes).unwrap();
        assert_eq!(identifier, OTBM_IDENTIFIER);
        assert_eq!(stream.root_payload(), [0, 4, 0, 0, 0]);
        assert_eq!(stream.child_payload(), Some(vec![node_type::MAP_DATA]));
        let children = stream.child_subtrees();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].node_type(), Some(node_type::TOWNS));
        assert!(stream.failed());

        // Garbage after the map-data end is never read, and EOF
        // at a sibling boundary is not a failure.
        for tail in [&[NODE_END, 0x00, 0x42][..], &[][..]] {
            let mut bytes = b"OTBM".to_vec();
            bytes.extend(open_node(&[0]));
            bytes.extend(open_node(&[node_type::MAP_DATA]));
            bytes.extend(Node::new(vec![node_type::TOWNS]).serialize_bytes());
            bytes.extend_from_slice(tail);
            let (_, mut stream) = NodeStream::open(&bytes).unwrap();
            stream.root_payload();
            stream.child_payload();
            assert_eq!(stream.child_subtrees().len(), 1);
            assert!(!stream.failed());
        }

        // Premature end keeps the partial node's payload, and
        // the stale `last_was_start` materialises as one empty
        // child of the partial node.
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(&[0]));
        bytes.extend(open_node(&[node_type::MAP_DATA]));
        bytes.extend_from_slice(&[NODE_START, node_type::TILE_AREA, 100]);
        let (_, mut stream) = NodeStream::open(&bytes).unwrap();
        stream.root_payload();
        stream.child_payload();
        let children = stream.child_subtrees();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].payload, [node_type::TILE_AREA, 100]);
        assert_eq!(children[0].children, [Node::new(Vec::new())]);
        assert!(stream.failed());

        // The empty child appears at whatever depth the
        // premature end lands, and only there: intact ancestors
        // and siblings get none, and the empty node itself is
        // childless.
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(&[0]));
        bytes.extend(open_node(&[node_type::MAP_DATA]));
        bytes.extend(open_node(&[node_type::TILE_AREA, 100, 0, 100, 0, 7]));
        bytes.extend(Node::new(vec![node_type::TILE, 0, 0]).serialize_bytes());
        bytes.extend_from_slice(&[NODE_START, node_type::TILE, 1, 0]);
        let (_, mut stream) = NodeStream::open(&bytes).unwrap();
        stream.root_payload();
        stream.child_payload();
        let children = stream.child_subtrees();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].children.len(), 2);
        assert!(children[0].children[0].children.is_empty());
        assert_eq!(children[0].children[1].payload, [node_type::TILE, 1, 0]);
        assert_eq!(children[0].children[1].children, [Node::new(Vec::new())]);
        assert!(stream.failed());

        // Premature end inside the map-data payload itself:
        // `child_subtrees` is the one empty child.
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(&[0]));
        bytes.extend_from_slice(&[NODE_START, node_type::MAP_DATA]);
        let (_, mut stream) = NodeStream::open(&bytes).unwrap();
        stream.root_payload();
        assert_eq!(stream.child_payload(), Some(vec![node_type::MAP_DATA]));
        assert_eq!(stream.child_subtrees(), [Node::new(Vec::new())]);
        assert!(stream.failed());

        // A syntax error between siblings materialises no
        // empty node anywhere.
        let mut bytes = b"OTBM".to_vec();
        bytes.extend(open_node(&[0]));
        bytes.extend(open_node(&[node_type::MAP_DATA]));
        bytes.extend(Node::new(vec![node_type::TOWNS]).serialize_bytes());
        bytes.push(0x00);
        let (_, mut stream) = NodeStream::open(&bytes).unwrap();
        stream.root_payload();
        stream.child_payload();
        let children = stream.child_subtrees();
        assert_eq!(children.len(), 1);
        assert!(children[0].children.is_empty());
        assert!(stream.failed());

        // Prefix validation, as in `loadMap`.
        assert!(matches!(
            NodeStream::open(b"OTB"),
            Err(Error::TooShort { .. })
        ));
        assert!(matches!(
            NodeStream::open(b"NOPE\xfe"),
            Err(Error::InvalidIdentifier { .. })
        ));
        assert!(matches!(
            NodeStream::open(b"OTBM\x00"),
            Err(Error::ExpectedNodeStart { .. })
        ));
    }
}
