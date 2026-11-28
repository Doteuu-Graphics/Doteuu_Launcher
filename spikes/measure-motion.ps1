# L0 UI spike: cost of continuous animation (Windows).
# Starts the executable with DL_SPIKE_MOTION=1 (drifting background image + pulsing cards),
# waits, then samples CPU and GPU (3D engine) utilisation of the whole process tree.
# Usage: pwsh -File spikes/measure-motion.ps1 -Exe <path> [-Settle 5] [-Sample 20]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [int]$Settle = 5,
    [int]$Sample = 20
)
$ErrorActionPreference = 'Stop'

function Get-TreeIds([int]$RootId) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
    $ids = New-Object System.Collections.Generic.List[int]
    $ids.Add($RootId)
    $i = 0
    while ($i -lt $ids.Count) {
        foreach ($p in $all) { if ($p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
        $i++
    }
    $ids
}

$env:DL_SPIKE_MOTION = '1'
$p = Start-Process -FilePath (Get-Item $Exe).FullName -PassThru
Remove-Item Env:DL_SPIKE_MOTION
Start-Sleep -Seconds $Settle

$ids = Get-TreeIds $p.Id
$procs = $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
$cpu0 = ($procs | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum

# GPU: sum "Utilization Percentage" of 3D engine instances that belong to the tree, averaged over samples.
$pattern = '(' + (($ids | ForEach-Object { "pid_$_" }) -join '|') + ')_.*engtype_3D'
$gpuSamples = @()
for ($s = 0; $s -lt $Sample; $s++) {
    $set = Get-Counter '\GPU Engine(*)\Utilization Percentage' -ErrorAction SilentlyContinue
    $sum = ($set.CounterSamples | Where-Object { $_.InstanceName -match $pattern } | Measure-Object CookedValue -Sum).Sum
    $gpuSamples += [double]$sum
}

$procs = $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
$cpu1 = ($procs | ForEach-Object { $_.Refresh(); $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum
$elapsed = $Sample * 1000.0  # Get-Counter takes about 1 s per sample
$cores = [Environment]::ProcessorCount

[pscustomobject][ordered]@{
    exe                       = (Get-Item $Exe).Name
    processes                 = $ids.Count
    cpuPercentOfOneCore       = [math]::Round(($cpu1 - $cpu0) / $elapsed * 100, 2)
    cpuPercentOfMachine       = [math]::Round(($cpu1 - $cpu0) / $elapsed / $cores * 100, 2)
    gpu3dPercentAvg           = [math]::Round((($gpuSamples | Measure-Object -Average).Average), 2)
    privateMB                 = [math]::Round((($procs | Measure-Object PrivateMemorySize64 -Sum).Sum) / 1MB, 1)
    workingSetMB              = [math]::Round((($procs | Measure-Object WorkingSet64 -Sum).Sum) / 1MB, 1)
} | ConvertTo-Json

$ids | Sort-Object -Descending | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
