//! Port of `lua_api_http.cpp`: the `http` table
//! (get/post/postJson + streaming postStream/postJsonStream/
//! streamRead/streamClose/streamStatus) over ureq (the original's
//! cpr/libcurl), with the original's localhost URL block, 10 s /
//! 30 s timeouts, 4 MB stream buffer cap and result-table shapes.
//!
//! Deviations: transport error wording is ureq's, not curl's;
//! redirect limit is ureq's default (5); response header names
//! are ureq's lowercased spellings (cpr keeps the wire case);
//! a stream buffer overflow keeps the original's "HTTP stream
//! buffer limit exceeded" message instead of being overwritten
//! by the curl write error; `streamClose` aborts the download
//! instead of only flagging the session finished; request
//! url/body/header byte strings that are not valid UTF-8 are
//! lossy-converted (response bodies stay byte-exact).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use mlua::{Lua, Result, Table, Value};

use crate::table_helpers::{lua_float_string, sol_int};

const MAX_BUFFERED_BYTES: usize = 4 * 1024 * 1024;
const BLOCKED_ERROR: &str = "Security: URL blocked (Localhost access denied)";

/// `isUrlSafe`: substring blocklist on the lowercased URL, plus
/// `file://`/`ftp://` scheme prefixes. Everything else passes,
/// exactly as in the original (private LAN ranges included).
fn is_url_safe(url: &str) -> bool {
    let low = url.to_ascii_lowercase();
    if low.contains("localhost")
        || low.contains("127.")
        || low.contains("0.0.0.0")
        || low.contains("[::1]")
        || low.contains("[::ffff:127.")
        || low.contains("//[::")
    {
        return false;
    }
    !(low.starts_with("file://") || low.starts_with("ftp://"))
}

/// sol2 `is<std::string>` + `as<std::string>`: strings pass
/// through, numbers convert through `lua_tolstring`
/// (`lua_isstring` accepts them), everything else does not match.
fn sol_string_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.to_string_lossy()),
        Value::Integer(number) => Some(number.to_string()),
        Value::Number(number) => Some(lua_float_string(*number)),
        _ => None,
    }
}

/// A required sol2 `std::string` argument.
fn sol_string_arg(value: &Value) -> Result<String> {
    sol_string_value(value).ok_or_else(|| {
        mlua::Error::RuntimeError(
            "sol: no matching function call takes this number of arguments and the specified types"
                .to_owned(),
        )
    })
}

/// A required sol2 `sol::table` argument.
fn sol_table_arg(value: Value) -> Result<Table> {
    match value {
        Value::Table(table) => Ok(table),
        _ => Err(mlua::Error::RuntimeError(
            "sol: no matching function call takes this number of arguments and the specified types"
                .to_owned(),
        )),
    }
}

/// sol2 `sol::optional<sol::table>`: a missing, nil or non-table
/// argument is simply absent, never an error.
fn sol_optional_table(value: &Value) -> Option<Table> {
    match value {
        Value::Table(table) => Some(table.clone()),
        _ => None,
    }
}

/// A required sol2 `int` argument (session ids).
fn sol_int_arg(value: &Value) -> Result<i32> {
    sol_int(value).ok_or_else(|| {
        mlua::Error::RuntimeError(
            "sol: no matching function call takes this number of arguments and the specified types"
                .to_owned(),
        )
    })
}

/// Header table to pairs: only entries whose key and value both
/// match `is<std::string>` (numbers included) are kept, folded
/// into cpr's case-insensitive header map (first spelling kept,
/// last value wins, in `lua_next` order).
fn header_pairs(headers: Option<&Table>) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Some(headers) = headers {
        for (key, value) in headers.pairs::<Value, Value>().flatten() {
            if let (Some(key), Some(value)) = (sol_string_value(&key), sol_string_value(&value)) {
                match pairs
                    .iter_mut()
                    .find(|(existing, _)| existing.eq_ignore_ascii_case(&key))
                {
                    Some(existing) => existing.1 = value,
                    None => pairs.push((key, value)),
                }
            }
        }
    }
    pairs
}

struct HttpResponse {
    status: i32,
    body: Vec<u8>,
    error: String,
    headers: Vec<(String, String)>,
}

