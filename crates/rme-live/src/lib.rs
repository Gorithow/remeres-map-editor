//! Live collaboration wire protocol (`live_packets.h`, `net_connection`,
//! `live_socket`, and the packet shapes `live_client`/`live_peer`/
//! `live_server` exchange).
//!
//! Framing: a little-endian `u32` payload size followed by the payload.
//! A payload is one or more packets back to back — both original parsers
//! loop `while (position < buffer.size())` over a received frame, so
//! [`decode_frame`] does the same. Strings are `u16` length + raw bytes
//! (kept as bytes here; the original treats them as UTF-8 at the edges).
//! Positions are `x:u16 y:u16 z:u8`. Tile payloads (node updates and
//! change lists) are OTBM tile nodes in the original's memory-stream
//! shape: the concatenated tile nodes plus a trailing node-end byte,
//! i.e. the children of an implicit root whose start byte is skipped.
//!
//! Deviations, all on inputs the original corrupts or crashes on:
//! strings longer than `u16::MAX` are an encode error (the original
//! truncates the length prefix but writes every byte), truncated or
//! oversized frames are errors instead of out-of-bounds reads, and
//! unknown packet types are reported instead of silently closing.

mod net_connection;
mod process_com;
mod rme_net;
mod session;
mod updater;

pub use net_connection::*;
pub use process_com::*;
pub use rme_net::*;
pub use session::*;
pub use updater::*;

use std::collections::BTreeMap;
use std::fmt;

use rme_core::{live_tile_node, parse_live_tile_node, LoadOptions, Position, Tile};
use rme_otbm::{Document, Node, NODE_END, NODE_START, WILDCARD_IDENTIFIER};

/// `__LIVE_NET_VERSION__` (`definitions.h`).
pub const LIVE_NET_VERSION: u32 = 5;
/// `__RME_VERSION_ID__` for editor 4.0.0: `major*10^7 + minor*10^5 +
/// subversion*10^3`. The server kicks clients whose hello carries a
/// different editor version.
pub const RME_VERSION_ID: u32 = 40_000_000;
/// Safety cap on one frame; the original allocates whatever the header
/// claims.
pub const MAX_FRAME_SIZE: usize = 64 * 1024 * 1024;

/// Packet type bytes (`live_packets.h`).
pub mod packet_type {
    pub const HELLO_FROM_CLIENT: u8 = 0x10;
    pub const READY_CLIENT: u8 = 0x11;
    pub const REQUEST_NODES: u8 = 0x20;
    pub const CHANGE_LIST: u8 = 0x21;
    pub const ADD_HOUSE: u8 = 0x23;
    pub const EDIT_HOUSE: u8 = 0x24;
    pub const REMOVE_HOUSE: u8 = 0x25;
    pub const CLIENT_TALK: u8 = 0x30;
    pub const CLIENT_UPDATE_CURSOR: u8 = 0x31;
    pub const HELLO_FROM_SERVER: u8 = 0x80;
    pub const KICK: u8 = 0x81;
    pub const ACCEPTED_CLIENT: u8 = 0x82;
    pub const CHANGE_CLIENT_VERSION: u8 = 0x83;
    pub const SERVER_TALK: u8 = 0x84;
    pub const NODE: u8 = 0x90;
    pub const CURSOR_UPDATE: u8 = 0x91;
    pub const START_OPERATION: u8 = 0x92;
    pub const UPDATE_OPERATION: u8 = 0x93;
    /// Defined but never sent or handled in the original.
    pub const CHAT_MESSAGE: u8 = 0x94;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A field ran past the end of the frame payload.
    Truncated,
    UnknownPacket(u8),
    /// A string (or tile stream) does not fit the `u16` length prefix.
    StringTooLong(usize),
    FrameTooLarge(usize),
    /// A tile stream was not a well-formed node sequence.
    InvalidTileStream(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "truncated live packet"),
            Self::UnknownPacket(kind) => write!(f, "unknown live packet type 0x{kind:02X}"),
            Self::StringTooLong(len) => {
                write!(
                    f,
                    "live string of {len} bytes exceeds the u16 length prefix"
                )
            }
            Self::FrameTooLarge(size) => write!(f, "live frame of {size} bytes is too large"),
            Self::InvalidTileStream(message) => write!(f, "invalid live tile stream: {message}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// `LiveCursor`: id, RGBA colour, position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveCursor {
    pub id: u32,
    pub color: [u8; 4],
    pub pos: Position,
}

/// One floor of a node update: the 4x4 tiles of the node at floor `z`,
/// indexed `x * 4 + y` like the original's `Floor::locs`. `None` is a
/// tile the sender had nothing on (the receiver clears it); a floor
/// whose tiles are all `None` is sent as a zero tile mask with no tile
/// stream, exactly like `sendFloor`.
#[derive(Debug, Clone, PartialEq)]
pub struct FloorUpdate {
    pub z: u8,
    pub tiles: [Option<Tile>; 16],
    /// Slots the sender marked present but whose tile node did not
    /// parse (`readTile` returned null): `receiveTile` adds no
    /// change for them, so the receiver keeps its existing tile
    /// instead of clearing it like an unsent slot. Never set on
    /// encode; a short tile stream (fewer nodes than mask bits,
    /// which dereferences null in the original) also lands here.
    pub unchanged: [bool; 16],
}

impl FloorUpdate {
    pub fn empty(z: u8) -> Self {
        Self {
            z,
            tiles: std::array::from_fn(|_| None),
            unchanged: [false; 16],
        }
    }

