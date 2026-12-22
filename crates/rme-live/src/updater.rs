//! Update check (`updater.cpp` + `MainFrame::OnUpdateReceived`).
//!
//! In the original this is compiled only on Windows
//! (`_USE_UPDATER_` in `definitions.h`), although the URL builder
//! already has a Linux branch. The port runs it on every platform:
//! the `USE_UPDATER` setting (default 1, preferences checkbox) is
//! the opt-out, and `-1` in the config asks for consent first,
//! exactly like `Application::OnInit`.
//!
//! Wire shape: `GET http://www.remeresmapeditor.com/update.php?
//! os=<windows|linux|unknown>&verid=<__RME_VERSION_ID__>[&beta]`,
//! response body `yes:<version>:<url>` when an update exists.
//! Anything else (no colons, `update != "yes"`, fetch failure) is
//! silent, as in the original: a failed `wxURL::GetInputStream`
//! posts no event at all.
//!
//! Deviations: the body read is capped (the original reads until
//! EOF however large), non-2xx answers count as failure, and the
//! fetch has timeouts (the original thread could hang forever).
//! The "I don't want any update notices" text the original passes
//! to `GUI::PopupDialog` is its ignored config-name parameter, so
//! no such checkbox ever existed; none is invented here.

use std::io::Read;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use crate::RME_VERSION_ID;

/// `UpdateChecker::connect`'s hard-coded address.
pub const UPDATE_CHECK_BASE_URL: &str = "http://www.remeresmapeditor.com/update.php";
/// Cap on the response body; a real answer is one short line.
pub const MAX_UPDATE_RESPONSE_BYTES: u64 = 64 * 1024;

/// The `os=` value: `windows` / `linux` / `unknown` for everything
/// else (macOS included — the original's `#else` branch).
pub fn update_os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

/// Builds the check URL (`UpdateChecker::connect`). `beta` is the
/// original's `__EXPERIMENTAL__` build flag.
pub fn update_check_url(os: &str, version_id: u32, beta: bool) -> String {
    let mut url = format!("{UPDATE_CHECK_BASE_URL}?os={os}&verid={version_id}");
    if beta {
        url.push_str("&beta");
    }
    url
}

/// The URL this build checks: current OS, editor 4.0.0, not beta.
pub fn default_update_check_url() -> String {
    update_check_url(update_os_name(), RME_VERSION_ID, false)
}

/// What startup does with the `USE_UPDATER` setting
/// (`Application::OnInit`): `-1` asks, `1` checks, anything else
/// stays quiet. The shipped default is `1`, so the consent
/// question only appears for a config that carries `-1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupUpdateAction {
    AskConsent,
    Check,
    Skip,
}

pub fn startup_update_action(use_updater: i32) -> StartupUpdateAction {
    match use_updater {
        -1 => StartupUpdateAction::AskConsent,
        1 => StartupUpdateAction::Check,
        _ => StartupUpdateAction::Skip,
    }
}

/// A parsed `yes:<version>:<url>` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateNotice {
    pub version: String,
    pub url: String,
}

/// `MainFrame::OnUpdateReceived`'s parsing: needs two colons, the
/// URL is everything after the second one (so it may itself
/// contain colons), and only `yes` produces a notice.
pub fn parse_update_response(data: &str) -> Option<UpdateNotice> {
    let first_colon = data.find(':')?;
    let second_colon = data[first_colon + 1..].find(':')? + first_colon + 1;
    if &data[..first_colon] != "yes" {
        return None;
    }
    Some(UpdateNotice {
        version: data[first_colon + 1..second_colon].to_owned(),
        url: data[second_colon + 1..].to_owned(),
    })
}

