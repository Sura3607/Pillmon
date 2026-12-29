# pillmon — Official User Guide

> **Current version:** `v0.1.0`  
> ← Overview: [README.md](../README.md) · Version index: [CHANGELOG.md](../CHANGELOG.md) · Latest release notes: [v0.1.0](../releases/v0.1.0.md) · Developer commands: [COMMANDS.md](./COMMANDS.md)

This file (`docs/GUIDE.md`) is the **single official living guide** for `pillmon` and is always updated in place to match the latest version.

---

## 1. Verified Performance (`v0.1.0`)

| Metric | Measured (`--release`) | Target |
| --- | --- | --- |
| Executable size | **`361.5 KB`** (`370,176 B`) | Minimal |
| **Private Working Set** | **`0.33 MB`** | `< 5 MB` |
| Working Set / Private Mem | `1.20 MB` / `1.63 MB` | — |
| Handles / Threads | `100` / `4` | Zero leaks |
| **Idle CPU (5s average)** | **`0.03%`** | `< 0.3%` |
| `shcore.dll` loaded | `False` (`23` DLLs) | Minimal |
| Unit tests | **`13/13 passed`** (`0.31s`) | 100% |

---

## 2. Build, Run & Verification

**Requirements:** Windows 10/11 (x64) and Rust toolchain. The `x86_64-pc-windows-gnu` target uses `-C link-self-contained=yes` configured in `.cargo/config.toml` so `cargo test` runs cleanly.

```powershell
# Stop any running instance, build release binary, and launch
Stop-Process -Name pillmon -ErrorAction SilentlyContinue
cargo build --release
Start-Process .\target\release\pillmon.exe
```

Verify formatting, linting, and unit tests:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --nocapture
```

See [COMMANDS.md](./COMMANDS.md) for RAM/CPU benchmark commands.

> Only a single instance of `pillmon.exe` runs at a time, enforced by the `Local\PillmonSingleInstance` named mutex.

---

## 3. Modules Reference (6 Tabs)

When collapsed, the pill displays `CPU % · RAM % · GPU %` with subtle color thresholds (**amber** at `>= 70%`, **coral red** at `>= 85%`). Expanding reveals a 6-tab bar:

| Tab | Module | Features | On-Demand Behavior |
| --- | --- | --- | --- |
| `RAM` | **Top RAM** | Top 5 apps grouped by executable name, `X.X / Y.Y GB` total, safe 2-step **`[×]` → `[Kill]`** (`2.5s` confirmation window). | Scans only when expanded; drops buffers to capacity `0` on collapse. |
| `CPU` | **Top CPU** | Top 5 CPU consumers via `GetProcessTimes` delta (fast `450ms` first sample), safe 2-step **`[×]` → `[Kill]`**. | Scans only when expanded; resets `prev_times` to capacity `0` on collapse. |
| `NET` | **Network Speed** | Live `↓ Download` / `↑ Upload` rates (`GetIfTable2`), 24-bar sparkline, session totals + **`[Reset]`** button. | Samples only when expanded; resets baseline on collapse to prevent spikes. |
| `PORT` | **Dev Ports Radar** | TCP listening ports across **IPv4 + IPv6** (`GetExtendedTcpTable`), filters Windows system noise (`svchost`, `lsass`, etc.), **`[Dev]` / `[All]`** toggle, **`[↻]`** refresh, **`[Open]`** (`http://localhost:<port>`), and safe 2-step **`[×]` → `[Kill]`**. | Scans only when expanded; drops buffers to capacity `0` on collapse. |
| `PLAY` | **Now Playing (SMTC)** | Reads active media sessions (Spotify, Chrome, Edge, VLC, etc.) via WinRT SMTC on a short-lived MTA thread with `SendInput` fallback. Includes mini equalizer and **`[-]` `[|◀]` `[▶/❚❚]` `[▶|]` `[+]`** controls. | Queries only on expand, periodic open refresh, or user action. |
| `FOCUS` | **Focus & Caffeine** | Pomodoro countdown (`25m` / `50m` / `5m`, `Start/Pause`, `Reset`, completion beep) + **Caffeine** (`SetThreadExecutionState` keep-awake, automatically restored on exit). Shows compact **`MM:SS`** / **`DONE`** / **`AWAKE`** badge on the collapsed pill when active. | Zero heap allocations; shares the existing 1-second timer. |

---

## 4. Multi-Monitor Drag & Portrait Auto-Snap

![Multi-monitor drag and portrait-aware auto-snap](../assets/multimonitor-snap.png)

- **Drag freely:** Hold left mouse button and drag `> 4px` across any number of monitors (including negative-X/Y coordinates and mixed DPIs). Never steals window focus (`MA_NOACTIVATE`).
- **12 taskbar-safe anchors (`rcWork`):**
  - Top edge: `TopLeft`, `TopCenter`, `TopRight`
  - Bottom edge: `BottomLeft`, `BottomCenter`, `BottomRight`
  - Side edges: `LeftTop/Center/Bottom`, `RightTop/Center/Bottom`
