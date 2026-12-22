//! Headless live-collaboration sessions: `live_server`, `live_peer` and
//! `live_client` on `std::net` threads instead of asio + wxWidgets.
//!
//! The original couples every socket to the GUI log tab and the editor;
//! here the same state machines run against a shared [`Map`] and report
//! what the log tab / editor would have shown as events on a channel.
//! Packet shapes and the login/editor dispatch are the original's:
//! a peer may only send hello/ready until it is ready, then node
//! requests, change lists, house packets (empty handlers), cursor
//! updates and chat; anything else severs the connection. The server
//! kicks on editor/protocol version mismatch and when all sixteen
//! client-id bits are taken, silently drops wrong passwords, assigns
//! the lowest free client-id bit on ready, answers node requests with
//! the requested half of the floors (0..7 or 8..15), fixes cursor ids
//! to the sender's client id, and broadcasts chat/cursors/operations
//! and dirty nodes to the peers that can see them (never back to the
//! owner of a change). The client sends hello on connect, answers
//! accepted with ready, batches node queries in a set, and applies
//! node updates only for nodes it asked about.
//!
//! Deviations, all where the original crashes, desyncs or needs the
//! GUI: `LivePeer::id` is never assigned in the original, so every
//! disconnect calls `removeClient(0)` and removes the first-ever
//! client (freeing its client-id bit and running
//! `clearVisible(remainingMask)`, which wipes nearly all visibility
//! bits) — here the disconnecting peer itself is removed and its
//! visibility set drops with it; binding port 0 (ephemeral) is
//! allowed for tests although
//! `setPort` still rejects it for the GUI path; a node update for an
//! unknown node is dropped with the original warning instead of
//! leaving its payload to be misread as further packets; dirty-node
//! broadcasts include floors that became empty so deletions propagate
//! through the sparse map (the original's floor objects lingered);
//! `ChangeClientVersion` is an event for the caller instead of closing
//! editors and reopening a map dialog; visibility is a per-peer node
//! set instead of the original's bit tricks in `QTreeNode::visible`
//! (which shifted by the client-id *value*, not its bit position).
//! The same id bug meant `close()` never closed the peer's socket
//! and the parse loop kept consuming the rest of the frame (and
//! later frames) after a kick/invalid packet; here severing really
//! closes and stops the frame, while the frame's login/editor
//! dispatch mode and the silent `connected` guard in
//! `parseHello`/`parseReady` are the original's. A frame too large
//! to buffer is rejected instead of the original's unbounded
//! `resize`, truncated packets error instead of reading out of
//! bounds, and OS error wording in the log lines is Rust's, not
//! asio's. `handleError`'s non-fatal branches are kept: a
//! connection-aborted read logs "{name} have left the server." and
//! any other read error logs "{host}: {error}", both without
//! removing the peer or re-arming the read (it stays in the client
//! list, deaf); a failed peer send likewise only logs
//! "{host}: {error}" and parsing continues, as the original's
//! fire-and-forget `async_write` did. The client keeps the same
//! branches ("You have left the server." on aborted, "{host}:
//! {error}" otherwise, deaf but not disconnected; EOF/reset log
//! "{host}: disconnected." before the disconnect), dispatches
//! packets sequentially within a frame like `parsePacket` (an
//! unknown type byte logs "Unknown packet receieved!" and closes,
//! without undoing earlier packets in the frame), converts the
//! `wxstr` fields (kick, chat, operation) through [`wx_utf8`],
//! reads the operation percent as the original's `int32_t` (a wire
//! value above `i32::MAX` wraps negative instead of finishing),
//! resets the local map on hello (a fresh `Editor` there), drops
//! node updates arriving before hello (a null-editor dereference
//! there), and never re-queries a node already requested or
//! visible (the drawer's `isRequested`/`isVisible` guard, folded
//! into `query_node`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use rme_core::{Map, Position, Tile};

use crate::{
    encode_packet, node_index_for_tile, pack_node_index, unpack_node_index, Error, FloorUpdate,
    FrameDecoder, LiveCodec, LiveCursor, LiveSocketState, NodeUpdate, Packet, PacketReader,
    LIVE_NET_VERSION, RME_VERSION_ID,
};

#[derive(Debug)]
pub enum SessionError {
    Io(io::Error),
    Protocol(Error),
    /// Name/password/port validation, with the original's message.
    Invalid(String),
    Closed,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Protocol(error) => write!(f, "{error}"),
            Self::Invalid(message) => write!(f, "{message}"),
            Self::Closed => write!(f, "live session is closed"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<io::Error> for SessionError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<Error> for SessionError {
    fn from(error: Error) -> Self {
        Self::Protocol(error)
    }
}

pub type SessionResult<T> = std::result::Result<T, SessionError>;

/// `LiveServer::setPort` validation for the GUI path (binding an
/// ephemeral port directly stays possible headlessly).
pub fn validate_port(port: i32) -> SessionResult<u16> {
    if !(1..=65535).contains(&port) {
        return Err(SessionError::Invalid(
            "Port must be a number in the range 1-65535.".to_owned(),
        ));
    }
    Ok(port as u16)
}

/// Lowest free client-id bit (`getFreeClientId`): sixteen clients,
/// ids 1, 2, 4, ..., 32768; `None` is the original's 0 ("Server is
/// full.").
fn free_client_id(mask: u32) -> Option<u32> {
    (0..16).map(|bit| 1u32 << bit).find(|id| mask & id == 0)
}

fn validated_state(name: &str, password: &str) -> SessionResult<LiveSocketState> {
    let mut state = LiveSocketState::new();
    if !state.set_name(name) || !state.set_password(password) {
        return Err(SessionError::Invalid(state.last_error().to_owned()));
    }
    Ok(state)
}

/// `wxString(bytes.c_str(), wxConvUTF8)` (the `wxstr` macro and
/// `parseHello`'s explicit conversions): the C string ends at the
/// first NUL, and bytes that are not valid UTF-8 convert to the
/// empty string rather than replacement characters.
fn wx_utf8(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end])
        .map(str::to_owned)
        .unwrap_or_default()
}

/// One dirty 4x4 node column with the floors that changed, the
/// `DirtyList` entry shape (`pos` packed node index + floor mask).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyNode {
    pub ndx: i32,
    pub ndy: i32,
    pub floors: u16,
}

/// Groups changed tile positions into dirty nodes, merging floor
/// masks per node (`DirtyList::AddPosition`).
pub fn dirty_nodes_for_positions(positions: &[Position]) -> Vec<DirtyNode> {
    let mut nodes: BTreeMap<(i32, i32), u16> = BTreeMap::new();
    for position in positions {
        if (0..16).contains(&position.z) {
            *nodes.entry((position.x >> 2, position.y >> 2)).or_default() |= 1 << position.z;
        }
    }
    nodes
        .into_iter()
        .map(|((ndx, ndy), floors)| DirtyNode { ndx, ndy, floors })
        .collect()
}

/// Builds a node update from the map (`sendNode`/`sendFloor`): tiles
/// are indexed `x * 4 + y` within the 4x4 column. Floors outside
/// `floor_mask` are not sent; floors inside it are sent when they hold
/// a tile, or always when `include_empty_floors` (dirty broadcasts,
/// so a cleared floor clears on the receiver too).
pub fn node_update_from_map(
    map: &Map,
    ndx: i32,
    ndy: i32,
    floor_mask: u16,
    include_empty_floors: bool,
) -> NodeUpdate {
    let mut floors = Vec::new();
    for z in 0..16i32 {
        if floor_mask & (1 << z) == 0 {
            continue;
        }
        let mut floor = FloorUpdate::empty(z as u8);
        let mut any = false;
        for x in 0..4i32 {
            for y in 0..4i32 {
                let position = Position::new(ndx * 4 + x, ndy * 4 + y, z);
                if let Some(tile) = map.get_tile(position) {
                    // Any stored tile means the floor exists in the
                    // original (`sendNode`'s send mask), even when
                    // `sendFloor` then sends none of its tiles
                    // (flags/house-only tiles have `size() == 0`)
                    // and the receiver clears the whole floor.
                    any = true;
                    floor.tiles[(x * 4 + y) as usize] = Some(tile.clone());
                }
            }
        }
        if any || include_empty_floors {
            floors.push(floor);
        }
    }
    NodeUpdate {
        ndx,
        ndy,
        underground: floor_mask & 0xFF00 != 0 && floor_mask & 0x00FF == 0,
        floors,
    }
}

/// Applies a node update (`receiveNode`/`receiveFloor`): every tile of
/// a sent floor is replaced, empty slots clear the tile, and
/// `unchanged` slots (unparseable tile nodes) keep theirs.
pub fn apply_node_update(map: &mut Map, update: &NodeUpdate) {
    for floor in &update.floors {
        for (index, slot) in floor.tiles.iter().enumerate() {
            if floor.unchanged[index] {
                continue;
            }
            let position = Position::new(
                update.ndx * 4 + (index / 4) as i32,
                update.ndy * 4 + (index % 4) as i32,
                i32::from(floor.z),
            );
            match slot {
                Some(tile) if !tile.is_empty() => {
                    map.tiles.insert(position, tile.clone());
                }
                _ => {
                    map.tiles.remove(&position);
                }
            }
        }
    }
}

/// Applies a change list; empty tiles remove the map tile.
pub fn apply_tile_changes(map: &mut Map, changes: &[(Position, Tile)]) {
    for (position, tile) in changes {
        if tile.is_empty() {
            map.tiles.remove(position);
        } else {
            map.tiles.insert(*position, tile.clone());
        }
    }
}

