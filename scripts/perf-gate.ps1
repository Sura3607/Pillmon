<#
.SYNOPSIS
    3-tier Performance Gate & Static Audit for pillmon (local & GitHub Actions).
.DESCRIPTION
    Tier 1 (Static): Binary size, PE VersionInfo, Cargo.toml / pillmon.rc / tag sync,
                     PE Import Table audit, and Cargo.lock forbidden crate guard.
    Tier 3 (Runtime): Warmup + soak measuring Private Working Set, RAM drift, idle CPU %,
                      CPU ms/s, handles, threads, GDI/USER objects, and loaded DLLs.
    Outputs a Markdown summary table to stdout and appends to $env:GITHUB_STEP_SUMMARY
    when running inside GitHub Actions.
#>
[CmdletBinding()]
param(
    [string]$ExePath = ".\target\release\pillmon.exe",
    [string]$ExpectedTag = "",
    [int]$WarmupSeconds = 5,
    [int]$SoakSeconds = 15,
    [double]$MaxExeKB = 800,
    [double]$MaxPrivateWsMB = 2.5,
    [double]$MaxRamDriftKB = 512,
    [double]$MaxIdleCpuPct = 0.30,
    [int]$MaxHandles = 150,
    [int]$MaxHandleDrift = 5,
    [int]$MaxThreads = 8,
    [int]$MaxGdiObjects = 25,
    [int]$MaxGdiDrift = 0,
    [int]$MaxLoadedDlls = 32,
    [switch]$StopExisting,
    [switch]$SkipRuntime,
    [switch]$RuntimeOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ($SkipRuntime -and $RuntimeOnly) {
    throw "Cannot specify both -SkipRuntime and -RuntimeOnly."
}

$rows = New-Object System.Collections.Generic.List[object]
$failures = New-Object System.Collections.Generic.List[string]
$notes = New-Object System.Collections.Generic.List[string]

function Add-Check {
    param(
        [string]$Metric,
        [string]$Measured,
        [string]$Threshold,
        [bool]$Passed,
        [string]$FailureMessage = ""
    )
    $status = if ($Passed) { "PASS" } else { "FAIL" }
    $rows.Add([PSCustomObject]@{
        Metric    = $Metric
        Measured  = $Measured
        Threshold = $Threshold
        Status    = $status
    })
    if (-not $Passed) {
        if ([string]::IsNullOrEmpty($FailureMessage)) {
            $FailureMessage = "$Metric failed (measured: $Measured, threshold: $Threshold)"
        }
        $failures.Add($FailureMessage)
    }
}

function Add-InfoRow {
    param(
        [string]$Metric,
        [string]$Measured,
        [string]$Threshold = "info"
    )
    $rows.Add([PSCustomObject]@{
        Metric    = $Metric
        Measured  = $Measured
        Threshold = $Threshold
        Status    = "INFO"
    })
}

function Get-RepoRoot {
    $scriptDir = Split-Path -Parent $PSCommandPath
    return (Resolve-Path (Join-Path $scriptDir "..")).Path
}

function Get-PrivateWsBytes {
    param(
        [int]$ProcessId,
        [System.Diagnostics.Process]$ProcessObj
    )
    for ($attempt = 0; $attempt -lt 2; $attempt++) {
        try {
            $perf = Get-CimInstance -ClassName Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$ProcessId" -ErrorAction Stop
            if ($null -ne $perf -and $null -ne $perf.WorkingSetPrivate) {
                return [double]$perf.WorkingSetPrivate
            }
        } catch {
            # Retry once below
        }
        if ($attempt -eq 0) {
            Start-Sleep -Milliseconds 300
        }
    }
    $notes.Add("Win32_PerfFormattedData_PerfProc_Process unavailable for PID $ProcessId; fell back to PrivateMemorySize64.")
    $ProcessObj.Refresh()
    return [double]$ProcessObj.PrivateMemorySize64
}

function Get-PeImportedDlls {
    param([string]$BinaryPath)

    $objdump = Get-Command objdump -ErrorAction SilentlyContinue
    if ($null -ne $objdump) {
        $output = & $objdump.Source -p $BinaryPath 2>$null
        if ($LASTEXITCODE -eq 0) {
            $dlls = foreach ($line in $output) {
                if ($line -match 'DLL Name:\s*(\S+)') {
                    $matches[1].ToLowerInvariant()
                }
            }
            return [PSCustomObject]@{
                Tool = "objdump"
                Dlls = @($dlls | Sort-Object -Unique)
            }
        }
    }

    $dumpbin = Get-Command dumpbin -ErrorAction SilentlyContinue
    if ($null -ne $dumpbin) {
        $output = & $dumpbin.Source /nologo /imports $BinaryPath 2>$null
        if ($LASTEXITCODE -eq 0) {
            $dlls = foreach ($line in $output) {
                if ($line -match '^\s{2,4}([A-Za-z0-9._-]+\.dll)\s*$') {
                    $matches[1].ToLowerInvariant()
                }
            }
            return [PSCustomObject]@{
                Tool = "dumpbin"
                Dlls = @($dlls | Sort-Object -Unique)
            }
        }
    }

    return [PSCustomObject]@{
        Tool = ""
        Dlls = @()
    }
}

$repoRoot = Get-RepoRoot
$cargoTomlPath = Join-Path $repoRoot "Cargo.toml"
$cargoLockPath = Join-Path $repoRoot "Cargo.lock"
$rcPath = Join-Path $repoRoot "assets\pillmon.rc"

$forbiddenStaticDlls = @(
    "shell32.dll",
    "iphlpapi.dll",
    "psapi.dll",
    "windowscodecs.dll",
    "iconcodecservice.dll",
    "msctf.dll",
    "webview2loader.dll",
    "pdh.dll",
    "d2d1.dll",
    "dwrite.dll",
    "winhttp.dll",
    "bcrypt.dll"
)

$forbiddenRuntimeDlls = @(
    "shell32.dll",
    "iphlpapi.dll",
    "psapi.dll",
    "windowscodecs.dll",
    "iconcodecservice.dll",
    "msctf.dll",
    "webview2loader.dll",
    "pdh.dll",
    "winhttp.dll",
    "bcrypt.dll"
)

$forbiddenCrates = @(
    "tokio",
    "async-std",
    "smol",
    "tauri",
    "wry",
    "webview2-com",
    "eframe",
    "egui",
    "iced",
    "slint",
    "actix-web",
    "axum",
    "reqwest"
)

# ==============================================================================
# Tier 1: Static Gate
# ==============================================================================

$cargoVersion = ""
if (-not $RuntimeOnly) {
if (Test-Path $cargoTomlPath) {
    $cargoContent = Get-Content -Path $cargoTomlPath -Raw
    if ($cargoContent -match '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') {
        $cargoVersion = $matches[1]
    }
}
Add-Check `
    -Metric "Cargo.toml version" `
    -Measured $(if ($cargoVersion) { $cargoVersion } else { "<missing>" }) `
    -Threshold "valid semver" `
    -Passed ([bool]$cargoVersion) `
    -FailureMessage "Could not extract version = ""X.Y.Z"" from Cargo.toml."

if (-not [string]::IsNullOrWhiteSpace($ExpectedTag)) {
    $tagVersion = $ExpectedTag -replace '^v', ''
    $tagMatch = ($cargoVersion -ne "") -and ($tagVersion -eq $cargoVersion)
    Add-Check `
        -Metric "Tag ↔ Cargo.toml sync" `
        -Measured "$ExpectedTag vs $cargoVersion" `
        -Threshold "exact match" `
        -Passed $tagMatch `
        -FailureMessage "Expected tag '$ExpectedTag' does not match Cargo.toml version '$cargoVersion'."
}

if ($cargoVersion -and (Test-Path $rcPath)) {
    $parts = $cargoVersion.Split('.')
    $commaVer = "$($parts[0]),$($parts[1]),$($parts[2]),0"
    $dotVer = "$cargoVersion.0"
    $rcContent = Get-Content -Path $rcPath -Raw
    $hasFileVer = $rcContent -match "(?m)^FILEVERSION\s+$([regex]::Escape($commaVer))\b"
    $hasProdVer = $rcContent -match "(?m)^PRODUCTVERSION\s+$([regex]::Escape($commaVer))\b"
    $hasStrFileVer = $rcContent -match "VALUE\s+""FileVersion"",\s*""$([regex]::Escape($dotVer))"""
    $hasStrProdVer = $rcContent -match "VALUE\s+""ProductVersion"",\s*""$([regex]::Escape($dotVer))"""
    $rcOk = $hasFileVer -and $hasProdVer -and $hasStrFileVer -and $hasStrProdVer
    Add-Check `
        -Metric "pillmon.rc version sync" `
        -Measured $(if ($rcOk) { $dotVer } else { "mismatch" }) `
        -Threshold $dotVer `
        -Passed $rcOk `
        -FailureMessage "assets/pillmon.rc versions do not match Cargo.toml version '$cargoVersion' (expected $commaVer / $dotVer)."
} elseif (-not (Test-Path $rcPath)) {
    Add-Check `
        -Metric "pillmon.rc version sync" `
        -Measured "<missing>" `
        -Threshold "exists & synced" `
        -Passed $false `
        -FailureMessage "assets/pillmon.rc not found."
}
}

