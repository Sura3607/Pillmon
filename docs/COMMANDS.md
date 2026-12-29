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
