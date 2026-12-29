# COMMANDS.md — Sổ tay lệnh PowerShell cho `pillmon`

> Tất cả lệnh bên dưới dùng trực tiếp trên **Windows PowerShell** / **PowerShell 7 (`pwsh`)** tại thư mục gốc dự án (`d:\Pillmon`).

## 1. Kiểm tra / Cài đặt Rust toolchain

Kiểm tra phiên bản hiện có:

```powershell
rustc --version; cargo --version; rustup --version
```

Cài mới (nếu chưa có), cập nhật và thêm `clippy` / `rustfmt`:

```powershell
winget install Rustlang.Rustup
rustup update stable
rustup component add clippy rustfmt
```

## 2. Kiểm tra code nhanh (Type-check / Lint / Format)

```powershell
cargo check
cargo clippy --all-targets
cargo fmt --check
```

> Tự động format code khi `cargo fmt --check` báo lệch: `cargo fmt`

## 3. Tắt tiến trình cũ, Build bản tối ưu & Chạy

Tắt `pillmon.exe` đang chạy trước khi build lại (tránh lỗi lock file `.exe` trên Windows):

```powershell
Stop-Process -Name pillmon -ErrorAction SilentlyContinue
```

Build bản release tối ưu:

```powershell
cargo build --release
```

Combo 1 dòng (tắt bản cũ → build release → chạy nền):

```powershell
Stop-Process -Name pillmon -ErrorAction SilentlyContinue; cargo build --release; if ($?) { Start-Process .\target\release\pillmon.exe }
```

## 4. Kiểm tra dung lượng file `.exe` sau build

```powershell
Get-Item .\target\release\pillmon.exe | Select-Object Name, @{N='Size(KB)';E={[math]::Round($_.Length/1KB,1)}}, @{N='Size(MB)';E={[math]::Round($_.Length/1MB,2)}}, LastWriteTime
```

## 5. Đo RAM & CPU thực tế của `pillmon.exe` (Benchmark nhanh)

Dùng `Win32_PerfFormattedData_PerfProc_Process` để đọc đúng **Private Working Set** khớp với Task Manager (và không bị phụ thuộc ngôn ngữ Windows).

**Đo tức thời — Private Working Set (MB), Working Set (MB) và CPU time (s):**

```powershell
$p = Get-Process -Name pillmon -ErrorAction Stop | Select-Object -First 1; $c = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($p.Id)"; [PSCustomObject]@{ Name=$p.ProcessName; PID=$p.Id; 'PrivateWS(MB)'=[math]::Round($c.WorkingSetPrivate/1MB,2); 'WorkingSet(MB)'=[math]::Round($p.WorkingSet64/1MB,2); 'CPU(s)'=[math]::Round($p.CPU,2) } | Format-Table -AutoSize
```

**Đo CPU % trung bình khi idle (lấy mẫu 5 giây):**

```powershell
$p = Get-Process -Name pillmon -ErrorAction Stop | Select-Object -First 1; $c0 = $p.CPU; $t0 = Get-Date; Start-Sleep 5; $p.Refresh(); $dt = ((Get-Date) - $t0).TotalSeconds; $cpuPct = [math]::Round((($p.CPU - $c0) / ($dt * [Environment]::ProcessorCount)) * 100, 3); $c = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($p.Id)"; [PSCustomObject]@{ 'PrivateWS(MB)'=[math]::Round($c.WorkingSetPrivate/1MB,2); 'WorkingSet(MB)'=[math]::Round($p.WorkingSet64/1MB,2); 'AvgCPU(%)'=$cpuPct } | Format-Table -AutoSize
```

**Ngưỡng mục tiêu:**
- `PrivateWS(MB)` **`< 5 MB`** (lý tưởng `2–4 MB`)
- `AvgCPU(%)` **`< 0.3%`** khi thu gọn đứng yên
