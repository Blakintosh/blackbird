# Old vs new hot-path measurements for Blackbird, driven from outside the process through UI Automation, so the
# same script measures the C# (Avalonia) app and the Rust (GPUI) app on the same real install.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File hotpaths.ps1 -Exe <modlauncher.exe> -Label old -Runs 5 -Project zm_repl -DataDir <copy of the data folder>
#
# Windows PowerShell 5.1 (powershell.exe), which ships UIAutomationClient. Writes one JSON line per run to stdout.
#
# Metrics per run:
#   window_ms        process start -> first visible top-level window
#   projects_ms      process start -> an element named like the expected project is in the UIA tree
#   startup_cpu_ms   CPU time the app used to get there (user + kernel)
#   private_mb / ws_mb  process-tree private bytes and working set, 3 s after the project list appeared
#   idle_cpu_ms      CPU time used over the next 10 s with nothing happening (no UIA queries either)
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$Label,
    [int]$Runs = 5,
    [string]$Project = "zm_repl",
    [int]$TimeoutMs = 20000,
    # Each app reads and writes only this folder (BLACKBIRD_DATA_DIR), never %APPDATA%\Blackbird.
    [Parameter(Mandatory = $true)][string]$DataDir
)
$env:BLACKBIRD_DATA_DIR = $DataDir

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint cmd);
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h) && GetWindow(h, 4) == IntPtr.Zero) { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
}
"@

function Get-TreeMemory([int]$rootPid) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
    $ids = @($rootPid); $frontier = @($rootPid)
    while ($frontier.Count -gt 0) {
        $next = @($all | Where-Object { $frontier -contains $_.ParentProcessId } | ForEach-Object { $_.ProcessId })
        $ids += $next; $frontier = $next
    }
    $priv = 0; $ws = 0
    foreach ($id in $ids) { $p = Get-Process -Id $id -ErrorAction SilentlyContinue; if ($p) { $priv += $p.PrivateMemorySize64; $ws += $p.WorkingSet64 } }
    return @([math]::Round($priv / 1MB, 1), [math]::Round($ws / 1MB, 1))
}

function Find-Named($root, [string]$name) {
    $cond = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::NameProperty), $name
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
}

for ($run = 1; $run -le $Runs; $run++) {
    # Only processes this script started are ever stopped: a Blackbird the user has open is left alone. (The C#
    # app is single-instance, so it can only be measured while no other Blackbird is running.)
    Start-Sleep -Milliseconds 800
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $Exe -WorkingDirectory (Split-Path $Exe) -PassThru
    $hwnd = [IntPtr]::Zero
    while ($hwnd -eq [IntPtr]::Zero -and $sw.ElapsedMilliseconds -lt $TimeoutMs) { $hwnd = [W]::Find([uint32]$proc.Id); if ($hwnd -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 2 } }
    $windowMs = $sw.ElapsedMilliseconds
    $projectsMs = $null
    $startupCpu = $null
    $root = $null
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        try {
            # A fresh root each poll: a cached one can keep the tree from before the list arrived.
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
            # Avalonia names list items by their text; GPUI/AccessKit by aria_label (the project key "map:<name>").
            $hit = Find-Named $root $Project
            if (-not $hit) { $hit = Find-Named $root ("map:" + $Project) }
            if ($hit) { $projectsMs = $sw.ElapsedMilliseconds; $proc.Refresh(); $startupCpu = [int]$proc.TotalProcessorTime.TotalMilliseconds; break }
        } catch { $root = $null }
        Start-Sleep -Milliseconds 5
    }
    Start-Sleep -Seconds 3
    $mem = Get-TreeMemory $proc.Id
    $proc.Refresh(); $before = $proc.TotalProcessorTime.TotalMilliseconds
    Start-Sleep -Seconds 10
    $proc.Refresh(); $idleCpu = [int]($proc.TotalProcessorTime.TotalMilliseconds - $before)
    [pscustomobject]@{ label = $Label; run = $run; window_ms = $windowMs; projects_ms = $projectsMs; startup_cpu_ms = $startupCpu; private_mb = $mem[0]; ws_mb = $mem[1]; idle_cpu_ms = $idleCpu } | ConvertTo-Json -Compress
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
}