    fn tile_mask(&self) -> u16 {
        // `sendFloor` sends a tile only when `Tile::size() > 0`:
        // ground or items (the original also counts creatures,
        // spawns, NPCs and location counts, which live in the map
        // registries here and are not serialized either way). A
        // tile carrying only flags, a house id or zones is not
        // sent, so the receiver clears that slot.
        let mut mask = 0u16;
        for (index, tile) in self.tiles.iter().enumerate() {
            if tile
                .as_ref()
                .is_some_and(|tile| tile.ground.is_some() || !tile.items.is_empty())
            {
                mask |= 1 << index;
            }
        }
        mask
    }
}

/// `PACKET_NODE` payload: one 4x4 node column. `ndx`/`ndy` are node
/// coordinates (tile coordinates divided by 4); `underground` says the
/// request covered floors 8..15 rather than 0..7. Floors not listed
/// were not sent (the original only sends floors that exist and match
/// the requested mask).
#[derive(Debug, Clone, PartialEq)]
pub struct NodeUpdate {
    pub ndx: i32,
    pub ndy: i32,
    pub underground: bool,
    pub floors: Vec<FloorUpdate>,
}

/// Packs a node request/update index: `(ndx << 18) | (ndy << 4) |
/// underground`, the shape both `queryNode` and `sendNode` produce.
pub fn pack_node_index(ndx: i32, ndy: i32, underground: bool) -> u32 {
    ((ndx as u32) << 18) | ((ndy as u32) << 4) | u32::from(underground)
}

/// Inverse of [`pack_node_index`], as the original parsers extract it
/// (`ndx = ind >> 18`, `ndy = (ind >> 4) & 0x3FFF`, `underground =
/// ind & 1`).
pub fn unpack_node_index(ind: u32) -> (i32, i32, bool) {
    (
        (ind >> 18) as i32,
        ((ind >> 4) & 0x3FFF) as i32,
        ind & 1 != 0,
    )
}

/// Node index for the node containing a tile position
/// (`LiveClient::queryNode` shifts tile coordinates right by 2).
pub fn node_index_for_tile(x: i32, y: i32, underground: bool) -> u32 {
    pack_node_index(x >> 2, y >> 2, underground)
}

/// One live packet. String fields are raw bytes, as on the wire.
#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    HelloFromClient {
        rme_version: u32,
        net_version: u32,
        client_version: u32,
        name: Vec<u8>,
        password: Vec<u8>,
    },
    ReadyClient,
    /// Packed node indices, see [`pack_node_index`].
    RequestNodes(Vec<u32>),
    /// Changed tiles with absolute positions (`sendChanges`).
    ChangeList(Vec<(Position, Tile)>),
    /// House packets exist in the enum and the peer dispatch, but their
    /// handlers are empty in the original and nothing sends them; they
    /// carry no payload as far as any shipped code is concerned.
    AddHouse,
    EditHouse,
    RemoveHouse,
    ClientTalk(Vec<u8>),
    ClientUpdateCursor(LiveCursor),
    HelloFromServer {
        map_name: Vec<u8>,
        width: u16,
        height: u16,
    },
    Kick(Vec<u8>),
    AcceptedClient,
    ChangeClientVersion,
    ServerTalk {
        speaker: Vec<u8>,
        message: Vec<u8>,
    },
    Node(NodeUpdate),
    CursorUpdate(LiveCursor),
    StartOperation(Vec<u8>),
    UpdateOperation(u32),
}

impl Packet {
    pub fn packet_type(&self) -> u8 {
        match self {
            Self::HelloFromClient { .. } => packet_type::HELLO_FROM_CLIENT,
            Self::ReadyClient => packet_type::READY_CLIENT,
            Self::RequestNodes(_) => packet_type::REQUEST_NODES,
            Self::ChangeList(_) => packet_type::CHANGE_LIST,
            Self::AddHouse => packet_type::ADD_HOUSE,
            Self::EditHouse => packet_type::EDIT_HOUSE,
            Self::RemoveHouse => packet_type::REMOVE_HOUSE,
            Self::ClientTalk(_) => packet_type::CLIENT_TALK,
            Self::ClientUpdateCursor(_) => packet_type::CLIENT_UPDATE_CURSOR,
            Self::HelloFromServer { .. } => packet_type::HELLO_FROM_SERVER,
            Self::Kick(_) => packet_type::KICK,
            Self::AcceptedClient => packet_type::ACCEPTED_CLIENT,
            Self::ChangeClientVersion => packet_type::CHANGE_CLIENT_VERSION,
            Self::ServerTalk { .. } => packet_type::SERVER_TALK,
            Self::Node(_) => packet_type::NODE,
            Self::CursorUpdate(_) => packet_type::CURSOR_UPDATE,
            Self::StartOperation(_) => packet_type::START_OPERATION,
            Self::UpdateOperation(_) => packet_type::UPDATE_OPERATION,
        }
    }
}

/// Tile decoding parameters. The original's `LiveSocket::mapVersion` is
/// never assigned after construction, so it stays at the `MapVersion`
/// default `MAP_OTBM_5` (raw OTBM version 4) regardless of the map.
#[derive(Debug, Clone, Default)]
pub struct LiveCodec {
    pub otbm_version: u32,
    pub options: LoadOptions,
}

impl LiveCodec {
    pub fn new() -> Self {
        Self {
            otbm_version: 4,
            options: LoadOptions::default(),
        }
    }
}

