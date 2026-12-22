//! Single-instance forwarding (`process_com.cpp` +
//! `Application::OnInit`'s `wxSingleInstanceChecker` dance).
//!
//! In the original this is compiled only on Windows
//! (`_USE_PROCESS_COM`): the first instance registers the wx IPC
//! service `rme_host`; a second instance, when `ONLY_ONE_INSTANCE`
//! is set, connects with topic `rme_talk`, executes the map file
//! name from its command line (if any) on the running instance and
//! exits. Accepting a `rme_talk` connection un-minimizes and
//! raises the window; executing a non-empty file name loads that
//! map. The server is created whether or not `ONLY_ONE_INSTANCE`
//! is set — the setting only gates forwarding-and-exiting.
//!
//! The port keeps those semantics on every platform over a
//! loopback TCP socket instead of wx IPC (DDE on Windows, a
//! socket elsewhere): the primary binds an ephemeral port and
//! records it in a per-user instance file, secondaries read it
//! back. Frames are `u32` length + `topic \0 file name`; the
//! reply is one byte, the `OnExec` result. A `rme_ping` topic
//! (no event, reply 1) tells a live primary from a stale instance
//! file without raising its window — the original's checker knew
//! without connecting, and with the setting off it never raised
//! the other instance either.
//!
//! Like the original's IPC, the socket is unauthenticated: any
//! local process can ask the editor to open a file. It binds
//! loopback only. File names travel as UTF-8 (lossy at the GUI
//! edge), where wxString was wide on Windows.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

/// The wx IPC service name (`RMEProcessServer::Create`).
pub const SERVICE_NAME: &str = "rme_host";
/// The connection topic (`MakeConnection(..., "rme_talk")`).
pub const TOPIC: &str = "rme_talk";
/// Liveness probe topic; see the module docs.
pub const PING_TOPIC: &str = "rme_ping";
/// Frame cap; a topic plus a path never legitimately nears this.
pub const MAX_PROCESS_FRAME: usize = 1024 * 1024;

const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// What a forwarded connection asks the running instance to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessEvent {
    /// `OnAcceptConnection`: un-minimize and raise the window.
    Raise,
    /// `OnExec` with a file name: `g_gui.LoadMap`.
    OpenFile(PathBuf),
}

/// The running instance's IPC server (`RMEProcessServer`).
/// Dropping it stops the accept thread and removes the instance
/// file if this server claimed it.
pub struct ProcessServer {
    addr: SocketAddr,
    events: Receiver<ProcessEvent>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    instance_file: Option<(PathBuf, String)>,
}

impl ProcessServer {
    /// Binds an ephemeral loopback port.
    pub fn bind_loopback() -> std::io::Result<Self> {
        Self::bind("127.0.0.1:0".parse().expect("loopback literal"))
    }

    pub fn bind(addr: SocketAddr) -> std::io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let addr = listener.local_addr()?;
        let (sender, events) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if thread_stop.load(Ordering::SeqCst) {
                    break;
                }
                match stream {
                    Ok(stream) => handle_connection(stream, &sender),
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            addr,
            events,
            stop,
            handle: Some(handle),
            instance_file: None,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Drains the events forwarded connections produced.
    pub fn drain_events(&self) -> Vec<ProcessEvent> {
        self.events.try_iter().collect()
    }
}

impl Drop for ProcessServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking accept; the thread sees the stop flag.
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if let Some((path, contents)) = &self.instance_file {
            if std::fs::read_to_string(path).is_ok_and(|current| &current == contents) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn handle_connection(mut stream: TcpStream, events: &std::sync::mpsc::Sender<ProcessEvent>) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let reply = read_frame(&mut stream)
        .and_then(|frame| {
            let (topic, file_name) = frame.split_once('\0')?;
            if topic.eq_ignore_ascii_case(PING_TOPIC) {
                return Some(true);
            }
            if !topic.eq_ignore_ascii_case(TOPIC) {
                return Some(false);
            }
            let _ = events.send(ProcessEvent::Raise);
            if file_name.is_empty() {
                return Some(false);
            }
            let _ = events.send(ProcessEvent::OpenFile(PathBuf::from(file_name)));
            Some(true)
        })
        .unwrap_or(false);
    let _ = stream.write_all(&[u8::from(reply)]);
    let _ = stream.shutdown(Shutdown::Both);
}

fn write_frame(stream: &mut TcpStream, topic: &str, file_name: &str) -> std::io::Result<()> {
    let payload = format!("{topic}\0{file_name}");
    stream.write_all(&(payload.len() as u32).to_le_bytes())?;
    stream.write_all(payload.as_bytes())
}

fn read_frame(stream: &mut TcpStream) -> Option<String> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header).ok()?;
    let size = u32::from_le_bytes(header) as usize;
    if size > MAX_PROCESS_FRAME {
        return None;
    }
    let mut payload = vec![0u8; size];
    stream.read_exact(&mut payload).ok()?;
    String::from_utf8(payload).ok()
}

/// One forwarded `Execute`: connects, sends topic + file name,
/// returns the running instance's `OnExec` result. An empty file
/// name still raises the window there, as in the original (the
/// connection itself is accepted before any execute).
pub fn forward(addr: SocketAddr, topic: &str, file_name: &str) -> std::io::Result<bool> {
    let mut stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    write_frame(&mut stream, topic, file_name)?;
    let mut reply = [0u8; 1];
    stream.read_exact(&mut reply)?;
    Ok(reply[0] != 0)
}

