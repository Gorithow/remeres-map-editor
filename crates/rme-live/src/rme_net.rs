//! The central-server connection (`rme_net.cpp`).
//!
//! Dead code in the original: the whole file sits under `#if 0`,
//! references types that no longer exist (`NetSocket`,
//! `NetworkConnection`) and has no call sites. What it describes
//! is a client for a hard-coded server (`127.0.0.1:31312`, an
//! earlier public address commented out) that decides whether
//! this editor may host live sessions (`CanHostLive`).
//!
//! The port implements that described protocol headlessly, on
//! the same `NetworkMessage` framing as live collaboration
//! (u32 size header, u16-length strings):
//!
//! - client → server `0x00`: hello — u32 `__LIVE_NET_VERSION__`,
//!   live user name, live password (the `LIVE_USERNAME` /
//!   `LIVE_PASSWORD` settings);
//! - server → client `0x00`: welcome — u8, `can_host` is `== 1`;
//! - server → client `0x01`: disconnect — string reason;
//! - either way `0x02`: ping, answered with a pong (`0x02`).
//!
//! Events mirror the wx events: established on welcome, lost on
//! disconnect (with the server's reason) or on socket loss (the
//! original's hard-coded `"GOOOFU"`; the event int 1/0 is
//! `from_server`). `EVT_RMENET_SHOW_SERVLIST` is declared but never
//! emitted there, and is a never-emitted variant here. Unknown
//! packet bytes are ignored, as the original's switch has no
//! default; a truncated packet closed the connection there (caught
//! `runtime_error`, then the socket-loss event), and does here.
//! `can_host` is set before the established event is queued, as in
//! `OnReceiveWelcome` (the original left it uninitialised until
//! then; here it starts false). An explicit `close()`/drop is the
//! original's `Close()` self-destruction: the socket goes away
//! without a lost event. Nothing in the GUI connects — as in the
//! original, there is no call site to wire.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

use crate::{Error, FrameDecoder, NetworkMessage, Result, LIVE_NET_VERSION};

/// The hard-coded server address (`RMENet::Connect`).
pub const RMENET_HOST: &str = "127.0.0.1";
pub const RMENET_PORT: u16 = 31312;

pub mod packet_type {
    /// Hello (client → server) and welcome (server → client).
    pub const HELLO: u8 = 0x00;
    pub const DISCONNECT: u8 = 0x01;
    /// Ping and pong share the byte.
    pub const PING: u8 = 0x02;
}

/// One server → client packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RmeNetPacket {
    Welcome { can_host: bool },
    Disconnect { message: String },
    Ping,
}

/// The hello frame `RMENet::Connect` sends on connecting.
pub fn encode_hello(username: &str, password: &str) -> Result<Vec<u8>> {
    let mut message = NetworkMessage::new();
    message.write_u8(packet_type::HELLO);
    message.write_u32(LIVE_NET_VERSION);
    message.write_string(username.as_bytes())?;
    message.write_string(password.as_bytes())?;
    Ok(message.finish())
}

/// The pong answering a ping (`OnReceivePing`).
pub fn encode_pong() -> Vec<u8> {
    let mut message = NetworkMessage::new();
    message.write_u8(packet_type::PING);
    message.finish()
}

/// Decodes one frame payload. `Ok(None)` is an unknown packet
/// byte, ignored like the original; truncated fields are errors.
pub fn decode_server_packet(payload: &[u8]) -> Result<Option<RmeNetPacket>> {
    let Some((&kind, rest)) = payload.split_first() else {
        return Err(Error::Truncated);
    };
    match kind {
        packet_type::HELLO => {
            let &can_host = rest.first().ok_or(Error::Truncated)?;
            Ok(Some(RmeNetPacket::Welcome {
                can_host: can_host == 1,
            }))
        }
        packet_type::DISCONNECT => {
            let len = rest.get(..2).ok_or(Error::Truncated)?;
            let len = u16::from_le_bytes([len[0], len[1]]) as usize;
            let bytes = &rest[2..];
            let bytes = bytes.get(..len).ok_or(Error::Truncated)?;
            Ok(Some(RmeNetPacket::Disconnect {
                message: String::from_utf8_lossy(bytes).into_owned(),
            }))
        }
        packet_type::PING => Ok(Some(RmeNetPacket::Ping)),
        _ => Ok(None),
    }
}

