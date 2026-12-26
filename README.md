<div align="center">

<img src="docs/screenshots/banner.png" width="100%" alt="AirCord banner">

<br>

<img src="branding/aircord/aircord-icon-ember.svg" width="92" alt="AirCord logo">

# AirCord

**As light as air.**<br>
Native Discord client for macOS, written in Rust — built on Apple Silicon with Metal-backed egui, AVFoundation, ScreenCaptureKit, VideoToolbox, pre-warmed TLS/DNS networking, and an in-app docked Inspect Element.

[![Release](https://img.shields.io/github/v/release/roulettegun/AirCord?style=flat-square&color=F04E23&label=release)](https://github.com/roulettegun/AirCord/releases)
[![macOS](https://img.shields.io/badge/macOS-12.3%2B%20Apple%20Silicon-111317?style=flat-square&logo=apple&logoColor=white)](https://github.com/roulettegun/AirCord/releases)
[![Windows](https://img.shields.io/badge/Windows-10%2F11%20x64%20%26%20ARM64-111317?style=flat-square&logo=windows&logoColor=white)](https://github.com/roulettegun/AirCord/releases)
[![Linux](https://img.shields.io/badge/Linux-ISO%20%7C%20AppImage%20%7C%20Arch%20%7C%20deb%20%7C%20rpm-111317?style=flat-square&logo=linux&logoColor=white)](https://github.com/roulettegun/AirCord/releases)
[![Rust](https://img.shields.io/badge/rust-stable-F04E23?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Linux CI](https://img.shields.io/github/actions/workflow/status/roulettegun/AirCord/linux.yml?style=flat-square&label=Linux%20build)](https://github.com/roulettegun/AirCord/actions)
[![Windows CI](https://img.shields.io/github/actions/workflow/status/roulettegun/AirCord/windows.yml?style=flat-square&label=Windows%20build)](https://github.com/roulettegun/AirCord/actions)
[![Website](https://img.shields.io/badge/site-roulettegun.github.io%2FAirCord-181B22?style=flat-square&logo=githubpages&logoColor=white)](https://roulettegun.github.io/AirCord/)
[![License](https://img.shields.io/badge/license-PolyForm%20Noncommercial-3f3f46?style=flat-square)](LICENSE)

</div>

> **Unofficial client.** Not affiliated with or endorsed by Discord. Third-party clients are against Discord's Terms of Service. Use at your own risk.

---

## Interface

![AirCord chat, channels and member list](docs/screenshots/chat.png)

<p>
  <img src="https://img.shields.io/badge/UI-egui%20%2B%20Metal-181B22?style=flat-square&logo=apple&logoColor=white" alt="egui + Metal">
  <img src="https://img.shields.io/badge/Electron-0%20MB-22c55e?style=flat-square" alt="Zero Electron">
  <img src="https://img.shields.io/badge/Accent-Ember%20%23F04E23-F04E23?style=flat-square" alt="Ember Accent">
  <img src="https://img.shields.io/badge/Layout-Split--View%20%26%20Zen-3f3f46?style=flat-square" alt="Split-View and Zen">
</p>

AirCord renders the entire interface natively on Apple Silicon with Metal-backed egui, custom vector composer icons, optional Ember (`#F04E23`) accent styling, Compact Chat Mode, Focus / Zen Mode (`Cmd + Shift + F`), and Split-View Multi-Chat (`Cmd + Click` or `Cmd + \`) to keep two live conversations open side by side.

---

## Speed & Footprint

<p>
  <img src="https://img.shields.io/badge/RAM-~45%20MB%20idle-F04E23?style=flat-square" alt="45 MB RAM">
  <img src="https://img.shields.io/badge/Binary-44%20MB%20Fat%20LTO-181B22?style=flat-square" alt="44 MB Fat LTO">
  <img src="https://img.shields.io/badge/Connect-Pre--warmed%20TLS%20%26%20DNS-22c55e?style=flat-square" alt="Pre-warmed TLS and DNS">
  <img src="https://img.shields.io/badge/Memory-mimalloc%20%2B%20macOS%20Zone%20Trim-181B22?style=flat-square" alt="mimalloc and macOS zone pressure relief">
</p>

<img src="docs/screenshots/process-viewer.png" width="760" alt="Built-in Process Viewer showing low RAM and CPU usage">

- **Instant Server Connect:** Pre-warms BoringSSL TLS contexts and OS DNS for `gateway.discord.gg`, `discord.com`, and `cdn.discordapp.com` in parallel while Keychain loads your saved login, with shared `OnceLock` HTTP/WebSocket pools, `TCP_NODELAY`, HTTP/2 adaptive windows, and immediate `op 7` gateway resumes.
- **16 ms Live Event Coalescing:** Incoming messages, edits, deletes, and voice state updates repaint on the very next 60 Hz frame.
- **Lean Memory:** `mimalloc` with on-demand page commits plus native macOS `malloc_zone_pressure_relief` actively hands freed CoreGraphics, AVFoundation, and VideoToolbox pages back to macOS.
- **Fat LTO Release Build:** Compiled with `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, and stripped symbols — zero Electron runtime.

---

## Power Features Built In

<p>
  <img src="https://img.shields.io/badge/Palette-%E2%8C%98K%20%2F%20%E2%8C%98%E2%87%A7P-F04E23?style=flat-square" alt="Command Palette">
  <img src="https://img.shields.io/badge/Privacy-Ghost%20Mode%20(%E2%8C%98%E2%87%A7G)-181B22?style=flat-square" alt="Ghost Mode">
  <img src="https://img.shields.io/badge/Archive-Message%20Vault-181B22?style=flat-square" alt="Message Vault">
  <img src="https://img.shields.io/badge/Voice-30s%20Clip%20Buffer%20(%E2%8C%98%E2%87%A7S)-22c55e?style=flat-square" alt="30s Voice Clips">
</p>

- **Command Palette (`Cmd + K` / `Cmd + Shift + P`):** Instant offline jump across servers, channels, DMs, and `>` command actions.
- **Ghost Mode (`Cmd + Shift + G`):** Suppresses typing indicators and read receipts while peeking across channels.
- **Split-View Multi-Chat (`Cmd + Click` / `Cmd + \`):** Pin any second channel or DM live beside your active chat.
- **Persistent Message Vault:** Local deleted/edited message archive with search under Settings → AirCord.
- **Keyword Radar & Local Aliases:** Real-time keyword alerts and per-user local nicknames stored strictly on disk.
- **Native Voice & Go Live Recorder (`Cmd + Shift + S`):** Rolling 30-second voice clip buffer and full call recording.
- **Ten AirCord UX Preferences:** Ember accent, Focus/Zen mode, compact chat, enter-to-send, external link controls, and more under **Settings → AirCord**.

---

## Video & Go Live (Native macOS Media Engine)

<p>
  <img src="https://img.shields.io/badge/Playback-AVFoundation-181B22?style=flat-square&logo=apple&logoColor=white" alt="AVFoundation">
  <img src="https://img.shields.io/badge/Screen%20Share-ScreenCaptureKit-F04E23?style=flat-square" alt="ScreenCaptureKit">
  <img src="https://img.shields.io/badge/Codec-VideoToolbox%20H.264-181B22?style=flat-square" alt="VideoToolbox H.264">
  <img src="https://img.shields.io/badge/Upload-Auto--Compress%20%3C10%20MB-22c55e?style=flat-square" alt="Auto-Compress under 10 MB">
</p>

- **Inline Video Playback:** MP4, MOV, GIFV, and Video Quests decoded natively with AVFoundation.
- **Go Live Screen & Window Sharing:** 60 fps display and window capture with system and per-app audio via ScreenCaptureKit — no virtual audio driver required.
- **Hardware Encode & Decode:** Apple Silicon VideoToolbox H.264 pipeline for low-latency streams.
- **Auto-Compress Under 10 MB:** Native VideoToolbox / AVFoundation MP4 transcoding before upload so clips fit Discord's non-Nitro limit automatically.

---

## Resizable Universal Inspect Element (`Cmd + Option + I`)

<p>
  <img src="https://img.shields.io/badge/Shortcut-%E2%8C%98%20%2B%20%E2%8C%A5%20%2B%20I-181B22?style=flat-square" alt="Cmd Option I">
  <img src="https://img.shields.io/badge/Dock-Resizable%20Same--Window%20WebView-F04E23?style=flat-square" alt="Resizable same-window dock">
  <img src="https://img.shields.io/badge/State-Auto--Restore%20on%20Switch-22c55e?style=flat-square" alt="Auto-restore">
</p>

- Opens a right-docked, drag-resizable Chromium-style DevTools inspector **inside the same AirCord window** via a child `wry::WebView`.
- Click-to-inspect picker (`Cmd + Option + C`) targets real messages and native Rust UI text across panels.
- Edit text live through the translated DOM (`Elements` / `Styles`) and tweak CSS theme variables in real time.
- Automatically restores original text when switching tabs, channels, DMs, or servers.

---

## macOS Integration, Auto-Update & `discord://` Handler

<p>
  <img src="https://img.shields.io/badge/Scheme-discord%3A%2F%2F%20Owner-F04E23?style=flat-square" alt="discord:// Owner">
  <img src="https://img.shields.io/badge/Updates-GitHub%20OTA-22c55e?style=flat-square&logo=github" alt="GitHub Auto-Update">
  <img src="https://img.shields.io/badge/Tray-NSStatusBar-181B22?style=flat-square" alt="Menu bar tray">
  <img src="https://img.shields.io/badge/Hotkeys-CGEventSourceKeyState-181B22?style=flat-square" alt="Global keybinds">
</p>

- **Automatic Browser Link Routing:** Registers `discord://` in `Info.plist` (`CFBundleURLTypes`) and via `NSAppleEventManager` + `LSSetDefaultHandlerForURLScheme`, so server invites, channels, user links, and OAuth2/bot flows open directly in **AirCord**.
- **Built-In GitHub Auto-Updater:** Checks `roulettegun/AirCord` releases in the background with SHA-256 verification and installs updates cleanly for the next launch.
- **Native Keychain Persistence:** Signed cleanly so macOS Keychain `"Always Allow"` persists across launches.
- **Menu Bar Tray, Global Hotkeys & Launch at Login:** Mute, Deafen, Push-to-Talk, Screen Share, and LaunchAgent autostart.

---

## Profiles, Expressions & Themes

<p>
  <img src="https://img.shields.io/badge/Expressions-Emoji%20%7C%20GIFs%20%7C%20Stickers-181B22?style=flat-square" alt="Emoji GIFs Stickers">
  <img src="https://img.shields.io/badge/Themes-Custom%20%26%20Live%20CSS-F04E23?style=flat-square" alt="Themes">
  <img src="https://img.shields.io/badge/Mods-Rencord%20Plugins-181B22?style=flat-square" alt="Rencord">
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

![AirCord colour themes](docs/screenshots/themes.png)

---

## Install

### macOS (Apple Silicon)

1. Download **`AirCord-0.5.0-arm64.dmg`** (styled drag-to-Applications installer) or **`AirCord-0.5.0-arm64.zip`** from [Releases](https://github.com/roulettegun/AirCord/releases) or [roulettegun.github.io/AirCord](https://roulettegun.github.io/AirCord/).
2. Open the DMG and drag **`AirCord.app`** into **`Applications`**.
3. If macOS Gatekeeper prompts on first launch, run:
   ```bash
   xattr -cr "/Applications/AirCord.app"
   ```

### Windows (10 / 11 — x64 & ARM64)

1. Download **`AirCordSetup-0.5.0.exe`** (installer) or **`AirCord-0.5.0-windows-x64.zip`** (portable) from [Releases](https://github.com/roulettegun/AirCord/releases).
2. Run **`AirCordSetup-0.5.0.exe`** — installs per-user with zero admin prompt, registers shortcuts & auto-updates, and preserves existing Windows Credential Manager logins.
3. Inspect Element opens with **`Ctrl + Shift + I`** (or **`F12`**), Command Palette with **`Ctrl + K`**, Ghost Mode with **`Ctrl + Shift + G`**, and Split-View with **`Ctrl + Click`** or **`Ctrl + \`**.

### Linux (Arch & All Distros — x86_64 & ARM64)

- **Mountable Linux Disk Image (`.iso` — Arch, Fedora, Ubuntu, Debian, Mint, NixOS, SteamOS, etc.):** Download **`AirCord-0.5.0-linux-x86_64.iso`** (or `aarch64`), mount it, and launch **`AirCord.AppImage`**, run **`./install.sh`**, or install the included Arch `.pkg.tar.zst`.
- **Universal `.AppImage` (Self-Mounting SquashFS Disk Image):** Download **`AirCord-0.5.0-linux-x86_64.AppImage`** (or `aarch64`), `chmod +x`, and run.
- **Arch Linux / Manjaro / EndeavourOS / CachyOS / SteamOS (`.pkg.tar.zst`):**
  ```bash
  curl -sfLO https://github.com/roulettegun/AirCord/releases/download/v0.5.0/aircord-0.5.0-1-x86_64.pkg.tar.zst && sudo pacman -U aircord-0.5.0-1-x86_64.pkg.tar.zst
  ```
  Or build with `makepkg -si` using [`packaging/linux/PKGBUILD`](packaging/linux/PKGBUILD).
- **Debian / Ubuntu / Mint / Pop!_OS (`.deb`):** `sudo apt install ./aircord_0.5.0_amd64.deb` (or `arm64`).
- **Fedora / RHEL / openSUSE (`.rpm`):** `sudo dnf install ./aircord-0.5.0-1.x86_64.rpm` (or `aarch64`).
- **Universal `.tar.gz` Installer (with automatic GitHub updates, no root required):**
  ```bash
  curl -sfL https://github.com/roulettegun/AirCord/releases/download/v0.5.0/AirCord-0.5.0-linux-x86_64.tar.gz | tar -xz && ./AirCord-0.5.0-linux-x86_64/install.sh
  ```

### Build From Source

```bash
# macOS
cargo build --release -p rustcord -p nowplaying-mac-helper
LOCAL_ARCH_ONLY=1 packaging/macos/package.sh target/release/rustcord

# Windows (Developer Command Prompt / PowerShell with LLVM + NASM)
build-installer.cmd

# Linux
cargo build --release -p rustcord
sh packaging/linux/package.sh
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
  <img src="https://img.shields.io/badge/Upstream-VRonGitHub%2FRustCord-181B22?style=flat-square&logo=github" alt="Upstream RustCord">
  <img src="https://img.shields.io/badge/Maintainer-Revan%20(roulettegun)-F04E23?style=flat-square" alt="Revan">
  <img src="https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0.0-3f3f46?style=flat-square" alt="License">
</p>

Built on top of upstream [VRonGitHub/RustCord](https://github.com/VRonGitHub/RustCord), reimagined and engineered for macOS as **AirCord** by **Revan** (`roulettegun`). Licensed under [PolyForm Noncommercial 1.0.0](LICENSE).
