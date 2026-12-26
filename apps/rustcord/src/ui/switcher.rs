//! The Quick Switcher & Command Palette (`Cmd+K` / `Cmd+Shift+P`), as Discord
//! web's QuickSwitcherStore fills it: with nothing typed, your previous
//! channels, drafts, mentions and the open server's unread channels; `@`, `#`,
//! `!` and `*` narrow to users, text channels, voice channels or servers; `>`
//! runs live AirCord command actions; and `?` (plus inline `Cmd+K` hits when
//! `cmd_k_search_messages` is enabled) searches loaded messages in memory with
//! zero disk I/O.

use super::paint_avatar;
use crate::app::{RustCord, SettingsTab};
use crate::store::{ChannelRow, Store};
use crate::style::{bold_font, icon, icon_font};
use discord::model::{channel_kind, Id};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Frame, Key, Rect, RichText, Sense, TextEdit};

/// Where the quick switcher keeps its highlighted result.
const SWITCHER_SEL: &str = "switcher_sel";
/// Channels remembered for "Previous Channels" (Discord keeps 8).
pub const HISTORY_LEN: usize = 8;
/// The most results shown.
const MAX_RESULTS: usize = 60;
/// Maximum inline message hits appended in `Mode::All`.
const MAX_INLINE_MESSAGES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaletteAction {
    ToggleGhostMode,
    ToggleZenMode,
    ToggleEmberAccent,
    ToggleSplitView,
    ToggleCompactChat,
    ToggleMute,
    ToggleDeafen,
    SaveVoiceClip,
    ToggleCallRecording,
    ToggleStreamerMode,
    OpenSettings(SettingsTab),
    OpenDevTools,
    CheckForUpdates,
    ReloadClient,
}

#[derive(Clone, Copy)]
struct CommandDef {
    action: PaletteAction,
    label: &'static str,
    shortcut: &'static str,
    keywords: &'static str,
}

const COMMANDS: &[CommandDef] = &[
    CommandDef {
        action: PaletteAction::ToggleGhostMode,
        label: "Toggle Ghost Mode",
        shortcut: if cfg!(target_os = "macos") { "⌘⇧G" } else { "Ctrl+Shift+G" },
        keywords: "ghost stealth typing read receipts silent",
    },
    CommandDef {
        action: PaletteAction::ToggleZenMode,
        label: "Toggle Focus / Zen Mode",
        shortcut: if cfg!(target_os = "macos") { "⌘⇧F" } else { "Ctrl+Shift+F" },
        keywords: "zen focus hide sidebar distraction free",
    },
    CommandDef {
        action: PaletteAction::ToggleEmberAccent,
        label: "Toggle AirCord Ember Accent (#F04E23)",
        shortcut: "Appearance",
        keywords: "ember orange accent theme color",
    },
    CommandDef {
        action: PaletteAction::ToggleSplitView,
        label: "Toggle Split View",
        shortcut: if cfg!(target_os = "macos") { "⌘\\" } else { "Ctrl+\\" },
        keywords: "split view multi chat pane dual",
    },
    CommandDef {
        action: PaletteAction::ToggleCompactChat,
        label: "Toggle Compact Chat Mode",
        shortcut: "Appearance",
        keywords: "compact chat density messages",
    },
    CommandDef {
        action: PaletteAction::ToggleMute,
        label: "Toggle Microphone Mute",
        shortcut: if cfg!(target_os = "macos") { "⌘⇧M" } else { "Ctrl+Shift+M" },
        keywords: "mute mic audio voice",
    },
    CommandDef {
        action: PaletteAction::ToggleDeafen,
        label: "Toggle Deafen",
        shortcut: if cfg!(target_os = "macos") { "⌘⇧D" } else { "Ctrl+Shift+D" },
        keywords: "deafen audio headphones voice",
    },
    CommandDef {
        action: PaletteAction::SaveVoiceClip,
        label: "Save 30s Voice Clip",
        shortcut: if cfg!(target_os = "macos") { "⌘⇧S" } else { "Ctrl+Shift+S" },
        keywords: "clip save voice record 30s buffer",
    },
    CommandDef {
        action: PaletteAction::ToggleCallRecording,
        label: "Toggle Call Recording",
        shortcut: "Voice",
        keywords: "record call audio capture",
    },
    CommandDef {
        action: PaletteAction::ToggleStreamerMode,
        label: "Toggle Streamer Mode",
        shortcut: "Privacy",
        keywords: "streamer mode hide personal invites",
    },
    CommandDef {
        action: PaletteAction::OpenSettings(SettingsTab::AirCordUx),
        label: "Open Settings: AirCord UX",
        shortcut: "Settings",
        keywords: "settings aircord ux preferences focus palette",
    },
    CommandDef {
        action: PaletteAction::OpenSettings(SettingsTab::MessageVault),
        label: "Open Settings: Message Vault",
        shortcut: "Settings",
        keywords: "settings message vault deleted edited history",
    },
    CommandDef {
        action: PaletteAction::OpenSettings(SettingsTab::KeywordRadar),
        label: "Open Settings: Keyword Radar",
        shortcut: "Settings",
        keywords: "settings keyword radar aliases watch",
    },
    CommandDef {
        action: PaletteAction::OpenSettings(SettingsTab::About),
        label: "Open Settings: About AirCord",
        shortcut: "Settings",
        keywords: "settings about version github updates",
    },
    CommandDef {
        action: PaletteAction::OpenDevTools,
        label: "Toggle Inspect Element / DevTools",
        shortcut: if cfg!(target_os = "macos") { "⌘⌥I" } else { "Ctrl+Shift+I" },
        keywords: "devtools inspect element console dom",
    },
    CommandDef {
        action: PaletteAction::CheckForUpdates,
        label: "Check for AirCord Updates",
        shortcut: "Updater",
        keywords: "update check release github",
    },
    CommandDef {
        action: PaletteAction::ReloadClient,
        label: "Reload AirCord",
        shortcut: if cfg!(target_os = "macos") { "⌘R" } else { "Ctrl+R" },
        keywords: "reload refresh gateway reconnect",
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    All,
    Users,
    Text,
    Voice,
    Servers,
    Commands,
    Messages,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Channel(Id),
    Voice(Id),
    User(Id),
    Guild(Id),
    Action(PaletteAction),
    Message(Id, Id),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Avatar,
    Hash,
    Voice,
    Thread,
    Command,
}

/// One row: a section header, or somewhere to go / an action to run.
#[derive(Clone)]
enum Row {
    Header(String),
    Item { label: String, sub: String, avatar: Option<String>, look: Look, to: Target },
}

/// The open switcher: what's typed and its rows (worked out again only when
/// the text changes).
#[derive(Default)]
pub struct Switcher {
    pub query: String,
    rows: Option<(String, Vec<Row>)>,
    focus_end: bool,
}

fn mode_of(q: &str) -> (Mode, &str) {
    match q.chars().next() {
        Some('@') => (Mode::Users, &q[1..]),
        Some('#') => (Mode::Text, &q[1..]),
        Some('!') => (Mode::Voice, &q[1..]),
        Some('*') => (Mode::Servers, &q[1..]),
        Some('>') => (Mode::Commands, &q[1..]),
        Some('?') => (Mode::Messages, &q[1..]),
        _ => (Mode::All, q),
    }
}

/// Discord ranks names that start with what's typed above ones that only
/// contain it.
fn score(label: &str, sub: &str, q: &str) -> Option<u8> {
    if q.is_empty() {
        return Some(2);
    }
    let l = label.trim_start_matches('#').to_lowercase();
    if l.starts_with(q) {
        Some(0)
    } else if l.contains(q) {
        Some(1)
    } else if sub.to_lowercase().contains(q) {
        Some(2)
    } else {
        None
    }
}

fn fuzzy_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = needle.chars().filter(|c| !c.is_whitespace());
    let Some(mut cur) = chars.next() else {
        return true;
    };
    for h in haystack.chars() {
        if h == cur {
            match chars.next() {
                Some(next) => cur = next,
                None => return true,
            }
        }
    }
    false
}

