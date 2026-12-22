//! Startup services from `application.cpp`: single-instance
//! forwarding (`process_com`), the update check (`updater`) and
//! `GOTO_WEBSITE_ON_BOOT`. The headless halves live in `rme-live`;
//! this module is the GUI side — dialogs with the original
//! wording, polling the background threads each frame, opening
//! forwarded maps.
//!
//! Deviations from the original, beyond the transport ones
//! documented in `rme-live`: process forwarding and the update
//! check run on every platform (the original compiles both only
//! on Windows), and a forwarded map replaces the open one through
//! the normal `open` path instead of a second editor tab.

use std::path::{Path, PathBuf};

use eframe::egui;
use rme_core::{ConfigKey, Settings};
use rme_editor::application::{show_welcome_dialog, take_crash_marker};
use rme_live::{
    acquire_instance, check_for_updates_async, default_update_check_url, forward,
    instance_file_path, startup_update_action, InstanceClaim, ProcessEvent, ProcessServer,
    StartupUpdateAction, TOPIC,
};

use crate::{RmeApp, StartupAction};

/// `.saving.txt` in the local data directory
/// (`GUI::GetLocalDataDirectory`, beside `rme.cfg` under
/// `data/`): written by `Editor::saveMap` before saving,
/// removed afterwards, consumed at startup.
pub(crate) fn crash_marker_path() -> PathBuf {
    let (config, _) = Settings::config_path();
    config
        .parent()
        .map(|parent| parent.join("data").join(".saving.txt"))
        .unwrap_or_else(|| PathBuf::from("data/.saving.txt"))
}

impl RmeApp {
    /// `Application::OnInit`'s single-instance dance. Returns
    /// true when another instance is running, `ONLY_ONE_INSTANCE`
    /// is set and the command-line map (if any) was forwarded to
    /// it: this process should exit without opening a window.
    /// Otherwise the IPC server is kept for forwarded maps.
    pub fn start_process_server(&mut self, map_arg: Option<&str>) -> bool {
        self.start_process_server_at(&instance_file_path(), map_arg)
    }

    fn start_process_server_at(&mut self, path: &Path, map_arg: Option<&str>) -> bool {
        match acquire_instance(path) {
            Ok(InstanceClaim::Primary(server)) => {
                self.process_server = Some(server);
                false
            }
            Ok(InstanceClaim::Secondary(addr)) => {
                if self.settings.get_boolean(ConfigKey::OnlyOneInstance) {
                    // Execute the file name (or just raise the
                    // running instance when there is none), then
                    // exit; a failed forward changes nothing, as
                    // in the original.
                    let _ = forward(addr, TOPIC, map_arg.unwrap_or(""));
                    true
                } else {
                    // The original still creates its server; the
                    // name is taken there, ours binds unregistered
                    // so forwarded maps can still reach this
                    // instance through its own port.
                    match ProcessServer::bind_loopback() {
                        Ok(server) => self.process_server = Some(server),
                        Err(_) => self.status = "Could not register IPC service!".to_owned(),
                    }
                    false
                }
            }
            Err(_) => {
                self.status = "Could not register IPC service!".to_owned();
                false
            }
        }
    }

    /// Forwarded connections: raise the window, open the map.
    pub fn poll_process_events(&mut self) {
        let Some(server) = &self.process_server else {
            return;
        };
        for event in server.drain_events() {
            match event {
                ProcessEvent::Raise => self.pending_raise = true,
                ProcessEvent::OpenFile(path) => self.open(path),
            }
        }
    }

    /// Crash-save recovery: `.saving.txt` in the local data
    /// directory (`GUI::GetLocalDataDirectory`, beside `rme.cfg`
    /// under `data/`) means the editor crashed while saving.
    /// The marker is consumed either way; a non-empty OTBM
    /// backup line raises the "Editor Crashed" prompt.
    pub fn check_crash_recovery(&mut self) {
        let marker = crash_marker_path();
        self.check_crash_recovery_at(&marker);
    }

