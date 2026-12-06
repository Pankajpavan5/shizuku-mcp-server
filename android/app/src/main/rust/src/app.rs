//! App state + egui rendering. No platform types here; lib.rs feeds events.

use crate::protocol::*;
use crate::relay::{ConnStatus, RelayCmd, RelayEvent};
use crate::settings::Settings;
use crate::shizuku::{self, ShizukuState};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Settings,
}

pub struct RelayApp {
    pub settings_dir: PathBuf,
    pub settings: Settings,
    pub screen: Screen,

    pub conn: ConnStatus,
    pub shizuku: ShizukuState,
    pub devices: Vec<OnlineDevice>,
    pub devices_truncated: bool,
    pub notices: Vec<String>,

    pub connect_enabled: Arc<AtomicBool>,
    pub stop_flag: Arc<AtomicBool>,
    pub cmd_tx: Option<mpsc::Sender<RelayCmd>>,
    pub ev_rx: Option<mpsc::Receiver<RelayEvent>>,

    pub update_check: UpdateCheck,
    pub update_rx: Option<mpsc::Receiver<UpdateCheck>>,

    theme_applied: bool,
}

#[derive(Debug, Clone, Default)]
pub enum UpdateCheck {
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Available(String),
    Failed(String),
}

impl RelayApp {
    pub fn new(settings_dir: PathBuf) -> Self {
        let mut settings = Settings::load(&settings_dir);
        // The relay thread only starts on an explicit Connect. After a process
        // restart nothing is connected, so persisted "on" would lie in the UI.
        if settings.connect_enabled {
            settings.connect_enabled = false;
            let _ = settings.save(&settings_dir);
        }
        let connect_enabled = Arc::new(AtomicBool::new(settings.connect_enabled));
        RelayApp {
            settings_dir,
            settings,
            screen: Screen::Home,
            conn: ConnStatus::Offline,
            shizuku: ShizukuState::Unknown,
            devices: Vec::new(),
            devices_truncated: false,
            notices: Vec::new(),
            connect_enabled,
            stop_flag: Arc::new(AtomicBool::new(false)),
            cmd_tx: None,
            ev_rx: None,
            update_check: UpdateCheck::Idle,
            update_rx: None,
            theme_applied: false,
        }
    }

    pub fn refresh_shizuku(&mut self) {
        self.shizuku = shizuku::state();
        log::info!("shizuku_state={}", self.shizuku.label());
    }

    pub fn drain_events(&mut self) {
        // Collect first to avoid borrowing self while mutating.
        let mut pending = Vec::new();
        if let Some(rx) = &self.ev_rx {
            while let Ok(e) = rx.try_recv() {
                pending.push(e);
            }
        }
        let mut idle = false;
        for e in pending {
            match e {
                RelayEvent::Status(s) => self.conn = s,
                RelayEvent::Devices(list, truncated) => {
                    self.devices = list;
                    self.devices_truncated = truncated;
                }
                RelayEvent::Shizuku(s) => self.shizuku = s,
                RelayEvent::Notice(msg) => {
                    if msg.starts_with("idle 30m") {
                        idle = true;
                    }
                    self.push_notice(msg);
                }
                RelayEvent::Error(msg) => {
                    // Fatal link error: stop reconnect, stop the service, and
                    // tell the user why.
                    self.push_notice(msg);
                    self.conn = ConnStatus::Offline;
                    self.settings.connect_enabled = false;
                    self.connect_enabled.store(false, Ordering::SeqCst);
                    let _ = self.save_settings();
                    self.cmd_tx = None;
                    self.ev_rx = None;
                    crate::platform::stop_foreground_service();
                }
            }
        }
        if idle {
            self.on_idle_disconnect();
        }
        self.drain_update();
    }

    fn push_notice(&mut self, msg: String) {
        self.notices.push(msg);
        if self.notices.len() > 50 {
            self.notices.remove(0);
        }
    }

    pub fn is_connecting(&self) -> bool {
        self.conn == ConnStatus::Connecting
    }

    // --- actions (all decisions here, in Rust) ---

    pub fn save_settings(&mut self) -> Result<(), String> {
        self.settings.save(&self.settings_dir).map_err(|e| e.to_string())
    }

    pub fn set_connect(&mut self, enabled: bool) {
        self.settings.connect_enabled = enabled;
        self.connect_enabled.store(enabled, Ordering::SeqCst);
        let _ = self.save_settings();
    }

    /// Request Shizuku permission (thin passthrough).
    pub fn request_shizuku_permission(&mut self) {
        shizuku::request_permission();
        self.refresh_shizuku();
    }

    // --- rendering ---