/// `NetworkMessage`: a 4-byte size header placeholder followed by the
/// payload, little-endian throughout (the original `memcpy`s native
/// values; every supported platform is little-endian). One cursor
/// (`position`) serves both directions as in the original: it starts
/// at 4 (past the header), writes append there and grow `size`, reads
/// consume from there. A received frame is [`NetworkMessage::from_payload`]
/// with the cursor at the first payload byte, matching the original's
/// header read leaving `position == 4` for the packet parser.
///
/// Deviations, all where the original has undefined behaviour: reads
/// past the payload are `Error::Truncated` and leave the cursor put
/// (the original reads out of bounds and advances anyway), and a
/// string over `u16::MAX` is an encode error (the original truncates
/// the length prefix but writes every byte, desyncing the peer).
#[derive(Debug, Clone)]
pub struct NetworkMessage {
    buffer: Vec<u8>,
    position: usize,
    size: usize,
}

impl Default for NetworkMessage {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkMessage {
    pub fn new() -> Self {
        Self {
            buffer: vec![0; 4],
            position: 4,
            size: 0,
        }
    }

    /// A received frame's payload, ready to read. The header is filled
    /// in as the original's receive path left it.
    pub fn from_payload(payload: &[u8]) -> Self {
        let mut buffer = Vec::with_capacity(4 + payload.len());
        buffer.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        buffer.extend_from_slice(payload);
        Self {
            buffer,
            position: 4,
            size: payload.len(),
        }
    }

    /// `clear()`: payload dropped, cursor back past the header. The
    /// old header bytes stay until `finish` overwrites them, as in
    /// the original.
    pub fn clear(&mut self) {
        self.buffer.resize(4, 0);
        self.position = 4;
        self.size = 0;
    }

    /// Cursor offset into the framed buffer (4 = first payload byte).
    pub fn position(&self) -> usize {
        self.position
    }

    /// Payload size so far (the value the header will carry). Writes
    /// grow it even when they overwrite already-read bytes, as the
    /// original's `expand` does.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Payload bytes written/received so far.
    pub fn payload(&self) -> &[u8] {
        &self.buffer[4..4 + self.size.min(self.buffer.len() - 4)]
    }

    /// Bytes between the cursor and the end of the payload.
    pub fn remaining(&self) -> usize {
        (4 + self.size).saturating_sub(self.position)
    }

    /// Cursor back to the first payload byte, to re-read a message
    /// just written.
    pub fn rewind(&mut self) {
        self.position = 4;
    }

    fn expand(&mut self, length: usize) {
        let end = self.position + length;
        if end > self.buffer.len() {
            self.buffer.resize(end, 0);
        }
        self.size += length;
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        self.expand(bytes.len());
        self.buffer[self.position..self.position + bytes.len()].copy_from_slice(bytes);
        self.position += bytes.len();
    }

    pub fn write_u8(&mut self, value: u8) {
        self.write_bytes(&[value]);
    }

    pub fn write_u16(&mut self, value: u16) {
        self.write_bytes(&value.to_le_bytes());
    }

    pub fn write_u32(&mut self, value: u32) {
        self.write_bytes(&value.to_le_bytes());
    }

    pub fn write_string(&mut self, value: &[u8]) -> Result<()> {
        let length = u16::try_from(value.len()).map_err(|_| Error::StringTooLong(value.len()))?;
        self.write_u16(length);
        self.write_bytes(value);
        Ok(())
    }

    /// `write<Position>`: x/y truncated to u16, z to u8.
    pub fn write_position(&mut self, position: Position) {
        self.write_u16(position.x as u16);
        self.write_u16(position.y as u16);
        self.write_u8(position.z as u8);
    }

    pub fn write_cursor(&mut self, cursor: &LiveCursor) {
        self.write_u32(cursor.id);
        self.write_bytes(&cursor.color);
        self.write_position(cursor.pos);
    }

    fn read_bytes(&mut self, count: usize) -> Result<&[u8]> {
        let end = self.position.checked_add(count).ok_or(Error::Truncated)?;
        if end > 4 + self.size || end > self.buffer.len() {
            return Err(Error::Truncated);
        }
        let slice = &self.buffer[self.position..end];
        self.position = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    pub fn read_u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.read_bytes(2)?.try_into().unwrap()))
    }

    pub fn read_u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.read_bytes(4)?.try_into().unwrap()))
    }

    /// `read<std::string>`: u16 length + raw bytes.
    pub fn read_string(&mut self) -> Result<Vec<u8>> {
        let length = usize::from(self.read_u16()?);
        Ok(self.read_bytes(length)?.to_vec())
    }

    /// `read<Position>`.
    pub fn read_position(&mut self) -> Result<Position> {
        Ok(Position::new(
            i32::from(self.read_u16()?),
            i32::from(self.read_u16()?),
            i32::from(self.read_u8()?),
        ))
    }

    pub fn read_cursor(&mut self) -> Result<LiveCursor> {
        let id = self.read_u32()?;
        let color: [u8; 4] = self.read_bytes(4)?.try_into().unwrap();
        let pos = self.read_position()?;
        Ok(LiveCursor { id, color, pos })
    }

    /// Fills in the size header and returns the framed bytes to send
    /// (`size + 4` bytes; the original's spare expand byte is not
    /// sent either).
    pub fn finish(mut self) -> Vec<u8> {
        let size = self.size as u32;
        self.buffer.resize(4 + self.size, 0);
        self.buffer[..4].copy_from_slice(&size.to_le_bytes());
        self.buffer
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.position
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.position.checked_add(count).ok_or(Error::Truncated)?;
        let slice = self.bytes.get(self.position..end).ok_or(Error::Truncated)?;
        self.position = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn string(&mut self) -> Result<Vec<u8>> {
        let length = usize::from(self.u16()?);
        Ok(self.take(length)?.to_vec())
    }

    fn position(&mut self) -> Result<Position> {
        Ok(Position::new(
            i32::from(self.u16()?),
            i32::from(self.u16()?),
            i32::from(self.u8()?),
        ))
    }

    fn cursor(&mut self) -> Result<LiveCursor> {
        let id = self.u32()?;
        let color: [u8; 4] = self.take(4)?.try_into().unwrap();
        let pos = self.position()?;
        Ok(LiveCursor { id, color, pos })
    }
}

