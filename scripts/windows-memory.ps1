<#
.SYNOPSIS
Starts Timer App, records its memory through four phases, and stops it.

.DESCRIPTION
The phases are: alone in front, covered by another window, full screen, and the projector
window. Each lasts -PhaseSeconds, with a sample every -IntervalSeconds.

Timer App runs against a scratch data folder, so your own timers are untouched. It is stopped
early if its private memory passes -LimitMB, and always stopped at the end.

Writes samples.csv (and, with -Screenshots, one picture of the screen per phase) to -OutDir.
Exits with 1 if private memory grew by more than -MaxGrowthMB or reached -LimitMB.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File windows-memory.ps1
#>
param(
    # timer-app.exe; found in the MSI's or the setup's install folder when left out.
    [string]$AppPath,
    [int]$PhaseSeconds = 30,
    [int]$IntervalSeconds = 2,
    [int]$LimitMB = 3072,
    [int]$MaxGrowthMB = 150,
    [string]$OutDir = (Join-Path $env:TEMP 'timer-app-memory'),
    # Save the whole screen at the end of each phase. Off by default: it shows whatever is open.
    [switch]$Screenshots
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace TimerAppProbe -Name Win32 -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint processId);
[DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
'@

if (-not $AppPath) {
    $candidates = @(
        (Join-Path $env:ProgramFiles 'Timer App\timer-app.exe'),
        (Join-Path $env:LOCALAPPDATA 'Timer App\timer-app.exe')
    )
    $AppPath = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $AppPath) {
        throw "Timer App is not in $($candidates -join ' or '). Pass its path with -AppPath."
    }
}
$AppPath = (Resolve-Path $AppPath).Path

