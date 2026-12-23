//! In-app docked Chromium/Electron-style Inspect Element & DevTools for RustCord Mac.
//!
//! Toggle with **Cmd+Option+I** on macOS (or **Ctrl+Shift+I** / **F12** elsewhere).
//! Opens **inside the exact same RustCord Mac window** as a resizable right-side
//! docked pane (powered by a child `wry::WebView` aligned pixel-perfectly to an
//! `egui::SidePanel::right`), shrinking the real live RustCord Mac interface to
//! the left — zero separate window, zero second Dock icon, zero fake HTML clone.
//!
//! Transcribes RustCord Mac's native Rust UI & messages into live, editable
//! Discord-structured HTML/CSS/JS:
//! - Inspect Element picker (`Cmd+Option+C`) snaps directly to individual real
//!   messages and layout regions in the native Rust UI.
//! - Double-click any message text, username, or timestamp (or click **Edit as HTML**)
//!   in the Elements DOM tree to edit the live Rust message on the very next frame.
//! - Click any CSS color swatch or hex value in the Styles pane to restyle the
//!   native Rust theme live.
//! - Run live JS commands in the Console (`RustCord.editMessage`, `RustCord.editAuthor`,
//!   `RustCord.deleteMessage`, `RustCord.setStyle`, `RustCord.reloadTheme`, `RustCord.send`).

use crate::app::RustCord;
use discord::model::{Id, Message};
use eframe::egui::{self, Color32, FontId, Key, Pos2, Rect, Rounding, Stroke, Vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::raw_window_handle::HasWindowHandle;
use wry::{WebContext, WebView, WebViewBuilder};

#[derive(Clone, Debug)]
pub struct InspectedElement {
    pub node_id: String,
    pub label: String,
    pub rect: Rect,
}

enum IpcCmd {
    Ready,
    Toggle,
    Close,
    TogglePick,
    ReloadTheme,
    Send(String),
    Copy(String),
    EditMessage {
        id: u64,
        content: Option<String>,
        author: Option<String>,
        timestamp: Option<String>,
    },
    DeleteMessage(u64),
    SetThemeColor {
        var: String,
        hex: String,
    },
}

struct DockedView {
    view: WebView,
    _context: Box<WebContext>,
    events: Receiver<IpcCmd>,
    visible: bool,
    bounds: Option<[i32; 4]>,
}

#[derive(Default)]
pub struct DevTools {
    pub open: bool,
    pub picking: bool,
    pub hovered: Option<InspectedElement>,
    pub selected: Option<InspectedElement>,
    /// Per-frame rendered bounding rects of visible message rows (filled only while picking).
    msg_rects: RefCell<Vec<(Id, Rect)>>,
    /// Local visual author overrides made via Inspect Element (per message ID).
    author_overrides: HashMap<Id, String>,
    /// Original untouched snapshots of locally edited/deleted messages, keyed by (channel_id, msg_id).
    /// Automatically restored when switching to another channel/DM/server/tab (matching real Discord).
    message_backups: HashMap<(Id, Id), Message>,
    /// Whether live CSS edits modified `app.theme` on the current tab.
    theme_edited: bool,
    /// Last active navigation tab: (guild_id, channel_id, friends_open).
    last_tab: Option<(Option<Id>, Option<Id>, bool)>,
    docked: Option<DockedView>,
    last_push: Option<Instant>,
    last_json: String,
    log_tail: Vec<String>,
    last_log_read: Option<Instant>,
}

impl DevTools {
    pub fn record_message_rect(&self, id: Id, rect: Rect) {
        self.msg_rects.borrow_mut().push((id, rect));
    }

    pub fn author_override(&self, id: Id) -> Option<String> {
        self.author_overrides.get(&id).cloned()
    }

    fn check_shortcuts(&self, ctx: &egui::Context) -> (bool, bool, bool) {
        ctx.input(|i| {
            let mac_toggle = cfg!(target_os = "macos")
                && i.modifiers.command
                && i.modifiers.alt
                && i.key_pressed(Key::I);
            let other_toggle = !cfg!(target_os = "macos")
                && i.modifiers.ctrl
                && i.modifiers.shift
                && i.key_pressed(Key::I);
            let f12 = i.key_pressed(Key::F12);

            let mac_pick = cfg!(target_os = "macos")
                && i.modifiers.command
                && i.modifiers.alt
                && i.key_pressed(Key::C);
            let other_pick = !cfg!(target_os = "macos")
                && i.modifiers.ctrl
                && i.modifiers.shift
                && i.key_pressed(Key::C);
            let esc = i.key_pressed(Key::Escape);
            (mac_toggle || other_toggle || f12, mac_pick || other_pick, esc)
        })
    }

    fn ensure_view(&mut self, parent: &impl HasWindowHandle, bounds: [i32; 4], ctx: &egui::Context) {
        if self.docked.is_some() {
            return;
        }
        let (tx, rx) = sync_channel::<IpcCmd>(64);
        let wake = ctx.clone();
        let data_dir = crate::paths::cache_dir().map(|d| d.join("devtools-webview"));
        let mut context = Box::new(WebContext::new(data_dir));
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_html(DEVTOOLS_HTML)
            .with_visible(true)
            .with_background_color((32, 33, 36, 255))
            .with_devtools(true)
            .with_ipc_handler(move |req| {
                let body = req.body();
                let cmd = serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| {
                    match v.get("cmd").and_then(|c| c.as_str())? {
                        "ready" => Some(IpcCmd::Ready),
                        "toggle" => Some(IpcCmd::Toggle),
                        "close" => Some(IpcCmd::Close),
                        "pick" => Some(IpcCmd::TogglePick),
                        "reload_theme" => Some(IpcCmd::ReloadTheme),
                        "send" => v
                            .get("text")
                            .and_then(|t| t.as_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| IpcCmd::Send(s.to_string())),
                        "copy" => v
                            .get("text")
                            .and_then(|t| t.as_str())
                            .map(|s| IpcCmd::Copy(s.to_string())),
                        "edit_message" => {
                            let id = v
                                .get("id")
                                .and_then(|x| x.as_str())
                                .and_then(|s| s.parse::<u64>().ok())?;
                            Some(IpcCmd::EditMessage {
                                id,
                                content: v.get("content").and_then(|x| x.as_str()).map(str::to_string),
                                author: v.get("author").and_then(|x| x.as_str()).map(str::to_string),
                                timestamp: v.get("timestamp").and_then(|x| x.as_str()).map(str::to_string),
                            })
                        }
                        "delete_message" => {
                            let id = v
                                .get("id")
                                .and_then(|x| x.as_str())
                                .and_then(|s| s.parse::<u64>().ok())?;
                            Some(IpcCmd::DeleteMessage(id))
                        }
                        "set_theme_color" => {
                            let var = v.get("var").and_then(|x| x.as_str())?.to_string();
                            let hex = v.get("hex").and_then(|x| x.as_str())?.to_string();
                            Some(IpcCmd::SetThemeColor { var, hex })
                        }
                        _ => None,
                    }
                });
                if let Some(c) = cmd {
                    let _ = tx.try_send(c);
                    wake.request_repaint();
                }
            })
            .with_bounds(wry::Rect {
                position: PhysicalPosition::new(bounds[0], bounds[1]).into(),
                size: PhysicalSize::new(bounds[2].max(1) as u32, bounds[3].max(1) as u32).into(),
            });

        match builder.build_as_child(parent) {
            Ok(view) => {
                self.docked = Some(DockedView {
                    view,
                    _context: context,
                    events: rx,
                    visible: true,
                    bounds: Some(bounds),
                });
            }
            Err(e) => {
                log::warn!("devtools: could not create in-app docked webview: {e}");
            }
        }
    }

    fn hide_view(&mut self) {
        if let Some(d) = self.docked.as_mut() {
            if d.visible {
                d.visible = false;
                let _ = d.view.set_visible(false);
            }
        }
    }

    fn place_view(&mut self, rect: Rect, ppp: f32) {
        let bounds = [
            (rect.min.x * ppp).round() as i32,
            (rect.min.y * ppp).round() as i32,
            (rect.width() * ppp).round().max(1.0) as i32,
            (rect.height() * ppp).round().max(1.0) as i32,
        ];
        if let Some(d) = self.docked.as_mut() {
            if d.bounds != Some(bounds) {
                let _ = d.view.set_bounds(wry::Rect {
                    position: PhysicalPosition::new(bounds[0], bounds[1]).into(),
                    size: PhysicalSize::new(bounds[2] as u32, bounds[3] as u32).into(),
                });
                d.bounds = Some(bounds);
            }
            if !d.visible {
                d.visible = true;
                let _ = d.view.set_visible(true);
            }
        }
    }

    fn refresh_log(&mut self) {
        if self
            .last_log_read
            .is_some_and(|t| t.elapsed() < Duration::from_millis(800))
        {
            return;
        }
        self.last_log_read = Some(Instant::now());
        if let Some(path) = crate::paths::config_dir().map(|d| d.join("rustcord.log")) {
            if let Ok(text) = std::fs::read_to_string(path) {
                let lines: Vec<String> = text.lines().rev().take(120).map(str::to_string).collect();
                self.log_tail = lines.into_iter().rev().collect();
            }
        }
    }
}