/// Where the primary records its port: per-user, in the temp
/// directory, named after the original service.
pub fn instance_file_path() -> PathBuf {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".to_owned());
    let user: String = user
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    std::env::temp_dir().join(format!("{SERVICE_NAME}-{user}"))
}

/// The outcome of claiming the single-instance slot.
pub enum InstanceClaim {
    /// This process is the running instance; keep the server
    /// alive for the application's lifetime.
    Primary(ProcessServer),
    /// Another instance is already running at this address.
    Secondary(SocketAddr),
}

/// `wxSingleInstanceChecker` + `RMEProcessServer::Create`:
/// claims `path` for this process, or reports the live primary
/// that already holds it. A stale file (primary gone) is taken
/// over. The caller decides what a secondary does — forward and
/// exit when `ONLY_ONE_INSTANCE` is set, run alongside otherwise.
pub fn acquire_instance(path: &Path) -> std::io::Result<InstanceClaim> {
    for _ in 0..3 {
        let mut server = ProcessServer::bind_loopback()?;
        let contents = server.local_addr().to_string();
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(mut file) => {
                file.write_all(contents.as_bytes())?;
                server.instance_file = Some((path.to_owned(), contents));
                return Ok(InstanceClaim::Primary(server));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                drop(server);
                let (live, snapshot) = live_primary(path);
                if let Some(addr) = live {
                    return Ok(InstanceClaim::Secondary(addr));
                }
                // Stale or unreadable: take over, but only the
                // exact file just probed — if another instance
                // claimed the slot meanwhile, its file differs
                // and the retry sees it as the live primary.
                if std::fs::read_to_string(path).ok() == snapshot {
                    let _ = std::fs::remove_file(path);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not claim the single-instance file",
    ))
}

/// The address in the instance file, if a primary answers
/// there, plus the last contents seen (the stale-takeover
/// snapshot). Retries while the file is empty/unparsable: a
/// starting primary creates it before writing its address.
fn live_primary(path: &Path) -> (Option<SocketAddr>, Option<String>) {
    let mut snapshot = None;
    for attempt in 0..50 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let Ok(contents) = std::fs::read_to_string(path) else {
            return (None, snapshot);
        };
        snapshot = Some(contents.clone());
        let Ok(addr) = contents.trim().parse::<SocketAddr>() else {
            continue;
        };
        return match forward(addr, PING_TOPIC, "") {
            Ok(true) => (Some(addr), snapshot),
            _ => (None, snapshot),
        };
    }
    (None, snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_instance_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rme-process-com-test-{tag}-{}", std::process::id()))
    }

    #[test]
    fn forward_raises_and_opens_like_original() {
        let server = ProcessServer::bind_loopback().expect("bind");
        let addr = server.local_addr();

        // Topic match is case-insensitive (`topic.Lower()`).
        assert!(forward(addr, "RME_TALK", "/maps/canary.otbm").expect("forward"));
        assert_eq!(
            server.drain_events(),
            vec![
                ProcessEvent::Raise,
                ProcessEvent::OpenFile(PathBuf::from("/maps/canary.otbm")),
            ]
        );

        // No file: raises, executes nothing, replies false.
        assert!(!forward(addr, TOPIC, "").expect("forward"));
        assert_eq!(server.drain_events(), vec![ProcessEvent::Raise]);

        // Wrong topic: no raise, no open.
        assert!(!forward(addr, "other", "/maps/x.otbm").expect("forward"));
        assert!(server.drain_events().is_empty());

        // Ping: answered, no event.
        assert!(forward(addr, PING_TOPIC, "").expect("ping"));
        assert!(server.drain_events().is_empty());
    }

    #[test]
    fn acquire_instance_primary_secondary_and_stale_takeover() {
        let path = temp_instance_path("claim");
        let _ = std::fs::remove_file(&path);

        let primary = match acquire_instance(&path).expect("acquire") {
            InstanceClaim::Primary(server) => server,
            InstanceClaim::Secondary(_) => panic!("first claim must be primary"),
        };
        match acquire_instance(&path).expect("acquire again") {
            InstanceClaim::Secondary(addr) => assert_eq!(addr, primary.local_addr()),
            InstanceClaim::Primary(_) => panic!("second claim must be secondary"),
        }
        // The ping behind the secondary claim raised nothing.
        assert!(primary.drain_events().is_empty());

        // Primary exits: instance file removed, next claim wins.
        drop(primary);
        assert!(!path.exists());
        let _primary = match acquire_instance(&path).expect("acquire after drop") {
            InstanceClaim::Primary(server) => server,
            InstanceClaim::Secondary(_) => panic!("claim after drop must be primary"),
        };
        drop(_primary);

        // Stale file pointing at a dead port is taken over.
        let dead = ProcessServer::bind_loopback().expect("bind");
        let dead_addr = dead.local_addr();
        drop(dead);
        std::fs::write(&path, dead_addr.to_string()).expect("write stale");
        match acquire_instance(&path).expect("acquire stale") {
            InstanceClaim::Primary(server) => drop(server),
            InstanceClaim::Secondary(_) => panic!("stale claim must be taken over"),
        }
        assert!(!path.exists());
    }

    #[test]
    fn instance_file_path_is_per_user_temp() {
        let path = instance_file_path();
        assert!(path.starts_with(std::env::temp_dir()));
        assert!(path
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .starts_with("rme_host-"));
    }
}
