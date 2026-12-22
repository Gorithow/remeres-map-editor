//! Live collaboration GUI wiring: the Live menu (Host/Join/Leave),
//! the host/join dialogs (`MainMenuBar::OnStartLive`/`OnJoinLive`),
//! the log tab (`live_tab`, a notebook page) and the editor bridge
//! (`NetworkedActionQueue` + `Editor::BroadcastNodes`).
//!
//! The original comments the Live menu out of `menubar.xml` but
//! keeps the handlers; we show the menu like Scripts. One map at a
//! time here, where the original had a tab per editor: hosting
//! shares the open map, joining replaces it with the remote map
//! (the original opened a second editor tab). The session runs on
//! its own shared `Map` in `rme-live`; this module mirrors tiles
//! between it and the GUI map — remote changes in, local dirty
//! batches out (drained from the history each frame).

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use eframe::egui;
use rme_core::{ConfigKey, Map, Position, Tile};
use rme_editor::History;
use rme_live::{
    dirty_nodes_for_positions, validate_port, ClientEvent, LiveClient, LiveClientConfig,
    LiveClientInfo, LiveCursor, LiveServer, LiveServerConfig, ServerEvent,
};

use crate::RmeApp;

/// `Host Live Server` dialog state; `error` keeps the dialog open
/// with the original's message, like its `while (true)` loop.
pub struct LiveHostDialog {
    name: String,
    port: i32,
    password: String,
    /// Shown with the original label/tooltip; never read there
    /// either (`allow_copy` is created and dropped).
    allow_copy: bool,
    error: Option<String>,
}

impl Default for LiveHostDialog {
    fn default() -> Self {
        Self {
            name: "RME Live Server".to_owned(),
            port: 31313,
            password: String::new(),
            allow_copy: false,
            error: None,
        }
    }
}

/// `Join Live Server` dialog state.
pub struct LiveJoinDialog {
    name: String,
    ip: String,
    port: i32,
    password: String,
    error: Option<String>,
}

impl Default for LiveJoinDialog {
    fn default() -> Self {
        Self {
            name: String::new(),
            ip: "localhost".to_owned(),
            port: 31313,
            password: String::new(),
            error: None,
        }
    }
}

enum LiveSession {
    Server {
        server: LiveServer,
        events: Receiver<ServerEvent>,
    },
    Client {
        client: LiveClient,
        events: Receiver<ClientEvent>,
    },
}

/// The running session. Its log lives in the separate
/// `LiveLogTab`, which outlives a spontaneous disconnect.
pub struct LiveUi {
    session: LiveSession,
    /// Our display name (server name when hosting, user name when
    /// joining) for chat lines we send.
    name: String,
    /// Last cursor we sent; the original sent on every mouse
    /// move (`UpdatePositionStatus`), we dedupe unchanged
    /// position+colour so a still mouse stays silent.
    last_cursor_sent: Option<(Position, [u8; 4])>,
}

/// One log grid row (`LiveLogTab::Message`/`Chat`): time, user,
/// message. `Message` rows carry the speaker "Server".
pub struct LiveLogRow {
    pub time: String,
    pub user: String,
    pub message: String,
}

/// The live log notebook page (`live_tab.cpp`): log grid, user
/// list and chat input. Created and selected when a session
/// starts (`createLogWindow` + `AddTab(tab, true)`).
pub struct LiveLogTab {
    pub rows: Vec<LiveLogRow>,
    /// Host only (`UpdateClientList` is never called on a
    /// client, whose user grid stays empty).
    pub clients: Vec<LiveClientInfo>,
    /// Blank user-grid rows: the grid starts with 5
    /// (`CreateGrid(5, 3)`); `UpdateClientList` deletes them,
    /// and a client never gets that call, so its 5 stay.
    blank_user_rows: usize,
    pub chat: String,
    /// `IsConnected`: false after `Disconnect`, which also makes
    /// the chat input read-only.
    pub connected: bool,
    selected_row: Option<usize>,
    selected_user: Option<usize>,
}

impl LiveLogTab {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            clients: Vec::new(),
            blank_user_rows: 5,
            chat: String::new(),
            connected: true,
            selected_row: None,
            selected_user: None,
        }
    }

    /// Notebook label, captured by `AddTab` from `GetTitle`:
    /// `LiveSocket::getHostName` is not virtual, so through the
    /// socket pointer it always reads "?", and the label is
    /// never refreshed after `Disconnect`.
    pub fn label(&self) -> &'static str {
        "Live Log - ?"
    }

    /// `GetTitle` as the original would compute it now (the
    /// notebook label itself never refreshes; see `label`).
    #[cfg(test)]
    pub fn title(&self) -> &'static str {
        if self.connected {
            "Live Log - ?"
        } else {
            "Live Log - Disconnected"
        }
    }

    /// `Message`: a "Server" row.
    pub fn message(&mut self, message: impl Into<String>) {
        self.rows.push(LiveLogRow {
            time: log_time(),
            user: "Server".to_owned(),
            message: message.into(),
        });
    }

    /// `Chat`: a row under the speaker's name.
    pub fn chat_row(&mut self, speaker: &str, message: &str) {
        self.rows.push(LiveLogRow {
            time: log_time(),
            user: speaker.to_owned(),
            message: message.to_owned(),
        });
    }

    /// `Disconnect`: the socket is gone, input read-only, rows
    /// and user list stay.
    pub fn disconnect(&mut self) {
        self.connected = false;
    }
}