fn send_packet(writer: &Mutex<TcpStream>, packet: &Packet) -> SessionResult<()> {
    let framed = encode_packet(packet)?;
    let mut stream = writer.lock().unwrap();
    stream.write_all(&framed)?;
    stream.flush()?;
    Ok(())
}

/// What the server's log tab / client list would show.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    Message(String),
    ClientConnected(LiveClientInfo),
    ClientDisconnected(LiveClientInfo),
    ClientList(Vec<LiveClientInfo>),
    /// Chat as logged by `broadcastChat`: the speaker is the server's
    /// own name, not the sender's — an original quirk, preserved.
    Chat {
        speaker: String,
        message: String,
    },
    /// A peer's change list was applied to the map.
    Changes {
        client_id: u32,
        positions: Vec<Position>,
    },
    Cursor(LiveCursor),
}

/// One connected (ready) peer, as in the log tab's client list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveClientInfo {
    /// Connection sequence number (the original's `clients` map key).
    pub id: u64,
    /// Client-id bit assigned on ready; 0 before that.
    pub client_id: u32,
    pub name: String,
    pub host: String,
    pub color: [u8; 4],
}

#[derive(Debug, Clone)]
pub struct LiveServerConfig {
    pub name: String,
    pub password: String,
    /// Sent in `HelloFromServer`; the original reads it from the map.
    pub map_name: String,
}

impl Default for LiveServerConfig {
    fn default() -> Self {
        Self {
            name: "User".to_owned(),
            password: String::new(),
            map_name: String::new(),
        }
    }
}

type PeerWriter = Arc<Mutex<TcpStream>>;
type VisibleNodes = HashSet<(i32, i32, bool)>;

struct PeerShared {
    writer: Arc<Mutex<TcpStream>>,
    info: LiveClientInfo,
    ready: bool,
    visible: HashSet<(i32, i32, bool)>,
}

struct ServerInner {
    state: LiveSocketState,
    map_name: String,
    map: Arc<Mutex<Map>>,
    clients: BTreeMap<u64, PeerShared>,
    client_id_mask: u32,
    events: Sender<ServerEvent>,
}

impl ServerInner {
    /// `updateClientList` passes the whole `clients` map: peers
    /// that have not readied yet appear too (empty name, client
    /// id 0), whenever an update happens to be triggered.
    fn client_list(&self) -> Vec<LiveClientInfo> {
        self.clients
            .values()
            .map(|peer| peer.info.clone())
            .collect()
    }

    fn writers(&self) -> Vec<Arc<Mutex<TcpStream>>> {
        self.clients
            .values()
            .map(|peer| Arc::clone(&peer.writer))
            .collect()
    }
}

/// `LiveServer`: accepts peers, owns the shared map.
pub struct LiveServer {
    inner: Arc<Mutex<ServerInner>>,
    local_addr: SocketAddr,
    stopped: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
    events: Option<Receiver<ServerEvent>>,
}

