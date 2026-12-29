# COMMANDS.md — PowerShell Developer Handbook

> All commands below run directly in **Windows PowerShell** / **PowerShell 7 (`pwsh`)** from the repository root (`d:\Pillmon`).

## 1. Check / Install Rust Toolchain

Verify installed versions:

```powershell
rustc --version; cargo --version; rustup --version
```

Install Rust and add `clippy` / `rustfmt`:

```powershell
winget install Rustlang.Rustup
rustup update stable
rustup component add clippy rustfmt
```

## 2. Quick Checks (Format / Lint / Tests)

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --nocapture
```

> Auto-format code: `cargo fmt`

## 3. Stop Running Instance, Build Release & Run

Stop any running `pillmon.exe` first (avoids locked `.exe` errors on Windows):

```powershell
Stop-Process -Name pillmon -ErrorAction SilentlyContinue
```

Build optimized release binary:

```powershell
cargo build --release
```

One-liner (stop old → build release → launch detached):

```powershell
Stop-Process -Name pillmon -ErrorAction SilentlyContinue; cargo build --release; if ($?) { Start-Process .\target\release\pillmon.exe }
```

## 4. Check Executable Size

```powershell
Get-Item .\target\release\pillmon.exe | Select-Object Name, @{N='Size(KB)';E={[math]::Round($_.Length/1KB,1)}}, @{N='Size(MB)';E={[math]::Round($_.Length/1MB,2)}}, LastWriteTime
```

## 5. Benchmark Private Working Set & Idle CPU

Uses `Win32_PerfFormattedData_PerfProc_Process` to read the exact **Private Working Set** shown in Task Manager (locale-independent).

**Instant snapshot (Private WS, Working Set, CPU time):**

```powershell
$p = Get-Process -Name pillmon -ErrorAction Stop | Select-Object -First 1; $c = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($p.Id)"; [PSCustomObject]@{ Name=$p.ProcessName; PID=$p.Id; 'PrivateWS(MB)'=[math]::Round($c.WorkingSetPrivate/1MB,2); 'WorkingSet(MB)'=[math]::Round($p.WorkingSet64/1MB,2); 'CPU(s)'=[math]::Round($p.CPU,2) } | Format-Table -AutoSize
```

**5-second idle CPU average:**

```powershell
$p = Get-Process -Name pillmon -ErrorAction Stop | Select-Object -First 1; $c0 = $p.CPU; $t0 = Get-Date; Start-Sleep 5; $p.Refresh(); $dt = ((Get-Date) - $t0).TotalSeconds; $cpuPct = [math]::Round((($p.CPU - $c0) / ($dt * [Environment]::ProcessorCount)) * 100, 3); $c = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($p.Id)"; [PSCustomObject]@{ 'PrivateWS(MB)'=[math]::Round($c.WorkingSetPrivate/1MB,2); 'WorkingSet(MB)'=[math]::Round($p.WorkingSet64/1MB,2); 'AvgCPU(%)'=$cpuPct } | Format-Table -AutoSize
```

**Target thresholds:**
- `PrivateWS(MB)` **`< 5 MB`** (ideal `2–4 MB`; current `v0.1.0` measures **`0.33 MB`**)
- `AvgCPU(%)` **`< 0.3%`** while collapsed and idle (current `v0.1.0` measures **`0.03%`**)

## 6. Local Performance Gate & CI/CD

Run the same 3-tier Performance Gate used in CI (static binary/import/dependency/version checks + 5s warmup + 15s live soak):

```powershell
# Full static + runtime gate (stops any already-running pillmon instance first)
.\scripts\perf-gate.ps1 -StopExisting

# Instant static-only check (no process launch)
.\scripts\perf-gate.ps1 -SkipRuntime

# Runtime soak only (warmup + 15s live metrics)
.\scripts\perf-gate.ps1 -RuntimeOnly -StopExisting
```

Optional tag check (used by release builds):

```powershell
.\scripts\perf-gate.ps1 -ExpectedTag v0.1.2 -StopExisting
```

**GitHub Actions workflows:**
- **`.github/workflows/ci.yml`** (**active**): Runs on push/PR to `main` and manual dispatch as separate DAG jobs:
  - Parallel roots: `Lint & Format` (`cargo fmt`, `clippy -D warnings`), `Build (Release GNU)` (`cargo build --release --locked`, uploads binary), and `Compat Check (MSVC)` (`cargo test --target x86_64-pc-windows-msvc --locked`).
  - Dependent chain: `Unit Tests (GNU)` (`needs: build`) → `Perf Gate — Static Audit` and `Perf Gate — Runtime Soak` (`needs: [build, test-gnu]`, matrix).
- **`.github/workflows/release.yml`** (**manual-only**, `workflow_dispatch`): Not triggered on tag push yet (uncomment the `push.tags` block in the file to activate). Builds `.exe`, portable `.zip`, `SHA256SUMS.txt`, Sigstore build provenance attestation, and publishes a GitHub Release using `releases/vX.Y.Z.md` when present. Includes inactive `if: false` stubs for Scoop and WinGet.
