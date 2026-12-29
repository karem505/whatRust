<p align="center">
  <img src="src-tauri/icons/128x128.png" width="96" alt="whatRust app icon — a lightweight WhatsApp Web desktop client">
</p>

# whatRust — Lightweight WhatsApp Web Desktop Client (Rust + Tauri)

<p align="center"><a href="https://github.com/sponsors/karem505"><img src="https://img.shields.io/badge/Sponsor%20this%20project-ea4aaa?style=for-the-badge&logo=githubsponsors&logoColor=white" alt="Sponsor this project on GitHub Sponsors" height="40"></a></p>

<p align="center"><b>Sponsorship goal: 10 monthly sponsors.</b> That funds one fixed day every month for whatRust releases and bug fixes on Linux, Windows and macOS.<br>
<a href="https://github.com/sponsors/karem505"><img src="https://img.shields.io/github/sponsors/karem505?label=sponsors%20so%20far&style=for-the-badge&color=ea4aaa&logo=githubsponsors&logoColor=white" alt="Number of GitHub sponsors"></a></p>

**whatRust is a free, open-source, lightweight desktop client for WhatsApp Web that runs on Linux, Windows, and macOS — a lean, native alternative to the official Electron-based WhatsApp Desktop app, built with Rust and Tauri v2. It runs multiple WhatsApp accounts at once, each in its own window with a fully isolated login.**