impl LiveServer {
    pub fn bind(
        addr: impl ToSocketAddrs,
        map: Arc<Mutex<Map>>,
        config: LiveServerConfig,
    ) -> SessionResult<Self> {
        let state = validated_state(&config.name, &config.password)?;
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;
        let (sender, events) = mpsc::channel();
        let inner = Arc::new(Mutex::new(ServerInner {
            state,
            map_name: config.map_name,
            map,
            clients: BTreeMap::new(),
            client_id_mask: 0,
            events: sender,
        }));
        let stopped = Arc::new(AtomicBool::new(false));
        let accept_thread = {
            let inner = Arc::clone(&inner);
            let stopped = Arc::clone(&stopped);
            std::thread::spawn(move || loop {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nodelay(true);
                        spawn_peer(Arc::clone(&inner), stream);
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => return,
                }
            })
        };
        {
            let inner = inner.lock().unwrap();
            let _ = inner.events.send(ServerEvent::Message(
                "New Live mapping session started.".to_owned(),
            ));
            let _ = inner.events.send(ServerEvent::Message(format!(
                "Hosted on server {local_addr}."
            )));
            let list = inner.client_list();
            let _ = inner.events.send(ServerEvent::ClientList(list));
        }
        Ok(Self {
            inner,
            local_addr,
            stopped,
            accept_thread: Some(accept_thread),
            events: Some(events),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn port(&self) -> u16 {
        self.local_addr.port()
    }

    /// `getHostName`: the bound endpoint.
    pub fn host_name(&self) -> String {
        self.local_addr.to_string()
    }

    pub fn map(&self) -> Arc<Mutex<Map>> {
        Arc::clone(&self.inner.lock().unwrap().map)
    }

    pub fn clients(&self) -> Vec<LiveClientInfo> {
        self.inner.lock().unwrap().client_list()
    }

    pub fn cursors(&self) -> Vec<LiveCursor> {
        self.inner.lock().unwrap().state.cursor_list()
    }

    /// Takes the event receiver (once); events queue from bind on.
    pub fn take_events(&mut self) -> Option<Receiver<ServerEvent>> {
        self.events.take()
    }

    fn broadcast(&self, packet: &Packet) {
        let writers = self.inner.lock().unwrap().writers();
        for writer in writers {
            let _ = send_packet(&writer, packet);
        }
    }

    /// `broadcastChat`: to every peer, sender included.
    pub fn broadcast_chat(&self, speaker: &str, message: &str) {
        broadcast_chat_from(&self.inner, speaker, message);
    }

    /// `broadcastCursor`: stored (unless the host's own id 0) and sent
    /// to everyone except the cursor's owner.
    pub fn broadcast_cursor(&self, cursor: LiveCursor) {
        broadcast_cursor_from(&self.inner, cursor);
    }

    /// `updateCursor`: the host's own cursor, id 0.
    pub fn update_cursor(&self, position: Position, color: [u8; 4]) {
        self.broadcast_cursor(LiveCursor {
            id: 0,
            color,
            pos: position,
        });
    }

    pub fn start_operation(&self, message: &str) {
        if self.inner.lock().unwrap().clients.is_empty() {
            return;
        }
        self.broadcast(&Packet::StartOperation(message.as_bytes().to_vec()));
    }

    pub fn update_operation(&self, percent: u32) {
        if self.inner.lock().unwrap().clients.is_empty() {
            return;
        }
        self.broadcast(&Packet::UpdateOperation(percent));
    }

    /// `broadcastNodes`: dirty nodes to the peers that can see them,
    /// skipping the change owner; underground and overground halves
    /// are sent as separate node packets like the original.
    pub fn broadcast_nodes(&self, dirty: &[DirtyNode], owner: u32) {
        broadcast_nodes_from(&self.inner, dirty, owner);
    }

    /// Host-side edit broadcast from changed positions.
    pub fn broadcast_changes(&self, positions: &[Position]) {
        self.broadcast_nodes(&dirty_nodes_for_positions(positions), 0);
    }

    /// `close`: drop every peer and stop accepting.
    pub fn close(&mut self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let writers = {
            let mut inner = self.inner.lock().unwrap();
            let _ = inner
                .events
                .send(ServerEvent::Message("Server was shutdown.".to_owned()));
            let writers = inner.writers();
            inner.clients.clear();
            inner.client_id_mask = 0;
            writers
        };
        for writer in writers {
            let _ = writer.lock().unwrap().shutdown(Shutdown::Both);
        }
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        self.close();
    }
}

enum PeerExit {
    /// EOF / reset: the original logs "{host}: disconnected."
    Disconnected,
    /// Deliberate sever (kick, invalid packet, wrong password).
    Severed,
    /// `handleError` non-fatal branches (connection aborted, other
    /// read errors): log this line, but neither remove the peer nor
    /// read from it again.
    Deaf(String),
}

/// `LivePeer::handleError` for a failed read: EOF and reset
/// disconnect, aborted logs the peer's name, anything else logs
/// "{host}: {error}" — the latter two keep the peer listed.
fn peer_exit_for_read_error(error: &io::Error, name: &str, host: &str) -> PeerExit {
    match error.kind() {
        io::ErrorKind::ConnectionReset | io::ErrorKind::UnexpectedEof => PeerExit::Disconnected,
        io::ErrorKind::ConnectionAborted => PeerExit::Deaf(format!("{name} have left the server.")),
        _ => PeerExit::Deaf(format!("{host}: {error}")),
    }
}

/// The original's function-static accept counter: ids keep rising
/// across servers for the life of the process and are never reused.
static NEXT_PEER_ID: AtomicU64 = AtomicU64::new(0);

fn spawn_peer(inner: Arc<Mutex<ServerInner>>, stream: TcpStream) {
    let host = stream
        .peer_addr()
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|_| "?".to_owned());
    let writer = Arc::new(Mutex::new(stream.try_clone().expect("clone peer stream")));
    let peer_id = {
        let mut inner = inner.lock().unwrap();
        let peer_id = NEXT_PEER_ID.fetch_add(1, Ordering::SeqCst);
        inner.clients.insert(
            peer_id,
            PeerShared {
                writer: Arc::clone(&writer),
                info: LiveClientInfo {
                    id: peer_id,
                    client_id: 0,
                    name: String::new(),
                    host: host.clone(),
                    color: [0; 4],
                },
                ready: false,
                visible: HashSet::new(),
            },
        );
        peer_id
    };
    std::thread::spawn(move || {
        let exit = peer_loop(&inner, peer_id, &writer, stream, &host);
        match exit {
            PeerExit::Deaf(line) => {
                let inner = inner.lock().unwrap();
                let _ = inner.events.send(ServerEvent::Message(line));
            }
            exit => remove_peer(&inner, peer_id, matches!(exit, PeerExit::Disconnected)),
        }
    });
}

fn remove_peer(inner: &Arc<Mutex<ServerInner>>, peer_id: u64, log_disconnect: bool) {
    let mut inner = inner.lock().unwrap();
    let Some(peer) = inner.clients.remove(&peer_id) else {
        return;
    };
    if peer.info.client_id != 0 {
        inner.client_id_mask &= !peer.info.client_id;
        inner.state.cursors.remove(&peer.info.client_id);
    }
    if log_disconnect {
        let _ = inner.events.send(ServerEvent::Message(format!(
            "{}: disconnected.",
            peer.info.host
        )));
    }
    if peer.ready {
        let _ = inner
            .events
            .send(ServerEvent::ClientDisconnected(peer.info));
    }
    // `removeClient` calls `updateClientList` unconditionally.
    let list = inner.client_list();
    let _ = inner.events.send(ServerEvent::ClientList(list));
}

fn peer_loop(
    inner: &Arc<Mutex<ServerInner>>,
    peer_id: u64,
    writer: &Arc<Mutex<TcpStream>>,
    mut stream: TcpStream,
    host: &str,
) -> PeerExit {
    let codec = LiveCodec::new();
    let mut decoder = FrameDecoder::new();
    let mut buffer = [0u8; 8192];
    let mut ready = false;
    loop {
        // Drain complete frames before blocking on more bytes.
        while let Some(frame) = decoder.next_frame() {
            let payload = match frame {
                Ok(payload) => payload,
                Err(_) => return PeerExit::Severed,
            };
            // The dispatch mode is chosen once per frame, before
            // parsing (`receive`'s CallAfter): a ready inside a
            // login frame does not turn the rest of that frame
            // into editor packets. Packets dispatch as they are
            // read, like the original parse loops.
            let login_frame = !ready;
            let mut reader = PacketReader::new(&payload, &codec);
            while let Some(packet) = reader.next_packet() {
                let packet = match packet {
                    Ok(packet) => packet,
                    // An unknown type byte hits the same default
                    // branch as a known-but-wrong-mode packet.
                    Err(Error::UnknownPacket(_)) => {
                        let inner = inner.lock().unwrap();
                        let _ = inner.events.send(ServerEvent::Message(
                            if login_frame {
                                "Invalid login packet receieved, connection severed."
                            } else {
                                "Invalid editor packet receieved, connection severed."
                            }
                            .to_owned(),
                        ));
                        return PeerExit::Severed;
                    }
                    Err(_) => return PeerExit::Severed,
                };
                if !handle_peer_packet(
                    inner,
                    peer_id,
                    writer,
                    packet,
                    login_frame,
                    &mut ready,
                    host,
                ) {
                    return PeerExit::Severed;
                }
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) => return PeerExit::Disconnected,
            Ok(count) => decoder.push(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                let name = inner
                    .lock()
                    .unwrap()
                    .clients
                    .get(&peer_id)
                    .map(|peer| peer.info.name.clone())
                    .unwrap_or_default();
                return peer_exit_for_read_error(&error, &name, host);
            }
        }
    }
}

/// `LivePeer::send`: fire-and-forget; a failed write only logs
/// "{host}: {error}" and never severs or stops the parse loop.
fn send_peer(
    inner: &Arc<Mutex<ServerInner>>,
    writer: &Arc<Mutex<TcpStream>>,
    packet: &Packet,
    host: &str,
) {
    if let Err(error) = send_packet(writer, packet) {
        let inner = inner.lock().unwrap();
        let _ = inner
            .events
            .send(ServerEvent::Message(format!("{host}: {error}")));
    }
}

/// Returns false when the connection must be severed. `login_frame`
/// is the frame's dispatch mode; `ready` is the peer's `connected`
/// flag, which `parseHello`/`parseReady` guard on silently.
fn handle_peer_packet(
    inner: &Arc<Mutex<ServerInner>>,
    peer_id: u64,
    writer: &Arc<Mutex<TcpStream>>,
    packet: Packet,
    login_frame: bool,
    ready: &mut bool,
    host: &str,
) -> bool {
    if login_frame {
        match packet {
            Packet::HelloFromClient {
                rme_version,
                net_version,
                name,
                password,
                ..
            } => {
                // `parseHello`'s connected guard: silent close, no
                // version/password checks, no invalid-packet log.
                if *ready {
                    return false;
                }
                if rme_version != RME_VERSION_ID {
                    send_peer(
                        inner,
                        writer,
                        &Packet::Kick(b"Wrong editor version.".to_vec()),
                        host,
                    );
                    return false;
                }
                if net_version != LIVE_NET_VERSION {
                    send_peer(
                        inner,
                        writer,
                        &Packet::Kick(b"Wrong protocol version.".to_vec()),
                        host,
                    );
                    return false;
                }
                let name = wx_utf8(&name);
                let mut guard = inner.lock().unwrap();
                if guard.state.password() != wx_utf8(&password) {
                    let _ = guard.events.send(ServerEvent::Message(
                        "Client tried to connect, but used the wrong password, connection refused."
                            .to_owned(),
                    ));
                    return false;
                }
                if let Some(peer) = guard.clients.get_mut(&peer_id) {
                    peer.info.name = name.clone();
                }
                let _ = guard
                    .events
                    .send(ServerEvent::Message(format!("{name} ({host}) connected.")));
                drop(guard);
                send_peer(inner, writer, &Packet::AcceptedClient, host);
                true
            }
            Packet::ReadyClient => {
                if *ready {
                    return false;
                }
                // `connected = true` precedes the free-id check, so
                // a full server still flips the flag before kicking.
                *ready = true;
                let (map, map_name) = {
                    let inner = inner.lock().unwrap();
                    (Arc::clone(&inner.map), inner.map_name.clone())
                };
                let (width, height) = {
                    let map = map.lock().unwrap();
                    (map.width, map.height)
                };
                {
                    let mut guard = inner.lock().unwrap();
                    if !guard.clients.contains_key(&peer_id) {
                        return false;
                    }
                    let Some(client_id) = free_client_id(guard.client_id_mask) else {
                        drop(guard);
                        send_peer(
                            inner,
                            writer,
                            &Packet::Kick(b"Server is full.".to_vec()),
                            host,
                        );
                        return false;
                    };
                    guard.client_id_mask |= client_id;
                    let peer = guard.clients.get_mut(&peer_id).unwrap();
                    peer.ready = true;
                    peer.info.client_id = client_id;
                    let info = peer.info.clone();
                    let list = guard.client_list();
                    let _ = guard.events.send(ServerEvent::ClientConnected(info));
                    let _ = guard.events.send(ServerEvent::ClientList(list));
                }
                send_peer(
                    inner,
                    writer,
                    &Packet::HelloFromServer {
                        map_name: map_name.as_bytes().to_vec(),
                        width,
                        height,
                    },
                    host,
                );
                true
            }
            _ => {
                let inner = inner.lock().unwrap();
                let _ = inner.events.send(ServerEvent::Message(
                    "Invalid login packet receieved, connection severed.".to_owned(),
                ));
                false
            }
        }
    } else {
        match packet {
            Packet::RequestNodes(nodes) => {
                let map = Arc::clone(&inner.lock().unwrap().map);
                let map = map.lock().unwrap();
                for index in nodes {
                    let (ndx, ndy, underground) = unpack_node_index(index);
                    {
                        let mut inner = inner.lock().unwrap();
                        if let Some(peer) = inner.clients.get_mut(&peer_id) {
                            peer.visible.insert((ndx, ndy, underground));
                        }
                    }
                    let mask = if underground { 0xFF00 } else { 0x00FF };
                    let update = node_update_from_map(&map, ndx, ndy, mask, false);
                    send_peer(inner, writer, &Packet::Node(update), host);
                }
                true
            }
            Packet::ChangeList(changes) => {
                let (map, client_id) = {
                    let inner = inner.lock().unwrap();
                    let client_id = inner
                        .clients
                        .get(&peer_id)
                        .map_or(0, |peer| peer.info.client_id);
                    (Arc::clone(&inner.map), client_id)
                };
                let positions: Vec<Position> =
                    changes.iter().map(|(position, _)| *position).collect();
                apply_tile_changes(&mut map.lock().unwrap(), &changes);
                {
                    let inner = inner.lock().unwrap();
                    let _ = inner.events.send(ServerEvent::Changes {
                        client_id,
                        positions: positions.clone(),
                    });
                }
                // NetworkedBatchAction broadcast, owner excluded.
                let dirty = dirty_nodes_for_positions(&positions);
                broadcast_nodes_from(inner, &dirty, client_id);
                true
            }
            Packet::AddHouse | Packet::EditHouse | Packet::RemoveHouse => true,
            Packet::ClientUpdateCursor(mut cursor) => {
                let (client_id, color_changed) = {
                    let mut inner = inner.lock().unwrap();
                    let Some(peer) = inner.clients.get_mut(&peer_id) else {
                        return false;
                    };
                    let changed = peer.info.color != cursor.color;
                    peer.info.color = cursor.color;
                    (peer.info.client_id, changed)
                };
                cursor.id = client_id;
                if color_changed {
                    let inner = inner.lock().unwrap();
                    let list = inner.client_list();
                    let _ = inner.events.send(ServerEvent::ClientList(list));
                }
                broadcast_cursor_from(inner, cursor);
                let inner = inner.lock().unwrap();
                let _ = inner.events.send(ServerEvent::Cursor(cursor));
                true
            }
            Packet::ClientTalk(message) => {
                let name = {
                    let inner = inner.lock().unwrap();
                    inner
                        .clients
                        .get(&peer_id)
                        .map(|peer| peer.info.name.clone())
                        .unwrap_or_default()
                };
                let message = wx_utf8(&message);
                broadcast_chat_from(inner, &name, &message);
                true
            }
            _ => {
                let inner = inner.lock().unwrap();
                let _ = inner.events.send(ServerEvent::Message(
                    "Invalid editor packet receieved, connection severed.".to_owned(),
                ));
                false
            }
        }
    }
}

fn broadcast_chat_from(inner: &Arc<Mutex<ServerInner>>, speaker: &str, message: &str) {
    let (writers, server_name, events) = {
        let inner = inner.lock().unwrap();
        if inner.clients.is_empty() {
            return;
        }
        (
            inner.writers(),
            inner.state.name().to_owned(),
            inner.events.clone(),
        )
    };
    let packet = Packet::ServerTalk {
        speaker: speaker.as_bytes().to_vec(),
        message: message.as_bytes().to_vec(),
    };
    for writer in writers {
        let _ = send_packet(&writer, &packet);
    }
    let _ = events.send(ServerEvent::Chat {
        speaker: server_name,
        message: message.to_owned(),
    });
}

fn broadcast_cursor_from(inner: &Arc<Mutex<ServerInner>>, cursor: LiveCursor) {
    let writers = {
        let mut inner = inner.lock().unwrap();
        if inner.clients.is_empty() {
            return;
        }
        if cursor.id != 0 {
            inner.state.cursors.insert(cursor.id, cursor);
        }
        inner
            .clients
            .values()
            .filter(|peer| peer.info.client_id != cursor.id)
            .map(|peer| Arc::clone(&peer.writer))
            .collect::<Vec<_>>()
    };
    for writer in writers {
        let _ = send_packet(&writer, &Packet::CursorUpdate(cursor));
    }
}

fn broadcast_nodes_from(inner: &Arc<Mutex<ServerInner>>, dirty: &[DirtyNode], owner: u32) {
    if dirty.is_empty() {
        return;
    }
    let (map, targets) = {
        let inner = inner.lock().unwrap();
        let targets: Vec<(PeerWriter, VisibleNodes)> = inner
            .clients
            .values()
            .filter(|peer| owner == 0 || peer.info.client_id != owner)
            .map(|peer| (Arc::clone(&peer.writer), peer.visible.clone()))
            .collect();
        (Arc::clone(&inner.map), targets)
    };
    if targets.is_empty() {
        return;
    }
    let map = map.lock().unwrap();
    for node in dirty {
        for (writer, visible) in &targets {
            // Each visible half gets its own `sendNode` even when
            // that half's floor mask is 0: the packet then carries
            // no floors and an overground header bit (`sendNode`
            // derives underground from the mask), which still
            // marks the node visible on the receiver.
            for (underground, mask) in [(true, node.floors & 0xFF00), (false, node.floors & 0x00FF)]
            {
                if visible.contains(&(node.ndx, node.ndy, underground)) {
                    let update = node_update_from_map(&map, node.ndx, node.ndy, mask, true);
                    let _ = send_packet(writer, &Packet::Node(update));
                }
            }
        }
    }
}

/// What the client's log tab / editor would show.
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    Message(String),
    Accepted,
    Hello {
        /// `"Live Map - {server map name}"`, as `parseHello` names it.
        map_name: String,
        width: u16,
        height: u16,
    },
    Kicked(String),
    Chat {
        speaker: String,
        message: String,
    },
    NodeApplied {
        ndx: i32,
        ndy: i32,
        underground: bool,
    },
    Cursor(LiveCursor),
    StartOperation {
        operation: String,
        status_text: String,
    },
    UpdateOperation {
        percent: u32,
        status_text: String,
    },
    /// The original closes all editors, loads a map and re-readies;
    /// headless, the caller decides and calls `send_ready`.
    ChangeClientVersion,
    Disconnected,
}