fn parse_hex_color(s: &str) -> Option<Color32> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

/// Restore all local Inspect Element message & theme edits back to their originals.
fn restore_originals(app: &mut RustCord, ctx: &egui::Context) {
    let backups = std::mem::take(&mut app.devtools.message_backups);
    let had_backups = !backups.is_empty();
    let had_authors = !app.devtools.author_overrides.is_empty();
    app.devtools.author_overrides.clear();
    let had_theme = std::mem::take(&mut app.devtools.theme_edited);

    for ((ch_id, msg_id), original) in backups {
        if let Some(cm) = app.store.messages.get_mut(&ch_id) {
            if let Some(existing) = cm.list.iter_mut().find(|m| m.id == msg_id) {
                *existing = original;
            } else {
                // Deleted locally: re-insert in snowflake ID order.
                let pos = cm.list.partition_point(|m| m.id.0 < msg_id.0);
                cm.list.insert(pos, original);
            }
        }
    }
    if had_theme {
        app.restore_theme();
    }
    if had_backups || had_authors || had_theme {
        app.devtools.last_push = None;
        app.devtools.last_json.clear();
        ctx.request_repaint();
    }
}

/// Reserve the docked right-hand DevTools column **before** `main_ui` renders so
/// RustCord Mac shrinks smoothly to the left (exact Electron Discord `Cmd+Option+I` layout).
pub fn show_dock(app: &mut RustCord, ctx: &egui::Context, frame: &eframe::Frame, hidden: bool) {
    // Clear per-frame message hitboxes before `main_ui` renders them.
    app.devtools.msg_rects.borrow_mut().clear();

    // Auto-restore original messages & theme whenever the user navigates to another tab/channel/DM/server.
    let current_tab = (app.current_guild, app.current_channel, app.friends_open);
    if app.devtools.last_tab.is_some_and(|prev| prev != current_tab) {
        restore_originals(app, ctx);
    }
    app.devtools.last_tab = Some(current_tab);

    let (toggle, pick, esc) = app.devtools.check_shortcuts(ctx);
    if toggle {
        app.devtools.open = !app.devtools.open;
        if !app.devtools.open {
            app.devtools.picking = false;
        }
        ctx.request_repaint();
    }
    if pick {
        app.devtools.open = true;
        app.devtools.picking = !app.devtools.picking;
        ctx.request_repaint();
    }
    if app.devtools.picking && esc {
        app.devtools.picking = false;
        ctx.request_repaint();
    }

    // Drain IPC messages sent from the docked DevTools WebView.
    let cmds: Vec<IpcCmd> = app
        .devtools
        .docked
        .as_mut()
        .map(|d| d.events.try_iter().collect())
        .unwrap_or_default();
    let mut dirty = false;
    for cmd in cmds {
        match cmd {
            IpcCmd::Ready => {
                dirty = true;
            }
            IpcCmd::Toggle => {
                app.devtools.open = !app.devtools.open;
                if !app.devtools.open {
                    app.devtools.picking = false;
                }
            }
            IpcCmd::Close => {
                app.devtools.open = false;
                app.devtools.picking = false;
            }
            IpcCmd::TogglePick => {
                app.devtools.picking = !app.devtools.picking;
                dirty = true;
            }
            IpcCmd::ReloadTheme => {
                app.restore_theme();
                dirty = true;
            }
            IpcCmd::Send(text) => {
                if let Some(ch) = app.current_channel {
                    app.send_message(ch, text);
                }
            }
            IpcCmd::Copy(text) => {
                ctx.copy_text(text);
            }
            IpcCmd::EditMessage {
                id,
                content,
                author,
                timestamp,
            } => {
                let target_id = Id(id);
                if let Some(ch) = app.current_channel {
                    if let Some(cm) = app.store.messages.get_mut(&ch) {
                        if let Some(msg) = cm.list.iter_mut().find(|m| m.id == target_id) {
                            app.devtools
                                .message_backups
                                .entry((ch, target_id))
                                .or_insert_with(|| msg.clone());
                            if let Some(c) = content {
                                msg.content = c;
                            }
                            if let Some(a) = author {
                                msg.author.global_name = Some(a.clone());
                                app.devtools.author_overrides.insert(target_id, a);
                            }
                            if let Some(ts) = timestamp {
                                msg.timestamp = ts;
                            }
                            dirty = true;
                            ctx.request_repaint();
                        }
                    }
                }
            }
            IpcCmd::DeleteMessage(id) => {
                let target_id = Id(id);
                if let Some(ch) = app.current_channel {
                    if let Some(cm) = app.store.messages.get_mut(&ch) {
                        if let Some(pos) = cm.list.iter().position(|m| m.id == target_id) {
                            let removed = cm.list.remove(pos);
                            app.devtools
                                .message_backups
                                .entry((ch, target_id))
                                .or_insert(removed);
                            app.devtools.author_overrides.remove(&target_id);
                            dirty = true;
                            ctx.request_repaint();
                        }
                    }
                }
            }
            IpcCmd::SetThemeColor { var, hex } => {
                if let Some(color) = parse_hex_color(&hex) {
                    match var.as_str() {
                        "--bg-primary" => {
                            app.theme.bg_primary = color;
                            app.theme.bg_message = color;
                        }
                        "--bg-secondary" => app.theme.bg_secondary = color,
                        "--bg-tertiary" => app.theme.bg_tertiary = color,
                        "--bg-floating" => app.theme.bg_floating = color,
                        "--text-normal" => app.theme.text_normal = color,
                        "--text-muted" => app.theme.text_muted = color,
                        "--header-primary" => app.theme.header_primary = color,
                        "--accent" => app.theme.accent = color,
                        _ => {}
                    }
                    app.devtools.theme_edited = true;
                    dirty = true;
                    ctx.request_repaint();
                }
            }
        }
    }
    if dirty {
        app.devtools.last_push = None;
        app.devtools.last_json.clear();
    }

    // Hide the child WebView whenever closed, minimized, or covered by full-window modals.
    if !app.devtools.open || hidden || app.settings_open {
        app.devtools.hide_view();
        return;
    }

    let mut panel_rect = None;
    let panel_bg = Color32::from_rgb(32, 33, 36);
    let border = Color32::from_rgb(60, 64, 67);

    egui::SidePanel::right("rustcord_mac_devtools_dock")
        .resizable(true)
        .default_width(430.0)
        .min_width(320.0)
        .max_width((ctx.screen_rect().width() * 0.6).max(360.0))
        .frame(
            egui::Frame::none()
                .fill(panel_bg)
                .stroke(Stroke::new(1.0_f32, border)),
        )
        .show(ctx, |ui| {
            // Leave 3px on the left edge so the egui splitter handle stays grabbable.
            let full = ui.max_rect();
            panel_rect = Some(Rect::from_min_max(
                Pos2::new(full.min.x + 3.0, full.min.y),
                full.max,
            ));
        });

    if let Some(rect) = panel_rect {
        let ppp = ctx.pixels_per_point();
        let initial_bounds = [
            (rect.min.x * ppp).round() as i32,
            (rect.min.y * ppp).round() as i32,
            (rect.width() * ppp).round().max(1.0) as i32,
            (rect.height() * ppp).round().max(1.0) as i32,
        ];
        app.devtools.ensure_view(frame, initial_bounds, ctx);
        app.devtools.place_view(rect, ppp);

        // Push live RustCord Mac state into the docked DevTools JS (throttled ~4 Hz).
        let due = app
            .devtools
            .last_push
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if due {
            app.devtools.last_push = Some(Instant::now());
            app.devtools.refresh_log();
            let json = build_state_json(app, ctx);
            if json != app.devtools.last_json {
                app.devtools.last_json = json.clone();
                if let Some(d) = app.devtools.docked.as_ref() {
                    let script = format!("window.__updateRustCord && window.__updateRustCord({json});");
                    let _ = d.view.evaluate_script(&script);
                }
            }
        }
    }
}