fn response_headers(response: &ureq::Response) -> Vec<(String, String)> {
    // cpr's header map is case-insensitive: duplicate names
    // collapse, last value wins.
    let mut headers: Vec<(String, String)> = Vec::new();
    for name in response.headers_names() {
        if let Some(value) = response.all(&name).into_iter().last() {
            match headers
                .iter_mut()
                .find(|(existing, _)| existing.eq_ignore_ascii_case(&name))
            {
                Some(existing) => existing.1 = value.to_owned(),
                None => headers.push((name, value.to_owned())),
            }
        }
    }
    headers
}

/// Agent with the original's timeout; proxy comes from the
/// environment like curl's, but ureq ignores `NO_PROXY`, so
/// bypass it here for matching hosts (curl semantics: comma list,
/// `*` matches all, a leading dot matches subdomains).
fn agent_for(url: &str, timeout: Duration) -> ureq::Agent {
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
    let bypass = no_proxy.split(',').map(str::trim).any(|entry| {
        let entry = entry.to_ascii_lowercase();
        entry == "*"
            || host == entry
            || entry
                .strip_prefix('.')
                .is_some_and(|domain| host.ends_with(domain) && host.len() > domain.len())
    });
    ureq::AgentBuilder::new()
        .timeout(timeout)
        .try_proxy_from_env(!bypass)
        .build()
}

/// One synchronous request; `body` None is GET, Some is POST.
fn perform_request(
    url: &str,
    body: Option<&[u8]>,
    headers: &[(String, String)],
    timeout: Duration,
) -> HttpResponse {
    let agent = agent_for(url, timeout);
    let mut request = match body {
        Some(_) => agent.post(url),
        None => agent.get(url),
    };
    for (key, value) in headers {
        request = request.set(key, value);
    }
    let outcome = match body {
        Some(body) => request.send_bytes(body),
        None => request.call(),
    };
    match outcome {
        Ok(response) | Err(ureq::Error::Status(_, response)) => {
            let status = i32::from(response.status());
            let headers = response_headers(&response);
            // cpr keeps the body as bytes in a std::string, and a
            // mid-body transport failure still returns the partial
            // body with `error` set; Lua strings are byte strings.
            let mut bytes = Vec::new();
            let error = match response.into_reader().read_to_end(&mut bytes) {
                Ok(_) => String::new(),
                Err(error) => error.to_string(),
            };
            HttpResponse {
                status,
                body: bytes,
                error,
                headers,
            }
        }
        Err(ureq::Error::Transport(error)) => HttpResponse {
            status: 0,
            body: Vec::new(),
            error: error.to_string(),
            headers: Vec::new(),
        },
    }
}

fn result_table(lua: &Lua, response: &HttpResponse) -> Result<Table> {
    let result = lua.create_table()?;
    result.set("status", response.status)?;
    result.set("body", lua.create_string(&response.body)?)?;
    result.set("error", response.error.as_str())?;
    result.set("ok", (200..300).contains(&response.status))?;
    let headers = lua.create_table()?;
    for (key, value) in &response.headers {
        headers.set(key.as_str(), value.as_str())?;
    }
    result.set("headers", headers)?;
    Ok(result)
}

fn blocked_table(lua: &Lua) -> Result<Table> {
    let result = lua.create_table()?;
    result.set("error", BLOCKED_ERROR)?;
    result.set("ok", false)?;
    Ok(result)
}

fn http_request(
    lua: &Lua,
    url: &str,
    body: Option<&[u8]>,
    headers: Option<&Table>,
) -> Result<Table> {
    if !is_url_safe(url) {
        return blocked_table(lua);
    }
    let response = perform_request(
        url,
        body,
        &header_pairs(headers),
        Duration::from_millis(10_000),
    );
    result_table(lua, &response)
}

/// sol2 `is<size_t>` + `as<size_t>` for the array scan: numbers
/// and numeric strings convert through `lua_tointeger` (floats
/// truncate, out-of-range reads 0) and wrap to unsigned.
fn sol_size_value(value: &Value) -> Option<usize> {
    let from_float = |v: f64| {
        if v.is_finite() && v > -9_223_372_036_854_775_808.0 && v < 9_223_372_036_854_775_808.0 {
            (v as i64) as usize
        } else {
            0
        }
    };
    match value {
        Value::Integer(v) => Some(*v as usize),
        Value::Number(v) => Some(from_float(*v)),
        Value::String(text) => {
            let text = text.to_str().ok()?;
            let text = text.trim();
            if let Ok(v) = text.parse::<i64>() {
                Some(v as usize)
            } else if let Ok(v) = text.parse::<f64>() {
                Some(from_float(v))
            } else {
                let (sign, digits) = match text.strip_prefix('-') {
                    Some(rest) => (-1i64, rest),
                    None => (1, text.strip_prefix('+').unwrap_or(text)),
                };
                i64::from_str_radix(digits.strip_prefix("0x")?, 16)
                    .ok()
                    .map(|v| (sign * v) as usize)
            }
        }
        _ => None,
    }
}