#[derive(Debug, Clone)]
pub struct LiveClientConfig {
    pub name: String,
    pub password: String,
    /// Sent in hello; the original always sends 0.
    pub client_version: u32,
}

impl Default for LiveClientConfig {
    fn default() -> Self {
        Self {
            name: "User".to_owned(),
            password: String::new(),
            client_version: 0,
        }
    }
}

struct ClientInner {
    state: LiveSocketState,
    map: Arc<Mutex<Map>>,
    map_name: String,
    host: String,
    hello_received: bool,
    writer: Arc<Mutex<TcpStream>>,
    query_nodes: BTreeSet<u32>,
    requested: HashSet<u32>,
    visible: HashSet<u32>,
    current_operation: String,
    events: Sender<ClientEvent>,
    closed: bool,
}

/// `LiveClient`: connects, says hello, keeps a local map fed by node
/// updates.
pub struct LiveClient {
    inner: Arc<Mutex<ClientInner>>,
    host: String,
    events: Option<Receiver<ClientEvent>>,
}

impl LiveClient {
    pub fn connect(addr: impl ToSocketAddrs, config: LiveClientConfig) -> SessionResult<Self> {
        let state = validated_state(&config.name, &config.password)?;
        let stream = TcpStream::connect(addr)?;
        stream.set_nodelay(true)?;
        let host = stream
            .peer_addr()
            .map(|addr| addr.ip().to_string())
            .unwrap_or_else(|_| "not connected".to_owned());
        let writer = Arc::new(Mutex::new(stream.try_clone()?));
        let (sender, events) = mpsc::channel();
        let inner = Arc::new(Mutex::new(ClientInner {
            state,
            map: Arc::new(Mutex::new(Map::default())),
            map_name: String::new(),
            host: host.clone(),
            hello_received: false,
            writer: Arc::clone(&writer),
            query_nodes: BTreeSet::new(),
            requested: HashSet::new(),
            visible: HashSet::new(),
            current_operation: String::new(),
            events: sender,
            closed: false,
        }));
        {
            let inner = inner.lock().unwrap();
            let _ = inner.events.send(ClientEvent::Message(
                "New Live mapping session started.".to_owned(),
            ));
            send_packet(
                &writer,
                &Packet::HelloFromClient {
                    rme_version: RME_VERSION_ID,
                    net_version: LIVE_NET_VERSION,
                    client_version: config.client_version,
                    name: inner.state.name().as_bytes().to_vec(),
                    password: inner.state.password().as_bytes().to_vec(),
                },
            )?;
        }
        {
            let inner = Arc::clone(&inner);
            std::thread::spawn(move || client_loop(inner, stream));
        }
        Ok(Self {
            inner,
            host,
            events: Some(events),
        })
    }

    pub fn host_name(&self) -> &str {
        &self.host
    }

    pub fn map(&self) -> Arc<Mutex<Map>> {
        Arc::clone(&self.inner.lock().unwrap().map)
    }

    pub fn map_name(&self) -> String {
        self.inner.lock().unwrap().map_name.clone()
    }

    pub fn cursors(&self) -> Vec<LiveCursor> {
        self.inner.lock().unwrap().state.cursor_list()
    }

    pub fn current_operation(&self) -> String {
        self.inner.lock().unwrap().current_operation.clone()
    }

    pub fn take_events(&mut self) -> Option<Receiver<ClientEvent>> {
        self.events.take()
    }

    fn send(&self, packet: &Packet) -> SessionResult<()> {
        let writer = {
            let inner = self.inner.lock().unwrap();
            if inner.closed {
                return Err(SessionError::Closed);
            }
            Arc::clone(&inner.writer)
        };
        let result = send_packet(&writer, packet);
        if let Err(error) = &result {
            // `send`'s async_write handler only logs the failure.
            let inner = self.inner.lock().unwrap();
            let _ = inner
                .events
                .send(ClientEvent::Message(format!("{}: {error}", inner.host)));
        }
        result
    }

    /// Whether the server hello arrived (`parseHello` created the
    /// editor); editor packets are only valid after it.
    pub fn hello_received(&self) -> bool {
        self.inner.lock().unwrap().hello_received
    }

    pub fn send_ready(&self) -> SessionResult<()> {
        self.send(&Packet::ReadyClient)
    }

    pub fn send_chat(&self, message: &str) -> SessionResult<()> {
        self.send(&Packet::ClientTalk(message.as_bytes().to_vec()))
    }

    /// `updateCursor`: id 77 on the wire, the server fixes it.
    pub fn update_cursor(&self, position: Position, color: [u8; 4]) -> SessionResult<()> {
        self.send(&Packet::ClientUpdateCursor(LiveCursor {
            id: 77,
            color,
            pos: position,
        }))
    }

    /// `queryNode`: flags the node containing tile (`x`, `y`) for the
    /// next [`send_node_requests`](Self::send_node_requests); the set
    /// dedupes like the original's `std::set`. Nodes already
    /// requested or visible are not re-queried: the original's
    /// drawer guarded on `isRequested`/`isVisible` before calling
    /// `QueryNode`, and that guard lives here so a per-frame caller
    /// does not re-request the whole viewport every frame.
    pub fn query_node(&self, x: i32, y: i32, underground: bool) {
        let index = node_index_for_tile(x, y, underground);
        let mut inner = self.inner.lock().unwrap();
        if inner.requested.contains(&index) || inner.visible.contains(&index) {
            return;
        }
        inner.query_nodes.insert(index);
        inner.requested.insert(index);
    }

    pub fn is_node_visible(&self, x: i32, y: i32, underground: bool) -> bool {
        self.inner
            .lock()
            .unwrap()
            .visible
            .contains(&node_index_for_tile(x, y, underground))
    }

