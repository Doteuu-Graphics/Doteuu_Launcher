# L0 UI spike measurement (Windows). Measures one built executable:
#   - file size
#   - time from process start until its main window exists and until its content is painted (median of N runs)
#   - idle memory of the whole process tree (WebView2 children included) after a settle time
#   - idle CPU of the process tree over a sampling window
# Usage: pwsh -File spikes/measure.ps1 -Exe <path> [-Runs 5] [-Settle 10] [-Sample 30]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [int]$Runs = 5,
    [int]$Settle = 10,
    [int]$Sample = 30,
    [int]$ProbeX = 975,
    [int]$ProbeY = 225
)
$ErrorActionPreference = 'Stop'

# Largest visible top-level window of a process (MainWindowHandle can be a hidden helper window).
Add-Type @"
using System; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public delegate bool EnumProc(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr p);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public static IntPtr Main(uint pid) {
    IntPtr best = IntPtr.Zero; long area = 0;
    EnumWindows((h, p) => {
      uint wp; GetWindowThreadProcessId(h, out wp);
      if (wp == pid && IsWindowVisible(h)) {
        RECT r; GetWindowRect(h, out r);
        long a = (long)(r.R - r.L) * (r.B - r.T);
        if (a > area && (r.R - r.L) > 200) { area = a; best = h; }
      }
      return true;
    }, IntPtr.Zero);
    return best;
  }
}
"@
[Win]::SetProcessDPIAware() | Out-Null


function Get-Tree([int]$RootId) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
    $ids = New-Object System.Collections.Generic.List[int]
    $ids.Add($RootId)
    $i = 0
    while ($i -lt $ids.Count) {
        $parent = $ids[$i]
        foreach ($p in $all) { if ($p.ParentProcessId -eq $parent -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
        $i++
    }
    $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
}

function Stop-Tree([int]$RootId) {
    Get-Tree $RootId | Sort-Object Id -Descending | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
}

$file = Get-Item $Exe
$result = [ordered]@{ exe = $file.Name; sizeMB = [math]::Round($file.Length / 1MB, 2) }

# Start-up: (a) time until a visible main window (wider than 200 px) exists and
# (b) time until the content is painted, detected when the pixel at (ProbeX, ProbeY)
# inside the window (default: the Play button) turns the key colour.
Add-Type -AssemblyName System.Drawing
function Test-Painted([IntPtr]$Handle) {
    $rect = New-Object Win+RECT
    [Win]::GetWindowRect($Handle, [ref]$rect) | Out-Null
    $bmp = New-Object System.Drawing.Bitmap 1, 1
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($rect.L + $ProbeX, $rect.T + $ProbeY, 0, 0, $bmp.Size)
    $c = $bmp.GetPixel(0, 0)
    $g.Dispose(); $bmp.Dispose()
    return ([math]::Abs($c.R - 143) -lt 24 -and [math]::Abs($c.G - 192) -lt 24 -and [math]::Abs($c.B - 112) -lt 24)
}
$times = @(); $paints = @()
for ($r = 1; $r -le $Runs; $r++) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $file.FullName -PassThru
    $h = [IntPtr]::Zero
    while ($h -eq [IntPtr]::Zero) {
        if ($sw.ElapsedMilliseconds -gt 20000) { throw "window did not appear" }
        Start-Sleep -Milliseconds 2
        $h = [Win]::Main([uint32]$p.Id)
    }
    $times += $sw.ElapsedMilliseconds
    [Win]::SetForegroundWindow($h) | Out-Null
    while (-not (Test-Painted $h)) {
        if ($sw.ElapsedMilliseconds -gt 20000) { throw "content was not painted" }
        Start-Sleep -Milliseconds 2
    }
    $paints += $sw.ElapsedMilliseconds
    Start-Sleep -Milliseconds 1000
    Stop-Tree $p.Id
    Start-Sleep -Milliseconds 800
}
function Get-Median($xs) { $s = $xs | Sort-Object; $s[[int][math]::Floor($s.Count / 2)] }
$result.windowMsMedian = Get-Median $times
$result.paintMsMedian = Get-Median $paints
$result.windowMsAll = ($times -join ',')
$result.paintMsAll = ($paints -join ',')

# Idle memory and CPU of the whole tree.
$p = Start-Process -FilePath $file.FullName -PassThru
Start-Sleep -Seconds $Settle
$tree = Get-Tree $p.Id
$result.processes = $tree.Count
$result.workingSetMB = [math]::Round((($tree | Measure-Object WorkingSet64 -Sum).Sum) / 1MB, 1)
$result.privateMB = [math]::Round((($tree | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB, 1)
$cpu0 = ($tree | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum
Start-Sleep -Seconds $Sample
$tree = Get-Tree $p.Id
$cpu1 = ($tree | ForEach-Object { $_.Refresh(); $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum
$cores = [Environment]::ProcessorCount
$result.idleCpuPercentOfMachine = [math]::Round((($cpu1 - $cpu0) / ($Sample * 1000)) / $cores * 100, 4)
Stop-Tree $p.Id

[pscustomobject]$result | ConvertTo-Json