/// Serializes tile nodes into the original's memory-stream shape: each
/// tile node in full, then one trailing node-end byte closing the
/// implicit root.
fn tile_stream(nodes: &[Node]) -> Vec<u8> {
    let mut stream = Vec::new();
    for node in nodes {
        stream.extend_from_slice(&node.serialize_bytes());
    }
    stream.push(NODE_END);
    stream
}

/// Parses a tile stream back into its tile nodes. The original reads it
/// by pointing the node reader one byte before the buffer (the string
/// length prefix's high byte, usually zero, stands in for the skipped
/// root start); here the implicit root is reconstructed explicitly.
fn parse_tile_stream(stream: &[u8]) -> Result<Vec<Node>> {
    let mut bytes = Vec::with_capacity(stream.len() + 5);
    bytes.extend_from_slice(&WILDCARD_IDENTIFIER);
    bytes.push(NODE_START);
    bytes.extend_from_slice(stream);
    let document =
        Document::parse(&bytes).map_err(|error| Error::InvalidTileStream(error.to_string()))?;
    Ok(document.root.children)
}

fn write_packet(message: &mut NetworkMessage, packet: &Packet) -> Result<()> {
    message.write_u8(packet.packet_type());
    match packet {
        Packet::HelloFromClient {
            rme_version,
            net_version,
            client_version,
            name,
            password,
        } => {
            message.write_u32(*rme_version);
            message.write_u32(*net_version);
            message.write_u32(*client_version);
            message.write_string(name)?;
            message.write_string(password)?;
        }
        Packet::ReadyClient
        | Packet::AddHouse
        | Packet::EditHouse
        | Packet::RemoveHouse
        | Packet::AcceptedClient
        | Packet::ChangeClientVersion => {}
        Packet::RequestNodes(nodes) => {
            message.write_u32(nodes.len() as u32);
            for node in nodes {
                message.write_u32(*node);
            }
        }
        Packet::ChangeList(changes) => {
            let nodes: Vec<Node> = changes
                .iter()
                .map(|(position, tile)| live_tile_node(Some(*position), tile))
                .collect();
            message.write_string(&tile_stream(&nodes))?;
        }
        Packet::ClientTalk(text) | Packet::Kick(text) | Packet::StartOperation(text) => {
            message.write_string(text)?;
        }
        Packet::ClientUpdateCursor(cursor) | Packet::CursorUpdate(cursor) => {
            message.write_cursor(cursor);
        }
        Packet::HelloFromServer {
            map_name,
            width,
            height,
        } => {
            message.write_string(map_name)?;
            message.write_u16(*width);
            message.write_u16(*height);
        }
        Packet::ServerTalk {
            speaker,
            message: text,
        } => {
            message.write_string(speaker)?;
            message.write_string(text)?;
        }
        Packet::Node(update) => {
            // sendNode marks underground from the floor mask's high byte;
            // the packed index carries only that one bit.
            message.write_u32(pack_node_index(update.ndx, update.ndy, update.underground));
            let mut floor_mask = 0u16;
            for floor in &update.floors {
                if floor.z < 16 {
                    floor_mask |= 1 << floor.z;
                }
            }
            message.write_u16(floor_mask);
            let mut floors: Vec<&FloorUpdate> =
                update.floors.iter().filter(|floor| floor.z < 16).collect();
            floors.sort_by_key(|floor| floor.z);
            floors.dedup_by_key(|floor| floor.z);
            for floor in floors {
                let tile_mask = floor.tile_mask();
                message.write_u16(tile_mask);
                if tile_mask != 0 {
                    let nodes: Vec<Node> = floor
                        .tiles
                        .iter()
                        .enumerate()
                        .filter(|(index, _)| tile_mask & (1 << index) != 0)
                        .map(|(_, tile)| live_tile_node(None, tile.as_ref().unwrap()))
                        .collect();
                    message.write_string(&tile_stream(&nodes))?;
                }
            }
        }
        Packet::UpdateOperation(percent) => message.write_u32(*percent),
    }
    Ok(())
}

/// Encodes one packet into a framed message ready for the socket.
pub fn encode_packet(packet: &Packet) -> Result<Vec<u8>> {
    encode_packets(std::slice::from_ref(packet))
}

/// Encodes several packets into one frame, as the original parsers
/// accept (each `send` in the original carries exactly one, but the
/// receive loop handles more).
pub fn encode_packets(packets: &[Packet]) -> Result<Vec<u8>> {
    let mut message = NetworkMessage::new();
    for packet in packets {
        write_packet(&mut message, packet)?;
    }
    Ok(message.finish())
}