    pub fn send_node_requests(&self) -> SessionResult<()> {
        let nodes = {
            let mut inner = self.inner.lock().unwrap();
            if inner.query_nodes.is_empty() {
                return Ok(());
            }
            let nodes: Vec<u32> = inner.query_nodes.iter().copied().collect();
            inner.query_nodes.clear();
            nodes
        };
        self.send(&Packet::RequestNodes(nodes))
    }

    /// Applies local tile changes and sends them (`sendChanges` after
    /// an editor commit): changes on nodes this client cannot see are
    /// dropped, as `Action::commit` drops them. Returns the positions
    /// actually sent; an empty list sends nothing.
    pub fn send_changes(&self, changes: &[(Position, Tile)]) -> SessionResult<Vec<Position>> {
        let sent: Vec<(Position, Tile)> = {
            let inner = self.inner.lock().unwrap();
            changes
                .iter()
                .filter(|(position, _)| {
                    let index = node_index_for_tile(position.x, position.y, position.z > 7);
                    inner.visible.contains(&index)
                })
                .cloned()
                .collect()
        };
        if sent.is_empty() {
            return Ok(Vec::new());
        }
        let map = self.map();
        apply_tile_changes(&mut map.lock().unwrap(), &sent);
        let positions: Vec<Position> = sent.iter().map(|(position, _)| *position).collect();
        self.send(&Packet::ChangeList(sent))?;
        Ok(positions)
    }

    /// `close`: shut the socket; the reader reports the disconnect.
    pub fn close(&self) {
        let writer = {
            let mut inner = self.inner.lock().unwrap();
            if inner.closed {
                return;
            }
            inner.closed = true;
            let _ = inner
                .events
                .send(ClientEvent::Message("Disconnected from server.".to_owned()));
            Arc::clone(&inner.writer)
        };
        let _ = writer.lock().unwrap().shutdown(Shutdown::Both);
    }
}

impl Drop for LiveClient {
    fn drop(&mut self) {
        self.close();
    }
}

enum ClientExit {
    /// Kick / unknown packet / malformed frame: `close()` ran.
    Closed,
    /// EOF or reset (`handleError`): log the host line, then close.
    Disconnected,
    /// `handleError`'s non-fatal branches: log this line, but
    /// neither close nor read again (deaf, still "connected").
    Deaf(String),
}

/// `LiveClient::handleError` for a failed read, mirroring the
/// peer mapping with the client's wording.
fn client_exit_for_read_error(error: &io::Error, host: &str) -> ClientExit {
    match error.kind() {
        io::ErrorKind::ConnectionReset | io::ErrorKind::UnexpectedEof => ClientExit::Disconnected,
        io::ErrorKind::ConnectionAborted => {
            ClientExit::Deaf("You have left the server.".to_owned())
        }
        _ => ClientExit::Deaf(format!("{host}: {error}")),
    }
}

fn client_loop(inner: Arc<Mutex<ClientInner>>, mut stream: TcpStream) {
    let host = inner.lock().unwrap().host.clone();
    let codec = LiveCodec::new();
    let mut decoder = FrameDecoder::new();
    let mut buffer = [0u8; 8192];
    let exit = 'outer: loop {
        while let Some(frame) = decoder.next_frame() {
            let payload = match frame {
                Ok(payload) => payload,
                Err(_) => break 'outer ClientExit::Closed,
            };
            // `parsePacket` dispatches as it reads: earlier
            // packets in the frame stand even when a later one
            // is unknown or malformed.
            let mut reader = PacketReader::new(&payload, &codec);
            while let Some(packet) = reader.next_packet() {
                let packet = match packet {
                    Ok(packet) => packet,
                    Err(Error::UnknownPacket(_)) => {
                        let inner = inner.lock().unwrap();
                        let _ = inner
                            .events
                            .send(ClientEvent::Message("Unknown packet receieved!".to_owned()));
                        break 'outer ClientExit::Closed;
                    }
                    Err(_) => break 'outer ClientExit::Closed,
                };
                if !handle_client_packet(&inner, packet) {
                    break 'outer ClientExit::Closed;
                }
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) => break ClientExit::Disconnected,
            Ok(count) => decoder.push(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => break client_exit_for_read_error(&error, &host),
        }
    };
    let mut inner = inner.lock().unwrap();
    if inner.closed {
        // Local `close()` already logged and shut the socket.
        return;
    }
    match exit {
        ClientExit::Deaf(line) => {
            let _ = inner.events.send(ClientEvent::Message(line));
        }
        ClientExit::Disconnected => {
            inner.closed = true;
            let _ = inner.events.send(ClientEvent::Message(format!(
                "{}: disconnected.",
                inner.host
            )));
            let _ = inner.events.send(ClientEvent::Disconnected);
        }
        ClientExit::Closed => {
            inner.closed = true;
            let _ = inner.events.send(ClientEvent::Disconnected);
        }
    }
}