/// nlohmann validates UTF-8 at `dump()` time and throws
/// `type_error.316`; mirror that instead of lossy-converting.
fn json_string(bytes: &[u8]) -> Result<serde_json::Value> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(serde_json::Value::String(text.to_owned())),
        Err(error) => Err(mlua::Error::RuntimeError(format!(
            "[json.exception.type_error.316] invalid UTF-8 byte at index {}: 0x{:02X}",
            error.valid_up_to(),
            bytes[error.valid_up_to()]
        ))),
    }
}

/// `luaToJson`, in the original's `is<T>` order. sol2's checks
/// are conversion checks, so `is<int>` catches every number and
/// numeric string (floats truncate toward zero, integers wrap
/// to 32 bits, out-of-range reads 0) and the `is<double>`
/// branch is unreachable; `is<std::string>` then catches the
/// remaining strings. Tables become arrays when their keys, in
/// `lua_next` order, convert to exactly 1, 2, 3, ... (empty
/// table is an object), otherwise objects whose keys match
/// `is<std::string>` (numeric keys spell through
/// `lua_tolstring`, other key types are skipped); nil and
/// everything else become null. Cyclic tables throw.
fn lua_to_json(value: &Value, visited: &mut HashSet<usize>) -> Result<serde_json::Value> {
    Ok(match value {
        Value::Boolean(b) => serde_json::Value::Bool(*b),
        _ if sol_int(value).is_some() => {
            serde_json::Value::Number(sol_int(value).expect("checked").into())
        }
        Value::String(text) => json_string(&text.as_bytes())?,
        Value::Table(table) => {
            let pointer = table.to_pointer() as usize;
            if !visited.insert(pointer) {
                return Err(mlua::Error::RuntimeError(
                    "Cyclic table detected in JSON conversion".to_owned(),
                ));
            }
            let pairs: Vec<(Value, Value)> = table
                .pairs::<Value, Value>()
                .collect::<std::result::Result<_, _>>()?;
            let is_array = !pairs.is_empty()
                && pairs
                    .iter()
                    .enumerate()
                    .all(|(index, (key, _))| sol_size_value(key) == Some(index + 1));
            let converted = if is_array {
                let mut array = Vec::with_capacity(pairs.len());
                for (_, value) in pairs {
                    array.push(lua_to_json(&value, visited)?);
                }
                serde_json::Value::Array(array)
            } else {
                // nlohmann objects are std::map: keys sorted, which
                // serde_json's default Map also does.
                let mut object = serde_json::Map::new();
                for (key, value) in pairs {
                    let key = match &key {
                        Value::String(text) => match json_string(&text.as_bytes())? {
                            serde_json::Value::String(key) => key,
                            _ => unreachable!("json_string builds strings"),
                        },
                        Value::Integer(_) | Value::Number(_) => {
                            sol_string_value(&key).expect("numbers are strings to sol2")
                        }
                        _ => continue,
                    };
                    object.insert(key, lua_to_json(&value, visited)?);
                }
                serde_json::Value::Object(object)
            };
            visited.remove(&pointer);
            converted
        }
        _ => serde_json::Value::Null,
    })
}

fn json_body_and_headers(
    body: &Table,
    headers: Option<&Table>,
) -> Result<(String, Vec<(String, String)>)> {
    let mut visited = HashSet::new();
    let json = lua_to_json(&Value::Table(body.clone()), &mut visited)?;
    // Content-Type first, caller headers override it (the
    // original merges into a Lua table, then into cpr's
    // case-insensitive header map).
    let mut merged = vec![("Content-Type".to_owned(), "application/json".to_owned())];
    for (key, value) in header_pairs(headers) {
        match merged
            .iter_mut()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(&key))
        {
            Some(existing) => existing.1 = value,
            None => merged.push((key, value)),
        }
    }
    Ok((json.to_string(), merged))
}