fn read_packet(reader: &mut Reader<'_>, codec: &LiveCodec) -> Result<Packet> {
    let kind = reader.u8()?;
    let packet = match kind {
        packet_type::HELLO_FROM_CLIENT => Packet::HelloFromClient {
            rme_version: reader.u32()?,
            net_version: reader.u32()?,
            client_version: reader.u32()?,
            name: reader.string()?,
            password: reader.string()?,
        },
        packet_type::READY_CLIENT => Packet::ReadyClient,
        packet_type::REQUEST_NODES => {
            let count = reader.u32()?;
            let mut nodes = Vec::with_capacity(count.min(1 << 20) as usize);
            for _ in 0..count {
                nodes.push(reader.u32()?);
            }
            Packet::RequestNodes(nodes)
        }
        packet_type::CHANGE_LIST => {
            let stream = reader.string()?;
            let mut changes = Vec::new();
            for node in parse_tile_stream(&stream)? {
                if let Some(change) =
                    parse_live_tile_node(&node, None, codec.otbm_version, &codec.options)
                {
                    changes.push(change);
                }
            }
            Packet::ChangeList(changes)
        }
        packet_type::ADD_HOUSE => Packet::AddHouse,
        packet_type::EDIT_HOUSE => Packet::EditHouse,
        packet_type::REMOVE_HOUSE => Packet::RemoveHouse,
        packet_type::CLIENT_TALK => Packet::ClientTalk(reader.string()?),
        packet_type::CLIENT_UPDATE_CURSOR => Packet::ClientUpdateCursor(reader.cursor()?),
        packet_type::HELLO_FROM_SERVER => Packet::HelloFromServer {
            map_name: reader.string()?,
            width: reader.u16()?,
            height: reader.u16()?,
        },
        packet_type::KICK => Packet::Kick(reader.string()?),
        packet_type::ACCEPTED_CLIENT => Packet::AcceptedClient,
        packet_type::CHANGE_CLIENT_VERSION => Packet::ChangeClientVersion,
        packet_type::SERVER_TALK => Packet::ServerTalk {
            speaker: reader.string()?,
            message: reader.string()?,
        },
        packet_type::NODE => {
            let (ndx, ndy, underground) = unpack_node_index(reader.u32()?);
            // sendNode's null-node branch writes a single zero byte where
            // receiveNode reads a u16 floor mask; a lone trailing byte is
            // that case, decoded as no floors instead of desyncing.
            let floor_mask = if reader.remaining() == 1 {
                let _ = reader.u8()?;
                0
            } else {
                reader.u16()?
            };
            let mut floors = Vec::new();
            for z in 0..16u8 {
                if floor_mask & (1 << z) == 0 {
                    continue;
                }
                let tile_mask = reader.u16()?;
                let mut floor = FloorUpdate::empty(z);
                if tile_mask != 0 {
                    let stream = reader.string()?;
                    let mut nodes = parse_tile_stream(&stream)?.into_iter();
                    for (index, slot) in floor.tiles.iter_mut().enumerate() {
                        if tile_mask & (1 << index) == 0 {
                            continue;
                        }
                        let position = Position::new(
                            ndx * 4 + (index / 4) as i32,
                            ndy * 4 + (index % 4) as i32,
                            i32::from(z),
                        );
                        match nodes.next() {
                            Some(node) => {
                                match parse_live_tile_node(
                                    &node,
                                    Some(position),
                                    codec.otbm_version,
                                    &codec.options,
                                ) {
                                    Some((_, tile)) => *slot = Some(tile),
                                    None => floor.unchanged[index] = true,
                                }
                            }
                            None => floor.unchanged[index] = true,
                        }
                    }
                }
                floors.push(floor);
            }
            Packet::Node(NodeUpdate {
                ndx,
                ndy,
                underground,
                floors,
            })
        }
        packet_type::CURSOR_UPDATE => Packet::CursorUpdate(reader.cursor()?),
        packet_type::START_OPERATION => Packet::StartOperation(reader.string()?),
        packet_type::UPDATE_OPERATION => Packet::UpdateOperation(reader.u32()?),
        other => return Err(Error::UnknownPacket(other)),
    };
    Ok(packet)
}

/// Sequential packet reader over one frame payload: the original
/// parsers (`LiveClient::parsePacket`, `LivePeer::parseLoginPacket`/
/// `parseEditorPacket`) dispatch each packet as they read it, so a
/// malformed or unknown packet later in the frame does not undo the
/// packets before it. Sessions use this; [`decode_frame`] is the
/// all-or-nothing convenience form.
pub struct PacketReader<'a> {
    reader: Reader<'a>,
    codec: &'a LiveCodec,
}

impl<'a> PacketReader<'a> {
    pub fn new(payload: &'a [u8], codec: &'a LiveCodec) -> Self {
        Self {
            reader: Reader::new(payload),
            codec,
        }
    }

    /// The next packet, or `None` at the end of the payload. After an
    /// error the reader is spent (the original desynced or read out
    /// of bounds; callers sever the connection).
    pub fn next_packet(&mut self) -> Option<Result<Packet>> {
        if self.reader.remaining() == 0 {
            return None;
        }
        Some(read_packet(&mut self.reader, self.codec))
    }
}

/// Decodes one frame payload (without the 4-byte size header) into its
/// packets, looping until the payload is exhausted like the original.
pub fn decode_frame(payload: &[u8], codec: &LiveCodec) -> Result<Vec<Packet>> {
    let mut reader = PacketReader::new(payload, codec);
    let mut packets = Vec::new();
    while let Some(packet) = reader.next_packet() {
        packets.push(packet?);
    }
    Ok(packets)
}

