<div align="center">

<img src="docs/screenshots/banner.png" width="100%" alt="RustCord Mac banner">

<br>

<img src="apps/rustcord/assets/rustcord.svg" width="84" alt="RustCord Mac logo">

# RustCord Mac

**Native Discord client for macOS, written in Rust.**<br>
Built on Apple Silicon with Metal-backed egui, AVFoundation, ScreenCaptureKit, VideoToolbox, and an in-app docked Inspect Element.

[![Release](https://img.shields.io/github/v/release/roulettegun/RustCord-Mac?style=flat-square&color=f74c00&label=release)](https://github.com/roulettegun/RustCord-Mac/releases)
[![macOS](https://img.shields.io/badge/macOS-12.3%2B%20Apple%20Silicon-111214?style=flat-square&logo=apple&logoColor=white)](https://github.com/roulettegun/RustCord-Mac/releases)
[![Rust](https://img.shields.io/badge/rust-stable-f74c00?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![CI](https://img.shields.io/github/actions/workflow/status/roulettegun/RustCord-Mac/macos-release.yml?style=flat-square&label=build)](https://github.com/roulettegun/RustCord-Mac/actions)
[![License](https://img.shields.io/badge/license-PolyForm%20Noncommercial-3f3f46?style=flat-square)](LICENSE)

</div>

> **Unofficial client.** Not affiliated with or endorsed by Discord. Third-party clients are against Discord's Terms of Service. Use at your own risk.

---

## Interface

![RustCord Mac chat, channels and member list](docs/screenshots/chat.png)

<p>
  <img src="https://img.shields.io/badge/UI-egui%20%2B%20Metal-18181b?style=flat-square&logo=apple&logoColor=white" alt="egui + Metal">
  <img src="https://img.shields.io/badge/Electron-0%20MB-22c55e?style=flat-square" alt="Zero Electron">
  <img src="https://img.shields.io/badge/Icons-Vector%20Upload%20%26%20Poll-3f3f46?style=flat-square" alt="Vector icons">
</p>

RustCord Mac draws the entire interface natively with Metal-backed egui, including custom vector icons for composer actions like **Upload a File** and **Create Poll** where Windows Segoe glyphs are absent on macOS.

---

## Performance

<p>
  <img src="https://img.shields.io/badge/RAM-~27%20MB%20idle-f74c00?style=flat-square" alt="~27 MB RAM">
  <img src="https://img.shields.io/badge/CPU-~2.0%25-18181b?style=flat-square" alt="~2% CPU">
  <img src="https://img.shields.io/badge/Architecture-arm64%20native-18181b?style=flat-square" alt="arm64 native">
</p>

<img src="docs/screenshots/process-viewer.png" width="760" alt="Built-in Process Viewer showing low RAM and CPU usage">

No bundled Chromium browser runtime. Cold launches happen immediately and memory stays a fraction of Electron Discord.

---

## Video & Go Live (Native macOS Media Engine)

<p>
  <img src="https://img.shields.io/badge/Playback-AVFoundation-18181b?style=flat-square&logo=apple&logoColor=white" alt="AVFoundation">
  <img src="https://img.shields.io/badge/Screen%20Share-ScreenCaptureKit-f74c00?style=flat-square" alt="ScreenCaptureKit">
  <img src="https://img.shields.io/badge/Codec-VideoToolbox%20H.264-18181b?style=flat-square" alt="VideoToolbox H.264">
  <img src="https://img.shields.io/badge/Audio-System%20%26%20Per--App-22c55e?style=flat-square" alt="System Audio">
</p>

- **Inline Video Playback:** MP4, MOV, GIFV, and Video Quests decoded natively with AVFoundation.
- **Go Live Screen & Window Sharing:** 60fps display and window capture with system/per-app audio via ScreenCaptureKit — no virtual audio driver required.
- **Hardware Encode & Decode:** Apple Silicon VideoToolbox H.264 pipeline for low-latency streams.
- **CompressToFit:** Native AVFoundation MP4 transcoding before upload.
- **Cameras & DM Video Calls:** Graduated from experimental on macOS.

---

## In-App Inspect Element (`Cmd + Option + I`)

<p>
  <img src="https://img.shields.io/badge/Shortcut-%E2%8C%98%20%2B%20%E2%8C%A5%20%2B%20I-18181b?style=flat-square" alt="Cmd Option I">
  <img src="https://img.shields.io/badge/Dock-Same%20Window%20WebView-f74c00?style=flat-square" alt="Same window dock">
  <img src="https://img.shields.io/badge/State-Auto--Restore%20on%20Switch-22c55e?style=flat-square" alt="Auto-restore">
</p>

- Opens a right-docked Chromium-style DevTools inspector **inside the same RustCord Mac window** via a child `wry::WebView`.
- Click-to-inspect picker (`Cmd + Option + C`) snaps onto real messages and panels.
- Edit Rust messages live through the translated DOM (`Elements` / `Styles`) and tweak CSS theme variables in real time.
- Automatically restores original message text when switching tabs, channels, DMs, or servers.

---

## macOS Integration & `discord://` Handler

<p>
  <img src="https://img.shields.io/badge/Scheme-discord%3A%2F%2F%20Owner-f74c00?style=flat-square" alt="discord:// Owner">
  <img src="https://img.shields.io/badge/Tray-NSStatusBar-18181b?style=flat-square" alt="Menu bar tray">
  <img src="https://img.shields.io/badge/Hotkeys-CGEventSourceKeyState-18181b?style=flat-square" alt="Global keybinds">
  <img src="https://img.shields.io/badge/Autostart-LaunchAgent-18181b?style=flat-square" alt="LaunchAgent">
</p>

- **Automatic Browser Link Routing:** Registers `discord://` in `Info.plist` (`CFBundleURLTypes`) and via `NSAppleEventManager` + `LSSetDefaultHandlerForURLScheme`, so server invites, channels, user links, and OAuth2/bot flows open directly in **RustCord Mac** instead of official Discord.
- **Native Vibrancy:** `NSVisualEffectView` backdrop support.
- **Menu Bar Tray & Notifications:** Mute, Deafen, Voice Settings, and window controls from the menu bar.
- **Global Keybinds & Launch at Login:** Push-to-Talk, Mute, Deafen, and Screen Share hotkeys plus LaunchAgent autostart.

---

## Profiles, Expressions & Context Menus

<p>
  <img src="https://img.shields.io/badge/Expressions-Emoji%20%7C%20GIFs%20%7C%20Stickers-18181b?style=flat-square" alt="Emoji GIFs Stickers">
  <img src="https://img.shields.io/badge/Themes-Custom%20%26%20Live%20CSS-f74c00?style=flat-square" alt="Themes">
  <img src="https://img.shields.io/badge/Mods-Rencord%20Plugins-18181b?style=flat-square" alt="Rencord">
</p>

<table>
  <tr>
    <td align="center" width="33%">
      <img src="docs/screenshots/profile.png" alt="User profile card"><br>
      <sub>Profiles</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/screenshots/emoji-picker.png" alt="Emoji, GIF and sticker picker"><br>
      <sub>Emoji, GIFs &amp; Stickers</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/screenshots/message-menu.png" alt="Message context menu"><br>
      <sub>Message Context Menu</sub>
    </td>
  </tr>
</table>

### Colour Themes

![RustCord Mac colour themes](docs/screenshots/themes.png)

---

## Install (macOS Apple Silicon)

1. Download **`RustCord-Mac-0.4.53-arm64.zip`** from [Releases](https://github.com/roulettegun/RustCord-Mac/releases).
2. Unzip and drag **`RustCord Mac.app`** into `/Applications`.
3. If Gatekeeper prompts on first open (ad-hoc signed build), run:
   ```bash
   xattr -cr "/Applications/RustCord Mac.app"
   ```

### Build From Source

```bash
cargo build --release -p rustcord
```

---

## Contributors

<table>
  <tr>
    <td align="center">
      <a href="https://github.com/roulettegun">
        <img src="https://github.com/roulettegun.png?size=64" width="64" alt="roulettegun"><br>
        <sub><b>Revan</b> (<code>roulettegun</code>)</sub>
      </a>
    </td>
    <td align="center">
      <a href="https://github.com/indra173318">
        <img src="https://avatars.githubusercontent.com/u/307703997?v=4" width="64" alt="indra173318"><br>
        <sub><b>Indra</b> (<code>indra173318</code>)</sub>
      </a>
    </td>
  </tr>
</table>

---

## Credits & License

<p>
  <img src="https://img.shields.io/badge/Upstream-VRonGitHub%2FRustCord-18181b?style=flat-square&logo=github" alt="Upstream RustCord">
  <img src="https://img.shields.io/badge/Maintainer-Revan%20(roulettegun)-f74c00?style=flat-square" alt="Revan">
  <img src="https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0.0-3f3f46?style=flat-square" alt="License">
</p>

Built on top of upstream [VRonGitHub/RustCord](https://github.com/VRonGitHub/RustCord) `0.4.53`, remastered and expanded for macOS by **Revan** (`roulettegun`). Licensed under [PolyForm Noncommercial 1.0.0](LICENSE).