    pub fn ui(&mut self, ctx: &egui::Context) {
        if !self.theme_applied {
            crate::theme::apply(ctx);
            self.theme_applied = true;
        }
        match self.screen {
            Screen::Home => self.home_ui(ctx),
            Screen::Settings => self.settings_ui(ctx),
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context, title: &str) {
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match self.screen {
                    Screen::Home => {
                        if ui.button("Settings").clicked() {
                            self.screen = Screen::Settings;
                            self.refresh_shizuku();
                        }
                    }
                    Screen::Settings => {
                        if ui.button("Home").clicked() {
                            self.screen = Screen::Home;
                        }
                    }
                });
            });
        });
    }

    fn home_ui(&mut self, ctx: &egui::Context) {
        self.top_bar(ctx, "Shizuku Relay");

        // Connection status at TOP.
        egui::TopBottomPanel::top("status").show(ctx, |ui| {
            ui.add_space(6.0);
            let (label, color) = match self.conn {
                ConnStatus::Connected => ("connected", egui::Color32::from_rgb(0x47, 0xC9, 0x7A)),
                ConnStatus::Connecting => ("connecting", egui::Color32::from_rgb(0xE3, 0xA1, 0x3A)),
                ConnStatus::Offline => ("offline", egui::Color32::from_rgb(0x7E, 0x8C, 0x9A)),
            };
            ui.horizontal(|ui| {
                ui.colored_label(color, "●");
                ui.heading(format!("Connection: {label}"));
            });
            // Shizuku state.
            let (sl, sc) = match self.shizuku {
                ShizukuState::Granted => ("Shizuku: granted", egui::Color32::from_rgb(0x47, 0xC9, 0x7A)),
                ShizukuState::Denied => ("Shizuku: denied", egui::Color32::from_rgb(0xE3, 0xA1, 0x3A)),
                ShizukuState::Unavailable => ("Shizuku: unavailable", egui::Color32::from_rgb(0xF0, 0x5B, 0x5B)),
                ShizukuState::Unknown => ("Shizuku: unknown", egui::Color32::from_rgb(0x7E, 0x8C, 0x9A)),
            };
            ui.colored_label(sc, sl);

            // Primary action Connect/Disconnect.
            ui.add_space(4.0);
            let enabled = self.connect_enabled.load(Ordering::SeqCst);
            if enabled {
                if ui.button("Disconnect").clicked() {
                    self.request_disconnect();
                }
            } else if ui.button("Connect").clicked() {
                self.request_connect();
            }
            ui.add_space(6.0);
        });

        // Connected device list at BOTTOM from ping snapshot.
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Connected devices");
            ui.separator();
            if self.devices.is_empty() {
                ui.weak("No devices in snapshot.");
            } else {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for d in &self.devices {
                        ui.group(|ui| {
                            ui.label(format!("{}", d.name));
                            ui.weak(d.device_id.clone());
                        });
                    }
                });
                if self.devices_truncated {
                    ui.weak("List truncated.");
                }
            }

            if !self.notices.is_empty() {
                ui.separator();
                ui.weak("Recent events:");
                egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                    for n in self.notices.iter().rev().take(10) {
                        ui.weak(n);
                    }
                });
            }
        });
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        self.top_bar(ctx, "Settings");

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(4.0);

                ui.label("WebSocket URL");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.ws_url)
                        .hint_text("wss://host/relay")
                        .desired_width(f32::INFINITY),
                );
                ui.weak("Public relay endpoint; /relay appended if missing. No cleartext (ws:// only for localhost testing is not enabled).");

                ui.add_space(8.0);

                // Authorization key: masked password field. Never logged.
                ui.label("Authorization key");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.auth_key)
                        .password(true)
                        .hint_text("Bearer key")
                        .desired_width(f32::INFINITY),
                );
                ui.weak("Sent as Authorization: Bearer. Stored app-private (0600). Never logged.");

                ui.add_space(8.0);

                ui.label("Device name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.device_name)
                        .hint_text("my phone")
                        .desired_width(f32::INFINITY),
                );

                ui.add_space(12.0);

                // Save, then Connect BELOW Save.
                let save = ui.add(egui::Button::new("Save").min_size(egui::vec2(ui.available_width(), 36.0)));
                if save.clicked() {
                    match self.save_settings() {
                        Ok(()) => self.push_notice("settings saved".into()),
                        Err(e) => self.push_notice(format!("save failed: {e}")),
                    }
                }

                ui.add_space(6.0);

                let enabled = self.connect_enabled.load(Ordering::SeqCst);
                let connect_label = if enabled { "Disconnect" } else { "Connect" };
                let connect = ui.add(egui::Button::new(connect_label).min_size(egui::vec2(ui.available_width(), 36.0)));
                if connect.clicked() {
                    // Persist current edits first.
                    let _ = self.save_settings();
                    if enabled {
                        self.request_disconnect();
                    } else {
                        self.request_connect();
                    }
                }

                ui.add_space(12.0);
                ui.separator();

                // Shizuku.
                ui.heading("Shizuku");
                let sl = match self.shizuku {
                    ShizukuState::Granted => "granted",
                    ShizukuState::Denied => "denied",
                    ShizukuState::Unavailable => "unavailable",
                    ShizukuState::Unknown => "unknown",
                };
                ui.label(format!("Shizuku state: {sl}"));
                if ui.button("Request / Grant Shizuku Permission").clicked() {
                    self.request_shizuku_permission();
                }

                ui.add_space(12.0);
                ui.separator();

                // Auto-disconnect.
                ui.heading("Auto-disconnect");
                ui.label("Auto-disconnect after 30 minutes with no run/screenshot command. Only run/screenshot reset the timer.");
                ui.label(format!("Currently: {}", if self.settings.connect_enabled { "enabled" } else { "disabled" }));

                ui.add_space(12.0);
                ui.separator();

                // Update check.
                ui.heading("Update check");
                ui.label(format!("Shizuku Relay v{}", APP_VERSION));
                if ui.button("Check for updates").clicked() {
                    self.start_update_check();
                }
                match &self.update_check {
                    UpdateCheck::Idle => {}
                    UpdateCheck::Checking => {
                        ui.weak("Checking GitHub releases…");
                    }
                    UpdateCheck::UpToDate(v) => {
                        ui.weak(format!("Up to date (latest {v})."));
                    }
                    UpdateCheck::Available(v) => {
                        ui.colored_label(egui::Color32::from_rgb(0x47, 0xC9, 0x7A), format!("Update available: {v}"));
                    }
                    UpdateCheck::Failed(e) => {
                        ui.weak(format!("Update check failed: {e}"));
                    }
                }
                ui.weak("Public repo: Pankajpavan5/shizuku-mcp-server");
            });
        });
    }

    /// Connect. Validates inputs, persists, starts foreground service, spawns
    /// relay. All decisions here (Rust). Reconnect only while connect_enabled.
    pub fn request_connect(&mut self) {
        let url = match crate::settings::relay_url(&self.settings.ws_url) {
            Some(u) => u,
            None => {
                self.push_notice("invalid WebSocket URL (need wss://, or ws:// on localhost)".into());
                return;
            }
        };
        if self.settings.auth_key.trim().is_empty() {
            self.push_notice("Authorization key is empty".into());
            return;
        }
        // Ensure app-private 0600 persistence + remember Connect.
        self.set_connect(true);

        // Device identity (stable ANDROID_ID; default name = model).
        let device_id = {
            let id = crate::platform::android_id();
            if id.is_empty() { "android-unknown".to_string() } else { id }
        };
        let device_name = {
            let n = self.settings.device_name.trim();
            if n.is_empty() { crate::platform::device_model() } else { n.to_string() }
        };
        let auth_key = self.settings.auth_key.clone();

        // Reset stop + start fresh relay (no auto-restart of an old one).
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(RelayCmd::Disconnect);
        }
        self.stop_flag.store(false, Ordering::SeqCst);
        self.stop_flag = Arc::new(AtomicBool::new(false));

        crate::platform::start_foreground_service();

        let (tx, rx) = crate::relay::spawn(
            crate::relay::RelayConfig { url, auth_key, device_name, device_id },
            self.connect_enabled.clone(),
            self.stop_flag.clone(),
        );
        self.cmd_tx = Some(tx);
        self.ev_rx = Some(rx);
        self.conn = ConnStatus::Connecting;
    }

    /// Disconnect. Persists Connect=off. Sends disconnect frame. Stops service.
    pub fn request_disconnect(&mut self) {
        self.set_connect(false);
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(RelayCmd::Disconnect);
        }
        self.cmd_tx = None;
        self.ev_rx = None;
        crate::platform::stop_foreground_service();
        self.conn = ConnStatus::Offline;
        self.devices.clear();
    }

    /// GitHub releases API update check (public repo). Never logs token.
    pub fn start_update_check(&mut self) {
        self.update_check = UpdateCheck::Checking;
        let (tx, rx) = mpsc::channel::<UpdateCheck>();
        self.update_rx = Some(rx);
        std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || {
                let res = crate::update::check_latest();
                let _ = tx.send(res);
            })
            .ok();
    }

    /// Called by relay when idle-30m fires: clear Connect + stop service.
    pub fn on_idle_disconnect(&mut self) {
        self.set_connect(false);
        self.stop_flag.store(true, Ordering::SeqCst);
        crate::platform::stop_foreground_service();
        self.conn = ConnStatus::Offline;
    }

    fn drain_update(&mut self) {
        let got = match &self.update_rx {
            Some(rx) => rx.try_recv().ok(),
            None => None,
        };
        if let Some(u) = got {
            self.update_check = u;
            self.update_rx = None;
        }
    }
}

// re-export for lib.rs
pub use crate::protocol::APP_VERSION;
