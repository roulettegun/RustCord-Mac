# RustCord Mac Full-Parity Fix Plan

## Goal
Bring RustCord Mac `0.4.53` to full feature parity with Windows/Linux and original Discord:
1. **Watch Videos**: Decode and play MP4/MOV/WebM video attachments, GIFV embeds (Tenor/Giphy/Klipy), video thumbnails, and inline video audio natively on macOS.
2. **Screen Share (Go Live)**: Full display and window screen sharing with system/app audio capture and hardware-accelerated H.264 encode/decode on macOS.
3. **Missing Original Discord Features on macOS**: Desktop notifications, menu bar tray icon, global keybinds (Push-to-Talk / Mute / Deafen), Launch at Login / Start Minimized, stable cameras (graduated from Experimental), CompressToFit video transcoding, and Video Quests.

## Environment & Prerequisites
- **Target OS**: macOS 12.3+ (tested on macOS 26.7.2, Apple Silicon / Universal).
- **Toolchain Check**: `Cargo.toml` declares `rust-version = "1.98"` while the current environment has `rustc 1.88.0`. Phase 0 will verify whether `rustup update` is needed or if workspace crates build cleanly on the installed toolchain.
- **Native Frameworks (Zero external C/GStreamer/FFmpeg dependencies)**:
  - `AVFoundation` + `CoreMedia` + `CoreVideo` (already partially in `crates/voice/Cargo.toml`)
  - `ScreenCaptureKit` (macOS 12.3+ display/window video + system/per-app audio capture)
  - `VideoToolbox` (hardware H.264 encode & decode)
  - `UserNotifications` (native macOS desktop notifications)
  - `ServiceManagement` / LaunchAgents (Launch at Login)
  - `CoreGraphics` / `AppKit` (`NSStatusBar`, `CGEventTap` for global keybinds)

---

## Phase 1: Native Video Playback on macOS ("See Videos")
Currently `apps/rustcord/src/video.rs` gates `decode_mp4`, inline video playback, and audio extraction to `#[cfg(any(windows, target_os = "linux"))]`. On macOS, `decode_mp4` returns an error.

### Files to Add / Modify
- **[MODIFY] `apps/rustcord/Cargo.toml`**
  - Add `objc2-av-foundation`, `objc2-core-media`, `objc2-core-video` under `[target.'cfg(target_os = "macos")'.dependencies]` (matching the versions already in `crates/voice/Cargo.toml`).