![Latest release](https://img.shields.io/github/v/release/karem505/whatRust?label=release)
![License: MIT](https://img.shields.io/github/license/karem505/whatRust)
![Platforms: Linux, Windows, macOS](https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20macOS-informational)
![Built with Rust and Tauri v2](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%20v2-orange)
![GitHub stars](https://img.shields.io/github/stars/karem505/whatRust?style=social)

> **Unofficial, independent project** — not affiliated with, endorsed by, or sponsored by WhatsApp or Meta. whatRust simply loads the official `web.whatsapp.com` interface in a native system webview.

> Also by the same author: [Rusty Inbox](https://aboelmakarem.pro/apps/rusty-inbox), a fast, open-source Rust email client for Linux, Windows and macOS.

> How whatRust is built and released, step by step: [Ship a Cross-Platform Desktop App with Rust + Tauri](https://aboelmakarem.pro/playbooks/ship-desktop-app-tauri?utm_source=github&utm_medium=readme&utm_campaign=whatrust), a short playbook (English and Arabic) on CI for three systems, tag-driven releases, AppImage, Flatpak and AUR packaging, and code signing, drawn from 30 real whatRust releases.

## Contents

- [What is whatRust?](#what-is-whatrust)
- [Video and screenshots](#video-and-screenshots)
- [Why whatRust? A lean, native WhatsApp Desktop alternative](#why-whatrust-a-lean-native-whatsapp-desktop-alternative)
- [Features](#features)
- [Run multiple WhatsApp accounts](#run-multiple-whatsapp-accounts)
- [Lock the app (optional)](#lock-the-app-optional)
- [whatRust vs the official WhatsApp Desktop (Electron)](#whatrust-vs-the-official-whatsapp-desktop-electron)
- [Requirements](#requirements)
- [Installation](#installation)
- [Getting started](#getting-started)
- [FAQ](#faq)
- [Limitations](#limitations)
- [Star history](#star-history)
- [Contributing](#contributing)
- [Privacy](#privacy)
- [Code signing policy](#code-signing-policy)
- [Disclaimer](#disclaimer)
- [License](#license)

## What is whatRust?

whatRust is an open-source **WhatsApp Web desktop client** for Linux, Windows, and macOS. It wraps the official `web.whatsapp.com` in your operating system's native webview and adds the desktop conveniences a browser tab can't — a system tray, native notifications, persistent login, global shortcuts, and microphone/camera access for voice messages and calls.

It is an **unofficial, open-source WhatsApp client** and a practical **WhatsApp Desktop alternative** for people who want a fast, native app with minimal overhead instead of the heavier Electron-based official build. It is not affiliated with WhatsApp or Meta.

## Video and screenshots

[![whatRust video: WhatsApp on your desktop, without the bloat (67 s)](docs/media/video-poster.jpg)](https://aboelmakarem.pro/apps/whatrust)

**[Watch the 67-second video](docs/media/whatrust-video.mp4)** (also on the [whatRust page](https://aboelmakarem.pro/apps/whatrust)). It is a real recording with a real account; the chats are hidden by whatRust's own privacy blur.

| | |
|---|---|
| ![whatRust running WhatsApp Web with the privacy blur on](docs/media/main.jpg) | ![Privacy blur panel: choose what gets blurred](docs/media/privacy-blur.jpg) |
| WhatsApp Web with the privacy blur on | Privacy blur panel (Ctrl+Shift+P) |
| ![Adding a second account in its own window](docs/media/accounts.jpg) | ![Settings: appearance, shortcuts, updates](docs/media/settings.jpg) |
| A second account, in its own window | Settings: appearance, shortcuts, updates |

## Why whatRust? A lean, native WhatsApp Desktop alternative

**whatRust's native app shell is small — typically around 90 MB** — because it reuses the webview that already ships with your OS instead of bundling its own browser engine the way Electron apps do. That gives it a much lighter baseline than the official Electron-based WhatsApp Desktop, which ships an entire Chromium runtime on top of the same WhatsApp Web page.

**Measured by a user on Windows 11** (Task Manager, same chats, [#91](https://github.com/karem505/whatRust/issues/91), thanks @brianfauzanlukman):

| | Memory |
|---|---|
| Official WhatsApp Desktop | ~861 MB (10 processes) |
| whatRust 0.6.16 | ~649 MB |
| **whatRust 0.7.0** | **~483 MB** (about 44% less than the official app) |

The official WhatsApp Desktop app is built on Electron, which packs an entire Chromium browser inside every app. whatRust instead renders WhatsApp Web through the OS-native webview — **WebKitGTK** on Linux, **WebView2** on Windows, and **WKWebView** on macOS — via [Tauri v2](https://tauri.app). The result is a fast, native WhatsApp desktop app with a small footprint of its own.

> **A fair caveat on total memory:** your overall RAM use is dominated by **WhatsApp Web itself** and grows with how many chats, groups, and media you keep open — commonly a few hundred MB up to ~1 GB for busy accounts. That cost is roughly the same in any browser-based client (whatRust, the official app, or a plain Chrome tab); whatRust's advantage is the lean native shell, not lighter web content.

## Features

- **Multiple WhatsApp accounts** — run several numbers at once, each in its own window with a fully isolated login (add, rename, and remove accounts). `Ctrl+1`…`Ctrl+9` (`Cmd` on macOS) switches to the Nth account. With all accounts in one window (always on Windows; **Settings → Accounts → Show all accounts in one window** elsewhere) the window title also lists the other accounts that have unread chats, and on Windows 11 the window border takes the shown account's colour
- **Sleep unused accounts** (optional, all accounts in one window) — unload a background account that has not been opened for 1, 4, 8 or 24 hours to free its memory; it reloads when you switch to it, and gets no notifications while asleep (Settings → Appearance)
- **Settings backup** — save your preferences and account list (names and order) to a JSON file and restore them on another computer; logins, chats and the lock password are never included (Settings → Appearance)
- **Optional app lock** — password (Argon2id) or biometric (Windows Hello / Touch ID / Linux polkit); locks on launch, on demand, on hide-to-tray, or after idle
- **System tray** icon with **close-to-tray** and an **unread message badge**
- **Native OS notifications** for new messages
- **Notification sound toggle** — silence WhatsApp's message alert tones and the native toast sound in Settings → Notifications; calls still ring
- **Notification and call volume** — two sliders in Settings → Notifications, one for message sounds and one for the call ringtone; voice messages, voices in a call and the rest of the system keep their volume
- **Do not disturb** — no whatRust notifications between a start and an end time you choose (it may cross midnight); messages still arrive (Settings → Notifications)
- **Display size** — a Smaller / Small / Default / Big page zoom in Settings, so the chat list stops crowding out the conversation on a high-DPI screen
- **Custom download folder** — pick where downloads are saved in Settings → Appearance, or reset to the system Downloads folder. A folder that disappears or stops being writable falls back to Downloads. On Windows the Save As dialog opens in that folder. In the Flatpak the folder is chosen through the desktop portal (needs `xdg-desktop-portal`)
- **Extract media ZIPs** (off by default) — Settings → Appearance, next to the download folder: when WhatsApp hands you a ZIP of photos, videos or documents, whatRust unpacks it into the download folder and deletes the ZIP. A ZIP that holds anything it will not open directly (programs, scripts, HTML), a path that leaves the folder, or an unreasonable size is left untouched
- **Chat list width** (off by default) — Settings → Appearance: a draggable divider between the chat list and the open chat; double-click it to reset. Applies after a restart
- **Custom app icon** — choose a square PNG (32–1024 px, up to 5 MB) as the app icon in Settings → Appearance: Dock icon on macOS (the unread badge still shows on top), window and taskbar icons on Windows, window icon on Linux X11 (Wayland compositors use the `.desktop` icon, so it does not change there). The tray / menu-bar icon stays as is, and the icon is app-wide, not per account
- **Persistent login** — scan the QR code once, stay signed in across restarts
- **Voice messages** everywhere, plus **voice & video calls** on macOS and Windows (whatRust's Linux builds can't place calls — see the FAQ)
- **Drag and drop files and images** — drop a photo, video, or document straight onto a chat to attach it
- **Paste images and files** — `Ctrl+V` a screenshot, a copied image, or files copied in your file manager into a chat (Linux needed whatRust's help for this; Windows and macOS webviews do it themselves)
- **Links open in your browser** — web, email, and phone links in chats go to your default apps; WhatsApp links (`wa.me`, group invites) stay in the app
- **Opens `whatsapp://` links** — "Open app" / click-to-chat buttons on websites open the chat in whatRust (registered by the installers, the `.deb`, the Flatpak, and the one-line AppImage install)
- **Download feedback** — a small toast confirms each download with **Open** and **Show in folder** buttons (programs and installers are only ever shown in their folder, never run)
- **Transcribe voice messages** (off by default) — choose **Transcribe** in a voice message's menu, or play it and press **Transcribe voice message**, to read it. It runs a speech-to-text program you already have, on your computer; see the [FAQ](#can-whatrust-transcribe-voice-messages)
- **Launch at startup** (auto-start), optional
- **Global keyboard shortcut** to show/hide the window (default `Ctrl/Cmd+Shift+W`; record your own by pressing the keys in Settings). On **Wayland**, bind `whatrust --toggle` to a system shortcut instead — see the FAQ.
- **Proxy** — route all account traffic through a SOCKS5 or HTTP proxy (Settings → Network; see the FAQ)
- **Automatic updates** — whatRust checks GitHub for a newer release shortly after start and every 6 hours, tells you, and installs it after checking its SHA-256 (Settings → Updates; see the FAQ). Turn it off in Settings → Updates
- **Single instance** — relaunching focuses the running window; `whatrust --toggle` from a second launch shows/hides it
- **Remembers window size and position**
- **Controls in WhatsApp's header are optional** — on Windows and in the one-window mode, turn off *whatRust controls in WhatsApp's header* to leave the page exactly as WhatsApp draws it; the account switcher and Settings stay reachable from the window's menu and the tray (Settings → Appearance, applies after a restart)
- **One-line install** on every platform
- **Cross-platform**: Linux, Windows, and macOS from one Rust + Tauri codebase

## Run multiple WhatsApp accounts

whatRust runs **multiple WhatsApp accounts at the same time** — each account opens in its **own window** with a **completely isolated session** (separate cookies, local storage, and IndexedDB), so you can stay signed in to several numbers at once without them interfering.

- On macOS, choose **whatRust → Settings…** or press `⌘,` (Command-comma). With **Menu bar only** or **Hide Dock icon** on, macOS shows no application menu, so right-click the whatRust icon in the menu bar and choose **Settings**.
- **Add an account** in **Settings → Accounts** with the **+ Add** button, then scan the new QR code; you can **rename** or **remove** accounts there too.
- Each account keeps its **own login, unread badge, and notifications**; the tray shows a **combined unread count** and a one-click switcher for every account.
- Your **first (default) account keeps its existing login** when you upgrade — no need to re-scan.

> **macOS note:** running **multiple accounts requires macOS 14 (Sonoma) or later**, where the system webview supports isolated data stores. On macOS 12–13 whatRust runs a single account. Linux and Windows have no such limit.

## Lock the app (optional)

whatRust can require a password — or a fingerprint / Windows Hello / Touch ID where your
OS supports it — before showing your chats. Enable it under **Settings → Security**.

- **Password** works on every platform (Argon2id, stored locally).
- **Biometric** is an optional shortcut: Windows Hello on Windows, Touch ID on any Mac
  that has it, and the system fingerprint dialog on Linux where polkit/`pam_fprintd` is
  configured (native `.deb` install only; AppImage and Flatpak use the password).
- Lock **on launch**, **on demand** (tray → *Lock now*), **when hidden to the tray**, or
  **after an idle timeout** — each toggleable in Settings.
- Forgot your password? **Reset** from the lock screen logs out all accounts and clears
  the lock (you'll re-scan the QR). There is no backdoor.

> **What the lock does and doesn't do:** it controls who can open whatRust's windows. It
> does **not** encrypt your data on disk — your WhatsApp session stays readable to other
> software running as your user, locked or not (the same posture as Signal Desktop). For
> at-rest protection, use full-disk encryption (FileVault / BitLocker / LUKS).

## What users say

> "This is a great replacement for the bulky and bloated app provided by WhatsApp/Meta." — [@jumpingjackflash5](https://github.com/karem505/whatRust/issues/27)

> "A great alternative to the heavy and overloaded official WhatsApp app. Everything feels much lighter and simpler." — [@94bash](https://github.com/karem505/whatRust/issues/29)

> "With the same number of chats, version 0.7.0 is more RAM efficient." — [@brianfauzanlukman](https://github.com/karem505/whatRust/issues/91#issuecomment-7166875602)

## whatRust vs the official WhatsApp Desktop (Electron)

| Feature | whatRust | Official WhatsApp Desktop (Electron) |
|---|---|---|
| App-shell memory overhead | Lean native shell (~90 MB), no bundled browser | Heavier — bundles a full Chromium + Node runtime |
| Total RAM (with WhatsApp Web loaded) | Dominated by WhatsApp Web (similar across clients) | Dominated by WhatsApp Web **+** Electron runtime |
| Measured on Windows 11 ([#91](https://github.com/karem505/whatRust/issues/91)) | **~483 MB** (0.7.0) | ~861 MB |
| Rendering engine | OS-native webview (WebKitGTK / WebView2 / WKWebView) | Bundled Chromium (Electron) |
| Built with | Rust + Tauri v2 | Electron (Chromium + Node.js) |
| Open source | ✅ Yes | ❌ No |
| Native Linux app | ✅ Yes | ⚠️ Limited |
| Windows / macOS | ✅ Yes | ✅ Yes |
| System tray + close to tray | ✅ Yes | ⚠️ Partial |
| Unread message badge | ✅ Yes | ✅ Yes |
| Native notifications | ✅ Yes | ✅ Yes |
| Voice messages (mic/camera) | ✅ Yes | ✅ Yes |
| Voice & video calls | ⚠️ macOS and Windows, not Linux (see the FAQ) | ✅ Yes |
| Multiple accounts (isolated sessions) | ✅ Yes | ❌ No |
| Optional app lock (password + biometric) | ✅ Yes | ❌ No |
| Global show/hide shortcut | ✅ Yes | ❌ No |
| Launch at startup | ✅ Yes | ✅ Yes |
| Affiliated with Meta | ❌ No (unofficial) | ✅ Yes |

## Requirements

| OS | Webview engine | Notes |
|---|---|---|
| **Linux** | WebKitGTK | Requires WebKitGTK **≥ 2.46.1** (older versions hang WhatsApp's QR login). AppImage may need `libfuse2`. |
| **Windows 10/11** | WebView2 | Uses the Evergreen WebView2 runtime (preinstalled on Windows 11). |
| **macOS** | WKWebView | macOS 12.1+ (SharedArrayBuffer for video upload needs Safari/WebKit 15.2; running **multiple accounts** needs macOS 14+); builds for Apple Silicon (arm64) and Intel (x64). |

## Installation

**Linux Flatpak (x86_64 or ARM64)** — one line:
```bash
curl -fsSL https://raw.githubusercontent.com/karem505/whatRust/master/install-flatpak.sh | sh
```
The Flatpak uses the GNOME runtime from Flathub, while the whatRust bundle itself is
published with each [GitHub release](https://github.com/karem505/whatRust/releases/latest).
It keeps its own sandboxed WhatsApp login, separate from a `.deb` or AppImage install.

> **Flatpak doesn't open?** If `flatpak run io.github.karem505.whatRust` prints `bwrap: Can't find source path /run/user/…/doc/by-app/…`, the Flatpak document portal has lost its mount (this affects every Flatpak app, not just whatRust). Run `systemctl --user restart xdg-document-portal` and open it again; the installer does this check for you.

**Linux AppImage / macOS** — one line:
```bash
curl -fsSL https://raw.githubusercontent.com/karem505/whatRust/master/install.sh | sh
```
Installs the AppImage to `~/.local/bin` on Linux (with an application-menu entry), or the `.dmg` app into `/Applications` on macOS (Apple Silicon). The script also clears macOS's download quarantine flag, which the unsigned build needs.

> **macOS: "whatRust is damaged and can't be opened"?** The app isn't damaged. The build is not signed with an Apple Developer ID, so macOS blocks it when it was downloaded with a browser (the `.dmg` from the release page). Drag whatRust into Applications, then run this once in Terminal and open it again:
>
> ```bash
> xattr -dr com.apple.quarantine /Applications/whatRust.app
> ```
>
> Installing with the `install.sh` line above avoids this. Updates installed by whatRust itself are not affected.

**Windows** — one line (PowerShell):
```powershell
irm https://raw.githubusercontent.com/karem505/whatRust/master/install.ps1 | iex
```
Downloads and runs the latest NSIS installer (`.exe`); an `.msi` and an x64 offline installer (`*_x64-setup-offline.exe`, bundling WebView2) are also available on the release page.

**Manual download** — grab a `.flatpak`, `.AppImage`/`.deb`/`.rpm`, `.dmg`, `.exe`, or `.msi` from the [latest release](https://github.com/karem505/whatRust/releases/latest). The `.rpm` (Fedora, openSUSE; since 0.6.17) is updated by your package manager from a newer `.rpm`: whatRust tells you about a new version but does not install it itself.

<details>
<summary><b>Build from source</b> (Rust + Cargo + Tauri CLI)</summary>

```bash
# Linux build dependencies (Ubuntu/Debian)
sudo apt install -y libwebkit2gtk-4.1-dev build-essential curl wget file \
  libxdo-dev libdbus-1-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev libhunspell-dev patchelf

cargo install tauri-cli --version "^2.0" --locked

cargo tauri dev      # run in development
cargo tauri build    # build installers for the current OS
cd src-tauri && cargo test   # run the unit tests
```
The checks a pull request must pass are listed in [CONTRIBUTING.md](CONTRIBUTING.md).
</details>

## Getting started

1. Launch whatRust. The WhatsApp Web QR screen appears.
2. On your phone, open **WhatsApp → Linked Devices → Link a Device** and scan the QR code.
3. You're in. Login persists, so you won't need to scan again next launch.
4. Closing the window hides whatRust to the tray (toggle this in Settings). Use the tray icon or the global shortcut to bring it back.

## FAQ

### What is whatRust?
whatRust is a free, open-source, lightweight WhatsApp Web desktop client built with Rust and Tauri v2 for Linux, Windows, and macOS.

### Is whatRust an official WhatsApp app?
No. whatRust is unofficial and independent — not affiliated with WhatsApp or Meta. It loads the official `web.whatsapp.com` in a native webview.

### How is whatRust different from the official WhatsApp Desktop app?
whatRust uses your OS's native webview instead of bundling a Chromium engine (as Electron does), which makes it considerably lighter. See the [comparison table](#whatrust-vs-the-official-whatsapp-desktop-electron).

### How much RAM does whatRust use?
whatRust's own native shell is small — around 90 MB. Your **total** memory use is mostly WhatsApp Web's own footprint and scales with how many chats and how much media you keep open — commonly a few hundred MB up to ~1 GB for busy accounts, similar to WhatsApp Web in a browser tab.

One user's side-by-side check on Windows (Task Manager, whatRust 0.6.16, [#91](https://github.com/karem505/whatRust/issues/91), thanks @brianfauzanlukman): about 649 MB for whatRust (642.7 MB of WebView2 plus 6 MB for the app itself) against 861 MB across 10 processes for the official WhatsApp app. The same user measured **about 483 MB on whatRust 0.7.0** with the same chats ([comment](https://github.com/karem505/whatRust/issues/91#issuecomment-7166875602)). These are single measurements, not a benchmark; your numbers depend on your chats and media. With several accounts, **Settings → Sleep unused accounts** frees the memory of accounts you have not opened for a while.

### Is whatRust lighter than the official WhatsApp Desktop app?
Its native shell is lighter because it doesn't bundle a Chromium browser engine the way the Electron-based official app does, so it has less baseline overhead. The WhatsApp Web content itself uses a similar amount in either app.

### Which operating systems does whatRust support?
Linux (WebKitGTK), Windows 10/11 (WebView2), and macOS 12.1+ (WKWebView).

### Can I use a proxy (SOCKS5 or HTTP)?

Yes. Open **Settings → Network**, pick **SOCKS5** or **HTTP**, enter the host and port, save, and restart whatRust (the settings page has a **Restart now** button). Every account's WhatsApp page then goes through that proxy. The default is **Off**.

- Proxies that need a **username and password are not supported** — the system webview engines (WebView2, WKWebView, WebKitGTK) don't accept credentials through this route, so whatRust rejects `user:pass@` rather than half-working. Use a local relay (e.g. a SOCKS5 forwarder on `127.0.0.1`) that handles the login for you.
- macOS needs **macOS 14 or later** for the proxy; on older versions the setting is disabled.
- If the saved proxy is ever invalid, whatRust blocks the connection instead of silently going direct.
- The update check and update download (see below) use the same proxy. If the saved proxy is invalid they fail instead of connecting directly. Links you open go to your default browser, which uses its own proxy settings.

### Does whatRust update itself? What does it send?

Yes, by default. A minute after start and then every 6 hours, whatRust asks `api.github.com` for the latest published release of `karem505/whatRust` (one anonymous request that sends only a `whatRust/<version>` User-Agent, no account, identifiers or usage data). If there is a newer version you get a notification (on Windows clicking it opens the page), an **Update to X.Y.Z** item in the tray menu, and **Settings → Updates** shows the release notes with **Download and install**. Files are downloaded from `github.com` and checked against the `SHA256SUMS` published with the release before anything is replaced or started; a mismatch, or a release without `SHA256SUMS`, is refused and the installed copy stays as it is.

How it installs depends on how you installed whatRust:

| Installed with | What happens |
|---|---|
| AppImage | replaced in place in the background; the new version starts the next time you open the app (or press **Restart now**) |
| macOS `.app` | replaced in place (the old bundle is kept until the swap succeeds); if its folder is not writable the `.dmg` is saved to Downloads and opened |
| Windows `.exe` setup | downloaded and verified in the background; the installer runs when you click **Restart and install** |
| Windows `.msi` | the MSI runs after you click **Download and install** |
| `.deb` | after you click **Download and install**; asks for your administrator password (`pkexec dpkg -i`) |
| Flatpak | the verified bundle is saved to Downloads and opened in your software center (the sandbox cannot update itself), or run `curl -fsSL https://raw.githubusercontent.com/karem505/whatRust/master/install-flatpak.sh \| sh` |
| built from source | only reported |

To turn it off, untick **Check for updates automatically** in **Settings → Updates** (the **Check now** button still works). **Install updates automatically** only applies where no password is needed; untick it to be asked first. Versions 0.6.10 and older do not have the updater: install the newest release by hand once.

### Windows Defender or VirusTotal flags the `.exe` installer
The Windows installers are not code-signed yet. Some antivirus engines flag unsigned NSIS installers (the `.exe`) by heuristics, while the `.msi`, with the same app inside, usually comes out clean ([#70](https://github.com/karem505/whatRust/issues/70), thanks @Iruhan21). Every release file is built on GitHub's public CI ([`release.yml`](.github/workflows/release.yml), logs on the Actions tab), and every release carries a `SHA256SUMS` file: if your download's SHA-256 matches, it is exactly the file CI built. If your antivirus blocks the `.exe`, use the `.msi` (x64).

### The window stays blank after I log in (old graphics card, Linux)
On GPUs with only OpenGL 2.1, WebKitGTK's GPU compositor can show the QR page but not WhatsApp's main page ([#87](https://github.com/karem505/whatRust/issues/87), thanks @yudhapriaw). Since 0.6.16, whatRust renders without the GPU automatically on Intel graphics older than Sandy Bridge. On any other GPU choose **Settings → Appearance → Rendering → Compatible** and restart whatRust.

### Is whatRust free and open source?
Yes — whatRust is free and open source under the MIT License. The source is on [GitHub](https://github.com/karem505/whatRust).

### Do voice messages, voice calls, and video calls work in whatRust?
Voice messages work on every platform — whatRust grants the webview microphone and camera access. Voice and video **calls** depend on the platform:

- **macOS:** yes. whatRust presents itself as the Safari that ships with your macOS — which is exactly what WKWebView is — so WhatsApp Web uses its Safari calling path.
- **Windows:** yes. WhatsApp Web now offers calls to Windows browsers, and voice and video calls connect inside whatRust's WebView2 window (confirmed on Windows 11, [#86](https://github.com/karem505/whatRust/issues/86)). Earlier, WhatsApp Web showed *"Make calls with the Windows app"* instead; if you still see that, WhatsApp hasn't enabled browser calling for your account yet.
- **Linux:** no. WhatsApp shows *"Your browser doesn't support calling"*, and that is accurate. The AppImage ships its own WebKitGTK, built **without** WebRTC, so what your distro has installed makes no difference there; the `.deb` and Flatpak use your distro's or the GNOME runtime's WebKitGTK, which usually lacks it too. Even a WebRTC-enabled WebKitGTK isn't enough today, because whatRust presents itself to WhatsApp as Chrome on Linux and WebKit can't run WhatsApp's Chrome calling path. This is an engine limitation, not a permissions problem — use the WhatsApp app on your phone for calls.

### Can whatRust transcribe voice messages?
Yes, with a speech-to-text program installed on your computer. whatRust does not include one and does not download a model. In **Settings → Startup**, turn on **Transcribe voice messages**, fill in **Transcription command** and restart whatRust. Then open a voice message's menu and choose **Transcribe**, or play it and press **Transcribe voice message**.

Two commands that work:

```
whisper-cli -m /path/to/ggml-large-v3-turbo.bin -l auto -nt -np -f {input}
transcribe-cli -q -m /path/to/cohere-transcribe-2.0-Q8_0.gguf -l ar --timestamps none -o {output} {input}
```

- `{input}` is the message as a 16 kHz mono WAV file. The text is read from what the program prints, or from the `{output}` file if the command uses it.
- Put paths with spaces in double quotes. The command runs directly, not through a shell, so `~`, `$HOME` and pipes do not work. If whatRust cannot find the program, use its full path.
- The audio is a temporary file that is deleted when the program ends. whatRust sends it nowhere; what your program does with it is up to that program.
- Messages up to 15 minutes, one at a time, 10 minutes of processing at most. The Flatpak sandbox cannot run programs installed on the system.

### Can I use multiple WhatsApp accounts in whatRust?
Yes. whatRust supports **multiple WhatsApp accounts** running at the same time — each opens in its own window with a fully isolated session, so different numbers stay logged in independently. Add, rename, and remove accounts from **Settings → Accounts**. On macOS this requires macOS 14 or later; Linux and Windows have no limit.

### Does whatRust have an app lock?

Yes. You can set a password under **Settings → Security** to require authentication before whatRust shows your chats. Biometric unlock (Windows Hello, Touch ID, or Linux polkit with an enrolled fingerprint) is an optional shortcut where the OS supports it. The lock controls window access — it does not encrypt data on disk (same posture as Signal Desktop). For at-rest protection use full-disk encryption.

### The global show/hide shortcut doesn't work on my Linux desktop (Wayland)

Wayland blocks apps from grabbing global hotkeys, so whatRust's built-in shortcut can't fire on a Wayland session (GNOME, KDE Plasma's Wayland, etc.) — this is a platform limitation, not specific to whatRust. The reliable approach is to let your desktop own the keybinding and have it toggle whatRust:

1. **Settings → Keyboard → View and Customize Shortcuts → Custom Shortcuts → +** (GNOME; KDE has an equivalent under *Custom Shortcuts*)
2. Name it `whatRust`, set the command to `whatrust --toggle`, and assign your key (e.g. `Ctrl+Shift+W`).

`whatrust --toggle` shows the window if it's hidden and hides it if it's visible — a true toggle that works on Wayland. For the Flatpak, bind `flatpak run io.github.karem505.whatRust --toggle` instead. (The built-in shortcut still works on X11, Windows, and macOS.)

### Does whatRust support the system tray and close-to-tray?
Yes. It adds a system tray icon with an unread-message badge, can close to the tray, and forwards new messages to native OS notifications.

### Do I have to log in every time I open whatRust?
No. Login is persistent — scan the QR code once via Linked Devices and you stay signed in across restarts.

### Is whatRust safe? Does it read my messages?
whatRust only loads the official `web.whatsapp.com` in a native webview and adds no message-handling layer of its own. The one exception is [voice message transcription](#can-whatrust-transcribe-voice-messages), which is off unless you turn it on and works only on the message you choose. It requests only the webview, microphone, and camera access that WhatsApp Web itself needs, and it is open source, so the code can be audited.

### My WhatsApp account went "under review" after linking whatRust — why?
whatRust doesn't talk to WhatsApp's servers itself: it shows the official `web.whatsapp.com` page, exactly as a browser tab would, and linking it is the same Linked Devices flow as WhatsApp Web. Account reviews are decided by WhatsApp's own automated systems, which whatRust can't see or influence. If your account is flagged, appeal through the WhatsApp app on your phone.

## Limitations

- **Windows unread count**: Windows tray icons ignore text labels, so the unread *number* appears only in the hover tooltip (the icon still switches to a badged variant). macOS shows the count on the Dock icon and Linux on the tray icon.
- **Linux launcher/dock badge**: the unread count is also sent to the launcher icon via the Unity `LauncherEntry` D-Bus API (.deb, AppImage with its `install.sh` desktop entry, and Flatpak). It shows on KDE Plasma's task manager, Dash to Dock / Ubuntu Dock, Plank and Latte; stock GNOME shows no app-icon badge without one of those extensions.
- **Notification click** focuses the window on Windows only — elsewhere use the tray icon or the global shortcut.
- **macOS** builds are unsigned (Apple Silicon and Intel). A `.dmg` downloaded with a browser shows "whatRust is damaged" until its quarantine flag is cleared (see Install).
- **macOS and Windows file drops** go directly to WhatsApp through the native webview. Drag files from Finder/File Explorer onto the open conversation; use the attach (+) button if a drag source does not provide a file the webview can read.
- **Linux drag-and-drop limits**: up to 200 files per drop, 500 MB per file, and 500 MB per drop total. Base64 transport is decoded incrementally while files stream in, but the page must still hold the final `File` data in memory. Larger batches can always be sent via WhatsApp's attach (+) → Document picker, which is not routed through these limits. Skipped files are reported in a notification. Native drops on macOS and Windows follow WhatsApp's own attachment limits.
- **Multiple accounts on macOS** require macOS 14+ (older macOS runs a single account); Linux and Windows are unrestricted.
- **Flatpak file access**: native drag-and-drop needs read-only access to your home
  files because Tauri does not yet route OS drops through the File Transfer portal.
  whatRust writes only to Downloads, its sandbox data, and its optional autostart entry.
  The wrapped WhatsApp page has no general filesystem API.

## Star history

whatRust passed **300 GitHub stars** in November 2026, and almost half of them came in November alone (144 new stars in the first two weeks, after 70 in October). If whatRust is useful to you, a ⭐ helps other Linux, Windows and macOS users find a lightweight WhatsApp Desktop alternative.

<a href="https://www.star-history.com/#karem505/whatRust&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=karem505/whatrust&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=karem505/whatrust&type=Date" />
    <img alt="whatRust GitHub star history: growth of the open-source WhatsApp desktop client for Linux, Windows and macOS" src="https://api.star-history.com/svg?repos=karem505/whatrust&type=Date" />
  </picture>
</a>

## Contributing

Contributions to this open-source WhatsApp client are welcome — open an issue or a pull request on [GitHub](https://github.com/karem505/whatRust). [CONTRIBUTING.md](CONTRIBUTING.md) has the build steps, the checks CI runs on every pull request, and what a good bug report includes (suggested in [#94](https://github.com/karem505/whatRust/issues/94) by @nishujangra).

## Privacy

whatRust collects no data and has no telemetry. It loads the official `web.whatsapp.com` page, and your chats stay between that page and WhatsApp's servers. The only other request it makes is the update check, which reads the latest release from GitHub's public API (`api.github.com`). Settings, logs and account profiles are stored only on your computer.

## Code signing policy

Windows builds are code signed for free through the [SignPath Foundation](https://signpath.org) program: free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org) (application in progress; see [#70](https://github.com/karem505/whatRust/issues/70)).

- Committers and reviewers: [karem505](https://github.com/karem505) (community pull requests are reviewed before they are merged)
- Approvers: [karem505](https://github.com/karem505)
- Every release is built by GitHub Actions from the tagged source in this repository ([`release.yml`](.github/workflows/release.yml)).

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it (see [Privacy](#privacy)).

## Disclaimer

whatRust is an unofficial, independent project. It is **not affiliated with, endorsed by, or sponsored by WhatsApp LLC or Meta Platforms, Inc.** "WhatsApp" is a trademark of its respective owner. whatRust only loads the official `web.whatsapp.com` interface in a native webview and does not modify or intercept WhatsApp's services.

## License

Released under the [MIT License](LICENSE).

## Built with

[Rust](https://www.rust-lang.org/) · [Tauri v2](https://tauri.app/) · [WhatsApp Web](https://web.whatsapp.com/)