// ---------------------------------------------------------------------
// Streaming sessions (`StreamSession` + the global session map)

struct StreamSession {
    chunks: Mutex<VecDeque<Vec<u8>>>,
    buffered_bytes: Mutex<usize>,
    finished: AtomicBool,
    cancelled: AtomicBool,
    error: Mutex<Option<String>>,
    status: AtomicI32,
    headers: Mutex<Vec<(String, String)>>,
}

impl StreamSession {
    fn new() -> Self {
        Self {
            chunks: Mutex::new(VecDeque::new()),
            buffered_bytes: Mutex::new(0),
            finished: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            error: Mutex::new(None),
            status: AtomicI32::new(0),
            headers: Mutex::new(Vec::new()),
        }
    }

    /// False when the 4 MB cap is exceeded (session then finished
    /// with the original's error message).
    fn append_chunk(&self, chunk: Vec<u8>) -> bool {
        let mut buffered = self.buffered_bytes.lock().expect("session lock");
        if *buffered + chunk.len() > MAX_BUFFERED_BYTES {
            *self.error.lock().expect("session lock") =
                Some("HTTP stream buffer limit exceeded".to_owned());
            self.finished.store(true, Ordering::SeqCst);
            return false;
        }
        *buffered += chunk.len();
        self.chunks.lock().expect("session lock").push_back(chunk);
        true
    }

    fn drain(&self) -> Vec<u8> {
        let mut chunks = self.chunks.lock().expect("session lock");
        let mut data = Vec::new();
        while let Some(chunk) = chunks.pop_front() {
            data.extend_from_slice(&chunk);
        }
        *self.buffered_bytes.lock().expect("session lock") = 0;
        data
    }

    fn has_chunks(&self) -> bool {
        !self.chunks.lock().expect("session lock").is_empty()
    }

    fn set_error(&self, error: String) {
        *self.error.lock().expect("session lock") = Some(error);
        self.finished.store(true, Ordering::SeqCst);
    }

    fn error(&self) -> Option<String> {
        self.error.lock().expect("session lock").clone()
    }

    fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }
}

fn sessions() -> &'static Mutex<HashMap<i32, std::sync::Arc<StreamSession>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<i32, std::sync::Arc<StreamSession>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_session_id() -> i32 {
    static NEXT: AtomicI32 = AtomicI32::new(0);
    NEXT.fetch_add(1, Ordering::SeqCst) + 1
}

/// Spawn the worker thread; returns the session id. Split from the
/// Lua wrapper so tests can stream from a local server (the Lua
/// entry points apply `is_url_safe` first, which blocks loopback).
fn start_stream(url: String, body: Vec<u8>, headers: Vec<(String, String)>) -> i32 {
    let session = std::sync::Arc::new(StreamSession::new());
    let session_id = next_session_id();
    sessions()
        .lock()
        .expect("sessions lock")
        .insert(session_id, session.clone());
    std::thread::spawn(move || {
        let agent = agent_for(&url, Duration::from_millis(30_000));
        let mut request = agent.post(&url);
        for (key, value) in &headers {
            request = request.set(key, value);
        }
        match request.send_bytes(&body) {
            Ok(response) | Err(ureq::Error::Status(_, response)) => {
                // The original publishes status/headers only
                // after cpr::Post returns, then sets the error
                // or finished flag; a buffer overflow has
                // already flagged finished with status still 0
                // in the meantime.
                let status = i32::from(response.status());
                let headers = response_headers(&response);
                let mut reader = response.into_reader();
                let mut buffer = [0u8; 8192];
                let mut read_error = None;
                let mut overflow = false;
                loop {
                    if session.cancelled.load(Ordering::SeqCst) {
                        break;
                    }
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(read) => {
                            if !session.append_chunk(buffer[..read].to_vec()) {
                                overflow = true;
                                break;
                            }
                        }
                        Err(error) => {
                            read_error = Some(error.to_string());
                            break;
                        }
                    }
                }
                session.status.store(status, Ordering::SeqCst);
                *session.headers.lock().expect("session lock") = headers;
                if let Some(error) = read_error {
                    session.set_error(error);
                } else if !overflow {
                    session.finished.store(true, Ordering::SeqCst);
                }
            }
            Err(ureq::Error::Transport(error)) => session.set_error(error.to_string()),
        }
    });
    session_id
}

