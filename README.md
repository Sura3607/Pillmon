<div align="center">

<img src="./assets/logo.jpg" alt="pillmon logo" width="96" />

# pillmon

**An ultra-lightweight Dynamic Island system monitor for Windows 11.**  
Written in **pure Rust + Win32 API** — no Electron, no WebView2, no background bloat.

<p>
  <img src="https://img.shields.io/badge/release-v0.2.1-3b82f6?style=flat" alt="Release v0.2.1" />
  <img src="https://img.shields.io/badge/Private%20RAM-0.33%20MB-10b981?style=flat" alt="Private RAM 0.33 MB" />
  <img src="https://img.shields.io/badge/Idle%20CPU-0.009%25-10b981?style=flat" alt="Idle CPU 0.009%" />
  <img src="https://img.shields.io/badge/binary-687.5%20KB-6366f1?style=flat" alt="Binary 687.5 KB" />
  <img src="https://img.shields.io/badge/license-MIT-f59e0b?style=flat" alt="MIT License" />
</p>

<p>
  <img src="https://img.shields.io/badge/Rust-000000?style=flat&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Win32%20API-0078D6?style=flat" alt="Win32 API" />
  <img src="https://img.shields.io/badge/GDI%20%2F%20DIBSection-1f2937?style=flat" alt="GDI / DIBSection" />
  <img src="https://img.shields.io/badge/Windows%2010%20%2F%2011-0078D4?style=flat" alt="Windows 10 / 11" />
  <img src="https://img.shields.io/badge/Zero%20WebView-10b981?style=flat" alt="Zero WebView" />
</p>