$resolvedExe = $null
if (Test-Path $ExePath) {
    $resolvedExe = (Resolve-Path $ExePath).Path
}
Add-Check `
    -Metric "Release binary exists" `
    -Measured $(if ($resolvedExe) { $resolvedExe } else { "<not found: $ExePath>" }) `
    -Threshold "present" `
    -Passed ([bool]$resolvedExe) `
    -FailureMessage "Binary not found at '$ExePath'."

if (-not $RuntimeOnly) {
if ($resolvedExe) {
    $exeItem = Get-Item $resolvedExe
    $exeKB = [math]::Round($exeItem.Length / 1KB, 1)
    Add-Check `
        -Metric "Executable size" `
        -Measured "$exeKB KB ($($exeItem.Length) B)" `
        -Threshold "<= $MaxExeKB KB" `
        -Passed ($exeKB -le $MaxExeKB) `
        -FailureMessage "Executable size $exeKB KB exceeds limit $MaxExeKB KB."

    $verInfo = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($resolvedExe)
    $expectedDotVer = if ($cargoVersion) { "$cargoVersion.0" } else { "" }
    $peVerOk = ($verInfo.ProductName -eq "pillmon") -and ($expectedDotVer -ne "") -and ($verInfo.FileVersion -eq $expectedDotVer)
    Add-Check `
        -Metric "PE VersionInfo" `
        -Measured "$($verInfo.ProductName) / $($verInfo.FileVersion)" `
        -Threshold "pillmon / $expectedDotVer" `
        -Passed $peVerOk `
        -FailureMessage "PE VersionInfo mismatch: got ProductName='$($verInfo.ProductName)', FileVersion='$($verInfo.FileVersion)'."

    $importResult = Get-PeImportedDlls -BinaryPath $resolvedExe
    if ($importResult.Tool -eq "") {
        Add-Check `
            -Metric "PE import audit" `
            -Measured "<no objdump/dumpbin>" `
            -Threshold "0 forbidden DLLs" `
            -Passed $false `
            -FailureMessage "Neither objdump nor dumpbin was found on PATH to inspect PE imports."
    } else {
        $badImports = @($importResult.Dlls | Where-Object { $forbiddenStaticDlls -contains $_ })
        Add-Check `
            -Metric "PE import audit ($($importResult.Tool))" `
            -Measured $(if ($badImports.Count -eq 0) { "$($importResult.Dlls.Count) DLLs (0 forbidden)" } else { "FORBIDDEN: $($badImports -join ', ')" }) `
            -Threshold "0 forbidden eager DLLs" `
            -Passed ($badImports.Count -eq 0) `
            -FailureMessage "Forbidden eager DLL import(s) detected: $($badImports -join ', ')."
    }
}

if (Test-Path $cargoLockPath) {
    $lockContent = Get-Content -Path $cargoLockPath -Raw
    $pkgNames = [regex]::Matches($lockContent, '(?m)^name\s*=\s*"([^"]+)"') | ForEach-Object { $_.Groups[1].Value.ToLowerInvariant() } | Sort-Object -Unique
    $badCrates = @($pkgNames | Where-Object { $forbiddenCrates -contains $_ })
    Add-Check `
        -Metric "Cargo.lock guard" `
        -Measured $(if ($badCrates.Count -eq 0) { "$($pkgNames.Count) crates (0 forbidden)" } else { "FORBIDDEN: $($badCrates -join ', ')" }) `
        -Threshold "0 forbidden crates" `
        -Passed ($badCrates.Count -eq 0) `
        -FailureMessage "Forbidden heavy crate(s) found in Cargo.lock: $($badCrates -join ', ')."
} else {
    Add-Check `
        -Metric "Cargo.lock guard" `
        -Measured "<missing>" `
        -Threshold "present & clean" `
        -Passed $false `
        -FailureMessage "Cargo.lock not found at '$cargoLockPath'."
}
}

# ==============================================================================
# Tier 3: Live Runtime Soak Gate
# ==============================================================================

$cpuCores = [Environment]::ProcessorCount
$osCaption = [System.Environment]::OSVersion.VersionString

if ($SkipRuntime) {
    $notes.Add("Runtime soak gate skipped (-SkipRuntime).")
} elseif ($resolvedExe) {
    $existing = @(Get-Process -Name "pillmon" -ErrorAction SilentlyContinue)
    if ($existing.Count -gt 0) {
        if ($StopExisting) {
            $existing | Stop-Process -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 500
        } else {
            Add-Check `
                -Metric "Runtime single-instance preflight" `
                -Measured "$($existing.Count) running" `
                -Threshold "0 running (or pass -StopExisting)" `
                -Passed $false `
                -FailureMessage "Existing pillmon process detected (PID: $($existing.Id -join ', ')). Re-run with -StopExisting."
        }
    }

    if ($existing.Count -eq 0 -or $StopExisting) {
        if (-not ("PillmonPerf.Win32" -as [type])) {
            Add-Type -Namespace "PillmonPerf" -Name "Win32" -MemberDefinition @'
[DllImport("user32.dll")]
public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
'@
        }

        $proc = $null
        try {
            $proc = Start-Process -FilePath $resolvedExe -PassThru
            Start-Sleep -Seconds $WarmupSeconds
            $proc.Refresh()

            if ($proc.HasExited) {
                Add-Check `
                    -Metric "Runtime survival (warmup ${WarmupSeconds}s)" `
                    -Measured "exited (code $($proc.ExitCode))" `
                    -Threshold "alive" `
                    -Passed $false `
                    -FailureMessage "pillmon.exe exited prematurely during ${WarmupSeconds}s warmup with exit code $($proc.ExitCode)."
            } else {
                # Sample T0
                $ws0 = Get-PrivateWsBytes -ProcessId $proc.Id -ProcessObj $proc
                $cpu0 = $proc.TotalProcessorTime.TotalSeconds
                $h0 = $proc.HandleCount
                $t0 = $proc.Threads.Count
                $gdi0 = [int][PillmonPerf.Win32]::GetGuiResources($proc.Handle, 0)
                $user0 = [int][PillmonPerf.Win32]::GetGuiResources($proc.Handle, 1)
                $sw = [System.Diagnostics.Stopwatch]::StartNew()

                Start-Sleep -Seconds $SoakSeconds
                $sw.Stop()
                $proc.Refresh()

                if ($proc.HasExited) {
                    Add-Check `
                        -Metric "Runtime survival (soak ${SoakSeconds}s)" `
                        -Measured "exited (code $($proc.ExitCode))" `
                        -Threshold "alive" `
                        -Passed $false `
                        -FailureMessage "pillmon.exe exited prematurely during ${SoakSeconds}s soak with exit code $($proc.ExitCode)."
                } else {
                    # Sample T1
                    $elapsedSec = [math]::Max($sw.Elapsed.TotalSeconds, 0.001)
                    $ws1 = Get-PrivateWsBytes -ProcessId $proc.Id -ProcessObj $proc
                    $cpu1 = $proc.TotalProcessorTime.TotalSeconds
                    $h1 = $proc.HandleCount
                    $t1 = $proc.Threads.Count
                    $gdi1 = [int][PillmonPerf.Win32]::GetGuiResources($proc.Handle, 0)
                    $user1 = [int][PillmonPerf.Win32]::GetGuiResources($proc.Handle, 1)

                    $loadedDlls = @()
                    try {
                        $loadedDlls = @($proc.Modules | Where-Object { $_.ModuleName -like "*.dll" } | ForEach-Object { $_.ModuleName.ToLowerInvariant() } | Sort-Object -Unique)
                    } catch {
                        $notes.Add("Could not enumerate process modules: $($_.Exception.Message)")
                    }

                    $privateWsMB = [math]::Round($ws1 / 1MB, 2)
                    $ramDriftKB = [math]::Round(($ws1 - $ws0) / 1KB, 1)
                    $cpuDeltaSec = [math]::Max($cpu1 - $cpu0, 0.0)
                    $avgCpuPct = [math]::Round(($cpuDeltaSec / ($elapsedSec * $cpuCores)) * 100, 3)
                    $cpuMsPerSec = [math]::Round(($cpuDeltaSec * 1000) / $elapsedSec, 2)
                    $handleDrift = $h1 - $h0
                    $gdiDrift = $gdi1 - $gdi0

                    Add-Check -Metric "Runtime survival" -Measured "alive ($([math]::Round($elapsedSec, 1))s soak)" -Threshold "alive" -Passed $true
                    Add-Check -Metric "Private Working Set" -Measured "$privateWsMB MB ($([math]::Round($ws1 / 1KB, 0)) KB)" -Threshold "<= $MaxPrivateWsMB MB" -Passed ($privateWsMB -le $MaxPrivateWsMB)
                    Add-Check -Metric "RAM drift (T0 -> T1)" -Measured "$ramDriftKB KB" -Threshold "<= $MaxRamDriftKB KB" -Passed ($ramDriftKB -le $MaxRamDriftKB)
                    Add-Check -Metric "Idle CPU %" -Measured "$avgCpuPct% ($cpuCores cores)" -Threshold "<= $MaxIdleCpuPct%" -Passed ($avgCpuPct -le $MaxIdleCpuPct)
                    Add-InfoRow -Metric "CPU time rate" -Measured "$cpuMsPerSec ms/s" -Threshold "info"
                    Add-Check -Metric "Kernel handles" -Measured "$h1" -Threshold "<= $MaxHandles" -Passed ($h1 -le $MaxHandles)
                    Add-Check -Metric "Handle drift (T0 -> T1)" -Measured "$handleDrift" -Threshold "<= $MaxHandleDrift" -Passed ($handleDrift -le $MaxHandleDrift)
                    Add-Check -Metric "Threads" -Measured "$t1" -Threshold "<= $MaxThreads" -Passed ($t1 -le $MaxThreads)
                    Add-Check -Metric "GDI objects" -Measured "$gdi1 (USER: $user1)" -Threshold "<= $MaxGdiObjects" -Passed ($gdi1 -le $MaxGdiObjects)
                    Add-Check -Metric "GDI drift (T0 -> T1)" -Measured "$gdiDrift" -Threshold "<= $MaxGdiDrift" -Passed ($gdiDrift -le $MaxGdiDrift)

                    if ($loadedDlls.Count -gt 0) {
                        Add-Check -Metric "Loaded DLLs (idle)" -Measured "$($loadedDlls.Count)" -Threshold "<= $MaxLoadedDlls" -Passed ($loadedDlls.Count -le $MaxLoadedDlls)
                        $badRuntime = @($loadedDlls | Where-Object { $forbiddenRuntimeDlls -contains $_ })
                        Add-Check `
                            -Metric "Forbidden runtime DLLs" `
                            -Measured $(if ($badRuntime.Count -eq 0) { "none" } else { $badRuntime -join ", " }) `
                            -Threshold "none" `
                            -Passed ($badRuntime.Count -eq 0) `
                            -FailureMessage "Forbidden DLL(s) loaded at idle: $($badRuntime -join ', ')."
                    }
                }
            }
        } finally {
            if ($null -ne $proc -and -not $proc.HasExited) {
                Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
            }
        }
    }
}

# ==============================================================================
# Summary Output (stdout + GitHub Step Summary)
# ==============================================================================

$heading = if ($SkipRuntime) {
    "### pillmon Performance Gate — Static Audit"
} elseif ($RuntimeOnly) {
    "### pillmon Performance Gate — Runtime Soak"
} else {
    "### pillmon Performance Gate Report"
}

$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine($heading)
[void]$sb.AppendLine("")
[void]$sb.AppendLine("- **OS:** ``$osCaption`` ($cpuCores logical cores)")
[void]$sb.AppendLine("- **Binary:** ``$ExePath``")
if (-not $SkipRuntime) {
    [void]$sb.AppendLine("- **Soak:** ${WarmupSeconds}s warmup + ${SoakSeconds}s measurement")
}
[void]$sb.AppendLine("")
[void]$sb.AppendLine("| Metric | Measured | Threshold | Status |")
[void]$sb.AppendLine("| --- | --- | --- | :---: |")
foreach ($row in $rows) {
    $badge = switch ($row.Status) {
        "PASS" { "PASS" }
        "FAIL" { "**FAIL**" }
        default { "INFO" }
    }
    [void]$sb.AppendLine("| $($row.Metric) | $($row.Measured) | $($row.Threshold) | $badge |")
}

if ($notes.Count -gt 0) {
    [void]$sb.AppendLine("")
    foreach ($note in $notes) {
        [void]$sb.AppendLine("> **Note:** $note")
    }
}

if ($failures.Count -gt 0) {
    [void]$sb.AppendLine("")
    [void]$sb.AppendLine("**Result: FAILED ($($failures.Count) issue(s))**")
    foreach ($f in $failures) {
        [void]$sb.AppendLine("- $f")
    }
} else {
    [void]$sb.AppendLine("")
    [void]$sb.AppendLine("**Result: PASSED**")
}

$report = $sb.ToString()
Write-Output $report

if ($env:GITHUB_STEP_SUMMARY) {
    Add-Content -Path $env:GITHUB_STEP_SUMMARY -Value $report -Encoding UTF8
}

if ($failures.Count -gt 0) {
    exit 1
}
exit 0
