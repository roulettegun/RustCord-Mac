//! Settings → AirCord → AirCord UX: high-impact UX preferences, Focus Mode,
//! Command Palette / Offline Message Search, Composer, and Privacy toggles.

use super::settings::{note, section, toggle_row};
use crate::app::RustCord;
use crate::style::Theme;
use eframe::egui::Ui;

impl RustCord {
    pub(super) fn aircord_ux_tab(&mut self, ui: &mut Ui, t: &Theme) {
        section(ui, t, 0, "Appearance & Focus");
        note(
            ui,
            t,
            "Customise AirCord's Ember look and distraction-free Focus / Zen Mode.",
        );
        if let Some(v) = toggle_row(
            ui,
            t,
            "AirCord Ember Accent (#F04E23)",
            "Override the accent colour with AirCord Ember orange (#F04E23) whenever RGB hue cycling is off.",
            self.prefs.ember_accent,
        ) {
            self.prefs.ember_accent = v;
            self.save_prefs();
            self.apply_theme();
        }
        if let Some(v) = toggle_row(
            ui,
            t,
            "Focus / Zen Mode (⌘⇧F)",
            "Hide the server rail, channel sidebar, member list, and user panel to focus purely on chat.",
            self.prefs.zen_mode,
        ) {
            self.prefs.zen_mode = v;
            self.save_prefs();
        }

        section(ui, t, 1, "Command Palette & Search");
        note(
            ui,
            t,
            "Press ⌘K for Quick Switcher, ⌘⇧P (or >) for Command Actions, and ? for instant in-memory message search.",
        );
        if let Some(v) = toggle_row(
            ui,
            t,
            "Search loaded messages in Cmd+K",
            "Include instant in-memory matches across loaded channels and DMs in default Cmd+K search (supports @author filters).",
            self.prefs.cmd_k_search_messages,
        ) {
            self.prefs.cmd_k_search_messages = v;
            self.save_prefs();
        }

        section(ui, t, 2, "Chat & Composer");
        if let Some(v) = toggle_row(
            ui,
            t,
            "Show timestamps on grouped messages",
            "Always display compact timestamps in the 40 px left gutter for grouped messages without needing to hover.",
            self.prefs.always_show_timestamps,
        ) {
            self.prefs.always_show_timestamps = v;
            self.save_prefs();
        }
        if let Some(v) = toggle_row(
            ui,
            t,
            "Show seconds in message timestamps",
            "Include seconds in message header and gutter timestamps (e.g. 5:51:23 PM).",
            self.prefs.show_seconds_in_timestamps,
        ) {
            self.prefs.show_seconds_in_timestamps = v;
            self.save_prefs();
        }
        if let Some(v) = toggle_row(
            ui,
            t,
            "Show character counter in message box",
            "Display a live character counter above the message box, highlighting in AirCord Ember at 80% and red past the limit.",
            self.prefs.composer_char_counter,
        ) {
            self.prefs.composer_char_counter = v;
            self.save_prefs();
        }
        let send_desc = if cfg!(target_os = "macos") {
            "Plain Enter inserts a newline; press Cmd+Enter to send a message or save an edit."
        } else {
            "Plain Enter inserts a newline; press Ctrl+Enter to send a message or save an edit."
        };
        if let Some(v) = toggle_row(
            ui,
            t,
            "Require Cmd+Enter to send (Enter inserts newline)",
            send_desc,
            self.prefs.cmd_enter_to_send,
        ) {
            self.prefs.cmd_enter_to_send = v;
            self.save_prefs();
        }

        section(ui, t, 3, "Privacy & Links");
        if let Some(v) = toggle_row(
            ui,
            t,
            "Skip \"Leaving AirCord\" external link prompt",
            "Open external HTTP(S) links straight in your browser without asking for confirmation.",
            self.prefs.skip_external_link_warning,
        ) {
            self.prefs.skip_external_link_warning = v;
            self.save_prefs();
        }
        if let Some(v) = toggle_row(
            ui,
            t,
            "Hide blocked & ignored users' messages",
            "Completely hide messages from blocked or ignored users instead of showing collapsed placeholder bars.",
            self.prefs.hide_blocked_messages,
        ) {
            self.prefs.hide_blocked_messages = v;
            self.save_prefs();
        }
        if let Some(v) = toggle_row(
            ui,
            t,
            "Start in Ghost Mode",
            "Automatically activate Ghost Mode (suppress typing indicators and automatic read receipts) when AirCord launches.",
            self.prefs.ghost_mode_on_startup,
        ) {
            self.prefs.ghost_mode_on_startup = v;
            self.save_prefs();
        }
    }
}