/// Fetches and parses one check URL. `None` covers every failure
/// and every "no update" answer, mirroring the original's silence.
pub fn fetch_update_notice(url: &str) -> Option<UpdateNotice> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(10))
        // ureq reads the proxy from the environment but ignores
        // NO_PROXY; bypass it for matching hosts (curl semantics),
        // like the Lua http API does.
        .try_proxy_from_env(!proxy_bypassed(url))
        .build();
    let response = agent.get(url).call().ok()?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_UPDATE_RESPONSE_BYTES)
        .read_to_end(&mut body)
        .ok()?;
    parse_update_response(&String::from_utf8_lossy(&body))
}

fn proxy_bypassed(url: &str) -> bool {
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', ':', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let no_proxy = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    no_proxy.split(',').map(str::trim).any(|entry| {
        let entry = entry.to_ascii_lowercase();
        entry == "*"
            || host == entry
            || entry
                .strip_prefix('.')
                .is_some_and(|domain| host.ends_with(domain) && host.len() > domain.len())
    })
}

/// `UpdateConnectionThread`: checks on a detached thread and
/// delivers at most one notice. The receiver disconnects when the
/// check finished without one.
pub fn check_for_updates_async(url: String) -> Receiver<UpdateNotice> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        if let Some(notice) = fetch_update_notice(&url) {
            let _ = sender.send(notice);
        }
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn url_shape_matches_original() {
        assert_eq!(
            update_check_url("windows", 40_000_000, false),
            "http://www.remeresmapeditor.com/update.php?os=windows&verid=40000000"
        );
        assert_eq!(
            update_check_url("linux", 40_000_000, true),
            "http://www.remeresmapeditor.com/update.php?os=linux&verid=40000000&beta"
        );
        assert!(default_update_check_url().contains("&verid=40000000"));
    }

    #[test]
    fn response_parsing_matches_on_update_received() {
        let notice = parse_update_response("yes:4.1.0:https://www.remeresmapeditor.com/download")
            .expect("yes answer");
        assert_eq!(notice.version, "4.1.0");
        assert_eq!(notice.url, "https://www.remeresmapeditor.com/download");
        // Trailing colon: empty URL, still a notice.
        assert_eq!(
            parse_update_response("yes:4.1.0:").map(|notice| notice.url),
            Some(String::new())
        );
        // Everything the original silently drops.
        for data in [
            "",
            "yes",
            "yes:4.1.0",
            "no:4.1.0:http://x",
            "YES:1:http://x",
        ] {
            assert_eq!(parse_update_response(data), None, "{data:?}");
        }
    }

    #[test]
    fn startup_action_follows_use_updater() {
        assert_eq!(startup_update_action(-1), StartupUpdateAction::AskConsent);
        assert_eq!(startup_update_action(1), StartupUpdateAction::Check);
        assert_eq!(startup_update_action(0), StartupUpdateAction::Skip);
        assert_eq!(startup_update_action(2), StartupUpdateAction::Skip);
    }

    /// Serves one canned HTTP response on loopback, returns its URL.
    fn serve_once(status: &str, body: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{addr}/update.php?os=linux&verid=40000000")
    }

    #[test]
    fn fetch_parses_yes_and_stays_silent_otherwise() {
        let notice = fetch_update_notice(&serve_once(
            "200 OK",
            "yes:9.9.9:https://example.invalid/dl",
        ))
        .expect("notice");
        assert_eq!(notice.version, "9.9.9");
        assert_eq!(
            fetch_update_notice(&serve_once("200 OK", "no:9.9.9:https://example.invalid")),
            None
        );
        assert_eq!(
            fetch_update_notice(&serve_once("404 Not Found", "yes:9.9.9:https://x")),
            None
        );
        // Connection refused: silent, like a null input stream.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        drop(listener);
        assert_eq!(fetch_update_notice(&format!("http://{addr}/")), None);
    }

    #[test]
    fn async_check_delivers_one_notice() {
        let url = serve_once("200 OK", "yes:1.2.3:https://example.invalid");
        let receiver = check_for_updates_async(url);
        let notice = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("notice arrives");
        assert_eq!(notice.version, "1.2.3");
    }
}
