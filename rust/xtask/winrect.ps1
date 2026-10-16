# The real on-screen rectangle of a process's main window, in logical (96 dpi) pixels, from Win32 (DWM's extended
# frame bounds, so the invisible resize border doesn't count), and optionally moves it first, the way dragging the
# title bar would. Used by window scenarios to check what the app can't report about itself.
#   powershell -File xtask/winrect.ps1 -ProcessId <pid> [-MoveTo "x,y"]
# Prints: x y width height maximized
param([Parameter(Mandatory)][int]$ProcessId, [string]$MoveTo)
$ErrorActionPreference = 'Stop'
Add-Type -Namespace W -Name U -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
[DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int s);
[DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
[DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
'@
$h = (Get-Process -Id $ProcessId).MainWindowHandle
if ($h -eq [IntPtr]::Zero) { throw "process $ProcessId has no main window" }
$scale = [W.U]::GetDpiForWindow($h) / 96.0
if ($MoveTo) {
    $x, $y = $MoveTo.Split(',') | ForEach-Object { [double]$_ }
    # SetWindowPos places the outer rect; offset by the invisible border so the visible frame lands on x,y.
    $outer = New-Object W.U+RECT; [W.U]::GetWindowRect($h, [ref]$outer) | Out-Null
    $frame = New-Object W.U+RECT; [W.U]::DwmGetWindowAttribute($h, 9, [ref]$frame, 16) | Out-Null
    $dx = $frame.L - $outer.L; $dy = $frame.T - $outer.T
    [W.U]::SetWindowPos($h, [IntPtr]::Zero, [int]($x * $scale) - $dx, [int]($y * $scale) - $dy, 0, 0, 0x0015) | Out-Null  # NOSIZE|NOZORDER|NOACTIVATE
    Start-Sleep -Milliseconds 200
}
$r = New-Object W.U+RECT
[W.U]::DwmGetWindowAttribute($h, 9, [ref]$r, 16) | Out-Null   # DWMWA_EXTENDED_FRAME_BOUNDS
$fmt = { param($v) [math]::Round($v / $scale) }
"{0} {1} {2} {3} {4}" -f (& $fmt $r.L), (& $fmt $r.T), (& $fmt ($r.R - $r.L)), (& $fmt ($r.B - $r.T)), [int][W.U]::IsZoomed($h)