    fn check_crash_recovery_at(&mut self, marker: &Path) {
        self.crash_recovery = take_crash_marker(marker);
    }

    /// The end of `OnInit` plus `OnEventLoopEnter`: the welcome
    /// dialog shows only with `WELCOME_DIALOG == 1` and no
    /// command-line map; a given map loads, otherwise a new
    /// empty map opens unless the welcome dialog is up. While
    /// the crash prompt is pending the action waits — the
    /// original's modal prompt blocks `OnInit`, and Yes returns
    /// before `m_startup` is set, so the action never runs.
    pub fn prepare_startup(&mut self, file_to_open: Option<PathBuf>) {
        let file_name = file_to_open
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.show_welcome = show_welcome_dialog(
            self.settings.get_integer(ConfigKey::WelcomeDialog),
            &file_name,
        );
        let action = match file_to_open {
            Some(path) => Some(StartupAction::LoadMap(path)),
            None if !self.show_welcome => Some(StartupAction::NewMap),
            None => None,
        };
        if self.crash_recovery.is_some() {
            self.pending_startup = action;
        } else if let Some(action) = action {
            self.run_startup_action(action);
        }
    }

    fn run_startup_action(&mut self, action: StartupAction) {
        match action {
            StartupAction::LoadMap(path) => self.open(path),
            // `NewMap` clears the new editor's changes itself;
            // `OnEventLoopEnter` clears them again.
            StartupAction::NewMap => self.new_map(),
        }
    }