/// `format00` time of day. UTC, like the script console (the
/// original used local time; no timezone source is wired here).
fn log_time() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!(
        "{:02}:{:02}:{:02}",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60
    )
}

impl RmeApp {
    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// `Editor::IsLiveClient`: joined someone else's session
    /// (hosting is not a client). Save/Save As disable for a
    /// client in `MainToolBar::UpdateButtons` / `UpdateMenubar`.
    pub fn is_live_client(&self) -> bool {
        matches!(
            self.live.as_ref().map(|live| &live.session),
            Some(LiveSession::Client { .. })
        )
    }

    /// The Live menu (`data/menubar.xml`, commented out upstream;
    /// enablement from `UpdateMenubar`: host needs a local map,
    /// join needs loaded assets, leave needs a live session).
    pub fn live_menu(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled(
                self.menu_enabled("LIVE_START"),
                egui::Button::new("Host Server"),
            )
            .clicked()
        {
            self.dispatch_menu_action("LIVE_START");
            ui.close();
        }
        if ui
            .add_enabled(
                self.menu_enabled("LIVE_JOIN"),
                egui::Button::new("Join Server"),
            )
            .clicked()
        {
            self.dispatch_menu_action("LIVE_JOIN");
            ui.close();
        }
        if ui
            .add_enabled(
                self.menu_enabled("LIVE_CLOSE"),
                egui::Button::new("Leave Server"),
            )
            .clicked()
        {
            self.dispatch_menu_action("LIVE_CLOSE");
            ui.close();
        }
    }

    /// `OnStartLive` guards, then the dialog.
    pub fn open_live_host_dialog(&mut self) {
        if self.map.is_none() {
            self.message_dialog = Some((
                "Error".to_owned(),
                "You need to have a map open to start a live mapping session.".to_owned(),
            ));
            return;
        }
        if self.is_live() {
            self.message_dialog = Some((
                "Error".to_owned(),
                "You can not start two live servers on the same map (or a server using a remote map)."
                    .to_owned(),
            ));
            return;
        }
        self.live_host_dialog = Some(LiveHostDialog::default());
    }

    pub fn open_live_join_dialog(&mut self) {
        // `OnJoinLive` opens the dialog unconditionally; only
        // `Update` gates the menu item (on loaded assets).
        self.live_join_dialog = Some(LiveJoinDialog::default());
    }