/// Rank and return matching `>` command actions.
fn match_commands(raw_query: &str) -> Vec<(u8, &'static CommandDef)> {
    let q = raw_query.trim().to_lowercase();
    if q.is_empty() {
        return COMMANDS.iter().map(|c| (0, c)).collect();
    }
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(u8, usize, &'static CommandDef)> = Vec::new();
    for (idx, cmd) in COMMANDS.iter().enumerate() {
        let label_l = cmd.label.to_lowercase();
        let combined = format!("{label_l} {} {}", cmd.shortcut.to_lowercase(), cmd.keywords);
        let rank = if label_l.starts_with(&q) {
            Some(0)
        } else if label_l.contains(&q) {
            Some(1)
        } else if tokens.iter().all(|tok| combined.contains(tok)) {
            Some(2)
        } else if fuzzy_subsequence(&label_l, &q) {
            Some(3)
        } else {
            None
        };
        if let Some(r) = rank {
            scored.push((r, idx, cmd));
        }
    }
    scored.sort_by_key(|(r, idx, _)| (*r, *idx));
    scored.into_iter().map(|(r, _, cmd)| (r, cmd)).collect()
}

/// Parse a `?` / inline message query into `(optional @author token, text query)`.
pub(crate) fn parse_message_query(raw: &str) -> (Option<String>, String) {
    let mut author: Option<String> = None;
    let mut terms: Vec<String> = Vec::new();
    for tok in raw.split_whitespace() {
        if let Some(a) = tok.strip_prefix('@').filter(|s| !s.is_empty()) {
            author = Some(a.to_lowercase());
        } else {
            terms.push(tok.to_lowercase());
        }
    }
    (author, terms.join(" "))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MessageHit {
    rank: u8,
    channel_id: Id,
    message_id: Id,
    label: String,
    sub: String,
    avatar: Option<String>,
}

fn snippet_around(content: &str, needle: &str, max_chars: usize) -> String {
    let flat: String = content.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    if chars.len() <= max_chars {
        return flat;
    }
    let start_char = if needle.is_empty() {
        0
    } else {
        let lower = flat.to_lowercase();
        if let Some(byte_idx) = lower.find(needle) {
            let lower_chars = lower[..byte_idx].chars().count();
            let mut seen_lower = 0usize;
            let mut orig_idx = chars.len();
            for (i, ch) in chars.iter().enumerate() {
                if seen_lower >= lower_chars {
                    orig_idx = i;
                    break;
                }
                seen_lower += ch.to_lowercase().count();
            }
            orig_idx.saturating_sub(max_chars / 3)
        } else {
            0
        }
    };
    let end_char = (start_char + max_chars).min(chars.len());
    let start_char = end_char.saturating_sub(max_chars);
    let mut out = String::new();
    if start_char > 0 {
        out.push('…');
    }
    out.extend(&chars[start_char..end_char]);
    if end_char < chars.len() {
        out.push('…');
    }
    out
}

/// Instant in-memory search over `store.messages` (zero disk I/O).
fn search_messages_in_store(
    store: &Store,
    current_channel: Option<Id>,
    raw_query: &str,
    allow_empty: bool,
    limit: usize,
) -> Vec<MessageHit> {
    let (author_filter, text_query) = parse_message_query(raw_query);
    if !allow_empty && author_filter.is_none() && text_query.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, Id, MessageHit)> = Vec::new();
    for (&channel_id, cm) in &store.messages {
        let Some(ch) = store.channels.get(&channel_id) else { continue };
        if store.is_hidden(ch) {
            continue;
        }
        let place = match ch.guild_id {
            Some(gid) => {
                let cname = Store::channel_label(ch);
                let server = store.guilds.get(&gid).map(|gs| gs.guild.name.as_str()).unwrap_or("");
                if server.is_empty() {
                    format!("#{cname}")
                } else {
                    format!("#{cname} · {server}")
                }
            }
            None => format!("{} · {}", store.label(ch), crate::i18n::tr("DM")),
        };
        for m in &cm.list {
            if m.meta.deleted {
                continue;
            }
            let content = m.content.trim();
            if content.is_empty() {
                continue;
            }
            let author_nick = store.nick_in(ch.guild_id, Some(channel_id), m.author.id);
            let author_name = author_nick.as_deref().unwrap_or_else(|| m.author.display_name());
            if let Some(af) = &author_filter {
                let nick_match = author_name.to_lowercase().contains(af);
                let user_match = m.author.username.to_lowercase().contains(af);
                if !nick_match && !user_match {
                    continue;
                }
            }
            let content_l = content.to_lowercase();
            if !text_query.is_empty() && !content_l.contains(&text_query) {
                continue;
            }
            let in_current = Some(channel_id) == current_channel;
            let rank = if in_current && (text_query.is_empty() || content_l.starts_with(&text_query)) {
                0
            } else if in_current {
                1
            } else if !text_query.is_empty() && content_l.starts_with(&text_query) {
                2
            } else {
                3
            };
            let ts = super::short_time(&m.timestamp);
            let snippet = snippet_around(content, &text_query, 88);
            hits.push((
                rank,
                m.id,
                MessageHit {
                    rank,
                    channel_id,
                    message_id: m.id,
                    label: format!("{author_name}: {snippet}"),
                    sub: if ts.is_empty() { place.clone() } else { format!("{place} · {ts}") },
                    avatar: Some(m.author.avatar_or_default(64)),
                },
            ));
        }
    }
    hits.sort_by_key(|(rank, id, _)| (*rank, std::cmp::Reverse(*id)));
    hits.truncate(limit);
    hits.into_iter().map(|(_, _, h)| h).collect()
}

fn add(found: &mut Vec<(u8, Row)>, rank: Option<u8>, row: Row) {
    if let Some(r) = rank {
        found.push((r, row));
    }
}

impl RustCord {
    /// Open the quick switcher, remembering the frame: the click or key that
    /// opened it is not a click outside it.
    pub fn open_switcher(&mut self, ctx: &egui::Context) {
        self.open_switcher_with(ctx, "");
    }

    /// Open the quick switcher / command palette pre-populated with `initial`
    /// (e.g. `">"` for `Cmd+Shift+P`).
    pub fn open_switcher_with(&mut self, ctx: &egui::Context, initial: &str) {
        // (Read before `data_mut`: asking the context for anything inside its
        // closure waits on the lock that closure holds, and froze RustCord.)
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("switcher_opened"), pass);
            // Each opening starts on the top result.
            d.remove::<usize>(egui::Id::new(SWITCHER_SEL));
        });
        self.switcher = Some(Switcher {
            query: initial.to_string(),
            rows: None,
            focus_end: !initial.is_empty(),
        });
    }

    /// Closes the quick switcher, forgetting its highlighted result.
    pub fn close_switcher(&mut self, ctx: &egui::Context) {
        self.switcher = None;
        ctx.data_mut(|d| d.remove::<usize>(egui::Id::new(SWITCHER_SEL)));
    }

    /// Remembers `channel` for "Previous Channels" (newest first).
    pub fn remember_visit(&mut self, channel: Id) {
        self.channel_history.retain(|c| *c != channel);
        self.channel_history.insert(0, channel);
        self.channel_history.truncate(HISTORY_LEN);
    }

    fn channel_row(&self, ctx: &egui::Context, id: Id) -> Option<Row> {
        let c = self.store.channels.get(&id)?;
        if self.store.is_hidden(c) {
            return None;
        }
        let (label, sub, avatar, look) = match c.guild_id {
            None => {
                let avatar = match c.kind {
                    channel_kind::GROUP_DM => Some(super::group_dm_icon(ctx, c, 64)),
                    _ => c.recipients.first().map(|u| u.avatar_or_default(64)),
                };
                (self.store.label(c), crate::i18n::tr("Direct Message").to_string(), avatar, Look::Avatar)
            }
            Some(g) => {
                let server = self.store.guilds.get(&g).map(|gs| gs.guild.name.clone()).unwrap_or_default();
                let look = if channel_kind::is_voice(c.kind) {
                    Look::Voice
                } else if channel_kind::is_thread(c.kind) {
                    Look::Thread
                } else {
                    Look::Hash
                };
                let name = c.name.clone().unwrap_or_default();
                (if look == Look::Hash { format!("#{name}") } else { name }, server, None, look)
            }
        };
        let to = if look == Look::Voice { Target::Voice(id) } else { Target::Channel(id) };
        Some(Row::Item { label, sub, avatar, look, to })
    }

    /// Nothing typed: Discord's sections.
    fn switcher_suggestions(&self, ctx: &egui::Context) -> Vec<Row> {
        let current = self.current_channel;
        let mut taken: Vec<Id> = current.into_iter().collect();
        let previous: Vec<(Id, Row)> = self.channel_history.iter().filter(|c| Some(**c) != current).filter_map(|c| Some((*c, self.channel_row(ctx, *c)?))).collect();
        taken.extend(previous.iter().take(3).map(|(c, _)| *c));
        let mut rest = Vec::new();
        // Drafts: channels with something typed and not sent.
        let mut drafts: Vec<Id> = self.drafts.iter().filter(|(c, text)| !text.trim().is_empty() && !taken.contains(c)).map(|(c, _)| *c).collect();
        drafts.sort_by(|a, b| b.cmp(a));
        let drafts: Vec<Row> = drafts
            .into_iter()
            .filter(|c| self.store.channels.get(c).is_some_and(|ch| ch.guild_id.is_none() || self.store.can_send(ch)))
            .filter_map(|c| {
                taken.push(c);
                self.channel_row(ctx, c)
            })
            .collect();
        if !drafts.is_empty() {
            rest.push(Row::Header(crate::i18n::tr("Drafts").to_string()));
            rest.extend(drafts);
        }
        // Mentions: where someone pinged you.
        let mut mentioned: Vec<Id> = self.store.read_states.iter().filter(|(c, rs)| rs.mentions > 0 && !taken.contains(c)).map(|(c, _)| *c).collect();
        mentioned.sort_by_key(|c| std::cmp::Reverse(self.store.channels.get(c).and_then(|ch| ch.last_message_id)));
        let mentions: Vec<Row> = mentioned
            .into_iter()
            .filter_map(|c| {
                taken.push(c);
                self.channel_row(ctx, c)
            })
            .collect();
        if !mentions.is_empty() {
            rest.push(Row::Header(crate::i18n::tr("Mentions").to_string()));
            rest.extend(mentions);
        }
        // The open server's unread channels and joined threads.
        if let Some(g) = self.current_guild.filter(|g| self.store.guilds.contains_key(g)) {
            let mut unread = Vec::new();
            for row in self.store.channel_rows(g) {
                if let ChannelRow::Channel { id, kind, .. } = row {
                    if channel_kind::is_text(kind) && !taken.contains(&id) && self.store.is_unread(id) {
                        unread.extend(self.channel_row(ctx, id));
                        taken.push(id);
                    }
                }
            }
            for t in self.store.joined_threads.iter().filter(|t| !taken.contains(t)) {
                if self.store.channels.get(t).is_some_and(|c| c.guild_id == Some(g)) && self.store.is_unread(*t) {
                    unread.extend(self.channel_row(ctx, *t));
                }
            }
            if !unread.is_empty() {
                rest.push(Row::Header(crate::i18n::tr("Unread Channels").to_string()));
                rest.extend(unread);
            }
        }
        // Three previous channels with other sections, seven without.
        let keep = if rest.is_empty() { 7 } else { 3 };
        let mut rows = Vec::new();
        if !previous.is_empty() {
            rows.push(Row::Header(crate::i18n::tr("Previous Channels").to_string()));
            rows.extend(previous.into_iter().take(keep).map(|(_, r)| r));
        }
        rows.extend(rest);
        rows
    }

    /// What's typed, searched in `mode`.
    fn switcher_search(&self, ctx: &egui::Context, mode: Mode, q: &str) -> Vec<Row> {
        if mode == Mode::Commands {
            let mut rows = vec![Row::Header(crate::i18n::tr("Command Actions").to_string())];
            for (_, cmd) in match_commands(q) {
                rows.push(Row::Item {
                    label: crate::i18n::tr(cmd.label).to_string(),
                    sub: cmd.shortcut.to_string(),
                    avatar: None,
                    look: Look::Command,
                    to: Target::Action(cmd.action),
                });
            }
            return rows;
        }
        if mode == Mode::Messages {
            let hits = search_messages_in_store(&self.store, self.current_channel, q, true, MAX_RESULTS);
            let mut rows = vec![Row::Header(crate::i18n::tr("Searching Loaded Messages").to_string())];
            for h in hits {
                rows.push(Row::Item {
                    label: h.label,
                    sub: h.sub,
                    avatar: h.avatar,
                    look: Look::Avatar,
                    to: Target::Message(h.channel_id, h.message_id),
                });
            }
            return rows;
        }

        let mut found: Vec<(u8, Row)> = Vec::new();
        if matches!(mode, Mode::All | Mode::Users) {
            for id in self.store.dm_list() {
                let Some(c) = self.store.channels.get(&id) else { continue };
                if mode == Mode::Users && c.kind != channel_kind::DM {
                    continue;
                }
                if let Some(row) = self.channel_row(ctx, id) {
                    let Row::Item { label, sub, .. } = &row else { continue };
                    let rank = score(label, sub, q);
                    add(&mut found, rank, row);
                }
            }
            let dm_with: Vec<Id> = self.store.dm_list().iter().filter_map(|c| self.store.channels.get(c)).filter(|c| c.kind == channel_kind::DM).filter_map(|c| c.recipients.first().map(|u| u.id)).collect();
            for r in self.store.relationships.values().filter(|r| r.kind == 1 && !dm_with.contains(&r.id)) {
                if let Some(u) = self.store.users.get(&r.id) {
                    let row = Row::Item { label: crate::streamer::name(u).into_owned(), sub: crate::streamer::username(u).into_owned(), avatar: Some(u.avatar_or_default(64)), look: Look::Avatar, to: Target::User(u.id) };
                    add(&mut found, score(u.display_name(), &u.username, q), row);
                }
            }
        }
        for gid in &self.store.guild_order {
            let Some(g) = self.store.guilds.get(gid) else { continue };
            if matches!(mode, Mode::All | Mode::Servers) {
                let row = Row::Item { label: g.guild.name.clone(), sub: crate::i18n::tr("Server").to_string(), avatar: g.guild.icon_url(64), look: Look::Avatar, to: Target::Guild(*gid) };
                add(&mut found, score(&g.guild.name, "", q), row);
            }
            if mode == Mode::Servers || mode == Mode::Users {
                continue;
            }
            for row in self.store.channel_rows(*gid) {
                let ChannelRow::Channel { id, name, kind, .. } = row else { continue };
                let wanted = match mode {
                    Mode::Voice => channel_kind::is_voice(kind),
                    _ => channel_kind::is_text(kind),
                };
                if !wanted {
                    continue;
                }
                let Some(rank) = score(&name, &g.guild.name, q) else { continue };
                // (Not a channel ShowHiddenChannels lists locked.)
                if let Some(row) = self.channel_row(ctx, id) {
                    found.push((rank, row));
                }
            }
        }
        // Stable: within a rank, Discord's order of DMs, friends, servers.
        found.sort_by_key(|(r, _)| *r);
        found.truncate(MAX_RESULTS);
        let mut rows: Vec<Row> = Vec::with_capacity(found.len() + 2);
        let header = match mode {
            Mode::All => None,
            Mode::Users => Some(match self.current_guild.and_then(|g| self.store.guilds.get(&g)) {
                Some(gs) => crate::i18n::trf("Search friends and users in: {name}", &[("name", &gs.guild.name)]),
                None => crate::i18n::tr("Searching All Users").to_string(),
            }),
            Mode::Text => Some(crate::i18n::tr("Searching Text Channels").to_string()),
            Mode::Voice => Some(crate::i18n::tr("Searching Voice Channels").to_string()),
            Mode::Servers => Some(crate::i18n::tr("Searching Servers").to_string()),
            Mode::Commands | Mode::Messages => None,
        };
        rows.extend(header.map(Row::Header));
        rows.extend(found.into_iter().map(|(_, r)| r));

        if mode == Mode::All && self.prefs.cmd_k_search_messages {
            let (author_filter, text_query) = parse_message_query(q);
            if author_filter.is_some() || text_query.chars().count() >= 2 {
                let hits = search_messages_in_store(&self.store, self.current_channel, q, false, MAX_INLINE_MESSAGES);
                if !hits.is_empty() {
                    rows.push(Row::Header(crate::i18n::tr("Messages").to_string()));
                    for h in hits {
                        rows.push(Row::Item {
                            label: h.label,
                            sub: h.sub,
                            avatar: h.avatar,
                            look: Look::Avatar,
                            to: Target::Message(h.channel_id, h.message_id),
                        });
                    }
                }
            }
        }
        rows
    }

    fn run_palette_action(&mut self, ctx: &egui::Context, action: PaletteAction) {
        match action {
            PaletteAction::ToggleGhostMode => self.toggle_ghost_mode(),
            PaletteAction::ToggleZenMode => {
                self.prefs.zen_mode = !self.prefs.zen_mode;
                self.save_prefs();
            }
            PaletteAction::ToggleEmberAccent => {
                self.prefs.ember_accent = !self.prefs.ember_accent;
                self.save_prefs();
                self.apply_theme();
            }
            PaletteAction::ToggleSplitView => self.toggle_split_channel(),
            PaletteAction::ToggleCompactChat => {
                self.prefs.compact_chat = !self.prefs.compact_chat;
                self.save_prefs();
            }
            PaletteAction::ToggleMute => self.toggle_self_mute(),
            PaletteAction::ToggleDeafen => self.toggle_self_deaf(),
            PaletteAction::SaveVoiceClip => {
                if self.voice.is_some() {
                    self.save_voice_clip();
                } else {
                    self.toast("Join a voice channel to save a 30s voice clip.", false);
                }
            }
            PaletteAction::ToggleCallRecording => {
                if self.voice.is_some() {
                    self.toggle_call_recording();
                } else {
                    self.toast("Join a voice channel to toggle call recording.", false);
                }
            }
            PaletteAction::ToggleStreamerMode => {
                self.prefs.streamer_mode = !self.prefs.streamer_mode;
                self.save_prefs();
            }
            PaletteAction::OpenSettings(tab) => {
                self.settings_tab = tab;
                self.settings_open = true;
            }
            PaletteAction::OpenDevTools => {
                self.devtools.open = !self.devtools.open;
                if !self.devtools.open {
                    self.devtools.picking = false;
                }
            }
            PaletteAction::CheckForUpdates => {
                if let Some(u) = &self.updater {
                    u.check_now();
                    self.settings_tab = SettingsTab::About;
                    self.settings_open = true;
                } else {
                    self.toast("Updater is unavailable in this build.", false);
                }
            }
            PaletteAction::ReloadClient => self.refresh(ctx),
        }
    }

    pub fn switcher_ui(&mut self, ctx: &egui::Context) {
        let Some(mut sw) = self.switcher.take() else { return };
        let t = self.theme.clone();
        let q = sw.query.trim().to_lowercase();
        let rows = match sw.rows.take() {
            Some((asked, rows)) if asked == q => rows,
            _ => {
                let (mode, rest) = mode_of(&q);
                if mode == Mode::All && rest.is_empty() {
                    self.switcher_suggestions(ctx)
                } else {
                    self.switcher_search(ctx, mode, rest.trim())
                }
            }
        };
        let picks: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Item { .. })).map(|(i, _)| i).collect();

        let mut chosen: Option<Target> = None;
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let edit_id = egui::Id::new("switcher_query_input");
        egui::Window::new("switcher")
            .title_bar(false)
            .collapsible(false)
            // As tall as its results (a fixed height of 0 squeezed the list
            // to two rows).
            .auto_sized()
            .min_width(560.0)
            .max_width(560.0)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 90.0))
            .frame(Frame::window(&ctx.style()).fill(t.bg_secondary).inner_margin(16.0).rounding(8.0))
            .show(ctx, |ui| {
                ui.label(RichText::new(crate::i18n::tr("Search for servers, channels, messages or > commands")).font(bold_font(13.0)).color(t.header_secondary));
                ui.add_space(6.0);
                let r = ui.add(
                    TextEdit::singleline(&mut sw.query)
                        .id(edit_id)
                        .hint_text(crate::i18n::tr("Where would you like to go? (> commands, ? messages)"))
                        .desired_width(f32::INFINITY)
                        .font(FontId::proportional(18.0))
                        .margin(vec2(10.0, 10.0)),
                );
                r.request_focus();
                if std::mem::take(&mut sw.focus_end) {
                    if let Some(mut st) = TextEdit::load_state(ui.ctx(), edit_id) {
                        let end = sw.query.chars().count();
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(end))));
                        st.store(ui.ctx(), edit_id);
                    }
                }
                // The highlighted result: ↑ / ↓ move it, as in Discord, and it
                // goes back to the top when what you typed changes.
                let sel_id = egui::Id::new(SWITCHER_SEL);
                let mut sel = if r.changed() { 0 } else { ui.data(|d| d.get_temp::<usize>(sel_id)).unwrap_or(0) };
                let (up, down) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
                if down {
                    sel += 1;
                }
                if up {
                    sel = sel.saturating_sub(1);
                }
                sel = sel.min(picks.len().saturating_sub(1));
                ui.data_mut(|d| d.insert_temp(sel_id, sel));
                let sel_row = picks.get(sel).copied();
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    if let Some(Row::Item { to, .. }) = sel_row.and_then(|i| rows.get(i)) {
                        chosen = Some(*to);
                    }
                }
                ui.add_space(8.0);
                crate::ui::scroll::vertical().max_height(360.0).show(ui, |ui| {
                    for (i, row) in rows.iter().enumerate() {
                        match row {
                            Row::Header(text) => {
                                ui.add_space(6.0);
                                ui.label(RichText::new(text.to_uppercase()).font(bold_font(12.0)).color(t.header_secondary));
                                ui.add_space(2.0);
                            }
                            Row::Item { label, sub, avatar, look, to } => {
                                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let is_sel = sel_row == Some(i);
                                if resp.hovered() || (is_sel && (!q.is_empty() || sel > 0)) {
                                    ui.painter().rect_filled(rect, 4.0, t.bg_hover);
                                }
                                if is_sel && (up || down) {
                                    resp.scroll_to_me(None);
                                }
                                let av = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(22.0, 22.0));
                                match look {
                                    Look::Avatar => paint_avatar(ui, av, avatar.clone(), label),
                                    Look::Hash => super::paint_hashtag(ui.painter(), Rect::from_center_size(av.center(), vec2(18.0, 18.0)), t.text_muted),
                                    Look::Voice | Look::Thread => {
                                        let glyph = if *look == Look::Voice { icon::VOICE } else { icon::THREAD };
                                        ui.painter().text(av.center(), Align2::CENTER_CENTER, glyph, icon_font(18.0), t.text_muted);
                                    }
                                    Look::Command => {
                                        ui.painter().text(av.center(), Align2::CENTER_CENTER, icon::BOLT, icon_font(17.0), t.accent);
                                    }
                                }
                                let sub_w = ui.painter().layout_no_wrap(sub.clone(), FontId::proportional(12.0), t.text_muted).size().x.min(200.0);
                                let label_w = (rect.width() - 38.0 - sub_w - 20.0).max(80.0);
                                let galley = ui.painter().layout(label.clone(), FontId::proportional(15.0), t.header_primary, label_w);
                                ui.painter().with_clip_rect(Rect::from_min_size(pos2(rect.left() + 38.0, rect.top()), vec2(label_w, rect.height()))).galley(pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0), galley, t.header_primary);
                                ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, sub, FontId::proportional(12.0), t.text_muted);
                                if resp.clicked() {
                                    chosen = Some(*to);
                                }
                            }
                        }
                    }
                });
                // Discord's tip under the results.
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(RichText::new(crate::i18n::tr("PROTIP:")).font(bold_font(12.0)).color(Color32::from_rgb(35, 165, 90)));
                    ui.label(RichText::new(crate::i18n::tr("Start searches with @ # ! * > (commands) or ? (messages).")).size(12.0).color(t.text_muted));
                });
                // The click on "Find or start a conversation" that opened this is still
                // this frame's click: it used to close the switcher at once.
                let opened = ui.data(|d| d.get_temp::<u64>(egui::Id::new("switcher_opened"))).unwrap_or(0);
                let fresh = ui.ctx().cumulative_pass_nr() <= opened + 1;
                if !fresh && ui.input(|i| i.pointer.any_click()) && !ui.rect_contains_pointer(ui.max_rect()) {
                    close = true;
                }
            });

        if let Some(to) = chosen {
            self.close_switcher(ctx);
            match to {
                Target::Channel(id) => {
                    let guild = self.store.channels.get(&id).and_then(|c| c.guild_id);
                    self.current_guild = guild;
                    self.select_channel(Some(id));
                }
                // (Discord joins a voice channel picked here.)
                Target::Voice(id) => {
                    self.current_guild = self.store.channels.get(&id).and_then(|c| c.guild_id);
                    self.join_voice(id);
                }
                Target::User(id) => self.open_dm_with(id, String::new()),
                Target::Guild(id) => self.select_guild(Some(id)),
                Target::Action(act) => self.run_palette_action(ctx, act),
                Target::Message(channel_id, message_id) => {
                    self.friends_open = false;
                    self.jump_to(channel_id, message_id);
                }
            }
            return;
        }
        if close {
            self.close_switcher(ctx);
        } else {
            sw.rows = Some((q, rows));
            self.switcher = Some(sw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{ChannelMessages, GuildState};
    use discord::model::{Channel, Guild, Message, User};

    #[test]
    fn prefixes_pick_what_is_searched() {
        assert!(mode_of("@vic") == (Mode::Users, "vic"));
        assert!(mode_of("#gen") == (Mode::Text, "gen"));
        assert!(mode_of("!lounge") == (Mode::Voice, "lounge"));
        assert!(mode_of("*rust") == (Mode::Servers, "rust"));
        assert!(mode_of(">ghost") == (Mode::Commands, "ghost"));
        assert!(mode_of("?deploy") == (Mode::Messages, "deploy"));
        assert!(mode_of("general") == (Mode::All, "general"));
        assert_eq!(score("#general", "S", "gen"), Some(0));
        assert_eq!(score("off-general", "S", "gen"), Some(1));
        assert_eq!(score("lobby", "General Server", "gen"), Some(2));
        assert_eq!(score("lobby", "S", "gen"), None);
    }

    #[test]
    fn command_palette_matches_and_ranks_actions() {
        // Empty query returns all commands.
        let all = match_commands("");
        assert!(all.len() >= 14);
        assert!(all.iter().any(|(_, c)| c.action == PaletteAction::ToggleGhostMode));
        assert!(all.iter().any(|(_, c)| c.action == PaletteAction::ToggleZenMode));
        assert!(all.iter().any(|(_, c)| c.action == PaletteAction::ToggleEmberAccent));
        assert!(all.iter().any(|(_, c)| c.action == PaletteAction::OpenSettings(SettingsTab::AirCordUx)));

        // Exact/substring matches rank highest.
        let ghost = match_commands("ghost");
        assert_eq!(ghost.first().map(|(_, c)| c.action), Some(PaletteAction::ToggleGhostMode));

        let zen = match_commands("zen");
        assert_eq!(zen.first().map(|(_, c)| c.action), Some(PaletteAction::ToggleZenMode));

        let ember = match_commands("ember");
        assert_eq!(ember.first().map(|(_, c)| c.action), Some(PaletteAction::ToggleEmberAccent));

        // Multi-token keyword match works.
        let vault = match_commands("deleted history");
        assert_eq!(vault.first().map(|(_, c)| c.action), Some(PaletteAction::OpenSettings(SettingsTab::MessageVault)));

        // Unknown gibberish matches nothing.
        assert!(match_commands("zzzzqqqqxxxx").is_empty());
    }

    #[test]
    fn offline_message_search_filters_by_author_and_ranks_current_channel() {
        let mut store = Store::default();
        let guild_id = Id(10);
        let ch_current = Id(100);
        let ch_other = Id(200);
        store.guilds.insert(
            guild_id,
            GuildState {
                guild: Guild { id: guild_id, name: "AirCord Lab".into(), ..Default::default() },
                channels: vec![ch_current, ch_other],
            },
        );
        store.channels.insert(
            ch_current,
            Channel { id: ch_current, guild_id: Some(guild_id), name: Some("general".into()), kind: channel_kind::GUILD_TEXT, ..Default::default() },
        );
        store.channels.insert(
            ch_other,
            Channel { id: ch_other, guild_id: Some(guild_id), name: Some("builds".into()), kind: channel_kind::GUILD_TEXT, ..Default::default() },
        );

        let alice = User { id: Id(1), username: "alice_dev".into(), global_name: Some("Alice".into()), ..Default::default() };
        let bob = User { id: Id(2), username: "bob_ops".into(), global_name: Some("Bob".into()), ..Default::default() };

        let mk_msg = |id: u64, ch: Id, author: &User, content: &str| Message {
            id: Id(id),
            channel_id: ch,
            author: author.clone(),
            content: content.into(),
            timestamp: "2026-12-25T15:30:00Z".into(),
            ..Default::default()
        };

        store.messages.insert(
            ch_other,
            ChannelMessages {
                list: vec![
                    mk_msg(1001, ch_other, &alice, "deploy pipeline passed on arm64"),
                    mk_msg(1005, ch_other, &bob, "deploy failed earlier"),
                ],
                loaded: true,
                ..Default::default()
            },
        );
        store.messages.insert(
            ch_current,
            ChannelMessages {
                list: vec![
                    mk_msg(1002, ch_current, &bob, "we will deploy soon"),
                    mk_msg(1003, ch_current, &alice, "deploy is ready now"),
                ],
                loaded: true,
                ..Default::default()
            },
        );

        assert_eq!(parse_message_query(" @Alice  deploy "), (Some("alice".into()), "deploy".into()));

        // Current channel prefix match ranks before non-prefix & other channels.
        let hits = search_messages_in_store(&store, Some(ch_current), "deploy", false, 20);
        assert_eq!(hits.len(), 4);
        assert_eq!(hits[0].message_id, Id(1003));
        assert_eq!(hits[0].channel_id, ch_current);
        assert_eq!(hits[1].message_id, Id(1002));
        assert!(hits[0].sub.contains("#general · AirCord Lab"));

        // `@author` filter narrows results cleanly.
        let alice_hits = search_messages_in_store(&store, Some(ch_current), "@alice deploy", false, 20);
        assert_eq!(alice_hits.len(), 2);
        assert!(alice_hits.iter().all(|h| h.label.starts_with("Alice:")));
    }

    #[test]
    fn snippet_around_handles_case_expanding_unicode_without_panicking() {
        let dotted_i = format!("{}{}deploy", "İ".repeat(50), "x".repeat(40));
        let snippet_i = snippet_around(&dotted_i, "deploy", 88);
        assert!(snippet_i.contains("deploy"), "missing match in snippet: {snippet_i}");

        let sharp_s = format!("{}{}deploy", "ẞ".repeat(50), "x".repeat(40));
        let snippet_s = snippet_around(&sharp_s, "deploy", 88);
        assert!(snippet_s.contains("deploy"), "missing match in snippet: {snippet_s}");

        let long_mid = format!("{}deploy{}", "İ".repeat(100), "x".repeat(100));
        let snippet_mid = snippet_around(&long_mid, "deploy", 88);
        assert!(snippet_mid.contains("deploy"), "missing match in mid snippet: {snippet_mid}");
    }
}