$running = @(Get-Process -Name 'timer-app' -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) {
    throw "Timer App is already running (process $($running.Id -join ', ')). Quit it first, so only the copy this script starts is measured."
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
# A fresh data folder each run, as on a first launch.
$dataDir = Join-Path $OutDir 'data'
if (Test-Path $dataDir) { Remove-Item -Recurse -Force $dataDir }
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null

$rows = New-Object System.Collections.Generic.List[object]
$script:hitLimit = $false
$script:openedInFront = $false
$script:app = $null
$script:cover = $null
$started = Get-Date

function Get-GpuMB([int]$id) {
    # The counter names are in English only; on other languages these columns stay empty.
    try {
        $samples = (Get-Counter -ErrorAction Stop -Counter @(
                "\GPU Process Memory(pid_$($id)_*)\Dedicated Usage",
                "\GPU Process Memory(pid_$($id)_*)\Shared Usage"
            )).CounterSamples
        $dedicated = ($samples | Where-Object { $_.Path -like '*dedicated usage' } | Measure-Object CookedValue -Sum).Sum
        $shared = ($samples | Where-Object { $_.Path -like '*shared usage' } | Measure-Object CookedValue -Sum).Sum
        return @([math]::Round($dedicated / 1MB), [math]::Round($shared / 1MB))
    } catch {
        return @($null, $null)
    }
}

function Add-Sample([string]$phase) {
    $app = $script:app
    $app.Refresh()
    $gpu = Get-GpuMB $app.Id
    $row = [pscustomobject]@{
        Seconds      = [int]((Get-Date) - $started).TotalSeconds
        Phase        = $phase
        PrivateMB    = [math]::Round($app.PrivateMemorySize64 / 1MB)
        WorkingSetMB = [math]::Round($app.WorkingSet64 / 1MB)
        GpuDedicatedMB = $gpu[0]
        GpuSharedMB  = $gpu[1]
        CpuSeconds   = [math]::Round($app.TotalProcessorTime.TotalSeconds, 1)
        Threads      = $app.Threads.Count
        Handles      = $app.HandleCount
        GdiObjects   = [TimerAppProbe.Win32]::GetGuiResources($app.Handle, 0)
        UserObjects  = [TimerAppProbe.Win32]::GetGuiResources($app.Handle, 1)
    }
    $rows.Add($row)
    Write-Host ('{0,4}s  {1,-12} private {2,6} MB  working set {3,6} MB  gpu {4,5}/{5,5} MB  cpu {6,6}s  threads {7,3}  handles {8,5}  gdi {9,4}  user {10,4}' -f `
            $row.Seconds, $row.Phase, $row.PrivateMB, $row.WorkingSetMB, $row.GpuDedicatedMB, $row.GpuSharedMB,
        $row.CpuSeconds, $row.Threads, $row.Handles, $row.GdiObjects, $row.UserObjects)
    return $row
}

function Wait-Pumping([double]$seconds) {
    # Keeps the covering window responsive while waiting.
    $until = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $until) {
        [System.Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 100
    }
}

# Returns false when the app reached the memory limit.
function Invoke-Phase([string]$name) {
    Write-Host "== $name"
    $until = (Get-Date).AddSeconds($PhaseSeconds)
    while ((Get-Date) -lt $until) {
        if ($script:app.HasExited) {
            throw "Timer App quit during '$name' with code $($script:app.ExitCode). See stderr.txt in $OutDir."
        }
        $row = Add-Sample $name
        if ($row.PrivateMB -ge $LimitMB) {
            $script:hitLimit = $true
            Write-Host "Stopping: Timer App reached $($row.PrivateMB) MB, the $LimitMB MB limit."
            return $false
        }
        Wait-Pumping $IntervalSeconds
    }
    if ($Screenshots) { Save-Screen $name }
    return $true
}

function Save-Screen([string]$name) {
    try {
        $area = [System.Windows.Forms.SystemInformation]::VirtualScreen
        $bitmap = New-Object System.Drawing.Bitmap $area.Width, $area.Height
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen($area.Left, $area.Top, 0, 0, $bitmap.Size)
        $bitmap.Save((Join-Path $OutDir (($name -replace ' ', '-') + '.png')))
        $graphics.Dispose()
        $bitmap.Dispose()
    } catch {
        Write-Host "No screenshot for ${name}: $_"
    }
}

function Set-AppInFront {
    $shell = New-Object -ComObject WScript.Shell
    [void]$shell.AppActivate($script:app.Id)
    $script:app.Refresh()
    [void][TimerAppProbe.Win32]::SetForegroundWindow($script:app.MainWindowHandle)
    Wait-Pumping 0.5
}

function Send-Shortcut([string]$keys) {
    Set-AppInFront
    [System.Windows.Forms.SendKeys]::SendWait($keys)
    Wait-Pumping 1
}

$previousDataDir = $env:TIMER_APP_DATA_DIR
try {
    $env:TIMER_APP_DATA_DIR = $dataDir
    Write-Host "Starting $AppPath"
    $script:app = Start-Process -FilePath $AppPath -PassThru `
        -RedirectStandardOutput (Join-Path $OutDir 'stdout.txt') `
        -RedirectStandardError (Join-Path $OutDir 'stderr.txt')

    $deadline = (Get-Date).AddSeconds(30)
    while ($script:app.MainWindowHandle -eq [IntPtr]::Zero) {
        if ($script:app.HasExited) {
            throw "Timer App quit while starting, with code $($script:app.ExitCode). See stderr.txt in $OutDir."
        }
        if ((Get-Date) -gt $deadline) { throw 'Timer App showed no window within 30 seconds.' }
        Start-Sleep -Milliseconds 250
        $script:app.Refresh()
    }

    # Before this script brings it forward: did the app put its own window in front?
    Wait-Pumping 2
    $frontProcess = [uint32]0
    [void][TimerAppProbe.Win32]::GetWindowThreadProcessId([TimerAppProbe.Win32]::GetForegroundWindow(), [ref]$frontProcess)
    $script:openedInFront = ($frontProcess -eq $script:app.Id)
    Write-Host "Opened in front of other windows: $(if ($script:openedInFront) { 'yes' } else { 'no' })"

    $ok = $true
    Set-AppInFront
    $ok = Invoke-Phase 'in front'

    if ($ok) {
        $script:cover = New-Object System.Windows.Forms.Form
        $script:cover.Text = 'Covering Timer App'
        $script:cover.BackColor = [System.Drawing.Color]::DimGray
        $script:cover.WindowState = 'Maximized'
        $script:cover.TopMost = $true
        $script:cover.Show()
        Wait-Pumping 1
        $ok = Invoke-Phase 'covered'
        $script:cover.Close()
        $script:cover.Dispose()
        $script:cover = $null
    }

    if ($ok) {
        Send-Shortcut '^+f'
        $ok = Invoke-Phase 'full screen'
        Send-Shortcut '^+f'
    }

    if ($ok) {
        Send-Shortcut '^+p'
        $ok = Invoke-Phase 'projector'
    }
} finally {
    if ($script:cover) { $script:cover.Close(); $script:cover.Dispose() }
    if ($script:app -and -not $script:app.HasExited) {
        $script:app.Kill()
        $script:app.WaitForExit(10000) | Out-Null
    }
    $env:TIMER_APP_DATA_DIR = $previousDataDir
    if ($rows.Count -gt 0) {
        $rows | Export-Csv -NoTypeInformation -Path (Join-Path $OutDir 'samples.csv')
    }
}

Write-Host ''
Write-Host '== Summary'
foreach ($group in ($rows | Group-Object Phase)) {
    $first = $group.Group[0]
    $last = $group.Group[$group.Count - 1]
    $minutes = [math]::Max(($last.Seconds - $first.Seconds) / 60, 0.01)
    Write-Host ('{0,-12} {1,6} MB -> {2,6} MB  ({3,7:N0} MB a minute)' -f `
            $group.Name, $first.PrivateMB, $last.PrivateMB, (($last.PrivateMB - $first.PrivateMB) / $minutes))
}
$baseline = $rows[0].PrivateMB
$peak = ($rows | Measure-Object PrivateMB -Maximum).Maximum
$growth = $peak - $baseline
Write-Host "Private memory: $baseline MB at first sample, $peak MB at most, $growth MB of growth."
Write-Host "Opened in front of other windows: $(if ($script:openedInFront) { 'yes' } else { 'no' })"
Write-Host "Samples: $(Join-Path $OutDir 'samples.csv')"

if ($script:hitLimit -or $growth -gt $MaxGrowthMB) {
    Write-Host "FAIL: memory grew by more than $MaxGrowthMB MB."
    exit 1
}
Write-Host "OK: memory grew by $MaxGrowthMB MB or less."