- **Portrait monitor optimization (`height > width`, e.g. 23.8" `1080×1920`):**
  - Landscape monitors place side anchors at **`25% / 50% / 75%`**.
  - Portrait monitors automatically place side anchors at **`20% / 50% / 80%`** to reduce top/bottom dead space.
  - Snap scoring uses aspect-ratio-normalized integer distance `(dx/W)² + (dy/H)²` so dragging near a narrow portrait bezel snaps accurately to side anchors.
- **Auto vertical side pill (`56×116` logical px):** Docking to a left or right edge automatically switches to a stacked vertical layout (toggleable in the right-click menu).
- **Magnetic glide & edge preview:** While dragging, a glowing blue edge bar previews the nearest anchor; releasing glides smoothly via `ease_out_cubic` (`160ms`).
- **Per-monitor fullscreen auto-hide:** Combines `SHQueryUserNotificationState` with `MonitorFromWindow` so fullscreen apps on one monitor do not hide `pillmon` on your other monitors.

---

## 5. Global Hotkeys & Mouse Controls

### Global Hotkeys (`RegisterHotKey` — `0%` idle CPU)

| Shortcut | Action |
| --- | --- |
| `Win + Alt + M` | Jump pill to the monitor currently containing the cursor |
| `Win + Alt + P` | Expand / Pin / Collapse panel |
| `Win + Alt + H` | Quick hide / show pill |
| `Win + Alt + Space` | Global Play / Pause media |
| `Win + Alt + ]` | Cycle to next module and expand |
| `Win + Alt + C` | Toggle **Caffeine** (keep display and PC awake) |

### Mouse Gestures

| Gesture | Behavior |
| --- | --- |
| **Hover dwell (`0.35s`)** | Peek open (leaving auto-collapses and frees RAM) |
| **Left-click top bar** | Expand & **Pin open** / Unpin & collapse |
| **Left-click tab or button** | Switch module or trigger action (`Open`, `Kill`, `Play`, `Reset`, `Caffeine`) |
| **Scroll wheel (`WM_MOUSEWHEEL`)** | Cycle through all 6 modules (even when collapsed) |
| **Middle-click (`WM_MBUTTONUP`)** | Global Play / Pause media |
| **Left-drag (`> 4px`)** | Move across monitors and snap into 1 of 12 anchors |
| **Right-click** | Context menu: `Module`, `Quick Position (12)`, `Vertical on Sides`, `Lock Position`, `Shortcuts`, `Exit` |

---

## 6. Configuration (`config.ini`)

Saved automatically at `%LOCALAPPDATA%\pillmon\config.ini`:

```ini
anchor=top_center          # top_left/center/right | left_top/center/bottom | right_top/center/bottom | bottom_left/center/right
monitor_x=960              # Center X of the anchored monitor
monitor_y=520              # Center Y of the anchored monitor
has_monitor=1              # 1 = restore monitor_x/y, 0 = primary monitor
vertical_on_sides=1        # 1 = auto vertical pill on left/right edges
locked=0                   # 1 = lock position to prevent accidental drags
active_module=0            # 0=RAM, 1=CPU, 2=NET, 3=PORT, 4=PLAY, 5=FOCUS
```

---

## 7. Architecture

```text
src/
├── main.rs                # Per-Monitor DPI v2, ImmDisableIME, single-instance mutex
├── metrics/
│   ├── cpu.rs             # GetSystemTimes delta
│   ├── ram.rs             # GlobalMemoryStatusEx
│   ├── gpu.rs             # D3DKMT (gdi32.dll) — avoids waking sleeping dGPUs
│   ├── processes.rs       # Top RAM, CpuProcessTracker, safe terminate helpers
│   ├── ports.rs           # IPv4/IPv6 TCP listeners (GetExtendedTcpTable)
│   ├── net.rs             # Network throughput (GetIfTable2)
│   └── media.rs           # Windows SMTC bridge (MTA worker + SendInput fallback)
├── modules/               # PanelModule trait + 6 modules (top_ram, top_cpu, network, dev_ports, now_playing, focus)
└── ui/
    ├── canvas.rs          # DIBSection + SDF rounded pill + bitshift blending
    ├── layout.rs          # 12 anchors, portrait awareness, normalized snap, config.ini
    ├── win32_raii.rs      # RAII wrappers for HANDLE/HDC/HBITMAP/HFONT/HMENU
    └── window.rs          # Win32 message loop, drag/snap, tabs, pin mode, 6 hotkeys
```

---

## 8. Troubleshooting

- **Safe Kill does nothing:** Elevated/system processes require running `pillmon` with matching privileges; PID `0`, PID `4`, and `pillmon` itself are always protected.
- **No media track shown:** Ensure the player supports Windows SMTC (Spotify, Chrome, Edge, Firefox, VLC). Hardware media key fallback still works via `Win+Alt+Space` or middle-click.
- **SmartScreen warning:** Compile locally from source with `cargo build --release` (see [COMMANDS.md](./COMMANDS.md)).