/// The wx events, as values: `EVT_RMENET_CONNECTION_ESTABLISHED`,
/// `EVT_RMENET_CONNECTION_LOST` (whose int was 1 for a server
/// disconnect, 0 for socket loss) and the declared-but-never-emitted
/// `EVT_RMENET_SHOW_SERVLIST`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RmeNetEvent {
    Established { can_host: bool },
    Lost { message: String, from_server: bool },
    ShowServList,
}

/// The address `RMENet::Connect` hard-codes.
pub fn default_addr() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), RMENET_PORT)
}

/// A connected `RMENet`: reader thread, ping auto-pong, events
/// drained with [`RmeNetClient::poll_events`].
pub struct RmeNetClient {
    writer: TcpStream,
    events: Receiver<RmeNetEvent>,
    can_host: Arc<AtomicBool>,
    /// Set by `close()`/drop so the reader's socket-loss report
    /// stays silent for an intentional close.
    closed: Arc<AtomicBool>,
}

impl RmeNetClient {
    /// Connects (the original waited up to 5 s) and sends hello.
    pub fn connect(
        addr: SocketAddr,
        username: &str,
        password: &str,
        timeout: Duration,
    ) -> std::io::Result<Self> {
        let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.write_all(&encode_hello(username, password).map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, error.to_string())
        })?)?;
        let mut reader = stream.try_clone()?;
        let (sender, events) = channel();
        let can_host = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let reader_can_host = Arc::clone(&can_host);
        let reader_closed = Arc::clone(&closed);
        std::thread::spawn(move || {
            // Socket loss reports GOOOFU unless this close was the
            // intentional `Close()` (parse-error closes still
            // report, as the original's socket event followed).
            let report_loss = |sender: &std::sync::mpsc::Sender<RmeNetEvent>| {
                if !reader_closed.load(Ordering::SeqCst) {
                    let _ = sender.send(RmeNetEvent::Lost {
                        message: "GOOOFU".to_owned(),
                        from_server: false,
                    });
                }
            };
            let mut decoder = FrameDecoder::new();
            let mut buffer = [0u8; 4096];
            'read: loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => {
                        report_loss(&sender);
                        break;
                    }
                    Ok(count) => decoder.push(&buffer[..count]),
                }
                while let Some(frame) = decoder.next_frame() {
                    let packet = frame.and_then(|payload| decode_server_packet(&payload));
                    match packet {
                        Ok(Some(RmeNetPacket::Welcome { can_host })) => {
                            // Set before the event, as OnReceiveWelcome.
                            reader_can_host.store(can_host, Ordering::SeqCst);
                            let _ = sender.send(RmeNetEvent::Established { can_host });
                        }
                        Ok(Some(RmeNetPacket::Disconnect { message })) => {
                            let _ = sender.send(RmeNetEvent::Lost {
                                message,
                                from_server: true,
                            });
                            break 'read;
                        }
                        Ok(Some(RmeNetPacket::Ping)) => {
                            if reader.write_all(&encode_pong()).is_err() {
                                report_loss(&sender);
                                break 'read;
                            }
                        }
                        Ok(None) => {}
                        Err(_) => {
                            // The original caught the parse error
                            // and closed; the socket-loss event
                            // follows from the close there, and is
                            // sent directly here.
                            report_loss(&sender);
                            break 'read;
                        }
                    }
                }
            }
            let _ = reader.shutdown(Shutdown::Both);
        });
        Ok(Self {
            writer: stream,
            events,
            can_host,
            closed,
        })
    }

    /// `RMENet::Connect()` itself: the hard-coded server, the
    /// `LIVE_USERNAME` / `LIVE_PASSWORD` settings values, and the
    /// original's 5-second connect wait. `Err` is its `false`
    /// (socket destroyed, nothing left behind).
    pub fn connect_default(username: &str, password: &str) -> std::io::Result<Self> {
        Self::connect(default_addr(), username, password, Duration::from_secs(5))
    }

    /// `RMENet::Log`: an empty body in the original.
    pub fn log(&self, _message: &str) {}

    /// Drains pending events.
    pub fn poll_events(&mut self) -> Vec<RmeNetEvent> {
        self.events.try_iter().collect()
    }

    /// `RMENet::CanHostLive`: already current before the established
    /// event is polled, as the original set the flag first.
    pub fn can_host_live(&self) -> bool {
        self.can_host.load(Ordering::SeqCst)
    }

    /// `RMENet::Close`: the socket is destroyed and the object
    /// schedules its own deletion; no lost event is generated.
    pub fn close(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        let _ = self.writer.shutdown(Shutdown::Both);
    }
}

