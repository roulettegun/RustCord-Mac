//! CompressToFit (RustCord's own, issue #375): an attachment too big for the
//! account's upload limit is made smaller before it is sent, instead of
//! Discord refusing it. The work is RustCord's (apps/rustcord/src/compress.rs);
//! this is its switch.

use crate::{Category, Plugin, PluginMeta};

pub struct CompressToFit;

impl Plugin for CompressToFit {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "CompressToFit",
            name: "CompressToFit",
            description: "Automatically shrinks oversized videos (via Apple Silicon VideoToolbox H.264/AAC) and images to fit under Discord's 10 MB upload limit before sending. Original files on disk are never modified.",
            authors: &["RustCord"],
            vencord_equivalent: None,
            default_enabled: true,
            category: Category::Media,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn enabled_by_default_and_toggleable() {
        let mut plugins = crate::Rencord::load(None);
        assert!(plugins.enabled("CompressToFit").is_some());
        let index = plugins
            .entries()
            .iter()
            .position(|p| p.meta.id == "CompressToFit")
            .unwrap();
        plugins.set_enabled(index, false);
        assert!(plugins.enabled("CompressToFit").is_none());
    }
}
