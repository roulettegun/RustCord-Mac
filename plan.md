# RustCord Mac — Next-Gen Feature Roadmap (`plan.md`)

High-impact features that official Discord still lacks (or locks behind Nitro/bots), designed specifically for **RustCord Mac**'s native Rust + Apple Silicon architecture (`egui`, `AVFoundation`, `VideoToolbox`, `ScreenCaptureKit`).

---

## Feature 1: Anti-Delete & Edit History Vault (Local Message Logger)

**The Discord Problem:** Official Discord permanently wipes deleted messages and overwrites edits with zero history. Important links, addresses, receipts, or context disappear the second someone hits delete.

**What RustCord Mac Adds:**
- **Inline Deleted Preservation:** When `MessageDelete` or `MessageDeleteBulk` arrives from the Gateway, RustCord keeps the message in memory (and optional local log) instead of erasing it, rendering it with a subtle red tint, strikethrough option, and a quiet `(deleted · 14:22)` badge — preserving text, embeds, and cached image thumbnails.
- **Collapsible Edit Diffs:** When `MessageUpdate` changes message content, store the previous revision in `edit_history: Vec<MessageRevision>` and show older versions cleanly above the current text (muted, collapsible) so you can see exactly what changed.
- **Controls & Privacy:** Toggle globally or per-server/DM in **Settings → RustCord → Message Vault**, with one-click **Purge Vault** and JSON/Markdown export.

**Implementation Touchpoints:**
- [store.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/store.rs): Add `deleted_at: Option<String>` and `edit_history: Vec<(String, String)>` side-table keyed by `(ChannelId, MessageId)`; intercept `MessageDelete`, `MessageDeleteBulk`, and `MessageUpdate`.
- [chat.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/chat.rs): Render deleted tint/badge and expandable edit revisions cleanly on the 4px grid.
- [settings.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/settings.rs): Add **Message Vault** toggle, retention cap, and purge button.

---

## Feature 2: Instant Native Voice & Go Live Recorder + 30s Clip Buffer

**The Discord Problem:** Discord has no built-in way to record a voice call or a friend's screen share. Users have to spin up OBS (heavy CPU/RAM) or invite Craig Bot (announces itself in the channel and only works in servers, never DMs).

**What RustCord Mac Adds:**
- **One-Click Call & Stream Recording:** Record any DM call, voice channel, or watched Go Live stream directly to `~/Movies/RustCord Clips/` as `.m4a` (AAC audio) or `.mp4` (hardware H.264 + AAC) with zero extra CPU load by tapping the already-decoded PCM and VideoToolbox streams.
- **Retroactive 30-Second Clip Buffer (`Cmd+Shift+S`):** Keeps a rolling low-memory ring buffer of the last 30–60 seconds of voice audio (and optionally active watched stream) so you can hit one shortcut *after* something funny happens and save it instantly.
- **Optional Per-Speaker Tracks:** Option to write your mic and remote speakers as separate audio tracks for clean editing.

**Implementation Touchpoints:**
- [voice_call.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/voice_call.rs) & `crates/voice`: Tap mixed/per-SSRC 48kHz PCM frames into a lock-free ring buffer.
- [video_macos.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/video_macos.rs) & [golive.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/golive.rs): Mux compressed H.264 NALUs + AAC into `.mp4` via `AVAssetWriter` (no re-encoding).
- [call.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/call.rs): Add quiet Record (`●`) and Save Clip (`30s`) controls to the voice/stream bar with live elapsed timer.

---

## Feature 3: Ghost Mode (Silent Typing + Peek Without Reading)

**The Discord Problem:** Official Discord broadcasts `"User is typing..."` on the very first keystroke and immediately clears unread/notification states the instant you click into a DM or channel — making it impossible to read quietly or draft a reply without pressure.

**What RustCord Mac Adds:**
- **Silent Typing:** Drops outgoing `POST /channels/{id}/typing` calls completely while keeping normal message sending intact.
- **Peek Without Reading (Manual Ack):** Suppresses automatic `AckMessage` when opening a channel or DM; shows a subtle floating **"Mark as Read"** pill at the top of the message list so you decide when a conversation is marked read (or auto-acks only when you send a reply).
- **Quick Toggle:** Single ghost icon in the bottom-left user panel (`apps/rustcord/src/ui/sidebar.rs`) + hotkey (`Cmd+Shift+G`) with clear active indicator.

**Implementation Touchpoints:**
- [typing_signal.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/typing_signal.rs): Short-circuit typing emission when `ghost_silent_typing` is enabled.
- [app.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/app.rs) & [backend.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/backend.rs): Gate `Command::Ack` behind `!ghost_no_ack` unless explicitly triggered.
- [sidebar.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/sidebar.rs) & [chat.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/chat.rs): Ghost status toggle and manual "Mark as Read" bar.

---

## Feature 4: Hardware VideoToolbox Auto-Compressor (Beat the 10 MB Cap)