**[User Guide](./docs/GUIDE.md)** · **[Changelog](./CHANGELOG.md)** · **[Release Notes v0.2.1](./releases/v0.2.1.md)** · **[Releases](https://github.com/Sura3607/Pillmon/releases/latest)** · **[Commands](./docs/COMMANDS.md)**

<br />

<img src="./assets/hero.png" alt="pillmon hero showcase" width="100%" />

</div>

---

## Quick Start

**Install prebuilt (recommended, no admin required):**  
Download `pillmon-setup-vX.Y.Z-x86_64-windows.exe` from the **[latest GitHub Release](https://github.com/Sura3607/Pillmon/releases/latest)**. Check for future updates anytime from the right-click menu (**`Kiểm tra cập nhật`**).

**Or install via Scoop:**

```powershell
scoop bucket add sura3607 https://github.com/Sura3607/scoop-bucket
scoop install sura3607/pillmon
```

**Or build from source:**

```powershell
git clone https://github.com/Sura3607/Pillmon.git
cd Pillmon
cargo build --release
Start-Process .\target\release\pillmon.exe
```

> **Requirements:** Windows 10/11 (x64) and Rust toolchain (`x86_64-pc-windows-gnu` is preconfigured in `.cargo/config.toml`).  
> Looking for lint, test, and benchmark commands? See **[docs/COMMANDS.md](./docs/COMMANDS.md)**.

---

## Why pillmon?

Most desktop widgets ship an entire Chromium or WebView2 runtime just to show three numbers. **pillmon** talks directly to the Windows kernel and GDI so it practically disappears into your system tray budget.

- **Featherweight footprint:** `0.33 MB` Private Working Set (`0 KB` drift), `0.009%` idle CPU, `687.5 KB` `opt-level = 3` executable.
- **Strictly on-demand:** Process lists, TCP ports, and network counters are only queried while expanded — collapsing drops buffers straight back to zero capacity, backed by a `2.5 MB` RAM watchdog.
- **Gaming-safe & dual-GPU friendly:** Runs at `BelowNormal` priority + Windows 11 EcoQoS with coalescable timers, detects borderless fullscreen games directly, and reads GPU utilization via `D3DKMT` (`gdi32.dll`) without waking a sleeping discrete GPU (dGPU).
- **Zero focus stealing:** Uses `WS_EX_NOACTIVATE` + `MA_NOACTIVATE` so clicking or dragging never interrupts your active app or game.

| Metric (`--release`, 20s soak) | `pillmon v0.2.1` | Target |
| --- | :---: | :---: |
| Executable size | `687.5 KB` (`opt-level = 3`, icon + updater + tray) | `<= 800 KB` |
| **Private Working Set** | **`0.33 MB`** (`340 KB`, `0 KB` drift) | `< 5 MB` |
| **CPU idle** | **`0.009%`** (`BelowNormal` + EcoQoS) | `< 0.3%` |
| Handles / Threads / GDI | **`136` / `4` / `17`** (`0` drift) | Zero leaks |
| Loaded DLLs (idle) | **`25`** (`winhttp`/`bcrypt`/`iphlpapi`/`psapi`: `False`) | `<= 32` |
| Unit tests | **`25/25 passed`** | 100% |

---

## 6 On-Demand Modules

<p align="center">
  <img src="./assets/bento-features.png" alt="pillmon 6 on-demand modules bento showcase" width="100%" />
</p>

- **`RAM` — Top RAM:** Grouped top 5 memory consumers with total GB usage and safe 2-step `×` → `Kill` confirmation.
- **`CPU` — Top CPU:** Delta `GetProcessTimes` tracking (fast `450ms` initial sample) with grouped rows and safe 2-step `Kill`.
- **`NET` — Network Speed:** Live `↓ Download` / `↑ Upload` throughput (`GetIfTable2`), 24-bar sparkline, and session totals with `Reset`.
- **`PORT` — Dev Ports Radar:** On-demand IPv4 + IPv6 TCP listener scan (`GetExtendedTcpTable`), filters Windows noise, `[Dev]/[All]` toggle, one-click `Open` (`http://localhost:<port>`), and safe 2-step `Kill`.
- **`PLAY` — Now Playing (SMTC):** Non-blocking WinRT media session reader (Spotify, Chrome, Edge, VLC) with `SendInput` fallback, mini equalizer, and transport/volume buttons.
- **`FOCUS` — Focus & Caffeine:** Pomodoro timer (`25m` / `50m` / `5m`) plus `Caffeine` (`SetThreadExecutionState`) keep-awake toggle with compact pill badges (`MM:SS` / `DONE` / `AWAKE`).

> Full module behavior, configuration options, and internal architecture live in **[docs/GUIDE.md](./docs/GUIDE.md)**.

---

## Multi-Monitor & Portrait Auto-Snap

<p align="center">
  <img src="./assets/multimonitor-snap.png" alt="pillmon multi-monitor and portrait display auto-snap" width="100%" />
</p>

- **Drag across 3+ monitors:** Works seamlessly across negative coordinates and mixed-DPI displays.
- **Portrait-aware anchoring:** Automatically detects `height > width` (e.g. a vertical 23.8" `1080×1920` display), normalizes snap distance by `(dx/W)² + (dy/H)²`, and switches side anchors from `25% / 50% / 75%` to `20% / 50% / 80%`.
- **Auto vertical mode & smart fullscreen hide:** Morphs into a slim `56×116` vertical pill on left/right edges, and hides only when a fullscreen app occupies the **same monitor** as `pillmon`.

---

## Controls & Global Hotkeys

<p align="center">
  <img src="./assets/shortcuts-ux.png" alt="pillmon global hotkeys and mouse gestures" width="100%" />
</p>

| Shortcut | Action |
| --- | --- |
| `Win + Alt + M` | Jump pill to the monitor under the cursor |
| `Win + Alt + P` | Expand / Pin / Collapse panel |
| `Win + Alt + H` | Quick hide / show pill |
| `Win + Alt + Space` | Global Play / Pause media |
| `Win + Alt + ]` | Cycle to next module and open |
| `Win + Alt + C` | Toggle Caffeine (keep screen awake) |

---

## Documentation

| Document | Purpose |
| --- | --- |
| [docs/GUIDE.md](./docs/GUIDE.md) | **Single official user guide** (always updated in place for the latest release) |
| [CHANGELOG.md](./CHANGELOG.md) | Compact version index with links to individual release notes |
| [releases/v0.2.1.md](./releases/v0.2.1.md) | Detailed release notes for `v0.2.1` |
| [docs/COMMANDS.md](./docs/COMMANDS.md) | PowerShell handbook for checking, testing, building, and benchmarking |

---

## SmartScreen Notice

`pillmon` builds as an unsigned native Windows executable. If you share or download prebuilt binaries, Windows Defender SmartScreen may display an *"Unknown publisher"* prompt — you can verify safety anytime by reviewing the source and compiling locally with `cargo build --release`.

## License

Released under the [MIT License](./LICENSE) © 2026 [Sura3607](https://github.com/Sura3607).