impl Drop for RmeNetClient {
    /// Dropping the client closes the socket (the reader thread's
    /// clone would otherwise keep it open past the client's life)
    /// without a lost event, like `close()`.
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn hello_frame_shape() {
        let frame = encode_hello("user", "secret").expect("hello");
        // u32 size + 0x00 + u32 version + two u16-length strings.
        let payload = &frame[4..];
        assert_eq!(
            u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize,
            payload.len()
        );
        assert_eq!(payload[0], 0x00);
        assert_eq!(
            u32::from_le_bytes(payload[1..5].try_into().unwrap()),
            LIVE_NET_VERSION
        );
        assert_eq!(&payload[5..], b"\x04\x00user\x06\x00secret");
        assert_eq!(encode_pong(), vec![1, 0, 0, 0, 0x02]);
    }

    #[test]
    fn server_packet_decoding() {
        assert_eq!(
            decode_server_packet(&[0x00, 1]).expect("welcome"),
            Some(RmeNetPacket::Welcome { can_host: true })
        );
        // Only exactly 1 hosts (`ReadU8() == 1`).
        assert_eq!(
            decode_server_packet(&[0x00, 2]).expect("welcome"),
            Some(RmeNetPacket::Welcome { can_host: false })
        );
        assert_eq!(
            decode_server_packet(&[0x01, 3, 0, b'b', b'y', b'e']).expect("disconnect"),
            Some(RmeNetPacket::Disconnect {
                message: "bye".to_owned()
            })
        );
        assert_eq!(
            decode_server_packet(&[0x02]).expect("ping"),
            Some(RmeNetPacket::Ping)
        );
        assert_eq!(decode_server_packet(&[0x7F]).expect("unknown"), None);
        assert!(decode_server_packet(&[]).is_err());
        assert!(decode_server_packet(&[0x00]).is_err());
        assert!(decode_server_packet(&[0x01, 5, 0, b'x']).is_err());
    }