**The Discord Problem:** Almost every macOS screen recording or iPhone clip exceeds Discord's 10 MB free upload limit. Official Discord just throws a "Your files are too powerful" Nitro upsell wall, forcing users to open HandBrake or sketchy web compressors.

**What RustCord Mac Adds:**
- **Instant Target-Size Hardware Transcode:** When you drag/drop or paste a video > 9.5 MB into the composer, RustCord Mac calculates the exact target bitrate from clip duration (`target_bits = 9.4 MB * 8 / duration_sec`) and uses Apple Silicon's hardware **VideoToolbox (`VTCompressionSession`)** to shrink it under 10 MB in ~1–3 seconds right inside the app.
- **Smart Image Shrink:** Automatically downscales/re-encodes oversized PNG/HEIC/RAW images to crisp WebP/JPEG under the limit without stripping aspect ratio.
- **Zero Friction UX:** Shows a compact **"Shrink to 9.5 MB"** button (with auto-compress toggle in Settings) directly on the oversized attachment pill in the composer.

**Implementation Touchpoints:**
- [compress.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/compress.rs) & `apps/rustcord/src/compress/`: Add macOS `AVAssetExportSession` / `VideoToolbox` target-bitrate hardware encoder path.
- [compose_tools.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/compose_tools.rs) & [chat.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/chat.rs): Detect > 9.5 MB pending attachments and show inline compress action + progress bar.

---

## Feature 5: Split-View Multi-Chat (2 Channels / DMs Side-by-Side)

**The Discord Problem:** Official Discord only lets you view one channel or DM at a time. Watching a live server chat while replying to a DM means constant tab-switching and losing scroll position.

**What RustCord Mac Adds:**
- **Native Side-by-Side Split (`Cmd+Click` or Right-Click → Open in Split View):** Pin any second channel or DM into a resizable right-hand chat column inside the same window — complete with its own independent scroll state, message list, and composer.
- **Fast Keyboard Controls:** `Cmd+\` toggles split view, `Cmd+Shift+\` swaps left/right panes, and dragging the center hairline resizes the split smoothly (just like the upgraded Inspect Element splitter).

**Implementation Touchpoints:**
- [app.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/app.rs): Add `split_channel: Option<Id>`, `split_width: f32`, and independent draft/scroll state for the secondary pane.
- [chat.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/chat.rs) & [sidebar.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/sidebar.rs): Refactor chat pane to accept `channel_id: Id` cleanly and render both panes side-by-side when active.
- [channel_menu.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/channel_menu.rs): Add **"Open in Split View"** context menu item.

---

## Feature 6: Keyword Radar & Local Aliases (Alerts Without `@pings`)

**The Discord Problem:** You only get notified when someone explicitly `@mentions` you. If someone mentions your name, your project, a drop, or a topic in a busy server without pinging you, you completely miss it. And you can't locally rename cluttered server/channel names.

**What RustCord Mac Adds:**
- **Keyword Radar:** Define custom keywords or regex rules (global or per-server). Whenever a live message matches, RustCord fires a native macOS notification and logs the jump-link in a dedicated **Radar** tab inside the Inbox (`apps/rustcord/src/ui/inbox.rs`).
- **Local Server / Channel / DM Aliases:** Right-click any server, channel, or DM → **"Local Rename"** to give it a clean personal label (stored locally, never synced to Discord).

**Implementation Touchpoints:**
- [store.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/store.rs) & [saved.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/saved.rs): Match incoming `MessageCreate` against compiled keyword rules and persist local aliases in config JSON.
- [inbox.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/inbox.rs): Add **Radar** tab with one-click jump-to-message.
- [guild_menu.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/guild_menu.rs) & [channel_menu.rs](file:///Users/revanveroka/Downloads/RustCord-0.4.53/apps/rustcord/src/ui/channel_menu.rs): Add **"Local Rename"** action.

---

## Recommended Build Order

| Phase | Feature | Effort | User Value |
| :--- | :--- | :--- | :--- |
| **Phase 1** | **Ghost Mode** (Silent Typing + Peek Without Reading) | Low | Instant daily utility, ~100 LOC |
| **Phase 2** | **Anti-Delete & Edit History Vault** | Medium | #1 most-requested Discord client feature |
| **Phase 3** | **Hardware VideoToolbox 10 MB Auto-Compressor** | Medium | Kills Nitro upload paywall natively on Apple Silicon |
| **Phase 4** | **Split-View Multi-Chat** | Medium | True desktop power-user upgrade |
| **Phase 5** | **Voice & Go Live Recorder + 30s Clip Buffer** | High | Replaces OBS + Craig Bot with zero overhead |
| **Phase 6** | **Keyword Radar & Local Aliases** | Low–Med | Never miss unpinged mentions |

> **Signing Note:** Keep signing every build with your persistent Apple Development identity (`059FD44C83B178C95D47C7878EFCE30E0F7EDB12`) so macOS Keychain **"Always Allow"** stays permanent across all future feature builds.
