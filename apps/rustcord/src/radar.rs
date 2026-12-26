//! Keyword Radar & Local Aliases for RustCord Mac.
//!
//! - **Keyword Radar**: watches incoming `MESSAGE_CREATE` events across all servers
//!   and DMs for user-defined keywords (even without `@pings`), logs jumpable hits,
//!   and fires native macOS notifications.
//! - **Local Aliases**: private local-only renames for any server, channel, or DM,
//!   cached in a lock-fast global map so every UI label reflects them instantaneously.
//!
//! Persisted locally to `<config_dir>/radar_aliases.json`.

use chrono::Local;
use discord::model::{Id, Message};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

const MAX_HITS: usize = 500;

#[derive(Default)]
struct AliasCache {
    guilds: HashMap<u64, String>,
    channels: HashMap<u64, String>,
}

static ALIASES: OnceLock<RwLock<AliasCache>> = OnceLock::new();

fn cache() -> &'static RwLock<AliasCache> {
    ALIASES.get_or_init(|| RwLock::new(AliasCache::default()))
}

pub fn guild_alias(id: Id) -> Option<String> {
    cache().read().ok()?.guilds.get(&id.0).cloned()
}

pub fn channel_alias(id: Id) -> Option<String> {
    cache().read().ok()?.channels.get(&id.0).cloned()
}

fn sync_cache(guilds: &HashMap<u64, String>, channels: &HashMap<u64, String>) {
    if let Ok(mut c) = cache().write() {
        c.guilds = guilds.clone();
        c.channels = channels.clone();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RadarHit {
    pub keyword: String,
    pub captured_at: String,
    pub guild_id: Option<u64>,
    pub guild_name: String,
    pub channel_id: u64,
    pub channel_name: String,
    pub message_id: u64,
    pub author_name: String,
    pub content: String,
}

#[derive(Clone, Debug)]
pub struct AliasDialog {
    pub is_guild: bool,
    pub id: Id,
    pub original: String,
    pub draft: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RadarFile {
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default = "default_true")]
    notify_macos: bool,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    hits: Vec<RadarHit>,
    #[serde(default)]
    guild_aliases: HashMap<u64, String>,
    #[serde(default)]
    channel_aliases: HashMap<u64, String>,
}

fn default_true() -> bool {
    true
}

pub struct RadarState {
    pub enabled: bool,
    pub notify_macos: bool,
    pub keywords: Vec<String>,
    pub hits: Vec<RadarHit>,
    pub guild_aliases: HashMap<u64, String>,
    pub channel_aliases: HashMap<u64, String>,
    pub new_keyword: String,
    pub search: String,
}

impl Default for RadarState {
    fn default() -> Self {
        Self {
            enabled: true,
            notify_macos: true,
            keywords: Vec::new(),
            hits: Vec::new(),
            guild_aliases: HashMap::new(),
            channel_aliases: HashMap::new(),
            new_keyword: String::new(),
            search: String::new(),
        }
    }
}

impl RadarState {
    fn path() -> Option<PathBuf> {
        crate::paths::config_dir().map(|d| d.join("radar_aliases.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        match serde_json::from_str::<RadarFile>(&raw) {
            Ok(f) => {
                sync_cache(&f.guild_aliases, &f.channel_aliases);
                Self {
                    enabled: f.enabled,
                    notify_macos: f.notify_macos,
                    keywords: f.keywords,
                    hits: f.hits,
                    guild_aliases: f.guild_aliases,
                    channel_aliases: f.channel_aliases,
                    new_keyword: String::new(),
                    search: String::new(),
                }
            }
            Err(e) => {
                log::warn!("radar: could not parse {}: {e}", path.display());
                Self::default()
            }
        }
    }

    pub fn save(&self) {
        sync_cache(&self.guild_aliases, &self.channel_aliases);
        let Some(path) = Self::path() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = RadarFile {
            enabled: self.enabled,
            notify_macos: self.notify_macos,
            keywords: self.keywords.clone(),
            hits: self.hits.clone(),
            guild_aliases: self.guild_aliases.clone(),
            channel_aliases: self.channel_aliases.clone(),
        };
        let Ok(json) = serde_json::to_string_pretty(&file) else { return };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub fn add_keyword(&mut self, raw: &str) -> bool {
        let kw = raw.trim().to_string();
        if kw.is_empty() {
            return false;
        }
        let lower = kw.to_lowercase();
        if self.keywords.iter().any(|k| k.to_lowercase() == lower) {
            return false;
        }
        self.keywords.push(kw);
        self.save();
        true
    }

    pub fn remove_keyword(&mut self, index: usize) {
        if index < self.keywords.len() {
            self.keywords.remove(index);
            self.save();
        }
    }

    pub fn clear_hits(&mut self) {
        self.hits.clear();
        self.save();
    }

    pub fn set_guild_alias(&mut self, id: Id, alias: &str) {
        let trimmed = alias.trim();
        if trimmed.is_empty() {
            self.guild_aliases.remove(&id.0);
        } else {
            self.guild_aliases.insert(id.0, trimmed.to_string());
        }
        self.save();
    }

    pub fn set_channel_alias(&mut self, id: Id, alias: &str) {
        let trimmed = alias.trim();
        if trimmed.is_empty() {
            self.channel_aliases.remove(&id.0);
        } else {
            self.channel_aliases.insert(id.0, trimmed.to_string());
        }
        self.save();
    }

    /// Check an incoming live message against all watched keywords.
    /// Supports plain case-insensitive substring match or `word:<term>` for whole-word match.
    pub fn check_message(
        &mut self,
        msg: &Message,
        me: Option<Id>,
        guild_id: Option<Id>,
        guild_name: String,
        channel_name: String,
    ) -> Option<RadarHit> {
        if !self.enabled || self.keywords.is_empty() || Some(msg.author.id) == me {
            return None;
        }
        if msg.content.trim().is_empty() {
            return None;
        }
        let haystack = msg.content.to_lowercase();
        let matched = self.keywords.iter().find(|rule| {
            let r = rule.trim();
            if let Some(word) = r.strip_prefix("word:").or_else(|| r.strip_prefix("WORD:")) {
                let needle = word.trim().to_lowercase();
                !needle.is_empty() && matches_whole_word(&haystack, &needle)
            } else {
                let needle = r.to_lowercase();
                !needle.is_empty() && haystack.contains(&needle)
            }
        })?;

        let hit = RadarHit {
            keyword: matched.clone(),
            captured_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            guild_id: guild_id.map(|g| g.0),
            guild_name,
            channel_id: msg.channel_id.0,
            channel_name,
            message_id: msg.id.0,
            author_name: msg.display_name().to_string(),
            content: msg.content.clone(),
        };
        self.hits.insert(0, hit.clone());
        if self.hits.len() > MAX_HITS {
            self.hits.truncate(MAX_HITS);
        }
        self.save();
        Some(hit)
    }
}

fn matches_whole_word(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let left_ok = idx == 0
            || haystack[..idx]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        let right_ok = end == haystack.len()
            || haystack[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if left_ok && right_ok {
            return true;
        }
        start = idx + needle.len();
    }
    false
}