/// Returns false when the connection must close.
fn handle_client_packet(inner: &Arc<Mutex<ClientInner>>, packet: Packet) -> bool {
    match packet {
        Packet::HelloFromServer {
            map_name,
            width,
            height,
        } => {
            // The map name is a raw `std::string` in the original
            // (no `wxstr`), so it is kept lossy rather than
            // wx-converted; invalid UTF-8 is the residual gap.
            let map_name = format!("Live Map - {}", String::from_utf8_lossy(&map_name));
            let mut inner = inner.lock().unwrap();
            inner.map_name = map_name.clone();
            inner.hello_received = true;
            // `parseHello` creates a fresh editor: the local map
            // and its node visibility start over (queued node
            // requests in `query_nodes` survive, as the original's
            // `queryNodeList` did).
            inner.requested.clear();
            inner.visible.clear();
            {
                let mut map = inner.map.lock().unwrap();
                *map = Map {
                    width,
                    height,
                    name: map_name.clone(),
                    ..Map::default()
                };
            }
            let _ = inner.events.send(ClientEvent::Hello {
                map_name,
                width,
                height,
            });
            true
        }
        Packet::Kick(message) => {
            let inner = inner.lock().unwrap();
            // `PopupDialog("Disconnected", wxstr(kickMessage), …)`.
            let _ = inner.events.send(ClientEvent::Kicked(wx_utf8(&message)));
            false
        }
        Packet::AcceptedClient => {
            let writer = {
                let inner = inner.lock().unwrap();
                let _ = inner.events.send(ClientEvent::Accepted);
                Arc::clone(&inner.writer)
            };
            // parseClientAccepted answers with ready; a failed
            // send only logs (`async_write` handler), it does not
            // close the connection.
            if let Err(error) = send_packet(&writer, &Packet::ReadyClient) {
                let inner = inner.lock().unwrap();
                let _ = inner
                    .events
                    .send(ClientEvent::Message(format!("{}: {error}", inner.host)));
            }
            true
        }
        Packet::ChangeClientVersion => {
            let inner = inner.lock().unwrap();
            let _ = inner.events.send(ClientEvent::ChangeClientVersion);
            true
        }
        Packet::ServerTalk { speaker, message } => {
            let inner = inner.lock().unwrap();
            let _ = inner.events.send(ClientEvent::Chat {
                speaker: wx_utf8(&speaker),
                message: wx_utf8(&message),
            });
            true
        }
        Packet::Node(update) => {
            let index = pack_node_index(update.ndx, update.ndy, update.underground);
            // `receiveNode` only checks that the leaf exists, and
            // both halves share one leaf: a node known in either
            // half accepts (and becomes visible in) the other —
            // which is how the server's zero-mask half packets
            // land.
            let other_half = pack_node_index(update.ndx, update.ndy, !update.underground);
            let mut guard = inner.lock().unwrap();
            if !guard.hello_received {
                // `parseNode` dereferences the editor `parseHello`
                // creates; before hello there is nowhere to apply
                // the update, so it is dropped instead of crashing.
                return true;
            }
            let known = |set: &HashSet<u32>| set.contains(&index) || set.contains(&other_half);
            if !known(&guard.requested) && !known(&guard.visible) {
                let _ = guard.events.send(ClientEvent::Message(format!(
                    "Warning: Received update for unknown tile ({}/{}/{})",
                    update.ndx * 4,
                    update.ndy * 4,
                    update.underground
                )));
                return true;
            }
            guard.requested.remove(&index);
            guard.visible.insert(index);
            let map = Arc::clone(&guard.map);
            let events = guard.events.clone();
            drop(guard);
            apply_node_update(&mut map.lock().unwrap(), &update);
            let _ = events.send(ClientEvent::NodeApplied {
                ndx: update.ndx,
                ndy: update.ndy,
                underground: update.underground,
            });
            true
        }
        Packet::CursorUpdate(cursor) => {
            let mut inner = inner.lock().unwrap();
            inner.state.cursors.insert(cursor.id, cursor);
            let _ = inner.events.send(ClientEvent::Cursor(cursor));
            true
        }
        Packet::StartOperation(operation) => {
            let operation = wx_utf8(&operation);
            let mut inner = inner.lock().unwrap();
            inner.current_operation = operation.clone();
            let _ = inner.events.send(ClientEvent::StartOperation {
                status_text: format!("Server Operation in Progress: {operation}... (0%)"),
                operation,
            });
            true
        }
        Packet::UpdateOperation(percent) => {
            let inner = inner.lock().unwrap();
            // `int32_t percent = message.read<uint32_t>()`: values
            // above `i32::MAX` wrap negative and never finish.
            let signed = percent as i32;
            let status_text = if signed >= 100 {
                "Server Operation Finished.".to_owned()
            } else {
                format!(
                    "Server Operation in Progress: {}... ({signed}%)",
                    inner.current_operation
                )
            };
            let _ = inner.events.send(ClientEvent::UpdateOperation {
                percent,
                status_text,
            });
            true
        }
        _ => {
            let inner = inner.lock().unwrap();
            let _ = inner
                .events
                .send(ClientEvent::Message("Unknown packet receieved!".to_owned()));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::Item;
    use std::sync::mpsc::RecvTimeoutError;

    fn tile(ground: u16) -> Tile {
        Tile {
            ground: Some(Item::new(ground)),
            ..Tile::default()
        }
    }

    fn server_map() -> Arc<Mutex<Map>> {
        let mut map = Map {
            width: 1000,
            height: 1000,
            ..Map::default()
        };
        map.tiles.insert(Position::new(100, 200, 7), tile(4526));
        map.tiles.insert(Position::new(101, 200, 7), tile(103));
        map.tiles.insert(Position::new(100, 200, 8), tile(999));
        Arc::new(Mutex::new(map))
    }

    fn wait_server(
        events: &Receiver<ServerEvent>,
        mut pick: impl FnMut(&ServerEvent) -> bool,
    ) -> ServerEvent {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match events.recv_timeout(left) {
                Ok(event) if pick(&event) => return event,
                Ok(_) => {}
                Err(error) => panic!("waiting for server event: {error}"),
            }
        }
    }

    fn wait_client(
        events: &Receiver<ClientEvent>,
        mut pick: impl FnMut(&ClientEvent) -> bool,
    ) -> ClientEvent {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match events.recv_timeout(left) {
                Ok(event) if pick(&event) => return event,
                Ok(_) => {}
                Err(error) => panic!("waiting for client event: {error}"),
            }
        }
    }

    fn connect_client(
        server: &LiveServer,
        name: &str,
        password: &str,
    ) -> (LiveClient, Receiver<ClientEvent>) {
        let mut client = LiveClient::connect(
            server.local_addr(),
            LiveClientConfig {
                name: name.to_owned(),
                password: password.to_owned(),
                client_version: 0,
            },
        )
        .unwrap();
        let events = client.take_events().unwrap();
        (client, events)
    }

    #[test]
    fn port_and_identity_validation_match_original() {
        assert_eq!(validate_port(7171).unwrap(), 7171);
        for bad in [0, -1, 65536] {
            assert_eq!(
                validate_port(bad).unwrap_err().to_string(),
                "Port must be a number in the range 1-65535."
            );
        }
        assert_eq!(free_client_id(0), Some(1));
        assert_eq!(free_client_id(0b101), Some(2));
        assert_eq!(free_client_id(0xFFFF), None);
        let error = LiveClient::connect(
            "127.0.0.1:1",
            LiveClientConfig {
                name: String::new(),
                ..LiveClientConfig::default()
            },
        )
        .err()
        .unwrap();
        assert_eq!(error.to_string(), "Must provide a name.");
    }

    #[test]
    fn dirty_nodes_merge_floor_masks() {
        let dirty = dirty_nodes_for_positions(&[
            Position::new(100, 200, 7),
            Position::new(101, 203, 8),
            Position::new(104, 200, 7),
            Position::new(100, 200, 20),
        ]);
        assert_eq!(
            dirty,
            vec![
                DirtyNode {
                    ndx: 25,
                    ndy: 50,
                    floors: (1 << 7) | (1 << 8),
                },
                DirtyNode {
                    ndx: 26,
                    ndy: 50,
                    floors: 1 << 7,
                },
            ]
        );
    }

    #[test]
    fn two_clients_sync_nodes_chat_cursor_and_changes() {
        let map = server_map();
        let mut server = LiveServer::bind(
            "127.0.0.1:0",
            Arc::clone(&map),
            LiveServerConfig {
                name: "Host".to_owned(),
                password: "secret".to_owned(),
                map_name: "canary".to_owned(),
            },
        )
        .unwrap();
        let server_events = server.take_events().unwrap();

        let (alice, alice_events) = connect_client(&server, "Alice", "secret");
        let hello = wait_client(&alice_events, |e| matches!(e, ClientEvent::Hello { .. }));
        assert_eq!(
            hello,
            ClientEvent::Hello {
                map_name: "Live Map - canary".to_owned(),
                width: 1000,
                height: 1000,
            }
        );
        let connected = wait_server(&server_events, |e| {
            matches!(e, ServerEvent::ClientConnected(_))
        });
        let ServerEvent::ClientConnected(info) = connected else {
            unreachable!()
        };
        assert_eq!((info.client_id, info.name.as_str()), (1, "Alice"));

        // Node request: overground floors only, then underground.
        alice.query_node(100, 200, false);
        alice.query_node(100, 200, false); // set dedupe
        alice.send_node_requests().unwrap();
        wait_client(&alice_events, |e| {
            matches!(
                e,
                ClientEvent::NodeApplied {
                    underground: false,
                    ..
                }
            )
        });
        {
            let map = alice.map();
            let map = map.lock().unwrap();
            assert_eq!(map.get_tile(Position::new(100, 200, 7)), Some(&tile(4526)));
            assert_eq!(map.get_tile(Position::new(100, 200, 8)), None);
        }
        alice.query_node(100, 200, true);
        alice.send_node_requests().unwrap();
        wait_client(&alice_events, |e| {
            matches!(
                e,
                ClientEvent::NodeApplied {
                    underground: true,
                    ..
                }
            )
        });
        assert_eq!(
            alice
                .map()
                .lock()
                .unwrap()
                .get_tile(Position::new(100, 200, 8)),
            Some(&tile(999))
        );

        let (bob, bob_events) = connect_client(&server, "Bob", "secret");
        wait_client(&bob_events, |e| matches!(e, ClientEvent::Hello { .. }));
        bob.query_node(100, 200, false);
        bob.send_node_requests().unwrap();
        wait_client(&bob_events, |e| {
            matches!(e, ClientEvent::NodeApplied { .. })
        });
        assert_eq!(server.clients().len(), 2);
        assert_eq!(server.clients()[1].client_id, 2);

        // Chat reaches both, server log speaker is the host (quirk).
        alice.send_chat("hello bob").unwrap();
        for events in [&alice_events, &bob_events] {
            let chat = wait_client(events, |e| matches!(e, ClientEvent::Chat { .. }));
            assert_eq!(
                chat,
                ClientEvent::Chat {
                    speaker: "Alice".to_owned(),
                    message: "hello bob".to_owned(),
                }
            );
        }
        let logged = wait_server(&server_events, |e| matches!(e, ServerEvent::Chat { .. }));
        assert_eq!(
            logged,
            ServerEvent::Chat {
                speaker: "Host".to_owned(),
                message: "hello bob".to_owned(),
            }
        );

        // Cursor id is fixed to Alice's client id; Alice gets no echo.
        alice
            .update_cursor(Position::new(100, 200, 7), [255, 0, 0, 255])
            .unwrap();
        let cursor = wait_client(&bob_events, |e| matches!(e, ClientEvent::Cursor(_)));
        let ClientEvent::Cursor(cursor) = cursor else {
            unreachable!()
        };
        assert_eq!(cursor.id, 1);
        assert_eq!(cursor.color, [255, 0, 0, 255]);

        // Alice edits a visible tile: server map + Bob update, and a
        // change on an unseen node is dropped client-side.
        let sent = alice
            .send_changes(&[
                (Position::new(100, 200, 7), tile(777)),
                (Position::new(500, 500, 7), tile(888)),
            ])
            .unwrap();
        assert_eq!(sent, vec![Position::new(100, 200, 7)]);
        wait_server(&server_events, |e| matches!(e, ServerEvent::Changes { .. }));
        assert_eq!(
            map.lock().unwrap().get_tile(Position::new(100, 200, 7)),
            Some(&tile(777))
        );
        wait_client(&bob_events, |e| {
            matches!(e, ClientEvent::NodeApplied { .. })
        });
        assert_eq!(
            bob.map()
                .lock()
                .unwrap()
                .get_tile(Position::new(100, 200, 7)),
            Some(&tile(777))
        );

        // Host broadcasts: operation, chat, node edit.
        server.start_operation("Saving");
        server.update_operation(50);
        server.update_operation(100);
        let start = wait_client(&alice_events, |e| {
            matches!(e, ClientEvent::StartOperation { .. })
        });
        assert!(matches!(
            start,
            ClientEvent::StartOperation { ref status_text, .. }
                if status_text == "Server Operation in Progress: Saving... (0%)"
        ));
        let done = wait_client(&alice_events, |e| {
            matches!(e, ClientEvent::UpdateOperation { percent: 100, .. })
        });
        assert!(matches!(
            done,
            ClientEvent::UpdateOperation { ref status_text, .. }
                if status_text == "Server Operation Finished."
        ));
        map.lock()
            .unwrap()
            .tiles
            .insert(Position::new(101, 200, 7), tile(555));
        server.broadcast_changes(&[Position::new(101, 200, 7)]);
        wait_client(&bob_events, |e| {
            matches!(e, ClientEvent::NodeApplied { .. })
        });
        assert_eq!(
            bob.map()
                .lock()
                .unwrap()
                .get_tile(Position::new(101, 200, 7)),
            Some(&tile(555))
        );

        // Disconnect frees the client-id bit.
        bob.close();
        wait_server(
            &server_events,
            |e| matches!(e, ServerEvent::ClientDisconnected(info) if info.name == "Bob"),
        );
        assert_eq!(server.clients().len(), 1);
        server.close();
    }

    #[test]
    fn client_list_and_zero_mask_broadcasts_match_original() {
        let map = server_map();
        let mut server = LiveServer::bind(
            "127.0.0.1:0",
            Arc::clone(&map),
            LiveServerConfig {
                name: "Host".to_owned(),
                password: "secret".to_owned(),
                map_name: "canary".to_owned(),
            },
        )
        .unwrap();
        let server_events = server.take_events().unwrap();
        // `createLogWindow`: two startup rows, then the (empty)
        // client list from `updateClientList`.
        assert!(matches!(
            server_events.recv_timeout(Duration::from_secs(5)),
            Ok(ServerEvent::Message(text)) if text == "New Live mapping session started."
        ));
        assert!(matches!(
            server_events.recv_timeout(Duration::from_secs(5)),
            Ok(ServerEvent::Message(text)) if text.starts_with("Hosted on server 127.0.0.1:")
        ));
        assert_eq!(
            server_events.recv_timeout(Duration::from_secs(5)),
            Ok(ServerEvent::ClientList(Vec::new()))
        );

        // A peer that never says hello still sits in the client
        // list (empty name, client id 0), and its removal still
        // triggers `updateClientList`.
        let raw = TcpStream::connect(server.local_addr()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while server.clients().is_empty() {
            assert!(std::time::Instant::now() < deadline, "peer never accepted");
            std::thread::sleep(Duration::from_millis(5));
        }
        let pending = server.clients();
        assert_eq!(pending.len(), 1);
        assert_eq!((pending[0].client_id, pending[0].name.as_str()), (0, ""));
        drop(raw);
        let list = wait_server(&server_events, |e| matches!(e, ServerEvent::ClientList(_)));
        assert_eq!(list, ServerEvent::ClientList(Vec::new()));

        // Alice sees only the underground half; a host edit on
        // the overground half still sends her that half's
        // zero-mask node packet, marking it visible (no floors,
        // no unknown-tile warning).
        let (alice, alice_events) = connect_client(&server, "Alice", "secret");
        wait_client(&alice_events, |e| matches!(e, ClientEvent::Hello { .. }));
        alice.query_node(100, 200, true);
        alice.send_node_requests().unwrap();
        wait_client(&alice_events, |e| {
            matches!(
                e,
                ClientEvent::NodeApplied {
                    underground: true,
                    ..
                }
            )
        });
        assert!(!alice.is_node_visible(100, 200, false));
        map.lock()
            .unwrap()
            .tiles
            .insert(Position::new(100, 200, 7), tile(555));
        server.broadcast_changes(&[Position::new(100, 200, 7)]);
        let applied = wait_client(&alice_events, |e| {
            matches!(e, ClientEvent::NodeApplied { .. })
        });
        assert_eq!(
            applied,
            ClientEvent::NodeApplied {
                ndx: 25,
                ndy: 50,
                underground: false,
            }
        );
        assert!(alice.is_node_visible(100, 200, false));
        // The zero-mask packet carried no floors: her overground
        // tile is still absent.
        assert_eq!(
            alice
                .map()
                .lock()
                .unwrap()
                .get_tile(Position::new(100, 200, 7)),
            None
        );

        // A second hello after ready is an invalid editor packet.
        alice
            .send(&Packet::HelloFromClient {
                rme_version: RME_VERSION_ID,
                net_version: LIVE_NET_VERSION,
                client_version: 0,
                name: b"Alice".to_vec(),
                password: b"secret".to_vec(),
            })
            .unwrap();
        let invalid = wait_server(
            &server_events,
            |e| matches!(e, ServerEvent::Message(text) if text.contains("Invalid editor packet")),
        );
        assert!(matches!(invalid, ServerEvent::Message(_)));
        server.close();
    }

    #[test]
    fn wrong_password_and_wrong_version_are_refused() {
        let mut server = LiveServer::bind(
            "127.0.0.1:0",
            server_map(),
            LiveServerConfig {
                password: "secret".to_owned(),
                ..LiveServerConfig::default()
            },
        )
        .unwrap();
        let server_events = server.take_events().unwrap();

        let (_mallory, mallory_events) = connect_client(&server, "Mallory", "wrong");
        wait_client(&mallory_events, |e| matches!(e, ClientEvent::Disconnected));
        let refused = wait_server(
            &server_events,
            |e| matches!(e, ServerEvent::Message(text) if text.contains("wrong password")),
        );
        assert!(matches!(refused, ServerEvent::Message(_)));
        assert!(server.clients().is_empty());

        // Raw hello with a wrong editor version gets the kick packet.
        let mut raw = TcpStream::connect(server.local_addr()).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let hello = Packet::HelloFromClient {
            rme_version: 1,
            net_version: LIVE_NET_VERSION,
            client_version: 0,
            name: b"Old".to_vec(),
            password: b"secret".to_vec(),
        };
        raw.write_all(&encode_packet(&hello).unwrap()).unwrap();
        let mut decoder = FrameDecoder::new();
        let mut buffer = [0u8; 256];
        let packets = loop {
            if let Some(frame) = decoder.next_packets(&LiveCodec::new()) {
                break frame.unwrap();
            }
            let count = raw.read(&mut buffer).unwrap();
            assert!(count > 0, "connection closed without a kick");
            decoder.push(&buffer[..count]);
        };
        assert_eq!(
            packets,
            vec![Packet::Kick(b"Wrong editor version.".to_vec())]
        );

        // An editor packet before login severs the connection.
        let mut raw = TcpStream::connect(server.local_addr()).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        raw.write_all(&encode_packet(&Packet::ClientTalk(b"hi".to_vec())).unwrap())
            .unwrap();
        let mut buffer = [0u8; 64];
        assert_eq!(raw.read(&mut buffer).unwrap(), 0);
        let invalid = wait_server(
            &server_events,
            |e| matches!(e, ServerEvent::Message(text) if text.contains("Invalid login packet")),
        );
        assert!(matches!(invalid, ServerEvent::Message(_)));
        server.close();
        // Events channel stays usable after close for queued messages.
        assert!(matches!(
            server_events.recv_timeout(Duration::from_millis(10)),
            Ok(_) | Err(RecvTimeoutError::Timeout)
        ));
    }
    #[test]
    fn wx_utf8_and_read_error_mapping_match_original() {
        assert_eq!(wx_utf8(b"Alice"), "Alice");
        // c_str() ends at the first NUL; invalid UTF-8 converts to
        // the empty string, not replacement characters.
        assert_eq!(wx_utf8(b"Al\0ice"), "Al");
        assert_eq!(wx_utf8(&[0xFF, b'a']), "");
        assert_eq!(wx_utf8("Zażółć".as_bytes()), "Zażółć");

        let aborted = io::Error::from(io::ErrorKind::ConnectionAborted);
        assert!(matches!(
            peer_exit_for_read_error(&aborted, "Alice", "127.0.0.1"),
            PeerExit::Deaf(line) if line == "Alice have left the server."
        ));
        let reset = io::Error::from(io::ErrorKind::ConnectionReset);
        assert!(matches!(
            peer_exit_for_read_error(&reset, "Alice", "127.0.0.1"),
            PeerExit::Disconnected
        ));
        let other = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(matches!(
            peer_exit_for_read_error(&other, "Alice", "127.0.0.1"),
            PeerExit::Deaf(line) if line.starts_with("127.0.0.1: ")
        ));

        // The client's `handleError` wording differs on aborted.
        assert!(matches!(
            client_exit_for_read_error(&aborted, "127.0.0.1"),
            ClientExit::Deaf(line) if line == "You have left the server."
        ));
        assert!(matches!(
            client_exit_for_read_error(&reset, "127.0.0.1"),
            ClientExit::Disconnected
        ));
        assert!(matches!(
            client_exit_for_read_error(&other, "127.0.0.1"),
            ClientExit::Deaf(line) if line.starts_with("127.0.0.1: ")
        ));
    }

    #[test]
    fn peer_frame_dispatch_and_wx_strings_match_original() {
        let mut server = LiveServer::bind(
            "127.0.0.1:0",
            server_map(),
            LiveServerConfig {
                password: "secret".to_owned(),
                map_name: "canary".to_owned(),
                ..LiveServerConfig::default()
            },
        )
        .unwrap();
        let server_events = server.take_events().unwrap();
        let hello = |name: &[u8], password: &[u8]| Packet::HelloFromClient {
            rme_version: RME_VERSION_ID,
            net_version: LIVE_NET_VERSION,
            client_version: 0,
            name: name.to_vec(),
            password: password.to_vec(),
        };
        let read_to_eof = |raw: &mut TcpStream| -> Vec<Packet> {
            let mut decoder = FrameDecoder::new();
            let mut packets = Vec::new();
            let mut buffer = [0u8; 256];
            loop {
                while let Some(frame) = decoder.next_packets(&LiveCodec::new()) {
                    packets.extend(frame.unwrap());
                }
                match raw.read(&mut buffer).unwrap() {
                    0 => return packets,
                    count => decoder.push(&buffer[..count]),
                }
            }
        };

        // One login frame: hello (name/password truncated at the
        // NUL by the wx conversion), ready, then a second ready —
        // the connected guard closes silently, with no
        // invalid-packet log, after Accepted + HelloFromServer.
        let mut raw = TcpStream::connect(server.local_addr()).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        raw.write_all(
            &crate::encode_packets(&[
                hello(b"Al\0ice", b"secret\0junk"),
                Packet::ReadyClient,
                Packet::ReadyClient,
            ])
            .unwrap(),
        )
        .unwrap();
        let packets = read_to_eof(&mut raw);
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0], Packet::AcceptedClient);
        assert!(matches!(packets[1], Packet::HelloFromServer { .. }));
        let connected = wait_server(&server_events, |e| {
            matches!(e, ServerEvent::ClientConnected(_))
        });
        let ServerEvent::ClientConnected(info) = connected else {
            unreachable!()
        };
        assert_eq!(info.name, "Al");

        // The dispatch mode is per frame: chat in the same frame
        // as ready is still a login packet, hence invalid there.
        let mut raw = TcpStream::connect(server.local_addr()).unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        raw.write_all(
            &crate::encode_packets(&[
                hello(b"Bob", b"secret"),
                Packet::ReadyClient,
                Packet::ClientTalk(b"hi".to_vec()),
            ])
            .unwrap(),
        )
        .unwrap();
        let packets = read_to_eof(&mut raw);
        assert_eq!(packets.len(), 2);
        let invalid = wait_server(
            &server_events,
            |e| matches!(e, ServerEvent::Message(text) if text.contains("Invalid login packet")),
        );
        assert!(matches!(invalid, ServerEvent::Message(_)));

        // Chat goes through wxstr too: NUL truncates, invalid
        // UTF-8 becomes the empty message.
        let (carol, carol_events) = connect_client(&server, "Carol", "secret");
        wait_client(&carol_events, |e| matches!(e, ClientEvent::Hello { .. }));
        carol
            .send(&Packet::ClientTalk(b"hi\0there".to_vec()))
            .unwrap();
        let chat = wait_client(&carol_events, |e| matches!(e, ClientEvent::Chat { .. }));
        assert_eq!(
            chat,
            ClientEvent::Chat {
                speaker: "Carol".to_owned(),
                message: "hi".to_owned(),
            }
        );
        carol.send(&Packet::ClientTalk(vec![0xFF])).unwrap();
        let chat = wait_client(&carol_events, |e| matches!(e, ClientEvent::Chat { .. }));
        assert_eq!(
            chat,
            ClientEvent::Chat {
                speaker: "Carol".to_owned(),
                message: String::new(),
            }
        );
        server.close();
    }
    #[test]
    fn client_wx_percent_unknown_and_node_guards_match_original() {
        // A scripted raw server: node before hello, wx-converted
        // chat/operation, wrapping percent, an unrequested node,
        // then a chat + unknown type byte in one frame.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut floor = FloorUpdate::empty(7);
        floor.tiles[0] = Some(tile(4526));
        let node = NodeUpdate {
            ndx: 25,
            ndy: 50,
            underground: false,
            floors: vec![floor],
        };
        let server_thread = std::thread::spawn(move || {
            let (mut raw, _) = listener.accept().unwrap();
            raw.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut decoder = FrameDecoder::new();
            let mut read_packets = |raw: &mut TcpStream| -> Vec<Packet> {
                loop {
                    if let Some(frame) = decoder.next_packets(&LiveCodec::new()) {
                        return frame.unwrap();
                    }
                    let mut buffer = [0u8; 4096];
                    let count = raw.read(&mut buffer).unwrap();
                    assert!(count > 0, "client closed early");
                    decoder.push(&buffer[..count]);
                }
            };
            // Hello, then Accepted -> ready.
            assert!(matches!(
                read_packets(&mut raw)[0],
                Packet::HelloFromClient { .. }
            ));
            raw.write_all(&encode_packet(&Packet::AcceptedClient).unwrap())
                .unwrap();
            assert_eq!(read_packets(&mut raw), vec![Packet::ReadyClient]);
            raw.write_all(
                &crate::encode_packets(&[
                    Packet::Node(node.clone()),
                    Packet::HelloFromServer {
                        map_name: b"canary".to_vec(),
                        width: 1000,
                        height: 1000,
                    },
                    Packet::ServerTalk {
                        speaker: b"Al\0ice".to_vec(),
                        message: vec![0xFF],
                    },
                    Packet::StartOperation(b"Sav\0ing".to_vec()),
                    Packet::UpdateOperation(u32::MAX),
                    Packet::UpdateOperation(100),
                    Packet::Node(node.clone()),
                ])
                .unwrap(),
            )
            .unwrap();
            // The client's node request, then the node itself.
            let request = read_packets(&mut raw);
            assert_eq!(
                request,
                vec![Packet::RequestNodes(vec![pack_node_index(25, 50, false)])]
            );
            raw.write_all(&encode_packet(&Packet::Node(node)).unwrap())
                .unwrap();
            // Re-querying the visible node must not resend it;
            // only the other node is requested.
            let request = read_packets(&mut raw);
            let verdict =
                if request == vec![Packet::RequestNodes(vec![pack_node_index(26, 50, false)])] {
                    "only-other"
                } else {
                    "wrong-request"
                };
            let mut payload = encode_packet(&Packet::ServerTalk {
                speaker: b"srv".to_vec(),
                message: verdict.as_bytes().to_vec(),
            })
            .unwrap()[4..]
                .to_vec();
            payload.push(0x94);
            let mut frame = (payload.len() as u32).to_le_bytes().to_vec();
            frame.extend_from_slice(&payload);
            raw.write_all(&frame).unwrap();
        });

        let mut client = LiveClient::connect(addr, LiveClientConfig::default()).unwrap();
        let events = client.take_events().unwrap();
        let collect_until = |pick: &mut dyn FnMut(&ClientEvent) -> bool| {
            let mut collected = Vec::new();
            loop {
                let event = events
                    .recv_timeout(Duration::from_secs(5))
                    .expect("client event");
                let done = pick(&event);
                collected.push(event);
                if done {
                    return collected;
                }
            }
        };
        let collected = collect_until(
            &mut |event| matches!(event, ClientEvent::Message(text) if text.contains("unknown tile")),
        );
        assert!(
            collected
                .iter()
                .all(|event| !matches!(event, ClientEvent::NodeApplied { .. })),
            "node before hello and unrequested node are dropped: {collected:?}"
        );
        assert!(collected.contains(&ClientEvent::Chat {
            speaker: "Al".to_owned(),
            message: String::new(),
        }));
        assert!(collected.iter().any(|event| matches!(
            event,
            ClientEvent::StartOperation { operation, status_text }
                if operation == "Sav"
                    && status_text == "Server Operation in Progress: Sav... (0%)"
        )));
        // Percent wraps through int32: u32::MAX is -1%, not done.
        assert!(collected.iter().any(|event| matches!(
            event,
            ClientEvent::UpdateOperation { percent: u32::MAX, status_text }
                if status_text == "Server Operation in Progress: Sav... (-1%)"
        )));
        assert!(collected.iter().any(|event| matches!(
            event,
            ClientEvent::UpdateOperation { percent: 100, status_text }
                if status_text == "Server Operation Finished."
        )));
        assert!(client.hello_received());

        client.query_node(100, 200, false);
        client.query_node(100, 200, false);
        client.send_node_requests().unwrap();
        wait_client(&events, |event| {
            matches!(event, ClientEvent::NodeApplied { .. })
        });
        assert_eq!(
            client
                .map()
                .lock()
                .unwrap()
                .get_tile(Position::new(100, 200, 7)),
            Some(&tile(4526))
        );
        // Visible nodes are not re-queried (drawer guard).
        client.query_node(100, 200, false);
        client.query_node(104, 200, false);
        client.send_node_requests().unwrap();
        let collected = collect_until(&mut |event| matches!(event, ClientEvent::Disconnected));
        let chat_at = collected
            .iter()
            .position(|event| {
                matches!(event, ClientEvent::Chat { message, .. } if message == "only-other")
            })
            .expect("chat before the unknown packet in the same frame");
        let unknown_at = collected
            .iter()
            .position(|event| {
                matches!(event, ClientEvent::Message(text) if text == "Unknown packet receieved!")
            })
            .expect("unknown packet logged");
        assert!(chat_at < unknown_at);
        server_thread.join().unwrap();

        // EOF: host line first, then the disconnect.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let dropper = std::thread::spawn(move || {
            let (mut raw, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let _ = raw.read(&mut buffer);
        });
        let mut client = LiveClient::connect(addr, LiveClientConfig::default()).unwrap();
        let events = client.take_events().unwrap();
        let mut seen = Vec::new();
        loop {
            let event = events.recv_timeout(Duration::from_secs(5)).unwrap();
            let done = matches!(event, ClientEvent::Disconnected);
            seen.push(event);
            if done {
                break;
            }
        }
        assert!(seen.contains(&ClientEvent::Message("127.0.0.1: disconnected.".to_owned())));
        dropper.join().unwrap();

        // Kick text is wx-converted for the popup.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let kicker = std::thread::spawn(move || {
            let (mut raw, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let _ = raw.read(&mut buffer);
            raw.write_all(&encode_packet(&Packet::Kick(b"Bye\0junk".to_vec())).unwrap())
                .unwrap();
        });
        let mut client = LiveClient::connect(addr, LiveClientConfig::default()).unwrap();
        let events = client.take_events().unwrap();
        assert_eq!(
            wait_client(&events, |event| matches!(event, ClientEvent::Kicked(_))),
            ClientEvent::Kicked("Bye".to_owned())
        );
        kicker.join().unwrap();

        // An unknown type byte to the server logs the invalid
        // login/editor line, like a wrong-mode known packet.
        let mut server =
            LiveServer::bind("127.0.0.1:0", server_map(), LiveServerConfig::default()).unwrap();
        let server_events = server.take_events().unwrap();
        let mut raw = TcpStream::connect(server.local_addr()).unwrap();
        raw.write_all(&[1, 0, 0, 0, 0x94]).unwrap();
        let invalid = wait_server(
            &server_events,
            |event| matches!(event, ServerEvent::Message(text) if text.contains("Invalid login packet")),
        );
        assert!(matches!(invalid, ServerEvent::Message(_)));
        drop(raw);
        server.close();
    }
}