/// Draw Chromium's blue content highlight overlay directly over the REAL RustCord Mac UI
/// on the left when Inspect Element Picker mode (`Cmd+Option+C` or cursor button) is active.
/// Snaps tightly to individual rendered message rows!
pub fn show_overlay(app: &mut RustCord, ctx: &egui::Context) {
    if !app.devtools.open || !app.devtools.picking {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let screen = ctx.screen_rect();
    let dock_x = app
        .devtools
        .docked
        .as_ref()
        .and_then(|d| d.bounds)
        .map(|b| b[0] as f32 / ctx.pixels_per_point())
        .unwrap_or(screen.max.x);
    if pos.x >= dock_x - 2.0 {
        return;
    }

    // First check exact per-message hitboxes recorded during `message_row`!
    let msg_hit = app
        .devtools
        .msg_rects
        .borrow()
        .iter()
        .find(|(_, r)| r.contains(pos))
        .copied();

    let info = if let Some((mid, mrect)) = msg_hit {
        InspectedElement {
            node_id: format!("m-{mid}"),
            label: format!("li#chat-messages-{mid}.messageListItem"),
            rect: mrect,
        }
    } else {
        inspect_real_ui(pos, screen, dock_x)
    };

    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Debug,
        egui::Id::new("rustcord_devtools_picker_overlay"),
    ));
    painter.rect(
        info.rect,
        Rounding::ZERO,
        Color32::from_rgba_unmultiplied(111, 168, 220, 72),
        Stroke::new(1.0_f32, Color32::from_rgb(111, 168, 220)),
    );
    let tag = format!(
        "{}  {:.0} × {:.0}",
        info.label,
        info.rect.width(),
        info.rect.height()
    );
    let galley = painter.layout_no_wrap(tag, FontId::monospace(11.5), Color32::from_rgb(232, 234, 237));
    let pad = Vec2::new(8.0, 4.0);
    let box_size = galley.size() + pad * 2.0;
    let tx = info.rect.min.x.clamp(8.0, (dock_x - box_size.x - 8.0).max(8.0));
    let ty = if info.rect.min.y > box_size.y + 8.0 {
        info.rect.min.y - box_size.y - 4.0
    } else {
        info.rect.min.y + 6.0
    };
    let tag_rect = Rect::from_min_size(Pos2::new(tx, ty), box_size);
    painter.rect_filled(tag_rect, Rounding::same(3.0), Color32::from_rgb(32, 33, 36));
    painter.rect_stroke(
        tag_rect,
        Rounding::same(3.0),
        Stroke::new(1.0_f32, Color32::from_rgb(60, 64, 67)),
    );
    painter.galley(tag_rect.min + pad, galley, Color32::from_rgb(232, 234, 237));

    app.devtools.hovered = Some(info.clone());
    if ctx.input(|i| i.pointer.primary_clicked()) {
        app.devtools.selected = Some(info);
        app.devtools.picking = false;
        app.devtools.last_push = None;
        app.devtools.last_json.clear();
        ctx.request_repaint();
    }
}