fn get_session(session_id: i32) -> Option<std::sync::Arc<StreamSession>> {
    sessions()
        .lock()
        .expect("sessions lock")
        .get(&session_id)
        .cloned()
}

fn http_post_stream(
    lua: &Lua,
    url: &str,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
) -> Result<Table> {
    if !is_url_safe(url) {
        return blocked_table(lua);
    }
    let result = lua.create_table()?;
    result.set("sessionId", start_stream(url.to_owned(), body, headers))?;
    result.set("ok", true)?;
    Ok(result)
}

/// `LuaAPI::registerHttp`. Signatures follow the sol2 types:
/// `std::string` arguments accept numbers, the headers argument
/// is `sol::optional<sol::table>` (non-table means absent) and
/// session ids are `int` (floats truncate, numeric strings
/// convert).
pub fn register_http(lua: &Lua) -> Result<()> {
    let http = lua.create_table()?;
    http.set(
        "get",
        lua.create_function(|lua, (url, headers): (Value, Value)| {
            let url = sol_string_arg(&url)?;
            let headers = sol_optional_table(&headers);
            http_request(lua, &url, None, headers.as_ref())
        })?,
    )?;
    http.set(
        "post",
        lua.create_function(|lua, (url, body, headers): (Value, Value, Value)| {
            let url = sol_string_arg(&url)?;
            let body = sol_string_arg(&body)?;
            let headers = sol_optional_table(&headers);
            http_request(lua, &url, Some(body.as_bytes()), headers.as_ref())
        })?,
    )?;
    http.set(
        "postJson",
        lua.create_function(|lua, (url, body, headers): (Value, Value, Value)| {
            let url = sol_string_arg(&url)?;
            let body = sol_table_arg(body)?;
            let headers = sol_optional_table(&headers);
            let (json, merged) = json_body_and_headers(&body, headers.as_ref())?;
            if !is_url_safe(&url) {
                return blocked_table(lua);
            }
            let response = perform_request(
                &url,
                Some(json.as_bytes()),
                &merged,
                Duration::from_millis(10_000),
            );
            result_table(lua, &response)
        })?,
    )?;
    http.set(
        "postStream",
        lua.create_function(|lua, (url, body, headers): (Value, Value, Value)| {
            let url = sol_string_arg(&url)?;
            let body = sol_string_arg(&body)?;
            let headers = sol_optional_table(&headers);
            http_post_stream(lua, &url, body.into_bytes(), header_pairs(headers.as_ref()))
        })?,
    )?;
    http.set(
        "postJsonStream",
        lua.create_function(|lua, (url, body, headers): (Value, Value, Value)| {
            let url = sol_string_arg(&url)?;
            let body = sol_table_arg(body)?;
            let headers = sol_optional_table(&headers);
            let (json, merged) = json_body_and_headers(&body, headers.as_ref())?;
            http_post_stream(lua, &url, json.into_bytes(), merged)
        })?,
    )?;
    http.set(
        "streamRead",
        lua.create_function(|lua, session_id: Value| {
            let session_id = sol_int_arg(&session_id)?;
            let result = lua.create_table()?;
            let Some(session) = get_session(session_id) else {
                result.set("ok", false)?;
                result.set("error", "Invalid session ID")?;
                result.set("finished", true)?;
                return Ok(result);
            };
            result.set("data", lua.create_string(session.drain())?)?;
            result.set("finished", session.is_finished())?;
            let error = session.error();
            result.set("hasError", error.is_some())?;
            if let Some(error) = error {
                result.set("error", error)?;
                result.set("ok", false)?;
            } else if session.is_finished() {
                let status = session.status.load(Ordering::SeqCst);
                result.set("ok", (200..300).contains(&status))?;
            } else {
                result.set("ok", true)?;
            }
            if session.is_finished() {
                result.set("status", session.status.load(Ordering::SeqCst))?;
                let headers = lua.create_table()?;
                for (key, value) in session.headers.lock().expect("session lock").iter() {
                    headers.set(key.as_str(), value.as_str())?;
                }
                result.set("headers", headers)?;
            }
            Ok(result)
        })?,
    )?;
    http.set(
        "streamClose",
        lua.create_function(|_, session_id: Value| {
            let session_id = sol_int_arg(&session_id)?;
            let removed = sessions()
                .lock()
                .expect("sessions lock")
                .remove(&session_id);
            match removed {
                Some(session) => {
                    session.cancelled.store(true, Ordering::SeqCst);
                    session.finished.store(true, Ordering::SeqCst);
                    Ok(true)
                }
                None => Ok(false),
            }
        })?,
    )?;
    http.set(
        "streamStatus",
        lua.create_function(|lua, session_id: Value| {
            let session_id = sol_int_arg(&session_id)?;
            let result = lua.create_table()?;
            let Some(session) = get_session(session_id) else {
                result.set("valid", false)?;
                result.set("finished", true)?;
                return Ok(result);
            };
            result.set("valid", true)?;
            result.set("finished", session.is_finished())?;
            let error = session.error();
            result.set("hasError", error.is_some())?;
            result.set("hasData", session.has_chunks())?;
            if let Some(error) = error {
                result.set("error", error)?;
            }
            if session.is_finished() {
                result.set("status", session.status.load(Ordering::SeqCst))?;
            }
            Ok(result)
        })?,
    )?;
    lua.globals().set("http", http)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// One-shot HTTP server: reads the request, replies with the
    /// given status/body, returns (url, request receiver).
    fn serve_once(status_line: &str, body: &[u8]) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut response = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: text/plain\r\nX-Test: yes\r\nX-Test: last\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            // Read until headers + declared body are in (small test
            // payloads arrive in one or two reads).
            loop {
                let read = stream.read(&mut buffer).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                if let Some(split) = text.find("\r\n\r\n") {
                    let content_length = text[..split]
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if text.len() - (split + 4) >= content_length {
                        break;
                    }
                }
            }
            sender
                .send(String::from_utf8_lossy(&request).into_owned())
                .unwrap();
            stream.write_all(&response).unwrap();
        });
        (format!("http://127.0.0.1:{port}/path"), receiver)
    }

    #[test]
    fn url_safety_matches_original_blocklist() {
        assert!(!is_url_safe("http://localhost:8080/x"));
        assert!(!is_url_safe("https://127.0.0.1/x"));
        assert!(!is_url_safe("http://0.0.0.0/x"));
        assert!(!is_url_safe("http://[::1]/x"));
        assert!(!is_url_safe("file:///etc/passwd"));
        assert!(!is_url_safe("FTP://example.com/x"));
        assert!(is_url_safe("https://api.anthropic.com/v1/messages"));
        // Original quirk: private LAN ranges are not blocked.
        assert!(is_url_safe("http://192.168.1.1/x"));
    }

    #[test]
    fn blocked_and_invalid_session_shapes() {
        let lua = Lua::new();
        register_http(&lua).unwrap();
        lua.load(
            r#"
            local r = http.get("http://localhost/x")
            assert(r.ok == false)
            assert(r.error == "Security: URL blocked (Localhost access denied)")
            assert(r.status == nil and r.body == nil)
            local s = http.postJsonStream("https://127.0.0.1/x", {a = 1})
            assert(s.ok == false and s.sessionId == nil)
            local read = http.streamRead(999999)
            assert(read.ok == false and read.finished == true)
            assert(read.error == "Invalid session ID")
            local status = http.streamStatus(999999)
            assert(status.valid == false and status.finished == true)
            assert(http.streamClose(999999) == false)
            -- sol2 argument conversion: session ids are int
            -- (numeric strings convert, floats truncate), the
            -- headers argument is optional<table> (a non-table
            -- is simply absent), string arguments reject bools.
            assert(http.streamRead("999999").error == "Invalid session ID")
            assert(http.streamStatus(999999.9).valid == false)
            assert(http.get("http://localhost/x", "nope").ok == false)
            assert(http.post("http://localhost/x", 42).ok == false)
            assert(not pcall(http.get, true))
            assert(not pcall(http.postJson, "http://localhost/x", "nope"))
            "#,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn lua_to_json_shapes_and_cycle() {
        let lua = Lua::new();
        register_http(&lua).unwrap();
        // Conversion runs before the URL block, so a cyclic body
        // throws even for a blocked URL, as in the original.
        let error = lua
            .load(
                r#"
                local t = {}
                t.self = t
                http.postJson("http://localhost/x", t)
                "#,
            )
            .exec()
            .unwrap_err();
        assert!(error.to_string().contains("Cyclic table detected"));

        let convert = |code: &str| -> String {
            let table: Table = lua.load(code).eval().unwrap();
            let mut visited = HashSet::new();
            lua_to_json(&Value::Table(table), &mut visited)
                .unwrap()
                .to_string()
        };
        assert_eq!(convert("return {1, 2, 3}"), "[1,2,3]");
        assert_eq!(convert("return {}"), "{}");
        // sol2 is<int> catches every number and numeric string
        // before is<double>/is<std::string>: floats truncate,
        // integers wrap to 32 bits, out-of-range reads 0.
        assert_eq!(
            convert(r#"return {b = 1, a = "x", nested = {true, 1.5}}"#),
            r#"{"a":"x","b":1,"nested":[true,1]}"#
        );
        assert_eq!(
            convert(r#"return {"42", -1.9, 3000000000, 1e30, "0x10"}"#),
            "[42,-1,-1294967296,0,16]"
        );
        assert_eq!(convert("return {[2] = 'b'}"), r#"{"2":"b"}"#);
        // Array scan converts keys too: string "1"/"2" in
        // lua_next order make an array, a float key in an
        // object spells through lua_tolstring, bool keys skip.
        assert_eq!(convert(r#"return {["1"] = 'a'}"#), r#"["a"]"#);
        assert_eq!(
            convert("return {[1.5] = 'a', [true] = 'b'}"),
            r#"{"1.5":"a"}"#
        );
        // Invalid UTF-8 in a string value throws like
        // nlohmann's dump() instead of lossy-converting.
        let table: Table = lua.load(r#"return {s = "\255"}"#).eval().unwrap();
        let mut visited = HashSet::new();
        let error = lua_to_json(&Value::Table(table), &mut visited).unwrap_err();
        assert!(error.to_string().contains("type_error.316"), "{error}");
    }

    #[test]
    fn sync_request_against_local_server() {
        let (url, request) = serve_once("201 Created", b"hello\xff\x00world");
        let response = perform_request(
            &url,
            Some(b"payload"),
            &[("X-Custom".to_owned(), "1".to_owned())],
            Duration::from_secs(5),
        );
        assert_eq!(response.status, 201);
        // Body bytes survive verbatim, invalid UTF-8 included.
        assert_eq!(response.body, b"hello\xff\x00world");
        assert_eq!(response.error, "");
        // Duplicate response headers collapse, last value wins.
        assert!(response
            .headers
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("x-test") && v == "last"));
        let request = request.recv().unwrap();
        assert!(request.starts_with("POST /path HTTP/1.1"), "{request}");
        assert!(request.contains("payload"));
    }

    #[test]
    fn streaming_against_local_server() {
        let (url, _request) = serve_once("200 OK", b"chunked-\xffbody");
        let session_id = start_stream(url, b"{}".to_vec(), Vec::new());
        let session = get_session(session_id).unwrap();
        for _ in 0..100 {
            if session.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(session.is_finished());
        assert_eq!(session.status.load(Ordering::SeqCst), 200);
        assert_eq!(session.drain(), b"chunked-\xffbody".to_vec());
        assert!(session.error().is_none());
    }

    #[test]
    fn header_pairs_sol_string_and_case_folding() {
        let lua = Lua::new();
        let headers: Table = lua
            .load(
                r#"return {
                    ["X-Num"] = 42,
                    ["x-num"] = 1.5,
                    [7] = "seven",
                    ["X-Bool"] = true,
                    [true] = "skip",
                }"#,
            )
            .eval()
            .unwrap();
        let pairs = header_pairs(Some(&headers));
        // Numeric values convert (lua_tolstring spelling),
        // case-variant names fold to one entry, bool key/value
        // entries are skipped. lua_next order is unspecified,
        // so compare as a set.
        let mut sorted = pairs.clone();
        sorted.sort();
        assert_eq!(sorted.len(), 2, "{pairs:?}");
        assert!(sorted.iter().any(|(k, v)| k == "7" && v == "seven"));
        assert!(sorted
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("x-num") && (v == "42" || v == "1.5")));
    }

    #[test]
    fn stream_buffer_cap() {
        let session = StreamSession::new();
        assert!(session.append_chunk(vec![b'x'; MAX_BUFFERED_BYTES]));
        assert!(!session.append_chunk(vec![b'y']));
        assert!(session.is_finished());
        assert_eq!(
            session.error().as_deref(),
            Some("HTTP stream buffer limit exceeded")
        );
    }
}
