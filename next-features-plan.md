# RustCord Mac — Next Major Features Plan

Four high-impact features grounded in gaps found in the current RustCord Mac `0.4.53` codebase. Ordered by daily usefulness and architectural leverage.

---

## 1. Hardware Voice Isolation & Neural Noise Suppression (Krisp-Tier Calls)

### Why it matters
Right now `apps/rustcord/src/voice_call.rs` exposes the `Voice Isolation` / `Echo Cancellation` controls and Noise Suppression popout, and `crates/voice/src/echo.rs` handles basic echo cancellation — but macOS users still get keyboard clatter, fan noise, and room echo compared to official Discord's Krisp engine.

### Architecture
- **Fast path (zero-cost Apple Silicon)**: Switch macOS mic capture in `crates/voice/src/capture.rs` to Apple's `kAudioUnitSubType_VoiceProcessingIO` audio unit when `voice_isolation` or `echo_cancellation` is enabled. This unlocks OS-level acoustic echo cancellation (AEC), auto-gain control, and beamformed noise suppression tuned for MacBook/AirPods mics with ~0% extra CPU.
- **Studio / Fallback path (pure-Rust RNNoise)**: Add optional `nnnoiseless` (pure-Rust RNNoise port, zero C toolchain) inside `crates/voice/src/` as a selectable mode in the existing Noise Suppression popout:
  - `Standard` (macOS `VoiceProcessingIO`)
  - `Krisp-Class (Neural)` (`nnnoiseless` 48 kHz denoiser)
  - `Studio (Off)` (raw pass-through)
- **Live Mic Test meter**: Show real-time pre-filter vs. post-filter dB reduction bars inside `Settings → Voice & Video`.

### Key Files
- `crates/voice/src/capture.rs` (enable `VoiceProcessingIO` mode on macOS)
- `crates/voice/src/mic.rs` & `crates/voice/Cargo.toml` (optional `nnnoiseless` stage)
- `apps/rustcord/src/voice_call.rs` (`noise_suppression_popout` mode selector)
- `apps/rustcord/src/ui/settings.rs` (pre/post dB meter)

---

## 2. Encrypted Local Cache with macOS Keychain Sealing

### Why it matters
In `apps/rustcord/src/cache.rs`, Windows seals `ready-v2.bin`, `social-v1.bin`, `registry-v1.bin`, and `msgs-v2/` using DPAPI — while macOS explicitly comments that cached messages, servers, and friend lists are **stored unencrypted on disk** inside the cache directory.

### Architecture
- **Key management**: Generate a random 256-bit per-device master key on first launch and store it in macOS Keychain (`SecItemAdd` / `SecItemCopyMatching`, `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`).
- **AEAD sealing**: Implement `#[cfg(target_os = "macos")]` `seal::encode` / `seal::decode` in `apps/rustcord/src/cache.rs` using `chacha20poly1305` (or `aes-gcm`) with a random 96-bit nonce prepended to the ciphertext and a format header matching Windows' versioned envelope.
- **Zero-friction migration**: If an older unsealed cache file is read, load it once, re-seal it immediately, and delete the plaintext copy. Keep a clean fallback if Keychain access is unavailable in headless tests.

### Key Files
- `apps/rustcord/src/cache.rs` (`mod seal` macOS implementation)
- `apps/rustcord/Cargo.toml` (add `chacha20poly1305`, `rand`, Keychain bindings if not already present)

---

## 3. Floating Picture-in-Picture (PiP) Window for Go Live Streams & Video Calls

### Why it matters
You can now watch videos and share/receive 60fps streams via `AVFoundation`, `ScreenCaptureKit`, and `VideoToolbox`, but switching to Xcode/browser/game hides the stream immediately. A native floating PiP window makes voice/video calls genuinely usable while multitasking on macOS.

### Architecture
- **Detached native window**: Spawn a borderless, rounded, always-on-top (`NSFloatingWindowLevel`) secondary window (`winit`/`eframe` viewport or native `NSPanel` with `NSVisualEffectView` vibrancy) sized at `360×202` (16:9, resizable with locked aspect ratio and corner snapping).
- **Content modes**:
  - Active Go Live stream video (renders directly from the existing decoded VideoToolbox texture).
  - Video call grid (active speaker + subtle speaking ring).
  - Voice-only compact pill (active speaker avatar + live waveform + call timer).
- **Hover controls**: Mute, Deafen, Return to Window, and Close PiP — plus auto-enter PiP toggle when `RustCord Mac` loses focus during an active stream/call.

### Key Files
- `apps/rustcord/src/ui/call.rs` & `apps/rustcord/src/ui/call_popout.rs` (PiP toggle & shared texture binding)
- `apps/rustcord/src/app.rs` (secondary viewport / focus-loss auto-PiP hook)
- `apps/rustcord/src/backdrop.rs` (rounded vibrancy surface)

---

## 4. Supercharged Instant Command Palette & Offline Message Search (`Cmd+K`)

### Why it matters
`apps/rustcord/src/ui/switcher.rs` handles basic channel/DM jumping, and `apps/rustcord/src/cache.rs` already keeps up to 1,000 recent messages across 200 channels on disk. Combining them turns `Cmd+K` into a Raycast-fast command palette + instant offline search that Discord's Electron app simply cannot match.

### Architecture
- **Incremental local index**: Index cached messages (`channel_id`, `message_id`, `author`, `content`, `timestamp`) in memory on a background thread using a compact trigram / token map (typically <8 MB RAM for 50k cached messages).
- **Unified `Cmd+K` prefixes**:
  - plain query → instant fuzzy jump to channels, DMs, servers, and cached messages (with highlighted snippet)
  - `>` → quick actions (`Toggle Mute`, `Toggle Deafen`, `Start Go Live`, `Open Inspect Element`, `Switch Theme`, `Clear Cache`, `Open Settings → ...`)
  - `@` → filter messages by author across cached channels
- **Zero network latency**: Returns cached hits in `<5 ms` on the very first keystroke while optionally merging live Discord REST search results asynchronously below.

### Key Files
- `apps/rustcord/src/ui/switcher.rs` (action mode `>`, author filter `@`, message snippet rows)
- `apps/rustcord/src/cache.rs` (expose cached message iterator for indexer)
- `apps/rustcord/src/ui/search.rs` (merge local hits with live API search)

---

## Suggested Implementation Order
1. **Encrypted Local Cache (Keychain)** — small, self-contained security win (~1–2 hours).
2. **Hardware Voice Isolation + RNNoise** — immediate daily call-quality jump for every voice user (~half day).
3. **Floating PiP Call / Stream Window** — unlocks multitasking for the new ScreenCaptureKit/VideoToolbox stack (~1 day).
4. **Instant `Cmd+K` Offline Search & Command Palette** — signature power-user feature that showcases Rust's speed (~half day).