- **[NEW] `apps/rustcord/src/video_macos.rs`**
  - Implement `decode_mp4_macos(bytes: &[u8], limits: (usize, usize, usize)) -> Result<Clip, String>` using `AVURLAsset` (backed by a temporary memory-mapped or temp file deleted on drop) + `AVAssetReader` + `AVAssetReaderTrackOutput` (`kCVPixelFormatType_32BGRA`).
  - Implement frame downscaling to `(max_w, max_h)` and frame-skipping to `max_frames`, matching the Windows/Linux `Collected` pipeline.
  - Implement streaming inline video player backend (video frames + seeking + `AVAssetReaderTrackOutput` Linear PCM audio track fed into RustCord Mac's existing `rodio` playback pipeline).
  - Implement single-frame still extraction for video attachment thumbnails.
- **[MODIFY] `apps/rustcord/src/video.rs`**
  - Update `#[cfg(any(windows, target_os = "linux"))]` gates to include `target_os = "macos"`.
  - Dispatch macOS calls to `video_macos`.
  - Remove the stub `decode_mp4` error on macOS.

---

## Phase 2: Screen Sharing (Go Live) & Hardware Video on macOS
Currently `crates/voice/src/screen.rs` restricts macOS to `SourceId::Camera(_)` only, and `crates/voice` lacks macOS screen capture, macOS system audio capture, and VideoToolbox hardware H.264 encode/decode.

### Files to Add / Modify
- **[MODIFY] `crates/voice/Cargo.toml`**
  - Under `[target.'cfg(target_os = "macos")'.dependencies]`, add `objc2-screen-capture-kit` (or minimal FFI bindings to `ScreenCaptureKit.framework` & `VideoToolbox.framework` while keeping `unsafe_code` isolated or audited per workspace policy).
- **[NEW] `crates/voice/src/screen/capture_macos.rs`**
  - Enumerate displays (`SourceId::Display(cg_display_id)`) and shareable windows (`SourceId::Window(cg_window_id)`) via `SCShareableContent`.
  - Check/request Screen Recording permission (`CGPreflightScreenCaptureAccess` / `CGRequestScreenCaptureAccess`).
  - Configure `SCStream` with `SCContentFilter` (display or window), target resolution, FPS, cursor visibility, and `kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange` (NV12) or `32BGRA`.
  - Deliver captured video frames into the existing `screen.rs` encode/preview loop.
- **[NEW] `crates/voice/src/screen/audio_macos.rs`**
  - Enable `SCStreamConfiguration.capturesAudio = true` and `excludesCurrentProcessAudio = true` (macOS 13+) to capture system or per-application audio at 48 kHz stereo float PCM and feed `audio_send`.
  - Support dynamic audio toggle and per-app audio selection matching Windows/Linux.
- **[NEW] `crates/voice/src/video_encode_macos.rs`**
  - Hardware H.264 encoder via `VideoToolbox` (`VTCompressionSessionCreate`, `kVTProfileLevel_H264_Baseline_AutoLevel` / `Main`, real-time low-latency mode, dynamic bitrate updates, on-demand IDR keyframes for PLI).
  - Automatic fallback to bundled `openh264` if hardware session creation fails.
- **[NEW] `crates/voice/src/video_decode_macos.rs`**
  - Hardware H.264 decoder via `VideoToolbox` (`VTDecompressionSessionCreate`) for watched Go Live streams and remote cameras, with automatic fallback to `openh264`.
- **[MODIFY] `crates/voice/src/screen.rs` & `crates/voice/src/video_receive.rs`**
  - Enable `SourceId::Display` and `SourceId::Window` on `target_os = "macos"` in `Worker::start` and `list_sources`.
  - Wire `video_encode_macos` and `video_decode_macos` into the `hardware` encoder/decoder tier.
- **[MODIFY] `apps/rustcord/src/ui/` & `apps/rustcord/src/voice_call.rs`**
  - Enable the Go Live picker modal (Screens / Applications tabs, resolution, FPS, audio toggle) on macOS.
  - Display a clear permission helper banner if macOS Screen Recording permission has not been granted.

---

## Phase 3: Missing Original Discord Features on macOS

### 3.1 Desktop Notifications
- **[MODIFY] `apps/rustcord/src/tray.rs`** (or new `apps/rustcord/src/notifications_macos.rs`)
  - Implement native macOS notifications via `UNUserNotificationCenter` (fallback to `NSUserNotification` / `osascript` if running unbundled during dev).
  - Include sender avatar/title/body, DND/streamer-mode suppression, and click-to-focus + jump-to-channel routing.

### 3.2 Menu Bar Icon (Tray) & Window Close Behavior
- **[MODIFY] `apps/rustcord/src/tray.rs`**
  - Add `NSStatusBar::systemStatusBar().statusItemWithLength(...)` with RustCord Mac icon, unread indicator, and menu (Open RustCord Mac, Mute, Deafen, Status selector, Quit).
  - Support "Minimize to Menu Bar" setting on macOS.

### 3.3 Global Keybinds (Push-to-Talk, Toggle Mute/Deafen, etc.)
- **[NEW] `apps/rustcord/src/keybinds_macos.rs`**
  - Implement background keybind listener using `CGEventTapCreate` / `NSEvent::addGlobalMonitorForEventsMatchingMask` so Push-to-Talk and global Discord shortcuts work while other apps are focused.
  - Check `AXIsProcessTrusted` / Input Monitoring permission and surface a one-click prompt to System Settings if needed.
- **[MODIFY] `apps/rustcord/src/ui/settings.rs`**
  - Enable the Keybinds settings tab and recorder on macOS.

### 3.4 Launch at Login & Start Minimized
- **[MODIFY] `apps/rustcord/src/autostart.rs`**
  - Implement macOS `opens_at_login()` and `set(enabled, minimized)` using `~/Library/LaunchAgents/app.rustcord.plist` (or `SMAppService` when bundled as `.app`), passing `--start-minimized` when configured.
  - Enable `started_minimized()` on macOS.
- **[MODIFY] `apps/rustcord/src/ui/settings.rs`**
  - Unhide "Open RustCord Mac at Login" and "Start Minimized" toggles on macOS.

### 3.5 Cameras on macOS (Graduate from Experimental)
- **[MODIFY] `apps/rustcord/src/ui/settings.rs` & `apps/rustcord/src/ui/chat.rs`**
  - Enable macOS cameras by default (remove `self.prefs.experiments.macos_cameras` gate).
  - Connect `camera_macos.rs` to the new `video_encode_macos` VideoToolbox pipeline.

### 3.6 CompressToFit Video Transcoding
- **[NEW] `apps/rustcord/src/compress/video_macos.rs`**
  - Implement H.264/AAC MP4 transcoding using `AVAssetReader` + `AVAssetWriter` targeting the exact Discord upload size limit (10 MB / 50 MB / 500 MB).
- **[MODIFY] `apps/rustcord/src/compress.rs`**
  - Enable `Kind::Video` on `target_os = "macos"`.

### 3.7 Video Quests
- **[MODIFY] `apps/rustcord/src/quest_video.rs`**
  - Enable video quest playback on macOS using the Phase 1 AVFoundation video player.

### 3.8 Electron-Style Inspect Element / DevTools (`Cmd+Option+I`)
RustCord Mac is native Rust (`egui` + `wry`), not Electron, so we add a lightweight, toggleable native DevTools drawer/window triggered by `Cmd+Option+I` on macOS (`Ctrl+Shift+I` elsewhere):
- **[NEW] `apps/rustcord/src/devtools.rs`**
  - **Shortcut**: Intercept `Cmd+Option+I` (`egui::Modifiers::COMMAND | egui::Modifiers::ALT` + `Key::I`) globally in the main app update loop.
  - **Element Inspector**: Hover/click picker mode that highlights the hovered `egui` widget bounds (like Electron's DevTools overlay) and displays its bounding rect, theme/style colors, font, and underlying Discord object metadata (channel ID, message ID, user ID, guild ID, raw JSON payload).
  - **Network & Gateway Tab**: Live viewer for Discord REST requests (`crates/discord/src/reqlog.rs`) and Gateway events/opcodes.
  - **Console / State Tab**: Live `rustcord.log` tail, memory/FPS stats, active Rencord plugins, and quick-copy JSON/IDs.
  - **WebView DevTools Hook**: When a `wry` WebView (login or embedded view) is open, also expose `webview.open_devtools()` so embedded web content can be inspected with real WebKit Inspector.
- **[MODIFY] `apps/rustcord/src/app.rs` & `apps/rustcord/src/ui/mod.rs`**
  - Wire `Cmd+Option+I` shortcut, element-picker highlight overlay, and the docked/floating DevTools panel.

---

## Phase 4: Remaster — Better Than Every Discord Fork
Go beyond parity with official Discord, Vesktop, ArmCord, Legcord, and Ripcord by leveraging native Rust + Apple Silicon/macOS frameworks:

### 4.1 Zero-Copy GPU Video & ProMotion 120Hz Pipeline
- **Direct GPU Texture Path**: Upload `CVPixelBuffer` (`IOSurface`) frames directly to GPU textures where supported, eliminating CPU-side copies during 60 fps Go Live streams and inline 4K video playback.
- **ProMotion 120Hz & Ultra-Low Idle**: Adaptive frame pacing that hits 120 fps during scrolling/animations while keeping idle RAM ~50 MB and idle CPU <1% (vs 600+ MB on Electron forks).

### 4.2 Native macOS Craft & Apple Silicon Polish
- **True Frosted-Glass Vibrancy**: Native `NSVisualEffectView` (`HUDWindow` / `Sidebar` material) behind the server/channel rail with integrated macOS traffic-light titlebar.
- **Native macOS Integrations**: QuickLook (`QLPreviewPanel`) spacebar preview for attachments, native macOS Share Sheet, Continuity Camera (iPhone as webcam via AVFoundation), and native Cmd-key conventions everywhere.
- **RustCord Mac Branding**: Update `Info.plist`, `.app` bundle name, menu bar title, and window title to **RustCord Mac**.

### 4.3 Studio-Grade Voice & 4K60 Screen Share
- **Per-App Audio Isolation**: ScreenCaptureKit per-application audio filtering with live app-picker UI while streaming, zero virtual audio driver (no BlackHole/Loopback install required).
- **Hardware-First Pipeline**: VideoToolbox hardware H.264 encode/decode with real-time bitrate adaptation, automatic HDR-to-SDR tone mapping on XDR displays, and built-in RNNoise + AEC3.

### 4.4 Power-User & Modding Supremacy
- **Live Theme & Rencord Hot-Reload**: Edit Vencord/BetterDiscord themes and inspect live UI tokens directly from the `Cmd+Option+I` DevTools panel with instant reload.
- **Zero Telemetry & Privacy-First**: No Electron, no Chromium updater, no Discord analytics/science calls, Keychain-backed token storage, and instant cold-start (<350 ms).

---

## Verification Plan
1. **Build & Unit Tests**:
   - `cargo check --workspace`
   - `cargo test -p voice`
   - `cargo test -p rustcord`
2. **Manual Verification on macOS**:
   - **Videos**: Open a channel with MP4/WebM attachments and Tenor GIFs; verify thumbnails, inline playback, seeking, and audio.
   - **Screen Share**: Join a voice channel, click Go Live, select a display and a window, toggle audio, verify remote viewers see smooth 60 fps video + hear system audio, and verify watching another user's stream uses VideoToolbox decode.
   - **Camera**: Toggle camera in a voice call without enabling any experimental flag.
   - **Notifications & Tray**: Receive a DM while unfocused; verify macOS notification banner + clicking jumps to DM; verify menu bar icon controls.
   - **Keybinds**: Bind Push-to-Talk and Toggle Mute; test while another app is focused.
   - **Autostart**: Toggle "Open at Login" in Settings; verify LaunchAgent plist / login item is created and removed cleanly.
   - **CompressToFit**: Upload a >10 MB video on a non-Nitro account with CompressToFit enabled; verify automatic H.264 compression.