    /// The "Editor Crashed" prompt, original wording. Yes
    /// renames the backups over their targets and opens the
    /// recovered map; No leaves the backups where they are.
    pub fn crash_recovery_window(&mut self, ctx: &egui::Context) {
        let Some(recovery) = self.crash_recovery.clone() else {
            return;
        };
        let mut answer: Option<bool> = None;
        egui::Window::new("Editor Crashed")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(recovery.prompt_text());
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("No").clicked() {
                        answer = Some(false);
                    }
                });
            });
        if let Some(yes) = answer {
            self.crash_recovery = None;
            if yes {
                // Early return from `OnInit`: the command-line
                // map / new map of `OnEventLoopEnter` never
                // happens, only the recovered map loads.
                self.pending_startup = None;
                let recovered = recovery.perform_recovery();
                self.open(recovered);
            } else if let Some(action) = self.pending_startup.take() {
                self.run_startup_action(action);
            }
        }
    }

    /// `GOTO_WEBSITE_ON_BOOT` + the update check, in the
    /// original's order. The consent question (`USE_UPDATER ==
    /// -1`) becomes a dialog on the first frame instead of
    /// blocking startup.
    pub fn start_startup_services(&mut self) {
        if self.settings.get_integer(ConfigKey::GotoWebsiteOnBoot) == 1 {
            self.pending_url = Some("http://www.remeresmapeditor.com/".to_owned());
            self.settings.set_integer(ConfigKey::GotoWebsiteOnBoot, 0);
            self.persist_settings();
        }
        match startup_update_action(self.settings.get_integer(ConfigKey::UseUpdater)) {
            StartupUpdateAction::AskConsent => self.update_consent = true,
            StartupUpdateAction::Check => {
                self.begin_update_check(default_update_check_url());
            }
            StartupUpdateAction::Skip => {}
        }
    }

    fn begin_update_check(&mut self, url: String) {
        self.update_receiver = Some(check_for_updates_async(url));
    }

    /// `EVT_UPDATE_CHECK_FINISHED`: a notice becomes the Update
    /// Notice dialog; a finished check without one is silent.
    pub fn poll_update_check(&mut self) {
        let Some(receiver) = &self.update_receiver else {
            return;
        };
        match receiver.try_recv() {
            Ok(notice) => {
                self.update_notice = Some(notice);
                self.update_receiver = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.update_receiver = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }

    /// The consent question and the Update Notice, original
    /// titles and wording (including its "newd" typo).
    pub fn update_windows(&mut self, ctx: &egui::Context) {
        if self.update_consent {
            let mut answer: Option<bool> = None;
            let mut open = true;
            egui::Window::new("Notice")
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(
                        "Do you want the editor to automatically check for updates?\n\
                         It will connect to the internet if you choose yes.\n\
                         You can change this setting in the preferences later.",
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Yes").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("No").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            // Closing the modal question counts as No, as in
            // the original (USE_UPDATER becomes 0, not -1 again).
            if !open && answer.is_none() {
                answer = Some(false);
            }
            if let Some(yes) = answer {
                self.update_consent = false;
                self.settings
                    .set_integer(ConfigKey::UseUpdater, i32::from(yes));
                self.persist_settings();
                if yes {
                    self.begin_update_check(default_update_check_url());
                }
            }
        }
        if let Some(notice) = self.update_notice.clone() {
            let mut answer: Option<bool> = None;
            let mut open = true;
            egui::Window::new("Update Notice")
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(format!(
                        "There is a newd update available ({}). \
                         Do you want to go to the website and download it?",
                        notice.version
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Yes").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("No").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            if !open && answer.is_none() {
                answer = Some(false);
            }
            if let Some(yes) = answer {
                self.update_notice = None;
                if yes && !notice.url.is_empty() {
                    self.pending_url = Some(notice.url);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn temp_instance_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rme-app-startup-test-{tag}-{}", std::process::id()))
    }

    #[test]
    fn second_instance_forwards_map_and_exits_when_setting_on() {
        let path = temp_instance_path("forward");
        let _ = std::fs::remove_file(&path);
        let mut first = RmeApp::default();
        assert!(!first.start_process_server_at(&path, None));
        assert!(first.process_server.is_some());

        // OnlyOneInstance defaults to 1.
        let mut second = RmeApp::default();
        assert!(second.start_process_server_at(&path, Some("/maps/forwarded.otbm")));
        assert!(second.process_server.is_none());

        first.poll_process_events();
        assert!(first.pending_raise);
        // The forwarded file does not exist: open reports it in
        // the status instead of replacing the (absent) map.
        assert!(first.map.is_none());
        assert_ne!(first.status, rme_editor::application::welcome_status_text());
    }

    #[test]
    fn second_instance_runs_alongside_when_setting_off() {
        let path = temp_instance_path("alongside");
        let _ = std::fs::remove_file(&path);
        let mut first = RmeApp::default();
        assert!(!first.start_process_server_at(&path, None));

        let mut second = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_boolean(ConfigKey::OnlyOneInstance, false);
                settings
            },
            ..RmeApp::default()
        };
        assert!(!second.start_process_server_at(&path, Some("/maps/x.otbm")));
        assert!(second.process_server.is_some());
        // Nothing was forwarded to the first instance.
        first.poll_process_events();
        assert!(!first.pending_raise);
    }

    #[test]
    fn update_check_notice_and_consent_flow() {
        // Consent: USE_UPDATER = -1 asks, does not check yet.
        let mut app = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_integer(ConfigKey::UseUpdater, -1);
                settings
            },
            ..RmeApp::default()
        };
        app.start_startup_services();
        assert!(app.update_consent);
        assert!(app.update_receiver.is_none());

        // Skip: USE_UPDATER = 0 stays quiet.
        let mut app = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_integer(ConfigKey::UseUpdater, 0);
                settings
            },
            ..RmeApp::default()
        };
        app.start_startup_services();
        assert!(!app.update_consent);
        assert!(app.update_receiver.is_none());

        // A yes answer from a local server becomes the dialog.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                let body = "yes:9.9.9:https://example.invalid/dl";
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        app.begin_update_check(format!("http://{addr}/update.php"));
        for _ in 0..100 {
            app.poll_update_check();
            if app.update_notice.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let notice = app.update_notice.clone().expect("notice dialog state");
        assert_eq!(notice.version, "9.9.9");
        assert!(app.update_receiver.is_none());
    }

    #[test]
    fn crash_recovery_prompt_state_from_marker() {
        let dir = std::env::temp_dir().join(format!("rme-app-crash-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let marker = dir.join(".saving.txt");
        let backup = dir.join("map.otbm~");
        std::fs::write(&backup, b"recovered").expect("backup");
        std::fs::write(&marker, format!("{}\n\n\n\n", backup.display())).expect("marker");

        let mut app = RmeApp::default();
        app.check_crash_recovery_at(&marker);
        assert!(app.crash_recovery.is_some());
        assert!(!marker.exists(), "marker consumed at startup");
        // The prompt renders headlessly and stays until answered.
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.crash_recovery_window(ctx);
        });
        assert!(app.crash_recovery.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_startup_welcome_file_and_new_map_gating() {
        // Welcome on, no file: dialog up, no map created yet.
        let mut app = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_integer(ConfigKey::WelcomeDialog, 1);
                settings
            },
            ..RmeApp::default()
        };
        app.prepare_startup(None);
        assert!(app.show_welcome);
        assert!(app.map.is_none());

        // Welcome off, no file: `OnEventLoopEnter` creates a
        // new empty map with cleared changes.
        let mut app = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_integer(ConfigKey::WelcomeDialog, 0);
                settings
            },
            ..RmeApp::default()
        };
        app.prepare_startup(None);
        assert!(!app.show_welcome);
        assert!(app.map.is_some());
        assert_eq!(app.tab_title, "Untitled-1.otbm");
        assert!(!app.current_tab_changed());
        assert_eq!(app.status, "Created new map");

        // A command-line file suppresses the welcome dialog
        // even when it fails to load, and no new map follows.
        let mut app = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_integer(ConfigKey::WelcomeDialog, 1);
                settings
            },
            ..RmeApp::default()
        };
        app.prepare_startup(Some(PathBuf::from("/maps/does-not-exist.otbm")));
        assert!(!app.show_welcome);
        assert!(app.map.is_none());
    }

    #[test]
    fn crash_prompt_defers_startup_action_until_answered() {
        let dir = std::env::temp_dir().join(format!("rme-app-crash-defer-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let marker = dir.join(".saving.txt");
        let backup = dir.join("map.otbm~");
        std::fs::write(&backup, b"recovered").expect("backup");
        std::fs::write(&marker, format!("{}\n\n\n\n", backup.display())).expect("marker");

        // No: the deferred new map runs.
        let mut app = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_integer(ConfigKey::WelcomeDialog, 0);
                settings
            },
            ..RmeApp::default()
        };
        app.check_crash_recovery_at(&marker);
        app.prepare_startup(None);
        assert!(app.map.is_none(), "startup waits behind the prompt");
        assert_eq!(app.pending_startup, Some(StartupAction::NewMap));
        app.crash_recovery = None;
        let action = app.pending_startup.take().expect("deferred action");
        app.run_startup_action(action);
        assert!(app.map.is_some());

        // Yes discards the deferred action (early `OnInit`
        // return): only the recovered map would load.
        let mut app = RmeApp {
            pending_startup: Some(StartupAction::NewMap),
            crash_recovery: Some(rme_editor::application::CrashRecovery {
                backup_otbm: backup.display().to_string(),
                ..Default::default()
            }),
            ..RmeApp::default()
        };
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.crash_recovery_window(ctx);
        });
        assert_eq!(app.pending_startup, Some(StartupAction::NewMap));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn goto_website_on_boot_fires_once() {
        let mut app = RmeApp {
            settings: {
                let mut settings = Settings::new();
                settings.set_integer(ConfigKey::GotoWebsiteOnBoot, 1);
                settings.set_integer(ConfigKey::UseUpdater, 0);
                settings
            },
            ..RmeApp::default()
        };
        app.start_startup_services();
        assert_eq!(
            app.pending_url.as_deref(),
            Some("http://www.remeresmapeditor.com/")
        );
        assert_eq!(app.settings.get_integer(ConfigKey::GotoWebsiteOnBoot), 0);
    }
}