    #[test]
    fn client_welcome_ping_pong_and_disconnect() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            // Read the hello frame.
            let mut header = [0u8; 4];
            stream.read_exact(&mut header).expect("header");
            let size = u32::from_le_bytes(header) as usize;
            let mut payload = vec![0u8; size];
            stream.read_exact(&mut payload).expect("hello");
            assert_eq!(payload[0], 0x00);
            // Welcome (can host) + ping in separate frames.
            stream.write_all(&[2, 0, 0, 0, 0x00, 1]).expect("welcome");
            stream.write_all(&encode_pong()).expect("ping");
            // Expect the pong back, then disconnect with a reason.
            let mut pong = [0u8; 5];
            stream.read_exact(&mut pong).expect("pong");
            assert_eq!(pong, [1, 0, 0, 0, 0x02]);
            let mut message = NetworkMessage::new();
            message.write_u8(packet_type::DISCONNECT);
            message.write_string(b"maintenance").expect("string");
            stream.write_all(&message.finish()).expect("disconnect");
        });

        let mut client =
            RmeNetClient::connect(addr, "user", "secret", Duration::from_secs(5)).expect("connect");
        let mut events = Vec::new();
        for _ in 0..100 {
            events.extend(client.poll_events());
            if events.len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            events,
            vec![
                RmeNetEvent::Established { can_host: true },
                RmeNetEvent::Lost {
                    message: "maintenance".to_owned(),
                    from_server: true,
                },
            ]
        );
        assert!(client.can_host_live());
        server.join().expect("server thread");
    }

    #[test]
    fn socket_loss_reports_gooofu() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            drop(stream);
        });
        let mut client =
            RmeNetClient::connect(addr, "u", "p", Duration::from_secs(5)).expect("connect");
        let mut events = Vec::new();
        for _ in 0..100 {
            events.extend(client.poll_events());
            if !events.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            events,
            vec![RmeNetEvent::Lost {
                message: "GOOOFU".to_owned(),
                from_server: false,
            }]
        );
        server.join().expect("server thread");
    }

    fn drain_until(client: &mut RmeNetClient, count: usize) -> Vec<RmeNetEvent> {
        let mut events = Vec::new();
        for _ in 0..100 {
            events.extend(client.poll_events());
            if events.len() >= count {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        events
    }

    #[test]
    fn can_host_is_set_before_the_event_is_polled() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            // Unknown packet byte first (ignored), then welcome.
            stream.write_all(&[1, 0, 0, 0, 0x7F]).expect("unknown");
            stream.write_all(&[2, 0, 0, 0, 0x00, 1]).expect("welcome");
            std::thread::sleep(Duration::from_millis(200));
        });
        let mut client =
            RmeNetClient::connect(addr, "u", "p", Duration::from_secs(5)).expect("connect");
        assert!(!client.can_host_live());
        client.log("ignored, as in the original");
        // OnReceiveWelcome sets can_host before queueing the event,
        // so it is current before poll_events runs.
        for _ in 0..100 {
            if client.can_host_live() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(client.can_host_live());
        assert_eq!(
            drain_until(&mut client, 1),
            vec![RmeNetEvent::Established { can_host: true }]
        );
        server.join().expect("server thread");
    }

    #[test]
    fn truncated_packet_closes_with_gooofu() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            // Welcome without its can_host byte: the original's
            // ReadU8 throws, Close() runs, socket-loss follows.
            stream.write_all(&[1, 0, 0, 0, 0x00]).expect("truncated");
            std::thread::sleep(Duration::from_millis(200));
        });
        let mut client =
            RmeNetClient::connect(addr, "u", "p", Duration::from_secs(5)).expect("connect");
        assert_eq!(
            drain_until(&mut client, 1),
            vec![RmeNetEvent::Lost {
                message: "GOOOFU".to_owned(),
                from_server: false,
            }]
        );
        server.join().expect("server thread");
    }

    #[test]
    fn close_and_drop_are_silent_and_close_the_socket() {
        for use_drop in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let addr = listener.local_addr().expect("addr");
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("accept");
                // Read the hello, then expect EOF once the client
                // closes/drops (the reader clone must not keep the
                // socket open).
                let mut buffer = [0u8; 64];
                let mut total = 0;
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) => break total,
                        Ok(count) => total += count,
                        Err(_) => break total,
                    }
                }
            });
            let mut client =
                RmeNetClient::connect(addr, "u", "p", Duration::from_secs(5)).expect("connect");
            if use_drop {
                drop(client);
            } else {
                client.close();
                std::thread::sleep(Duration::from_millis(100));
                assert_eq!(client.poll_events(), vec![], "no lost event on Close()");
                drop(client);
            }
            assert!(server.join().expect("server thread") > 0, "hello arrived");
        }
    }

    #[test]
    fn default_address_is_the_hard_coded_server() {
        assert_eq!(default_addr().ip().to_string(), RMENET_HOST);
        assert_eq!(default_addr().port(), 31312);
    }
}