fn inspect_real_ui(pos: Pos2, screen: Rect, dock_x: f32) -> InspectedElement {
    let right = dock_x.min(screen.max.x);
    let (node_id, label, rect) = if pos.y < 32.0 {
        (
            "titlebar",
            "header.titlebar",
            Rect::from_min_max(screen.min, Pos2::new(right, 32.0)),
        )
    } else if pos.x < 72.0 {
        (
            "guilds",
            "nav.guilds",
            Rect::from_min_max(Pos2::new(0.0, 32.0), Pos2::new(72.0, screen.max.y)),
        )
    } else if pos.x < 312.0 {
        if pos.y > screen.max.y - 54.0 {
            (
                "user-panel",
                "section.user-panel",
                Rect::from_min_max(Pos2::new(72.0, screen.max.y - 54.0), Pos2::new(312.0, screen.max.y)),
            )
        } else {
            (
                "channels",
                "aside.channels",
                Rect::from_min_max(Pos2::new(72.0, 32.0), Pos2::new(312.0, screen.max.y - 54.0)),
            )
        }
    } else if pos.y < 80.0 {
        (
            "chat-header",
            "header.chat-header",
            Rect::from_min_max(Pos2::new(312.0, 32.0), Pos2::new(right, 80.0)),
        )
    } else if pos.y > screen.max.y - 68.0 {
        (
            "composer",
            "form.message-composer",
            Rect::from_min_max(Pos2::new(312.0, screen.max.y - 68.0), Pos2::new(right, screen.max.y)),
        )
    } else {
        (
            "messages",
            "ol.messages-list",
            Rect::from_min_max(Pos2::new(312.0, 80.0), Pos2::new(right, screen.max.y - 68.0)),
        )
    };
    InspectedElement {
        node_id: node_id.to_string(),
        label: label.to_string(),
        rect,
    }
}

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn build_state_json(app: &RustCord, ctx: &egui::Context) -> String {
    let t = &app.theme;
    let screen = ctx.screen_rect();
    let active_guild = app.current_guild.and_then(|id| app.store.guilds.get(&id));
    let active_channel = app.current_channel.and_then(|id| app.store.channels.get(&id));

    let guilds: Vec<serde_json::Value> = app
        .store
        .guilds
        .values()
        .take(30)
        .map(|g| {
            serde_json::json!({
                "id": g.guild.id.to_string(),
                "name": g.guild.name,
                "channels": g.channels.len(),
                "active": app.current_guild == Some(g.guild.id),
            })
        })
        .collect();

    let channels: Vec<serde_json::Value> = active_guild
        .map(|g| {
            g.channels
                .iter()
                .take(40)
                .filter_map(|cid| app.store.channels.get(cid))
                .map(|c| {
                    serde_json::json!({
                        "id": c.id.to_string(),
                        "name": c.name.as_deref().unwrap_or("channel"),
                        "kind": c.kind,
                        "active": app.current_channel == Some(c.id),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let messages: Vec<serde_json::Value> = app
        .current_channel
        .and_then(|ch| app.store.messages.get(&ch))
        .map(|cm| {
            cm.list
                .iter()
                .rev()
                .take(40)
                .rev()
                .map(|m| {
                    let author = app
                        .devtools
                        .author_override(m.id)
                        .unwrap_or_else(|| m.display_name().to_string());
                    serde_json::json!({
                        "id": m.id.to_string(),
                        "author": author,
                        "author_id": m.author.id.to_string(),
                        "timestamp": m.timestamp,
                        "content": m.content,
                        "attachments": m.attachments.len(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mut streams = Vec::new();
    if let Some(gl) = &app.go_live {
        if let Some(h) = &gl.handle {
            let s = h.stats();
            streams.push(serde_json::json!({
                "name": "Go Live (Outbound)",
                "status": "200 Live",
                "codec": s.engine,
                "res": format!("{}x{}", s.width, s.height),
                "fps": format!("{:.1}", s.fps),
                "kbps": s.bitrate_kbps,
            }));
        }
    }
    for w in &app.watching {
        if let Some(h) = &w.handle {
            let s = h.stats();
            streams.push(serde_json::json!({
                "name": format!("Stream {}", w.streamer),
                "status": "200 Live",
                "codec": s.engine,
                "res": format!("{}x{}", s.width, s.height),
                "fps": format!("{:.1}", s.fps),
                "kbps": s.bitrate_kbps,
            }));
        }
    }

    let plugins: Vec<serde_json::Value> = app
        .rencord
        .entries()
        .iter()
        .map(|e| serde_json::json!({ "id": e.meta.id, "name": e.meta.name, "enabled": e.enabled }))
        .collect();

    let selected = app.devtools.selected.as_ref().map(|el| {
        serde_json::json!({
            "node_id": el.node_id,
            "label": el.label,
            "w": el.rect.width().round() as i32,
            "h": el.rect.height().round() as i32,
            "x": el.rect.min.x.round() as i32,
            "y": el.rect.min.y.round() as i32,
        })
    });

    serde_json::json!({
        "picking": app.devtools.picking,
        "selected": selected,
        "viewport": {
            "w": screen.width().round() as i32,
            "h": screen.height().round() as i32,
            "dpr": ctx.pixels_per_point(),
        },
        "me_id": app.store.me_id().map(|id| id.to_string()),
        "guild": active_guild.map(|g| serde_json::json!({ "id": g.guild.id.to_string(), "name": g.guild.name })),
        "channel": active_channel.map(|c| serde_json::json!({ "id": c.id.to_string(), "name": c.name.as_deref().unwrap_or("dm"), "kind": c.kind })),
        "voice_connected": app.voice.as_ref().is_some_and(|v| v.connected),
        "video_playing": app.video_player.is_some(),
        "theme_base": app.rencord.theme.base,
        "palette": {
            "--bg-primary": hex(t.bg_primary),
            "--bg-secondary": hex(t.bg_secondary),
            "--bg-tertiary": hex(t.bg_tertiary),
            "--bg-floating": hex(t.bg_floating),
            "--text-normal": hex(t.text_normal),
            "--text-muted": hex(t.text_muted),
            "--header-primary": hex(t.header_primary),
            "--accent": hex(t.accent),
        },
        "guilds": guilds,
        "channels": channels,
        "messages": messages,
        "streams": streams,
        "plugins": plugins,
        "logs": app.devtools.log_tail,
    })
    .to_string()
}

/// Exact Chromium/Electron dark DevTools interface rendered inside the right-hand
/// docked child WebView inside RustCord Mac — with live Discord DOM transcription,
/// double-click inline text/author/timestamp editing, Edit as HTML, Delete node,
/// and live CSS variable editing that immediately mutates the native Rust app.
const DEVTOOLS_HTML: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<style>
:root {
  --bg: #202124;
  --bar: #292a2d;
  --hover: #2d2f34;
  --sel: #2c3e55;
  --line: #3c4043;
  --text: #e8eaed;
  --muted: #9aa0a6;
  --accent: #8ab4f8;
  --tag: #5db0d7;
  --attr: #9bbbdc;
  --val: #f28b54;
  --str: #f28b82;
  --num: #81c995;
  --warn: #fdd663;
  --err: #f28b82;
  --mono: "SF Mono", Menlo, Monaco, ui-monospace, monospace;
  --sans: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
}
* { box-sizing: border-box; margin: 0; padding: 0; }
html, body {
  width: 100%; height: 100%;
  background: var(--bg); color: var(--text);
  font: 12px/1.4 var(--sans);
  overflow: hidden; user-select: none;
}
.root { display: flex; flex-direction: column; height: 100vh; }

/* Chromium DevTools top tab bar */
.bar {
  height: 28px; background: var(--bar);
  border-bottom: 1px solid var(--line);
  display: flex; align-items: center; padding: 0 4px; gap: 2px;
  flex-shrink: 0;
}
.icon-btn {
  width: 26px; height: 24px; border: 0; border-radius: 3px;
  background: transparent; color: var(--muted);
  display: inline-flex; align-items: center; justify-content: center;
  cursor: pointer;
}
.icon-btn:hover { background: var(--hover); color: var(--text); }
.icon-btn.active { color: var(--accent); background: rgba(138,180,248,0.14); }
.sep { width: 1px; height: 16px; background: var(--line); margin: 0 4px; }
.tabs { display: flex; height: 100%; align-items: stretch; flex: 1; overflow: hidden; }
.tab {
  border: 0; background: transparent; color: var(--muted);
  padding: 0 10px; font: 400 12px/28px var(--sans);
  cursor: pointer; position: relative; white-space: nowrap;
}
.tab:hover { color: var(--text); background: var(--hover); }
.tab.active { color: var(--accent); }
.tab.active::after {
  content: ""; position: absolute; left: 0; right: 0; bottom: 0;
  height: 2px; background: var(--accent);
}

/* Panes */
.pane { display: none; flex: 1; min-height: 0; flex-direction: column; }
.pane.active { display: flex; }

/* Elements action bar for selected message */
.el-actions {
  height: 26px; background: var(--bar); border-bottom: 1px solid var(--line);
  display: flex; align-items: center; padding: 0 8px; gap: 6px;
  flex-shrink: 0; font-size: 11px; color: var(--muted);
}
.el-actions .hint { margin-left: auto; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* Elements split: DOM tree top, Styles/Computed bottom */
.dom-tree {
  flex: 1; overflow: auto; padding: 6px 4px;
  font: 11.5px/1.65 var(--mono); user-select: text;
}
.node {
  display: block; padding: 1px 6px;
  border-radius: 2px; cursor: pointer; white-space: nowrap;
}
.node:hover { background: var(--hover); }
.node.selected { background: var(--sel); }
.arrow {
  display: inline-block; width: 13px; color: var(--muted);
  font-size: 9px; text-align: center;
}
.t-tag { color: var(--tag); }
.t-attr { color: var(--attr); }
.t-val { color: var(--val); }
.t-txt { color: var(--text); }
.t-txt.editable { border-bottom: 1px dotted rgba(138,180,248,0.45); cursor: text; }
.t-txt.editable:hover { background: rgba(138,180,248,0.16); border-radius: 2px; }
.t-dim { color: var(--muted); }

.inline-edit {
  background: #17181b; color: var(--text);
  border: 1px solid var(--accent); border-radius: 2px;
  font: 11.5px/1.4 var(--mono); padding: 0 4px; outline: none;
  min-width: 180px; width: 62%;
}

/* Edit as HTML overlay box inside Elements pane */
.html-editor-wrap {
  display: none; flex-direction: column;
  border-top: 1px solid var(--line); background: #17181b;
  padding: 6px 8px; gap: 6px; flex-shrink: 0;
}
.html-editor-wrap.open { display: flex; }
.html-editor {
  width: 100%; height: 92px; resize: vertical;
  background: #111215; color: var(--text);
  border: 1px solid var(--accent); border-radius: 3px;
  padding: 6px; font: 11.5px/1.5 var(--mono); outline: none;
}

/* Lower Styles / Computed panel */
.subpane {
  height: 224px; flex-shrink: 0;
  border-top: 1px solid var(--line);
  display: flex; flex-direction: column; background: var(--bg);
}
.subbar {
  height: 24px; background: var(--bar);
  border-bottom: 1px solid var(--line);
  display: flex; align-items: center; padding: 0 8px; gap: 12px;
}
.subtab {
  border: 0; background: transparent; color: var(--muted);
  font: 400 11.5px/24px var(--sans); cursor: pointer; position: relative;
}
.subtab.active { color: var(--accent); }
.subtab.active::after {
  content: ""; position: absolute; left: 0; right: 0; bottom: 0;
  height: 1.5px; background: var(--accent);
}
.subbody { flex: 1; overflow: auto; padding: 8px 10px; font: 11.5px/1.6 var(--mono); user-select: text; }
.css-rule { margin-bottom: 10px; border-bottom: 1px solid rgba(255,255,255,0.06); padding-bottom: 6px; }
.css-sel { color: var(--muted); }
.css-prop { padding-left: 14px; display: flex; align-items: center; gap: 6px; }
.css-k { color: var(--attr); }
.css-v { color: var(--text); }
.color-pick {
  width: 12px; height: 12px; padding: 0; border: 1px solid rgba(255,255,255,0.3);
  border-radius: 2px; background: transparent; cursor: pointer; flex-shrink: 0;
}
.color-pick::-webkit-color-swatch-wrapper { padding: 0; }
.color-pick::-webkit-color-swatch { border: 0; }
.hex-in {
  width: 68px; background: transparent; color: var(--text); border: 1px solid transparent;
  border-radius: 2px; font: 11.5px var(--mono); padding: 0 3px; outline: none;
}
.hex-in:hover { border-color: var(--line); }
.hex-in:focus { border-color: var(--accent); background: #17181b; }

/* Chromium Box Model diagram */
.box-wrap { display: flex; justify-content: center; padding: 8px 0; }
.bm-margin {
  border: 1px dashed rgba(246,178,107,0.65); background: rgba(246,178,107,0.12);
  padding: 14px 20px; position: relative; text-align: center;
}
.bm-border {
  border: 1px solid rgba(255,229,153,0.65); background: rgba(255,229,153,0.12);
  padding: 10px 16px;
}
.bm-padding {
  border: 1px dashed rgba(147,196,125,0.65); background: rgba(147,196,125,0.14);
  padding: 10px 16px;
}
.bm-content {
  border: 1px solid rgba(111,168,220,0.85); background: rgba(111,168,220,0.22);
  padding: 6px 14px; color: var(--text); font-variant-numeric: tabular-nums;
}
.bm-lbl { position: absolute; top: 2px; left: 4px; font-size: 9px; color: var(--muted); }

/* Console */
.console-bar {
  height: 26px; background: var(--bar); border-bottom: 1px solid var(--line);
  display: flex; align-items: center; padding: 0 6px; gap: 6px;
}
.filter-in {
  flex: 1; height: 20px; background: var(--bg); color: var(--text);
  border: 1px solid var(--line); border-radius: 3px; padding: 0 6px;
  font: 11.5px var(--sans); outline: none;
}
.filter-in:focus { border-color: var(--accent); }
.console-out {
  flex: 1; overflow: auto; font: 11.5px/1.55 var(--mono); user-select: text;
}
.log-row {
  padding: 2px 8px; border-bottom: 1px solid rgba(255,255,255,0.04);
  white-space: pre-wrap; word-break: break-word;
}
.log-row.err { color: var(--err); background: rgba(242,139,130,0.08); }
.log-row.warn { color: var(--warn); background: rgba(253,214,99,0.07); }
.log-row.eval { color: var(--accent); }
.console-prompt {
  display: flex; align-items: center; border-top: 1px solid var(--line);
  padding: 4px 8px; gap: 6px; background: var(--bg);
}
.console-prompt span { color: var(--accent); font: 12px var(--mono); }
.console-prompt input {
  flex: 1; border: 0; background: transparent; color: var(--text);
  font: 11.5px var(--mono); outline: none;
}

/* Network & Application tables */
.tbl { width: 100%; border-collapse: collapse; font: 11.5px/1.5 var(--mono); font-variant-numeric: tabular-nums; }
.tbl th {
  text-align: left; font-weight: 500; color: var(--muted);
  background: var(--bar); padding: 4px 8px;
  border-bottom: 1px solid var(--line); border-right: 1px solid var(--line);
}
.tbl td {
  padding: 4px 8px; border-bottom: 1px solid rgba(255,255,255,0.05);
  color: var(--text);
}
.tbl tr:hover td { background: var(--hover); }
.status-ok { color: var(--num); }
.toolbar-btn {
  height: 20px; padding: 0 8px; border: 1px solid var(--line); border-radius: 3px;
  background: var(--bg); color: var(--text); font: 11px var(--sans); cursor: pointer;
}
.toolbar-btn:hover { background: var(--hover); border-color: var(--muted); }
.toolbar-btn:disabled { opacity: 0.4; cursor: default; }
.toolbar-btn.danger:hover { border-color: var(--err); color: var(--err); }
</style>
</head>
<body>
<div class="root">
  <div class="bar">
    <button id="btn-pick" class="icon-btn" title="Select an element or message in RustCord Mac (Cmd+Option+C)">
      <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">
        <path d="M2.5 7V3.5a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1V7"/>
        <path d="M6.5 13.5h-3a1 1 0 0 1-1-1v-2"/>
        <path d="M8.5 7.5l5.5 2.3-2.4.9-.9 2.4-2.2-5.6z"/>
      </svg>
    </button>
    <div class="sep"></div>
    <div class="tabs">
      <button class="tab active" data-tab="elements">Elements</button>
      <button class="tab" data-tab="console">Console</button>
      <button class="tab" data-tab="network">Network</button>
      <button class="tab" data-tab="application">Application</button>
    </div>
    <button id="btn-close" class="icon-btn" title="Close DevTools (Cmd+Option+I)">
      <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round">
        <path d="M4 4l8 8M12 4l-8 8"/>
      </svg>
    </button>
  </div>

  <!-- ELEMENTS -->
  <div id="pane-elements" class="pane active">
    <div class="el-actions">
      <button id="btn-edit-html" class="toolbar-btn" disabled>Edit as HTML</button>
      <button id="btn-del-node" class="toolbar-btn danger" disabled>Delete</button>
      <button id="btn-copy-id" class="toolbar-btn" disabled>Copy ID</button>
      <span class="hint">Double-click text to edit live</span>
    </div>
    <div id="dom-tree" class="dom-tree"></div>
    <div id="html-editor-wrap" class="html-editor-wrap">
      <textarea id="html-editor" class="html-editor" spellcheck="false"></textarea>
      <div style="display:flex;gap:6px;align-items:center;">
        <button id="btn-html-apply" class="toolbar-btn">Apply HTML (Cmd+Enter)</button>
        <button id="btn-html-cancel" class="toolbar-btn">Cancel</button>
      </div>
    </div>
    <div class="subpane">
      <div class="subbar">
        <button class="subtab active" data-sub="styles">Styles</button>
        <button class="subtab" data-sub="computed">Computed</button>
        <button id="btn-reset-styles" class="toolbar-btn" style="margin-left:auto;height:18px;font-size:10.5px;">Reset Theme</button>
      </div>
      <div id="sub-styles" class="subbody"></div>
      <div id="sub-computed" class="subbody" style="display:none"></div>
    </div>
  </div>

  <!-- CONSOLE -->
  <div id="pane-console" class="pane">
    <div class="console-bar">
      <button id="btn-clear" class="icon-btn" title="Clear console">
        <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4">
          <circle cx="8" cy="8" r="5.5"/><path d="M4.2 4.2l7.6 7.6"/>
        </svg>
      </button>
      <input id="log-filter" class="filter-in" placeholder="Filter" />
    </div>
    <div id="console-out" class="console-out"></div>
    <div class="console-prompt">
      <span>&gt;</span>
      <input id="repl" placeholder="RustCord.editMessage(id, 'text') | RustCord.setStyle('--bg-primary', '#0d1117')" autocomplete="off" />
    </div>
  </div>

  <!-- NETWORK -->
  <div id="pane-network" class="pane">
    <div class="console-bar">
      <span style="color:var(--muted);font-size:11.5px;">Live RTC &amp; VideoToolbox Streams</span>
    </div>
    <div style="flex:1;overflow:auto;">
      <table class="tbl">
        <thead><tr><th>Name</th><th>Status</th><th>Codec</th><th>Resolution</th><th>FPS</th><th>Bitrate</th></tr></thead>
        <tbody id="net-body"></tbody>
      </table>
    </div>
  </div>

  <!-- APPLICATION / RENCORD -->
  <div id="pane-application" class="pane">
    <div class="console-bar">
      <button id="btn-reload-theme" class="toolbar-btn">Reload Theme</button>
      <span id="theme-meta" style="color:var(--muted);font-size:11.5px;margin-left:6px;"></span>
    </div>
    <div style="flex:1;overflow:auto;">
      <table class="tbl">
        <thead><tr><th>Rencord Plugin</th><th>ID</th><th>State</th></tr></thead>
        <tbody id="app-body"></tbody>
      </table>
    </div>
  </div>
</div>

<script>
const post = (obj) => window.ipc && window.ipc.postMessage(JSON.stringify(obj));

window.addEventListener('keydown', (e) => {
  if (e.metaKey && e.altKey && e.key.toLowerCase() === 'i') {
    e.preventDefault(); post({ cmd: 'toggle' });
  } else if (e.metaKey && e.altKey && e.key.toLowerCase() === 'c') {
    e.preventDefault(); post({ cmd: 'pick' });
  } else if (e.key === 'F12') {
    e.preventDefault(); post({ cmd: 'toggle' });
  } else if ((e.key === 'Backspace' || e.key === 'Delete') && !isTyping(e.target)) {
    const mid = selectedMessageId();
    if (mid) {
      e.preventDefault();
      post({ cmd: 'delete_message', id: mid });
    }
  }
});

const isTyping = (el) => el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable);

document.getElementById('btn-pick').onclick = () => post({ cmd: 'pick' });
document.getElementById('btn-close').onclick = () => post({ cmd: 'close' });
document.getElementById('btn-reload-theme').onclick = () => post({ cmd: 'reload_theme' });
document.getElementById('btn-reset-styles').onclick = () => post({ cmd: 'reload_theme' });

document.querySelectorAll('.tab').forEach((btn) => {
  btn.onclick = () => {
    document.querySelectorAll('.tab').forEach((b) => b.classList.remove('active'));
    document.querySelectorAll('.pane').forEach((p) => p.classList.remove('active'));
    btn.classList.add('active');
    document.getElementById('pane-' + btn.dataset.tab).classList.add('active');
  };
});

document.querySelectorAll('.subtab').forEach((btn) => {
  btn.onclick = () => {
    document.querySelectorAll('.subtab').forEach((b) => b.classList.remove('active'));
    btn.classList.add('active');
    document.getElementById('sub-styles').style.display = btn.dataset.sub === 'styles' ? 'block' : 'none';
    document.getElementById('sub-computed').style.display = btn.dataset.sub === 'computed' ? 'block' : 'none';
  };
});

let STATE = null;
let SELECTED_ID = 'messages';
let INLINE_EDITING = false;
const EXPANDED = new Set(['app-mount', 'messages']);
const EVAL_LINES = [];

function selectedMessageId() {
  if (!SELECTED_ID) return null;
  if (SELECTED_ID.startsWith('m-')) return SELECTED_ID.slice(2).split(':')[0];
  return null;
}

function findMessage(id) {
  if (!STATE || !STATE.messages) return null;
  return STATE.messages.find((m) => m.id === String(id)) || null;
}

window.RustCord = {
  get state() { return STATE; },
  get guild() { return STATE && STATE.guild; },
  get channel() { return STATE && STATE.channel; },
  get messages() { return (STATE && STATE.messages) || []; },
  editMessage(id, content) {
    post({ cmd: 'edit_message', id: String(id), content: String(content) });
    return `updated message ${id}`;
  },
  editAuthor(id, author) {
    post({ cmd: 'edit_message', id: String(id), author: String(author) });
    return `updated author of ${id}`;
  },
  deleteMessage(id) {
    post({ cmd: 'delete_message', id: String(id) });
    return `deleted message ${id} locally`;
  },
  setStyle(varName, hex) {
    post({ cmd: 'set_theme_color', var: String(varName), hex: String(hex) });
    return `${varName} = ${hex}`;
  },
  reloadTheme() { post({ cmd: 'reload_theme' }); return 'theme restored'; },
  send(text) { post({ cmd: 'send', text: String(text) }); return 'sent'; },
  copy(text) { post({ cmd: 'copy', text: String(text) }); return 'copied'; },
};

const esc = (s) => String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');

function updateActionBar() {
  const mid = selectedMessageId();
  document.getElementById('btn-edit-html').disabled = !mid;
  document.getElementById('btn-del-node').disabled = !mid;
  document.getElementById('btn-copy-id').disabled = !mid;
}

document.getElementById('btn-del-node').onclick = () => {
  const mid = selectedMessageId();
  if (mid) post({ cmd: 'delete_message', id: mid });
};
document.getElementById('btn-copy-id').onclick = () => {
  const mid = selectedMessageId();
  if (mid) post({ cmd: 'copy', text: mid });
};

// Edit as HTML: transcribes the selected native Rust Message to/from Discord HTML
const htmlWrap = document.getElementById('html-editor-wrap');
const htmlArea = document.getElementById('html-editor');
let editingHtmlMsgId = null;

document.getElementById('btn-edit-html').onclick = () => {
  const mid = selectedMessageId();
  const m = findMessage(mid);
  if (!m) return;
  editingHtmlMsgId = m.id;
  htmlArea.value = `<li id="chat-messages-${m.id}" class="messageListItem">\n  <span class="username">${esc(m.author)}</span>\n  <time datetime="${esc(m.timestamp)}">${esc(m.timestamp)}</time>\n  <div id="message-content-${m.id}" class="markup">${esc(m.content)}</div>\n</li>`;
  htmlWrap.classList.add('open');
  htmlArea.focus();
};

function applyHtmlEdit() {
  if (!editingHtmlMsgId) return;
  const tpl = document.createElement('template');
  tpl.innerHTML = htmlArea.value.trim();
  const root = tpl.content;
  const authorEl = root.querySelector('.username');
  const timeEl = root.querySelector('time');
  const contentEl = root.querySelector('.markup');
  post({
    cmd: 'edit_message',
    id: editingHtmlMsgId,
    author: authorEl ? authorEl.textContent : undefined,
    timestamp: timeEl ? timeEl.textContent : undefined,
    content: contentEl ? contentEl.textContent : undefined,
  });
  htmlWrap.classList.remove('open');
  editingHtmlMsgId = null;
}
document.getElementById('btn-html-apply').onclick = applyHtmlEdit;
document.getElementById('btn-html-cancel').onclick = () => {
  htmlWrap.classList.remove('open');
  editingHtmlMsgId = null;
};
htmlArea.addEventListener('keydown', (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') { e.preventDefault(); applyHtmlEdit(); }
  if (e.key === 'Escape') { htmlWrap.classList.remove('open'); editingHtmlMsgId = null; }
});

function renderTree(scrollToSelected = false) {
  if (!STATE || INLINE_EDITING) return;
  const el = document.getElementById('dom-tree');
  const prevScroll = el.scrollTop;
  const rows = [];

  const push = (id, depth, tag, attrs, text, hasKids, editField) => {
    const exp = EXPANDED.has(id);
    const arrow = hasKids ? (exp ? '▾' : '▸') : '';
    const sel = SELECTED_ID === id ? ' selected' : '';
    const attrHtml = Object.entries(attrs || {})
      .map(([k,v]) => ` <span class="t-attr">${esc(k)}</span>=<span class="t-val">"${esc(v)}"</span>`)
      .join('');
    const editAttr = editField ? ` class="t-txt editable" data-edit-msg="${esc(editField.msgId)}" data-edit-field="${esc(editField.field)}" title="Double-click to edit in RustCord Mac"` : ' class="t-txt"';
    const txtHtml = (text !== null && text !== undefined && (text !== '' || editField))
      ? `<span${editAttr}>${esc(text)}</span>`
      : '';
    const closeHtml = !hasKids || !exp
      ? `<span class="t-dim">&lt;/</span><span class="t-tag">${tag}</span><span class="t-dim">&gt;</span>`
      : '';
    rows.push(
      `<div class="node${sel}" data-id="${esc(id)}" data-expandable="${hasKids ? '1' : ''}" style="padding-left:${depth * 14 + 4}px"><span class="arrow">${arrow}</span><span class="t-dim">&lt;</span><span class="t-tag">${tag}</span>${attrHtml}<span class="t-dim">&gt;</span>${txtHtml}${closeHtml}</div>`
    );
  };

  push('app-mount', 0, 'div', { id: 'app-mount', 'data-theme': STATE.theme_base || 'dark' }, '', true);
  if (EXPANDED.has('app-mount')) {
    push('titlebar', 1, 'header', { class: 'titlebar' }, 'RustCord Mac', false);

    push('guilds', 1, 'nav', { class: 'guilds', 'data-count': STATE.guilds.length }, '', STATE.guilds.length > 0);
    if (EXPANDED.has('guilds')) {
      for (const g of STATE.guilds) {
        push('g-' + g.id, 2, 'div', { class: g.active ? 'guild selected' : 'guild', 'data-id': g.id }, g.name, false);
      }
    }

    push('channels', 1, 'aside', { class: 'channels', 'data-count': STATE.channels.length }, '', STATE.channels.length > 0);
    if (EXPANDED.has('channels')) {
      for (const c of STATE.channels) {
        push('c-' + c.id, 2, 'div', { class: c.active ? 'channel selected' : 'channel', 'data-id': c.id }, '#' + c.name, false);
      }
    }

    const chAttrs = STATE.channel ? { class: 'chat-header', 'data-channel-id': STATE.channel.id } : { class: 'chat-header' };
    push('chat-header', 1, 'header', chAttrs, STATE.channel ? '#' + STATE.channel.name : 'Home', false);

    push('messages', 1, 'ol', { class: 'messages-list', 'data-loaded': STATE.messages.length }, '', STATE.messages.length > 0);
    if (EXPANDED.has('messages')) {
      for (const m of STATE.messages) {
        const mid = 'm-' + m.id;
        push(mid, 2, 'li', { id: 'chat-messages-' + m.id, class: 'messageListItem' }, '', true);
        if (EXPANDED.has(mid)) {
          push(mid + ':author', 3, 'span', { class: 'username', 'data-author-id': m.author_id }, m.author, false, { msgId: m.id, field: 'author' });
          push(mid + ':time', 3, 'time', { datetime: m.timestamp }, m.timestamp, false, { msgId: m.id, field: 'timestamp' });
          push(mid + ':content', 3, 'div', { id: 'message-content-' + m.id, class: 'markup' }, m.content, false, { msgId: m.id, field: 'content' });
        }
      }
    }

    push('composer', 1, 'form', { class: 'message-composer' }, '', false);
    push('user-panel', 1, 'section', { class: 'user-panel', 'data-user-id': STATE.me_id || '', 'data-voice': STATE.voice_connected }, '', false);
  }

  el.innerHTML = rows.join('');
  if (scrollToSelected) {
    const activeEl = el.querySelector('.node.selected');
    if (activeEl) activeEl.scrollIntoView({ block: 'center' });
  } else {
    el.scrollTop = prevScroll;
  }

  el.querySelectorAll('.node').forEach((n) => {
    n.onclick = (e) => {
      if (e.target.tagName === 'INPUT') return;
      const id = n.dataset.id;
      const expandable = n.dataset.expandable === '1';
      if (SELECTED_ID === id && expandable) {
        if (EXPANDED.has(id)) EXPANDED.delete(id); else EXPANDED.add(id);
      } else {
        SELECTED_ID = id;
        if (expandable) EXPANDED.add(id);
      }
      renderTree();
      renderSubpane();
      updateActionBar();
    };
  });

  // Double-click any transcribed Rust message content/username/timestamp to edit live!
  el.querySelectorAll('.t-txt.editable').forEach((span) => {
    span.ondblclick = (e) => {
      e.stopPropagation();
      const msgId = span.dataset.editMsg;
      const field = span.dataset.editField;
      const m = findMessage(msgId);
      if (!m) return;
      INLINE_EDITING = true;
      const input = document.createElement('input');
      input.type = 'text';
      input.className = 'inline-edit';
      input.value = m[field] ?? '';
      span.replaceWith(input);
      input.focus();
      input.select();

      let done = false;
      const commit = (save) => {
        if (done) return;
        done = true;
        INLINE_EDITING = false;
        if (save) {
          const payload = { cmd: 'edit_message', id: msgId };
          payload[field] = input.value;
          post(payload);
        }
        renderTree();
      };
      input.onkeydown = (ev) => {
        if (ev.key === 'Enter') { ev.preventDefault(); commit(true); }
        else if (ev.key === 'Escape') { ev.preventDefault(); commit(false); }
      };
      input.onblur = () => commit(true);
    };
  });
  updateActionBar();
}

function renderSubpane() {
  if (!STATE) return;
  const stylesEl = document.getElementById('sub-styles');
  if (stylesEl.contains(document.activeElement)) return; // don't clobber while editing hex color
  const sel = STATE.selected;
  const pal = STATE.palette || {};
  const palRows = Object.entries(pal).map(([k,v]) =>
    `<div class="css-prop"><span class="css-k">${esc(k)}</span>: <input class="color-pick" type="color" data-var="${esc(k)}" value="${esc(v)}" /><input class="hex-in" type="text" data-var="${esc(k)}" value="${esc(v)}" />;</div>`
  ).join('');
  const dims = sel
    ? `<div class="css-prop"><span class="css-k">width</span>: <span class="css-v">${sel.w}px</span>;</div><div class="css-prop"><span class="css-k">height</span>: <span class="css-v">${sel.h}px</span>;</div><div class="css-prop"><span class="css-k">origin</span>: <span class="css-v">${sel.x}px, ${sel.y}px</span>;</div>`
    : `<div class="css-prop"><span class="css-k">viewport</span>: <span class="css-v">${STATE.viewport.w}px × ${STATE.viewport.h}px @ ${STATE.viewport.dpr}x</span>;</div>`;

  stylesEl.innerHTML = `
    <div class="css-rule">
      <div class="css-sel">${esc(sel ? sel.label : SELECTED_ID)} {</div>
      ${dims}
      <div class="css-sel">}</div>
    </div>
    <div class="css-rule">
      <div class="css-sel">:root /* Live Editable RustCord Mac Theme */ {</div>
      ${palRows}
      <div class="css-sel">}</div>
    </div>`;

  stylesEl.querySelectorAll('.color-pick').forEach((inp) => {
    inp.oninput = () => post({ cmd: 'set_theme_color', var: inp.dataset.var, hex: inp.value });
  });
  stylesEl.querySelectorAll('.hex-in').forEach((inp) => {
    inp.onchange = () => post({ cmd: 'set_theme_color', var: inp.dataset.var, hex: inp.value });
  });

  const w = sel ? sel.w : STATE.viewport.w;
  const h = sel ? sel.h : STATE.viewport.h;
  document.getElementById('sub-computed').innerHTML = `
    <div class="box-wrap">
      <div class="bm-margin"><span class="bm-lbl">margin</span>
        <div class="bm-border">
          <div class="bm-padding">
            <div class="bm-content">${w} × ${h}</div>
          </div>
        </div>
      </div>
    </div>`;
}

function renderConsole() {
  if (!STATE) return;
  const filter = document.getElementById('log-filter').value.trim().toLowerCase();
  const out = document.getElementById('console-out');
  const html = [];
  for (const line of (STATE.logs || [])) {
    if (filter && !line.toLowerCase().includes(filter)) continue;
    const cls = line.includes('ERROR') ? ' err' : line.includes('WARN') ? ' warn' : '';
    html.push(`<div class="log-row${cls}">${esc(line)}</div>`);
  }
  for (const item of EVAL_LINES) {
    if (filter && !item.text.toLowerCase().includes(filter)) continue;
    html.push(`<div class="log-row ${item.cls}">${esc(item.text)}</div>`);
  }
  const atBottom = out.scrollHeight - out.scrollTop - out.clientHeight < 28;
  out.innerHTML = html.join('');
  if (atBottom) out.scrollTop = out.scrollHeight;
}

document.getElementById('log-filter').oninput = renderConsole;
document.getElementById('btn-clear').onclick = () => { EVAL_LINES.length = 0; renderConsole(); };
document.getElementById('repl').addEventListener('keydown', (e) => {
  if (e.key !== 'Enter') return;
  const input = e.target;
  const expr = input.value.trim();
  if (!expr) return;
  input.value = '';
  if (expr === 'clear()') { EVAL_LINES.length = 0; renderConsole(); return; }
  EVAL_LINES.push({ cls: 'eval', text: '> ' + expr });
  try {
    const res = (0, eval)(expr);
    const out = typeof res === 'object' ? JSON.stringify(res, null, 2) : String(res);
    EVAL_LINES.push({ cls: '', text: out });
  } catch (err) {
    EVAL_LINES.push({ cls: 'err', text: String(err) });
  }
  renderConsole();
});

function renderNetwork() {
  if (!STATE) return;
  const body = document.getElementById('net-body');
  const rows = [];
  rows.push(`<tr><td>Discord Gateway</td><td class="status-ok">101 Open</td><td>WSS</td><td>${STATE.guilds.length} guilds</td><td>—</td><td>—</td></tr>`);
  if (STATE.voice_connected) {
    rows.push(`<tr><td>Voice RTC (DAVE E2EE)</td><td class="status-ok">200 Connected</td><td>Opus 48kHz</td><td>—</td><td>50</td><td>64 kbps</td></tr>`);
  }
  if (STATE.video_playing) {
    rows.push(`<tr><td>Inline Video</td><td class="status-ok">200 Playing</td><td>AVFoundation</td><td>Native</td><td>—</td><td>—</td></tr>`);
  }
  for (const s of (STATE.streams || [])) {
    rows.push(`<tr><td>${esc(s.name)}</td><td class="status-ok">${esc(s.status)}</td><td>${esc(s.codec)}</td><td>${esc(s.res)}</td><td>${esc(s.fps)}</td><td>${s.kbps} kbps</td></tr>`);
  }
  body.innerHTML = rows.join('');
}

function renderApplication() {
  if (!STATE) return;
  document.getElementById('theme-meta').textContent = `Theme: ${STATE.theme_base || 'dark'}`;
  document.getElementById('app-body').innerHTML = (STATE.plugins || []).map((p) =>
    `<tr><td>${esc(p.name)}</td><td style="color:var(--muted)">${esc(p.id)}</td><td class="${p.enabled ? 'status-ok' : ''}">${p.enabled ? 'Enabled' : 'Off'}</td></tr>`
  ).join('');
}

let lastPickedNode = null;
window.__updateRustCord = (next) => {
  STATE = next;
  document.getElementById('btn-pick').classList.toggle('active', !!next.picking);
  let jump = false;
  if (next.selected && next.selected.node_id && next.selected.node_id !== lastPickedNode) {
    lastPickedNode = next.selected.node_id;
    SELECTED_ID = next.selected.node_id;
    EXPANDED.add('app-mount');
    if (SELECTED_ID.startsWith('m-')) {
      EXPANDED.add('messages');
      EXPANDED.add(SELECTED_ID);
    }
    jump = true;
  }
  renderTree(jump);
  renderSubpane();
  renderConsole();
  renderNetwork();
  renderApplication();
};
post({ cmd: 'ready' });
</script>
</body>
</html>"##;