/// Incremental frame splitter for a TCP stream: feed bytes as they
/// arrive, pull complete frames out. Mirrors the original's
/// header-then-payload async reads.
#[derive(Debug, Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next complete frame's payload, or `None` while incomplete.
    pub fn next_frame(&mut self) -> Option<Result<Vec<u8>>> {
        if self.buffer.len() < 4 {
            return None;
        }
        let size = u32::from_le_bytes(self.buffer[..4].try_into().unwrap()) as usize;
        if size > MAX_FRAME_SIZE {
            self.buffer.clear();
            return Some(Err(Error::FrameTooLarge(size)));
        }
        if self.buffer.len() < 4 + size {
            return None;
        }
        let payload = self.buffer[4..4 + size].to_vec();
        self.buffer.drain(..4 + size);
        Some(Ok(payload))
    }

    /// The next complete frame decoded into packets.
    pub fn next_packets(&mut self, codec: &LiveCodec) -> Option<Result<Vec<Packet>>> {
        self.next_frame()
            .map(|frame| frame.and_then(|payload| decode_frame(&payload, codec)))
    }
}

/// `LiveSocket` identity state: name/password with the original's
/// validation (`setName`/`setPassword`, length in characters as
/// `wxString::length` counts), last error, and the cursor table.
/// `logMessage` is the session event channel in this port (the
/// original `CallAfter`s into the log tab and drops the message
/// when there is none).
#[derive(Debug, Clone)]
pub struct LiveSocketState {
    name: String,
    password: String,
    last_error: String,
    pub cursors: BTreeMap<u32, LiveCursor>,
}

