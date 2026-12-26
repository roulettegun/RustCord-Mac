//! Persistent local Message Vault for RustCord Mac.
//!
//! Captures deleted and edited messages to `<config_dir>/message_vault.json` so
//! history survives restarts, can be searched across all servers and DMs, and
//! can be exported to Markdown or JSON.

use chrono::Local;
use discord::model::{Id, Message};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const MAX_ENTRIES: usize = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VaultKind {
    Deleted,
    Edited,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VaultEntry {
    pub kind: VaultKind,
    pub captured_at: String,
    pub guild_id: Option<u64>,
    pub guild_name: String,
    pub channel_id: u64,
    pub channel_name: String,
    pub message_id: u64,
    pub author_id: u64,
    pub author_name: String,
    pub old_content: String,
    pub new_content: Option<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct VaultFile {
    enabled: bool,
    entries: Vec<VaultEntry>,
}

pub struct MessageVault {
    pub enabled: bool,
    pub entries: Vec<VaultEntry>,
    pub search: String,
    /// 0 = All, 1 = Deleted, 2 = Edited
    pub filter: u8,
}

impl Default for MessageVault {
    fn default() -> Self {
        Self {
            enabled: true,
            entries: Vec::new(),
            search: String::new(),
            filter: 0,
        }
    }
}

impl MessageVault {
    fn path() -> Option<PathBuf> {
        crate::paths::config_dir().map(|d| d.join("message_vault.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        match serde_json::from_str::<VaultFile>(&raw) {
            Ok(file) => Self {
                enabled: file.enabled,
                entries: file.entries,
                search: String::new(),
                filter: 0,
            },
            Err(e) => {
                log::warn!("vault: could not parse {}: {e}", path.display());
                Self::default()
            }
        }
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let payload = VaultFile {
            enabled: self.enabled,
            entries: self.entries.clone(),
        };
        let Ok(json) = serde_json::to_string(&payload) else { return };
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.save();
        }
    }

    pub fn record_delete(
        &mut self,
        msg: &Message,
        guild_id: Option<Id>,
        guild_name: String,
        channel_name: String,
    ) {
        if !self.enabled || msg.meta.pending {
            return;
        }
        let attachments: Vec<String> = msg
            .attachments
            .iter()
            .map(|a| {
                if a.url.is_empty() {
                    a.filename.clone()
                } else {
                    format!("{} ({})", a.filename, a.url)
                }
            })
            .collect();
        if msg.content.trim().is_empty() && attachments.is_empty() {
            return;
        }
        // Avoid duplicate delete records for the same message ID.
        if self
            .entries
            .iter()
            .any(|e| e.kind == VaultKind::Deleted && e.message_id == msg.id.0)
        {
            return;
        }
        self.push(VaultEntry {
            kind: VaultKind::Deleted,
            captured_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            guild_id: guild_id.map(|g| g.0),
            guild_name,
            channel_id: msg.channel_id.0,
            channel_name,
            message_id: msg.id.0,
            author_id: msg.author.id.0,
            author_name: msg.display_name().to_string(),
            old_content: msg.content.clone(),
            new_content: None,
            attachments,
        });
    }

    pub fn record_edit(
        &mut self,
        old: &Message,
        new: &Message,
        guild_id: Option<Id>,
        guild_name: String,
        channel_name: String,
    ) {
        if !self.enabled || old.meta.pending || old.content == new.content {
            return;
        }
        self.push(VaultEntry {
            kind: VaultKind::Edited,
            captured_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            guild_id: guild_id.map(|g| g.0),
            guild_name,
            channel_id: old.channel_id.0,
            channel_name,
            message_id: old.id.0,
            author_id: old.author.id.0,
            author_name: old.display_name().to_string(),
            old_content: old.content.clone(),
            new_content: Some(new.content.clone()),
            attachments: Vec::new(),
        });
    }

    fn push(&mut self, entry: VaultEntry) {
        self.entries.insert(0, entry);
        if self.entries.len() > MAX_ENTRIES {
            self.entries.truncate(MAX_ENTRIES);
        }
        self.save();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    pub fn counts(&self) -> (usize, usize) {
        let mut del = 0;
        let mut ed = 0;
        for e in &self.entries {
            match e.kind {
                VaultKind::Deleted => del += 1,
                VaultKind::Edited => ed += 1,
            }
        }
        (del, ed)
    }

    pub fn export_markdown(&self) -> String {
        let mut out = String::from("# AirCord — Message Vault Export\n\n");
        for e in &self.entries {
            let tag = match e.kind {
                VaultKind::Deleted => "DELETED",
                VaultKind::Edited => "EDITED",
            };
            out.push_str(&format!(
                "### [{tag}] {} — {} ({} / #{})\n",
                e.author_name, e.captured_at, e.guild_name, e.channel_name
            ));
            match e.kind {
                VaultKind::Deleted => {
                    out.push_str(&format!("{}\n", e.old_content));
                    for a in &e.attachments {
                        out.push_str(&format!("- Attachment: {a}\n"));
                    }
                }
                VaultKind::Edited => {
                    out.push_str(&format!("- **Before:** {}\n", e.old_content));
                    out.push_str(&format!(
                        "- **After:** {}\n",
                        e.new_content.as_deref().unwrap_or("")
                    ));
                }
            }
            out.push('\n');
        }
        out
    }

    pub fn export_json(&self) -> String {
        serde_json::to_string_pretty(&self.entries).unwrap_or_else(|_| "[]".to_string())
    }
}