    /// Starts hosting the open map. On failure returns the
    /// original's dialog wording and leaves no session behind
    /// (`CloseLiveServer` after a failed bind).
    fn start_live_server(&mut self, dialog: &LiveHostDialog) -> Result<(), String> {
        let Some(map) = &self.map else {
            return Err("You need to have a map open to start a live mapping session.".to_owned());
        };
        let port = validate_port(dialog.port).map_err(|error| error.to_string())?;
        let map_name = self
            .path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "untitled".to_owned());
        let shared = Arc::new(Mutex::new(map.clone()));
        let mut server = LiveServer::bind(
            ("0.0.0.0", port),
            shared,
            LiveServerConfig {
                name: dialog.name.clone(),
                password: dialog.password.clone(),
                map_name,
            },
        )
        .map_err(|error| match error {
            rme_live::SessionError::Invalid(message) => message,
            _ => "Could not bind socket! Try another port?".to_owned(),
        })?;
        let events = server.take_events().expect("fresh server events");
        // `StartLiveServer` replaces the action queue with a
        // networked one: pre-live undo history is gone.
        self.history.replace_queue();
        self.live = Some(LiveUi {
            session: LiveSession::Server { server, events },
            name: dialog.name.clone(),
            last_cursor_sent: None,
        });
        // `createLogWindow`: log tab appended and selected. The
        // session queued the two startup rows and the empty
        // client list at bind; drain them now so the tab opens
        // populated, exactly once.
        self.live_log = Some(LiveLogTab::new());
        self.live_log_selected = true;
        self.poll_live();
        self.status = format!("Hosting live session on port {port}.");
        Ok(())
    }

    /// Connects as a client; the remote map replaces the open one
    /// when the hello arrives (`parseHello` naming it
    /// "Live Map - …"). Empty name becomes "User", as upstream.
    fn join_live_server(&mut self, dialog: &LiveJoinDialog) -> Result<(), String> {
        let port = validate_port(dialog.port).map_err(|error| error.to_string())?;
        let name = if dialog.name.is_empty() {
            "User".to_owned()
        } else {
            dialog.name.clone()
        };
        let mut client = LiveClient::connect(
            (dialog.ip.as_str(), port),
            LiveClientConfig {
                name: name.clone(),
                password: dialog.password.clone(),
                client_version: 0,
            },
        )
        .map_err(|error| error.to_string())?;
        let events = client.take_events().expect("fresh client events");
        self.live = Some(LiveUi {
            session: LiveSession::Client { client, events },
            name,
            last_cursor_sent: None,
        });
        // As hosting: the session queued the startup row at
        // connect; drain it into the fresh tab exactly once.
        self.live_log = Some(LiveLogTab::new());
        self.live_log_selected = true;
        self.poll_live();
        self.status = format!("Joining live server {}:{port}…", dialog.ip);
        Ok(())
    }

    /// `OnCloseLive` / `CloseLiveEditors`: the session ends and
    /// its log tab is deleted; the map stays open as a local map
    /// (the original closed the remote editor tab instead).
    pub fn leave_live(&mut self) {
        if let Some(mut live) = self.live.take() {
            match &mut live.session {
                LiveSession::Server { server, .. } => {
                    server.close();
                    // `CloseLiveServer` restores a plain queue in
                    // the server branch only; a client keeps its.
                    self.history.replace_queue();
                }
                LiveSession::Client { client, .. } => client.close(),
            }
            self.live_log = None;
            self.live_log_selected = false;
            self.status = "Left the live session.".to_owned();
        }
    }

    /// Tab close on the live log page. The original's veto for
    /// a connected log tab is unreachable (`OnNotebookPageClose`
    /// returns early for non-map tabs), so it closes even
    /// mid-session; the session runs on logless (the original
    /// kept a dangling `log` pointer — that crash is not
    /// reproduced).
    pub fn request_close_live_log(&mut self) {
        self.live_log = None;
        self.live_log_selected = false;
    }

    pub fn live_windows(&mut self, ctx: &egui::Context) {
        if let Some(mut dialog) = self.live_host_dialog.take() {
            let mut open = true;
            let mut confirmed = false;
            let mut cancelled = false;
            egui::Window::new("Host Live Server")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    egui::Grid::new("live-host-grid").show(ui, |ui| {
                        ui.label("Server Name:");
                        ui.text_edit_singleline(&mut dialog.name);
                        ui.end_row();
                        ui.label("Port:");
                        ui.add(egui::DragValue::new(&mut dialog.port).range(1..=65535));
                        ui.end_row();
                        ui.label("Password:");
                        ui.add(egui::TextEdit::singleline(&mut dialog.password).password(true));
                        ui.end_row();
                    });
                    ui.checkbox(&mut dialog.allow_copy, "Allow copy & paste between maps.")
                        .on_hover_text(
                            "Allows remote clients to copy & paste from the hosted map to local maps.",
                        );
                    if let Some(error) = &dialog.error {
                        ui.label(error);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            confirmed = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancelled = true;
                        }
                    });
                });
            if confirmed {
                match self.start_live_server(&dialog) {
                    Ok(()) => {}
                    Err(error) => {
                        dialog.error = Some(error);
                        self.live_host_dialog = Some(dialog);
                    }
                }
            } else if open && !cancelled {
                self.live_host_dialog = Some(dialog);
            }
        }
        if let Some(mut dialog) = self.live_join_dialog.take() {
            let mut open = true;
            let mut confirmed = false;
            let mut cancelled = false;
            egui::Window::new("Join Live Server")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    egui::Grid::new("live-join-grid").show(ui, |ui| {
                        ui.label("Name:");
                        ui.text_edit_singleline(&mut dialog.name);
                        ui.end_row();
                        ui.label("IP:");
                        ui.text_edit_singleline(&mut dialog.ip);
                        ui.end_row();
                        ui.label("Port:");
                        ui.add(egui::DragValue::new(&mut dialog.port).range(1..=65535));
                        ui.end_row();
                        ui.label("Password:");
                        ui.add(egui::TextEdit::singleline(&mut dialog.password).password(true));
                        ui.end_row();
                    });
                    if let Some(error) = &dialog.error {
                        ui.label(error);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() {
                            confirmed = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancelled = true;
                        }
                    });
                });
            if confirmed {
                match self.join_live_server(&dialog) {
                    Ok(()) => {}
                    Err(error) => {
                        dialog.error = Some(error);
                        self.live_join_dialog = Some(dialog);
                    }
                }
            } else if open && !cancelled {
                self.live_join_dialog = Some(dialog);
            }
        }
    }

    /// The live log notebook page (`LiveLogTab`): log grid
    /// (Time/User/Message, message column taking the slack like
    /// `OnResizeChat`'s width-160) with the chat input under it,
    /// and the 280px user grid (colour/# /Name) on the right.
    /// Row selection is single-row (`wxGridSelectRows`); the
    /// grids are read-only. The chat input sends on Enter —
    /// the original's `OnChat` is empty, so its input never
    /// sends; ours keeps the working chat as a noted deviation.
    pub fn live_log_tab(&mut self, ui: &mut egui::Ui) {
        let mut send = false;
        if let Some(log) = &mut self.live_log {
            ui.horizontal_top(|ui| {
                let user_width = 280.0;
                let log_width = (ui.available_width() - user_width - 8.0).max(200.0);
                ui.vertical(|ui| {
                    ui.set_width(log_width);
                    let message_width = (log_width - 160.0).max(100.0);
                    egui::Grid::new("live-log-header")
                        .num_columns(3)
                        .min_col_width(0.0)
                        .show(ui, |ui| {
                            ui.add_sized([60.0, 16.0], egui::Label::new("Time"));
                            ui.add_sized([100.0, 16.0], egui::Label::new("User"));
                            ui.add_sized([message_width, 16.0], egui::Label::new("Message"));
                            ui.end_row();
                        });
                    egui::ScrollArea::vertical()
                        .id_salt("live-log-rows")
                        .stick_to_bottom(true)
                        .max_height((ui.available_height() - 32.0).max(60.0))
                        .show(ui, |ui| {
                            egui::Grid::new("live-log-grid")
                                .num_columns(3)
                                .min_col_width(0.0)
                                .striped(true)
                                .show(ui, |ui| {
                                    for (index, row) in log.rows.iter().enumerate() {
                                        let selected = log.selected_row == Some(index);
                                        if ui
                                            .add_sized(
                                                [60.0, 16.0],
                                                egui::Button::selectable(selected, &row.time)
                                                    .frame(false),
                                            )
                                            .clicked()
                                        {
                                            log.selected_row = Some(index);
                                        }
                                        if ui
                                            .add_sized(
                                                [100.0, 16.0],
                                                egui::Button::selectable(selected, &row.user)
                                                    .frame(false),
                                            )
                                            .clicked()
                                        {
                                            log.selected_row = Some(index);
                                        }
                                        if ui
                                            .add_sized(
                                                [message_width, 16.0],
                                                egui::Button::selectable(selected, &row.message)
                                                    .frame(false),
                                            )
                                            .clicked()
                                        {
                                            log.selected_row = Some(index);
                                        }
                                        ui.end_row();
                                    }
                                });
                        });
                    // Read-only once disconnected (`Disconnect`).
                    let response = ui.add_enabled(
                        log.connected,
                        egui::TextEdit::singleline(&mut log.chat).desired_width(f32::INFINITY),
                    );
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        send = true;
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(user_width);
                    egui::Grid::new("live-user-header")
                        .num_columns(3)
                        .min_col_width(0.0)
                        .show(ui, |ui| {
                            ui.add_sized([24.0, 16.0], egui::Label::new(""));
                            ui.add_sized([36.0, 16.0], egui::Label::new("#"));
                            ui.add_sized([200.0, 16.0], egui::Label::new("Name"));
                            ui.end_row();
                        });
                    egui::Grid::new("live-user-grid")
                        .num_columns(3)
                        .min_col_width(0.0)
                        .striped(true)
                        .show(ui, |ui| {
                            for (index, client) in log.clients.iter().enumerate() {
                                let selected = log.selected_user == Some(index);
                                // Colour cell (`getUsedColor`), then
                                // (clientId >> 1) + 1, then name.
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::Vec2::new(24.0, 16.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    0.0,
                                    egui::Color32::from_rgba_unmultiplied(
                                        client.color[0],
                                        client.color[1],
                                        client.color[2],
                                        client.color[3],
                                    ),
                                );
                                if response.clicked() {
                                    log.selected_user = Some(index);
                                }
                                if ui
                                    .add_sized(
                                        [36.0, 16.0],
                                        egui::Button::selectable(
                                            selected,
                                            format!("{}", (client.client_id >> 1) + 1),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    log.selected_user = Some(index);
                                }
                                if ui
                                    .add_sized(
                                        [200.0, 16.0],
                                        egui::Button::selectable(selected, &client.name)
                                            .frame(false),
                                    )
                                    .clicked()
                                {
                                    log.selected_user = Some(index);
                                }
                                ui.end_row();
                            }
                            for _ in 0..log.blank_user_rows {
                                ui.add_sized([24.0, 16.0], egui::Label::new(""));
                                ui.add_sized([36.0, 16.0], egui::Label::new(""));
                                ui.add_sized([200.0, 16.0], egui::Label::new(""));
                                ui.end_row();
                            }
                        });
                });
            });
        }
        if send {
            self.send_live_chat();
        }
    }

    fn send_live_chat(&mut self) {
        // Before the server hello the peer is still in login
        // dispatch: a talk packet there is an invalid login
        // packet and severs the connection (the original's chat
        // input never sent at all). Keep the text for later.
        if let Some(live) = &self.live {
            if let LiveSession::Client { client, .. } = &live.session {
                if !client.hello_received() {
                    return;
                }
            }
        }
        let Some(log) = &mut self.live_log else {
            return;
        };
        if !log.connected {
            return;
        }
        let message = std::mem::take(&mut log.chat);
        if message.is_empty() {
            return;
        }
        let Some(live) = &self.live else {
            return;
        };
        match &live.session {
            LiveSession::Server { server, .. } => {
                // `broadcastChat` echoes to every peer and logs
                // under the server's name — but returns early,
                // unlogged, when no clients are connected.
                if log.clients.is_empty() {
                    return;
                }
                // The session emits the log row itself, under
                // the server's name (`broadcastChat` logs
                // `name`, not the speaker).
                server.broadcast_chat(&live.name, &message);
            }
            LiveSession::Client { client, .. } => {
                let _ = client.send_chat(&message);
                let name = live.name.clone();
                log.chat_row(&name, &message);
            }
        }
    }

    /// Our cursor colour from settings (`CURSOR_RED/GREEN/BLUE/
    /// ALPHA`, read fresh on every send like the original).
    fn cursor_color(&self) -> [u8; 4] {
        let channel = |key: ConfigKey| self.settings.get_integer(key).clamp(0, 255) as u8;
        [
            channel(ConfigKey::CursorRed),
            channel(ConfigKey::CursorGreen),
            channel(ConfigKey::CursorBlue),
            channel(ConfigKey::CursorAlpha),
        ]
    }

    /// `updateCursor` from the canvas mouse move: host
    /// broadcasts (id 0), client sends for the server to fix
    /// and rebroadcast. No-op offline or when unchanged.
    pub fn send_live_cursor(&mut self, position: Position) {
        let color = self.cursor_color();
        let Some(live) = &mut self.live else {
            return;
        };
        if live.last_cursor_sent == Some((position, color)) {
            return;
        }
        // Same login-dispatch guard as chat: no cursor packets
        // before the hello creates the live editor.
        if let LiveSession::Client { client, .. } = &live.session {
            if !client.hello_received() {
                return;
            }
        }
        live.last_cursor_sent = Some((position, color));
        match &live.session {
            LiveSession::Server { server, .. } => server.update_cursor(position, color),
            LiveSession::Client { client, .. } => {
                let _ = client.update_cursor(position, color);
            }
        }
    }

    /// Peer cursors to draw (`getCursorList`): the host's table
    /// holds clients only, a client's holds everyone the server
    /// broadcast, host included.
    pub fn live_cursors(&self) -> Vec<LiveCursor> {
        match &self.live {
            Some(live) => match &live.session {
                LiveSession::Server { server, .. } => server.cursors(),
                LiveSession::Client { client, .. } => client.cursors(),
            },
            None => Vec::new(),
        }
    }

    /// Per-frame bridge: drain session events into the log/map,
    /// then broadcast whatever the history recorded since the
    /// last frame (`Editor::BroadcastNodes`). Offline, the dirty
    /// list is drained and dropped so it cannot leak into a
    /// session started later.
    pub fn poll_live(&mut self) {
        let dirty_lists = self.history.take_dirty();
        let Some(live) = &mut self.live else {
            return;
        };
        let mut map_changed = false;
        match &mut live.session {
            LiveSession::Server { server, events } => {
                let shared = server.map();
                while let Ok(event) = events.try_recv() {
                    match event {
                        ServerEvent::Message(message) => {
                            if let Some(log) = &mut self.live_log {
                                log.message(message);
                            }
                        }
                        // The "{name} ({host}) connected." /
                        // "{host}: disconnected." rows arrive as
                        // Message events (the original's log
                        // calls); these carry the peer info only.
                        ServerEvent::ClientConnected(_) => {}
                        ServerEvent::ClientDisconnected(_) => {}
                        ServerEvent::ClientList(clients) => {
                            if let Some(log) = &mut self.live_log {
                                log.clients = clients;
                                log.blank_user_rows = 0;
                            }
                        }
                        ServerEvent::Chat { speaker, message } => {
                            if let Some(log) = &mut self.live_log {
                                log.chat_row(&speaker, &message);
                            }
                        }
                        ServerEvent::Changes { positions, .. } => {
                            // The session already rebroadcast to the
                            // other peers, owner excluded; mirror
                            // the tiles into the GUI map.
                            if let Some(map) = &mut self.map {
                                let shared = shared.lock().unwrap();
                                for position in positions {
                                    match shared.tiles.get(&position) {
                                        Some(tile) => {
                                            map.tiles.insert(position, tile.clone());
                                        }
                                        None => {
                                            map.tiles.remove(&position);
                                        }
                                    }
                                }
                                map_changed = true;
                            }
                        }
                        ServerEvent::Cursor(_) => {}
                    }
                }
                // One broadcast per batch, as NetworkedBatchAction
                // did, so each remote owner stays excluded from
                // its own echo.
                for dirty in &dirty_lists {
                    // Local host edit: sync the session map first,
                    // then broadcast the dirty nodes. Remote
                    // batches carry no tiles (already mirrored
                    // from the session event above).
                    {
                        let mut shared = shared.lock().unwrap();
                        for (position, tile) in &dirty.tiles {
                            match tile {
                                Some(tile) => {
                                    shared.tiles.insert(*position, tile.clone());
                                }
                                None => {
                                    shared.tiles.remove(position);
                                }
                            }
                        }
                    }
                    let positions: Vec<Position> = dirty.positions.iter().copied().collect();
                    server.broadcast_nodes(&dirty_nodes_for_positions(&positions), dirty.owner);
                }
            }
            LiveSession::Client { client, events } => {
                let mut hello: Option<(String, u16, u16)> = None;
                let mut applied: Vec<(i32, i32, bool)> = Vec::new();
                let mut disconnected = false;
                let mut kicked: Option<String> = None;
                while let Ok(event) = events.try_recv() {
                    match event {
                        ClientEvent::Message(message) => {
                            if let Some(log) = &mut self.live_log {
                                log.message(message);
                            }
                        }
                        ClientEvent::Accepted => {}
                        ClientEvent::Hello {
                            map_name,
                            width,
                            height,
                        } => hello = Some((map_name, width, height)),
                        ClientEvent::Kicked(reason) => {
                            // `parseKick`: close (logging the
                            // disconnect), then a popup with the
                            // kick message.
                            kicked = Some(reason);
                            disconnected = true;
                        }
                        ClientEvent::Chat { speaker, message } => {
                            if let Some(log) = &mut self.live_log {
                                log.chat_row(&speaker, &message);
                            }
                        }
                        ClientEvent::NodeApplied {
                            ndx,
                            ndy,
                            underground,
                        } => applied.push((ndx, ndy, underground)),
                        ClientEvent::Cursor(_) => {}
                        ClientEvent::StartOperation { status_text, .. }
                        | ClientEvent::UpdateOperation { status_text, .. } => {
                            self.status = status_text;
                        }
                        ClientEvent::ChangeClientVersion => {
                            if let Some(log) = &mut self.live_log {
                                log.message(
                                    "Server asks for another client version; not switching.",
                                );
                            }
                        }
                        ClientEvent::Disconnected => disconnected = true,
                    }
                }
                if let Some((map_name, width, height)) = hello {
                    let map = Map {
                        width,
                        height,
                        // `Map::setName`, not an OTBM description.
                        name: map_name.clone(),
                        ..Map::default()
                    };
                    self.map = Some(map);
                    self.path = None;
                    self.history = History::from_settings(&self.settings);
                    self.selection.clear();
                    self.pasting = false;
                    self.browse_position = None;
                    self.status = format!("Live map: {map_name}");
                    self.tab_title = map_name;
                    // `createEditorWindow` appends and selects
                    // the map tab after the log tab.
                    self.live_log_selected = false;
                    map_changed = true;
                }
                if !applied.is_empty() {
                    if let Some(map) = &mut self.map {
                        let shared = client.map();
                        let shared = shared.lock().unwrap();
                        for (ndx, ndy, _underground) in applied {
                            // A node packet's floor mask may span
                            // both halves; mirror every floor the
                            // session applied, not just the half
                            // the header bit names.
                            for z in 0..16 {
                                for x in 0..4 {
                                    for y in 0..4 {
                                        let position = Position::new(ndx * 4 + x, ndy * 4 + y, z);
                                        match shared.tiles.get(&position) {
                                            Some(tile) => {
                                                map.tiles.insert(position, tile.clone());
                                            }
                                            None => {
                                                map.tiles.remove(&position);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        map_changed = true;
                    }
                }
                if disconnected {
                    // `close()`: log row + `Disconnect`; the log
                    // tab stays, read-only and closable, and the
                    // map stays open. A kick also pops its reason.
                    if let Some(log) = &mut self.live_log {
                        log.message("Disconnected from server.");
                    }
                    if let Some(log) = &mut self.live_log {
                        log.disconnect();
                    }
                    if let Some(reason) = kicked {
                        self.message_dialog = Some(("Disconnected".to_owned(), reason));
                    }
                    self.status = "Disconnected from live server.".to_owned();
                    self.live = None;
                    if map_changed {
                        self.rebuild_floor_tiles();
                    }
                    return;
                }
                // Ask for the nodes around the view centre
                // (`Editor::queryNode` from the canvas); the
                // session dedupes requests and skips nodes
                // already requested/visible. Before the hello
                // there is no live editor: node requests and
                // change lists would be invalid login packets
                // and sever the connection, so local edits made
                // while joining stay local (the original edited
                // a separate tab) and nothing is queried yet.
                if self.map.is_some() && client.hello_received() {
                    let underground = self.floor > 7;
                    let zoom_px = (32.0 / (self.zoom_divisor * self.content_scale)) as f32;
                    let half_w = (self.canvas_size.x / zoom_px.max(1.0) / 2.0).ceil() as i32;
                    let half_h = (self.canvas_size.y / zoom_px.max(1.0) / 2.0).ceil() as i32;
                    let (cx, cy) = (self.center.x as i32, self.center.y as i32);
                    let mut x = cx - half_w.max(8);
                    while x <= cx + half_w.max(8) {
                        let mut y = cy - half_h.max(8);
                        while y <= cy + half_h.max(8) {
                            client.query_node(x, y, underground);
                            y += 4;
                        }
                        x += 4;
                    }
                    let _ = client.send_node_requests();
                }
                for dirty in &dirty_lists {
                    if !client.hello_received() {
                        break;
                    }
                    if dirty.tiles.is_empty() {
                        // ACTION_REMOTE: tiles came from the
                        // server, never sent back.
                        continue;
                    }
                    // Client edit: send the changed tiles; the
                    // session drops nodes we cannot see (the
                    // original also reverted those tiles — ours
                    // stay local-only, a noted deviation).
                    let changes: Vec<(Position, Tile)> = dirty
                        .tiles
                        .iter()
                        .map(|(position, tile)| (*position, tile.clone().unwrap_or_default()))
                        .collect();
                    let _ = client.send_changes(&changes);
                }
            }
        }
        if map_changed {
            self.rebuild_floor_tiles();
        }
    }
}

/// `DrawLiveCursors` visibility/alpha for one cursor on the
/// viewed floor: above-ground cursors vanish underground and
/// vice versa (underground cursors also vanish on floor 8, the
/// original's `floor <= 8` quirk), and a cursor above the viewed
/// floor (`pos.z < floor`) is drawn at half alpha, min 64.
/// `None` means do not draw. Position needs no adjustment here:
/// the original's absolute floor offset lands on the same tile
/// our relative `to_screen` draws.
pub fn live_cursor_color(cursor: &LiveCursor, floor: i32) -> Option<[u8; 4]> {
    const GROUND: i32 = 7; // `rme::MapGroundLayer`
    if cursor.pos.z <= GROUND && floor > GROUND {
        return None;
    }
    if cursor.pos.z > GROUND && floor <= 8 {
        return None;
    }
    let mut color = cursor.color;
    if cursor.pos.z < floor {
        color[3] = (color[3] / 2).max(64);
    }
    Some(color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_core::Item;
    use rme_editor::paint_ground;
    use std::time::{Duration, Instant};

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn poll_until(app: &mut RmeApp, timeout: Duration, mut done: impl FnMut(&RmeApp) -> bool) {
        let start = Instant::now();
        while start.elapsed() < timeout {
            app.poll_live();
            if done(app) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("condition not met within {timeout:?}");
    }

    #[test]
    fn host_and_join_sync_tiles_both_ways() {
        let port = free_port();
        let position = Position::new(100, 100, 7);

        let mut host = RmeApp::default();
        let mut map = Map::default();
        map.tile_mut(position).ground = Some(Item::new(4526));
        host.map = Some(map);
        host.start_live_server(&LiveHostDialog {
            port: i32::from(port),
            ..LiveHostDialog::default()
        })
        .unwrap();
        assert!(host.is_live());
        // Log tab created and selected, with the startup rows.
        assert!(host.live_log_selected);
        let host_log = host.live_log.as_ref().unwrap();
        assert_eq!(host_log.label(), "Live Log - ?");
        assert_eq!(host_log.rows.len(), 2);
        assert_eq!(host_log.rows[0].user, "Server");
        assert_eq!(
            host_log.rows[0].message,
            "New Live mapping session started."
        );
        assert!(host_log.rows[1]
            .message
            .starts_with("Hosted on server 0.0.0.0:"));
        assert_eq!(host_log.rows[0].time.len(), 8);
        assert_eq!(host_log.blank_user_rows, 0);

        let mut guest = RmeApp {
            center: egui::Vec2::new(100.0, 100.0),
            floor: 7,
            ..RmeApp::default()
        };
        guest
            .join_live_server(&LiveJoinDialog {
                name: "Guest".to_owned(),
                ip: "127.0.0.1".to_owned(),
                port: i32::from(port),
                ..LiveJoinDialog::default()
            })
            .unwrap();

        // Hello replaces the guest map; node query brings the tile.
        poll_until(&mut guest, Duration::from_secs(5), |app| {
            app.map
                .as_ref()
                .and_then(|map| map.get_tile(position))
                .and_then(|tile| tile.ground.as_ref())
                .is_some_and(|ground| ground.id == 4526)
        });
        host.poll_live();
        assert_eq!(
            host.live_log.as_ref().unwrap().clients.len(),
            1,
            "host sees the guest in the client list"
        );
        // Startup and connected rows land exactly once (the
        // session's log events, not GUI duplicates).
        let host_rows = &host.live_log.as_ref().unwrap().rows;
        assert_eq!(
            host_rows
                .iter()
                .filter(|row| row.message == "New Live mapping session started.")
                .count(),
            1
        );
        assert_eq!(
            host_rows
                .iter()
                .filter(|row| row.message.ends_with("connected."))
                .count(),
            1
        );

        // Guest paints; host GUI map follows.
        {
            let map = guest.map.as_mut().unwrap();
            let action = paint_ground(map, &[position], 103);
            guest.history.push(action);
        }
        guest.poll_live();
        poll_until(&mut host, Duration::from_secs(5), |app| {
            app.map
                .as_ref()
                .and_then(|map| map.get_tile(position))
                .and_then(|tile| tile.ground.as_ref())
                .is_some_and(|ground| ground.id == 103)
        });

        // Host paints; guest GUI map follows (node broadcast).
        {
            let map = host.map.as_mut().unwrap();
            let action = paint_ground(map, &[position], 4526);
            host.history.push(action);
        }
        host.poll_live();
        poll_until(&mut guest, Duration::from_secs(5), |app| {
            app.map
                .as_ref()
                .and_then(|map| map.get_tile(position))
                .and_then(|tile| tile.ground.as_ref())
                .is_some_and(|ground| ground.id == 4526)
        });

        // Cursors both ways: guest's lands in the host table
        // (and the host's own is not stored there), host's
        // reaches the guest as id 0; colours come from settings
        // (default 0/166/0/128). Resending unchanged is deduped.
        let guest_cursor = Position::new(101, 102, 7);
        guest.send_live_cursor(guest_cursor);
        guest.send_live_cursor(guest_cursor);
        poll_until(&mut host, Duration::from_secs(5), |app| {
            app.live_cursors()
                .iter()
                .any(|cursor| cursor.pos == guest_cursor && cursor.color == [0, 166, 0, 128])
        });
        let host_cursor = Position::new(99, 98, 7);
        host.send_live_cursor(host_cursor);
        assert!(
            host.live_cursors().iter().all(|cursor| cursor.id != 0),
            "host table stores clients only"
        );
        poll_until(&mut guest, Duration::from_secs(5), |app| {
            app.live_cursors()
                .iter()
                .any(|cursor| cursor.id == 0 && cursor.pos == host_cursor)
        });

        // Chat lands as a speaker row in the host log; the
        // guest's own row is logged locally too. The guest log
        // tab was deselected by the hello's map tab.
        assert!(!guest.live_log_selected);
        assert_eq!(guest.live_log.as_ref().unwrap().blank_user_rows, 5);
        guest.live_log.as_mut().unwrap().chat = "hello host".to_owned();
        guest.send_live_chat();
        assert!(guest
            .live_log
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .any(|row| row.user == "Guest" && row.message == "hello host"));
        // Host row reads under the server's name, not the
        // guest's (`broadcastChat` logs its own `name`).
        poll_until(&mut host, Duration::from_secs(5), |app| {
            app.live_log.as_ref().is_some_and(|log| {
                log.rows
                    .iter()
                    .any(|row| row.user == "RME Live Server" && row.message == "hello host")
            })
        });

        // Host chat with clients connected logs and echoes.
        host.live_log.as_mut().unwrap().chat = "welcome".to_owned();
        host.send_live_chat();
        poll_until(&mut guest, Duration::from_secs(5), |app| {
            app.live_log.as_ref().is_some_and(|log| {
                log.rows
                    .iter()
                    .any(|row| row.user == "RME Live Server" && row.message == "welcome")
            })
        });

        // Leave deletes the log tab (`CloseLiveEditors`).
        guest.leave_live();
        host.leave_live();
        assert!(!guest.is_live() && !host.is_live());
        assert!(guest.live_log.is_none() && host.live_log.is_none());
        assert!(!guest.live_log_selected && !host.live_log_selected);
    }

    #[test]
    fn live_dialogs_and_menu_render_headlessly() {
        let mut app = RmeApp::default();
        // Host without a map: original error dialog.
        app.open_live_host_dialog();
        assert!(app.live_host_dialog.is_none());
        assert!(app
            .message_dialog
            .as_ref()
            .is_some_and(|(_, text)| text.contains("need to have a map open")));
        app.message_dialog = None;

        app.map = Some(Map::default());
        app.open_live_host_dialog();
        app.open_live_join_dialog();
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.menu_button("Live", |ui| app.live_menu(ui));
                app.live_log_tab(ui);
            });
            app.live_windows(ctx);
        });
        assert!(app.live_host_dialog.is_some());
        assert!(app.live_join_dialog.is_some());

        // The log page renders its grids headlessly.
        let mut log = LiveLogTab::new();
        log.message("New Live mapping session started.");
        log.chat_row("Guest", "hello");
        log.clients.push(LiveClientInfo {
            id: 0,
            client_id: 2,
            name: "Guest".to_owned(),
            host: "127.0.0.1".to_owned(),
            color: [255, 0, 0, 255],
        });
        app.live_log = Some(log);
        app.live_log_selected = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::TopBottomPanel::top("tabs").show(ctx, |ui| app.tab_strip(ui));
            egui::CentralPanel::default().show(ctx, |ui| app.live_log_tab(ui));
        });
        assert!(app.live_log_selected);
    }

    #[test]
    fn live_log_tab_disconnects_in_place_and_cycles() {
        // Host, then a guest whose server vanishes: the guest
        // log tab stays, disconnected and closable, while Leave
        // would have deleted it.
        let port = free_port();
        let mut host = RmeApp::default();
        host.new_map();
        host.start_live_server(&LiveHostDialog {
            port: i32::from(port),
            ..LiveHostDialog::default()
        })
        .unwrap();
        let mut guest = RmeApp::default();
        guest
            .join_live_server(&LiveJoinDialog {
                name: "Guest".to_owned(),
                ip: "127.0.0.1".to_owned(),
                port: i32::from(port),
                ..LiveJoinDialog::default()
            })
            .unwrap();
        poll_until(&mut guest, Duration::from_secs(5), |app| app.map.is_some());
        // Cycle: map tab -> live log -> map tab.
        assert!(!guest.live_log_selected);
        guest.cycle_tab(true);
        assert!(guest.live_log_selected);
        guest.cycle_tab(true);
        assert!(!guest.live_log_selected);
        guest.cycle_tab(false);
        assert!(guest.live_log_selected);
        // Connected close is not vetoed (the original's veto is
        // unreachable): the host log closes mid-session and the
        // session runs on logless.
        host.request_close_live_log();
        assert!(host.live_log.is_none() && host.is_live());

        host.leave_live();
        poll_until(&mut guest, Duration::from_secs(5), |app| !app.is_live());
        let log = guest.live_log.as_ref().expect("log tab survives");
        assert!(!log.connected);
        assert_eq!(log.title(), "Live Log - Disconnected");
        assert_eq!(log.label(), "Live Log - ?", "label never refreshes");
        // `handleError` logs the host line before `close()`'s
        // "Disconnected from server." row.
        let messages: Vec<&str> = log.rows.iter().map(|row| row.message.as_str()).collect();
        let host_line = messages
            .iter()
            .position(|message| *message == "127.0.0.1: disconnected.")
            .expect("host disconnected row");
        let close_line = messages
            .iter()
            .position(|message| *message == "Disconnected from server.")
            .expect("close row");
        assert!(host_line < close_line);
        // Chat input is dead once disconnected.
        guest.live_log.as_mut().unwrap().chat = "anyone?".to_owned();
        guest.send_live_chat();
        assert!(guest
            .live_log
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .all(|row| row.message != "anyone?"));
        // Now the tab closes.
        guest.request_close_tab();
        assert!(guest.live_log.is_none());
        assert!(!guest.live_log_selected);
    }

    #[test]
    fn live_cursor_visibility_and_alpha_follow_draw_live_cursors() {
        let cursor = |z: i32, alpha: u8| LiveCursor {
            id: 1,
            color: [10, 20, 30, alpha],
            pos: Position::new(100, 100, z),
        };
        // Same floor: colour untouched.
        assert_eq!(
            live_cursor_color(&cursor(7, 128), 7),
            Some([10, 20, 30, 128])
        );
        // Above the viewed floor: alpha halved, floor of 64.
        assert_eq!(
            live_cursor_color(&cursor(5, 128), 7),
            Some([10, 20, 30, 64])
        );
        assert_eq!(
            live_cursor_color(&cursor(5, 200), 7),
            Some([10, 20, 30, 100])
        );
        assert_eq!(
            live_cursor_color(&cursor(9, 100), 10),
            Some([10, 20, 30, 64])
        );
        // Below the viewed floor: full alpha.
        assert_eq!(
            live_cursor_color(&cursor(7, 128), 5),
            Some([10, 20, 30, 128])
        );
        // Cross-half cursors hidden, incl. underground on floor 8.
        assert_eq!(live_cursor_color(&cursor(7, 128), 8), None);
        assert_eq!(live_cursor_color(&cursor(8, 128), 7), None);
        assert_eq!(live_cursor_color(&cursor(9, 128), 8), None);
        assert_eq!(
            live_cursor_color(&cursor(9, 128), 9),
            Some([10, 20, 30, 128])
        );
        assert_eq!(
            live_cursor_color(&cursor(8, 128), 9),
            Some([10, 20, 30, 64])
        );
    }
}