impl Default for LiveSocketState {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveSocketState {
    pub fn new() -> Self {
        Self {
            name: "User".to_owned(),
            password: String::new(),
            last_error: String::new(),
            cursors: BTreeMap::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, new_name: &str) -> bool {
        if new_name.is_empty() {
            self.set_last_error("Must provide a name.");
            return false;
        }
        if new_name.chars().count() > 32 {
            self.set_last_error("Name is too long.");
            return false;
        }
        self.name = new_name.to_owned();
        true
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    pub fn set_password(&mut self, new_password: &str) -> bool {
        if new_password.chars().count() > 32 {
            self.set_last_error("Password is too long.");
            return false;
        }
        self.password = new_password.to_owned();
        true
    }

    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    pub fn set_last_error(&mut self, error: &str) {
        self.last_error = error.to_owned();
    }

    /// Base `getHostName`: `"?"`. It is not virtual, so the server
    /// and client versions hide it rather than override it — which
    /// is why the log tab label always reads `Live Log - ?`.
    pub fn host_name(&self) -> &'static str {
        "?"
    }

    /// `getCursorList` (the original's unordered_map order is arbitrary;
    /// sorted by id here).
    pub fn cursor_list(&self) -> Vec<LiveCursor> {
        self.cursors.values().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::{Item, ItemAttribute, TileFlags};

    #[test]
    fn packet_type_bytes_match_live_packets_h() {
        use packet_type::*;
        assert_eq!(
            [
                HELLO_FROM_CLIENT,
                READY_CLIENT,
                REQUEST_NODES,
                CHANGE_LIST,
                ADD_HOUSE,
                EDIT_HOUSE,
                REMOVE_HOUSE,
                CLIENT_TALK,
                CLIENT_UPDATE_CURSOR,
                HELLO_FROM_SERVER,
                KICK,
                ACCEPTED_CLIENT,
                CHANGE_CLIENT_VERSION,
                SERVER_TALK,
                NODE,
                CURSOR_UPDATE,
                START_OPERATION,
                UPDATE_OPERATION,
                CHAT_MESSAGE,
            ],
            [
                0x10, 0x11, 0x20, 0x21, 0x23, 0x24, 0x25, 0x30, 0x31, 0x80, 0x81, 0x82, 0x83, 0x84,
                0x90, 0x91, 0x92, 0x93, 0x94,
            ]
        );
    }

    fn tile(ground: u16, items: &[u16]) -> Tile {
        Tile {
            ground: Some(Item::new(ground)),
            items: items.iter().map(|id| Item::new(*id)).collect(),
            ..Tile::default()
        }
    }

    fn roundtrip(packet: &Packet) -> Vec<Packet> {
        let framed = encode_packet(packet).unwrap();
        let size = u32::from_le_bytes(framed[..4].try_into().unwrap()) as usize;
        assert_eq!(size, framed.len() - 4);
        decode_frame(&framed[4..], &LiveCodec::new()).unwrap()
    }

    #[test]
    fn hello_and_server_packets_roundtrip_with_exact_bytes() {
        let hello = Packet::HelloFromClient {
            rme_version: RME_VERSION_ID,
            net_version: LIVE_NET_VERSION,
            client_version: 0,
            name: b"Filip".to_vec(),
            password: Vec::new(),
        };
        let framed = encode_packet(&hello).unwrap();
        // size, type, versions, name, empty password
        assert_eq!(&framed[4..5], &[0x10]);
        assert_eq!(
            u32::from_le_bytes(framed[5..9].try_into().unwrap()),
            40_000_000
        );
        assert_eq!(roundtrip(&hello), vec![hello]);

        for packet in [
            Packet::ReadyClient,
            Packet::AcceptedClient,
            Packet::ChangeClientVersion,
            Packet::AddHouse,
            Packet::Kick(b"Wrong protocol version.".to_vec()),
            Packet::HelloFromServer {
                map_name: b"canary".to_vec(),
                width: 65000,
                height: 65000,
            },
            Packet::ServerTalk {
                speaker: b"Host".to_vec(),
                message: b"hi".to_vec(),
            },
            Packet::ClientTalk(b"hello".to_vec()),
            Packet::StartOperation(b"Saving".to_vec()),
            Packet::UpdateOperation(42),
            Packet::RequestNodes(vec![
                node_index_for_tile(100, 200, false),
                node_index_for_tile(104, 200, true),
            ]),
        ] {
            assert_eq!(roundtrip(&packet), vec![packet]);
        }
    }

    #[test]
    fn node_index_packing_matches_original() {
        assert_eq!(pack_node_index(25, 50, false), (25 << 18) | (50 << 4));
        assert_eq!(
            unpack_node_index(pack_node_index(25, 50, true)),
            (25, 50, true)
        );
        // queryNode shifts tile coords right by 2 first.
        assert_eq!(
            node_index_for_tile(103, 201, false),
            pack_node_index(25, 50, false)
        );
    }

    #[test]
    fn cursor_roundtrip() {
        let cursor = LiveCursor {
            id: 77,
            color: [255, 0, 128, 200],
            pos: Position::new(1000, 2000, 7),
        };
        assert_eq!(
            roundtrip(&Packet::ClientUpdateCursor(cursor)),
            vec![Packet::ClientUpdateCursor(cursor)]
        );
        assert_eq!(
            roundtrip(&Packet::CursorUpdate(cursor)),
            vec![Packet::CursorUpdate(cursor)]
        );
    }

    #[test]
    fn change_list_tiles_roundtrip() {
        let mut house_tile = tile(4526, &[2160]);
        house_tile.house_id = Some(42);
        house_tile.flags = TileFlags::PROTECTION_ZONE;
        let mut complex = tile(103, &[]);
        complex.items.push(Item {
            id: 1988,
            attributes: vec![ItemAttribute::Text(b"note".to_vec())],
            ..Item::default()
        });
        let packet = Packet::ChangeList(vec![
            (Position::new(100, 200, 7), tile(4526, &[2160, 2161])),
            (Position::new(101, 200, 7), house_tile),
            (Position::new(102, 200, 8), complex),
        ]);
        assert_eq!(roundtrip(&packet), vec![packet]);
    }

    #[test]
    fn node_update_floors_and_empty_floor() {
        let mut floor7 = FloorUpdate::empty(7);
        floor7.tiles[0] = Some(tile(4526, &[]));
        floor7.tiles[5] = Some(tile(103, &[2160]));
        floor7.tiles[15] = Some(Tile::default()); // empty: not sent
        let packet = Packet::Node(NodeUpdate {
            ndx: 25,
            ndy: 50,
            underground: false,
            floors: vec![floor7, FloorUpdate::empty(6)],
        });
        let decoded = roundtrip(&packet);
        let Packet::Node(update) = &decoded[0] else {
            panic!("expected node packet");
        };
        assert_eq!(
            (update.ndx, update.ndy, update.underground),
            (25, 50, false)
        );
        // Floors come back in mask order (z ascending).
        assert_eq!(update.floors.len(), 2);
        assert_eq!(update.floors[0].z, 6);
        assert!(update.floors[0].tiles.iter().all(Option::is_none));
        assert_eq!(update.floors[1].tiles[0], Some(tile(4526, &[])));
        assert_eq!(update.floors[1].tiles[5], Some(tile(103, &[2160])));
        assert_eq!(update.floors[1].tiles[15], None);
    }

    #[test]
    fn send_floor_size_criterion_and_unparseable_tiles() {
        // `sendFloor` sends only `Tile::size() > 0` tiles: a
        // flags-only or house-only tile is left out of the mask, so
        // the receiver clears that slot.
        let mut floor = FloorUpdate::empty(7);
        floor.tiles[0] = Some(Tile {
            flags: TileFlags::PROTECTION_ZONE,
            ..Tile::default()
        });
        floor.tiles[1] = Some(Tile {
            house_id: Some(42),
            ..Tile::default()
        });
        floor.tiles[2] = Some(tile(4526, &[]));
        let packet = Packet::Node(NodeUpdate {
            ndx: 25,
            ndy: 50,
            underground: false,
            floors: vec![floor],
        });
        let Packet::Node(update) = &roundtrip(&packet)[0] else {
            panic!("expected node packet");
        };
        assert_eq!(update.floors[0].tiles[0], None);
        assert_eq!(update.floors[0].tiles[1], None);
        assert_eq!(update.floors[0].tiles[2], Some(tile(4526, &[])));

        // A mask bit whose tile node does not parse (unknown type,
        // empty child, or a stream shorter than the mask) keeps the
        // receiver's tile: `receiveTile` adds no change.
        let mut message = NetworkMessage::new();
        message.write_u8(packet_type::NODE);
        message.write_u32(pack_node_index(25, 50, false));
        message.write_u16(1 << 7);
        message.write_u16(0b111);
        // Node 0: unknown type. Node 1: tile with an empty child.
        // Node 2: missing from the stream entirely.
        let stream = [
            NODE_START, 0x63, NODE_END, //
            NODE_START, 0x05, NODE_START, NODE_END, NODE_END, //
            NODE_END,
        ];
        message.write_string(&stream).unwrap();
        let framed = message.finish();
        let packets = decode_frame(&framed[4..], &LiveCodec::new()).unwrap();
        let Packet::Node(update) = &packets[0] else {
            panic!("expected node packet");
        };
        assert_eq!(update.floors[0].unchanged[..4], [true, true, true, false]);
        assert!(update.floors[0].tiles.iter().all(Option::is_none));

        // House id 0 is a plain tile both ways (`isHouseTile`).
        let mut zero_house = tile(4526, &[]);
        zero_house.house_id = Some(0);
        let packet = Packet::ChangeList(vec![(Position::new(100, 200, 7), zero_house)]);
        let Packet::ChangeList(changes) = &roundtrip(&packet)[0] else {
            panic!("expected change list");
        };
        assert_eq!(changes[0].1.house_id, None);
        assert_eq!(LiveSocketState::new().host_name(), "?");
    }

    #[test]
    fn frame_decoder_handles_partial_and_batched_frames() {
        let mut decoder = FrameDecoder::new();
        let framed = encode_packets(&[Packet::ReadyClient, Packet::UpdateOperation(100)]).unwrap();
        let second = encode_packet(&Packet::AcceptedClient).unwrap();
        decoder.push(&framed[..3]);
        assert!(decoder.next_frame().is_none());
        decoder.push(&framed[3..]);
        decoder.push(&second);
        let codec = LiveCodec::new();
        assert_eq!(
            decoder.next_packets(&codec).unwrap().unwrap(),
            vec![Packet::ReadyClient, Packet::UpdateOperation(100)]
        );
        assert_eq!(
            decoder.next_packets(&codec).unwrap().unwrap(),
            vec![Packet::AcceptedClient]
        );
        assert!(decoder.next_frame().is_none());
    }

    #[test]
    fn malformed_input_is_an_error_not_a_crash() {
        let codec = LiveCodec::new();
        assert_eq!(
            decode_frame(&[packet_type::CHAT_MESSAGE], &codec),
            Err(Error::UnknownPacket(0x94))
        );
        assert_eq!(
            decode_frame(&[packet_type::KICK, 10, 0, b'a'], &codec),
            Err(Error::Truncated)
        );
        assert_eq!(
            encode_packet(&Packet::ClientTalk(vec![b'x'; 70_000])),
            Err(Error::StringTooLong(70_000))
        );
        let mut decoder = FrameDecoder::new();
        decoder.push(&u32::MAX.to_le_bytes());
        assert!(matches!(
            decoder.next_frame(),
            Some(Err(Error::FrameTooLarge(_)))
        ));
    }

    #[test]
    fn socket_state_validation_matches_original() {
        let mut state = LiveSocketState::new();
        assert_eq!(state.name(), "User");
        assert!(!state.set_name(""));
        assert_eq!(state.last_error(), "Must provide a name.");
        assert!(!state.set_name(&"x".repeat(33)));
        assert_eq!(state.last_error(), "Name is too long.");
        assert!(state.set_name("Filip"));
        assert!(!state.set_password(&"x".repeat(33)));
        assert_eq!(state.last_error(), "Password is too long.");
        assert!(state.set_password("secret"));
        state.cursors.insert(
            2,
            LiveCursor {
                id: 2,
                color: [0; 4],
                pos: Position::new(1, 2, 3),
            },
        );
        assert_eq!(state.cursor_list().len(), 1);
    }

    #[test]
    fn network_message_write_read_clear_roundtrip() {
        let mut message = NetworkMessage::new();
        assert_eq!(message.position(), 4);
        assert_eq!(message.size(), 0);
        message.write_u8(0x10);
        message.write_u16(0xBEEF);
        message.write_u32(0xDEAD_BEEF);
        message.write_string(b"hello").expect("string");
        // Position writes truncate x/y to u16 and z to u8.
        message.write_position(Position::new(0x1_0002, 3, 0x107));
        assert_eq!(message.size(), 1 + 2 + 4 + 2 + 5 + 5);
        assert_eq!(message.position(), 4 + message.size());
        assert_eq!(message.remaining(), 0);

        message.rewind();
        assert_eq!(message.read_u8().expect("u8"), 0x10);
        assert_eq!(message.read_u16().expect("u16"), 0xBEEF);
        assert_eq!(message.read_u32().expect("u32"), 0xDEAD_BEEF);
        assert_eq!(message.read_string().expect("string"), b"hello");
        assert_eq!(
            message.read_position().expect("pos"),
            Position::new(2, 3, 7)
        );
        assert_eq!(message.remaining(), 0);
        // Truncated reads error without moving the cursor (the
        // original reads out of bounds).
        let position = message.position();
        assert!(matches!(message.read_u8(), Err(Error::Truncated)));
        assert_eq!(message.position(), position);

        // clear() drops the payload and the cursor resets; the
        // message is reusable like the original's readMessage.
        message.clear();
        assert_eq!((message.position(), message.size()), (4, 0));
        message.write_u8(0x02);
        assert_eq!(message.finish(), vec![1, 0, 0, 0, 0x02]);

        // A received payload reads from the first payload byte.
        let mut received = NetworkMessage::from_payload(&[0x02, 3, 0, b'b', b'y', b'e']);
        assert_eq!(received.size(), 6);
        assert_eq!(received.read_u8().expect("kind"), 0x02);
        assert_eq!(received.read_string().expect("reason"), b"bye");
        assert!(matches!(received.read_u16(), Err(Error::Truncated)));

        // Over-long strings are an encode error, not the original's
        // truncated-length desync.
        let mut message = NetworkMessage::new();
        assert!(matches!(
            message.write_string(&vec![0u8; usize::from(u16::MAX) + 1]),
            Err(Error::StringTooLong(_))
        ));
    }
}
