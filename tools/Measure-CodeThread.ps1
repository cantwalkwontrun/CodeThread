# Launch only the supplied CodeThread build. Measure process CPU and the busiest
# per-process Windows GPU engine. Requires English performance counter names.
# The restore callback corresponds to tray-icon 0.28 on Windows.
param([Parameter(Mandatory)][string]$Binary,[ValidatePattern('^[A-Za-z0-9_-]+$')][string]$Label='CodeThread',[ValidateRange(3,600)][int]$IdleSeconds=30,[switch]$Autoplay,[string]$LogDirectory=$PSScriptRoot)
$Binary=(Resolve-Path -LiteralPath $Binary).Path
$ErrorActionPreference='Stop'
if(-not ('CTProbe' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public class CTProbe {
    delegate bool Callback(IntPtr h,IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback cb,IntPtr arg);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder sb,int size);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int cmd);
    public static bool Send(IntPtr h,uint pid,uint msg,int w,int l){
        uint id;GetWindowThreadProcessId(h,out id);return id==pid && PostMessage(h,msg,(IntPtr)w,(IntPtr)l);
    }
    public static IntPtr Tray(uint pid){
        IntPtr result=IntPtr.Zero;
        EnumWindows(delegate(IntPtr h,IntPtr unused){
            uint id;GetWindowThreadProcessId(h,out id);
            if(id==pid){var name=new StringBuilder(256);GetClassName(h,name,256);
                if(name.ToString()=="tray_icon_app"){result=h;return false;}}
            return true;
        },IntPtr.Zero);return result;
    }
}
'@
}
function Measure-CodeThreadPhase([string]$phase,[int]$count) {
    $proc.Refresh()
    $cpu=$proc.TotalProcessorTime.TotalMilliseconds
    $watch=[Diagnostics.Stopwatch]::StartNew()
    $sampleSet=Get-Counter -Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 1 -MaxSamples $count -ErrorAction SilentlyContinue
    $proc.Refresh()
    $ms=$proc.TotalProcessorTime.TotalMilliseconds-$cpu
    $secs=$watch.Elapsed.TotalSeconds
    $samples=foreach($set in $sampleSet){
        $hit=@($set.CounterSamples | Where-Object { $_.InstanceName -like "pid_$($proc.Id)_*" -and $_.Status -in 0,1 })
        if($hit.Count){ ($hit | Measure-Object -Property CookedValue -Maximum).Maximum }
    }
    $gpu=$samples|Measure-Object -Average -Maximum
    if(!$gpu.Count){throw "No per-process GPU engine samples for $phase"}
    if([CTProbe]::Tray($proc.Id) -eq 0){throw "Missing tray window in $phase"}
    if($phase -eq 'minimised'){
        if([CTProbe]::IsWindowVisible($h)){throw "Window did not hide in the tray"}
    }elseif(![CTProbe]::IsWindowVisible($h) -or [CTProbe]::IsIconic($h)){
        throw "Expected visible, restored window in $phase"
    }
    $obj=[pscustomobject]@{phase=$phase;version=$Label; visible=[CTProbe]::IsWindowVisible($h);minimised=[CTProbe]::IsIconic($h);tray=([CTProbe]::Tray($proc.Id) -ne 0);wallSec=[math]::Round($secs,3);cpuMs=$ms;cpuPercent=[math]::Round($ms/10/$secs/[Environment]::ProcessorCount,5);oneCorePercent=[math]::Round($ms/10/$secs,4);gpuSampleCount=$gpu.Count;gpuAvg=$gpu.Average;gpuPeak=$gpu.Maximum;workingSetMiB=[math]::Round($proc.WorkingSet64/1MB,2)}
    $obj | ConvertTo-Json -Compress | Tee-Object -FilePath (Join-Path $LogDirectory "$Label.jsonl") -Append
}
$proc=Start-Process -FilePath (Resolve-Path -LiteralPath $Binary).Path -WorkingDirectory (Split-Path -Parent $Binary) -WindowStyle Normal -PassThru
try {
    for($i=0;$i -lt 80;$i++){
        Start-Sleep -Milliseconds 200
        $proc.Refresh()
        $h=$proc.MainWindowHandle
        if($h -ne 0 -and $proc.MainWindowTitle -match "^CodeThread(?:\s|$)"){break}
    }
    if($proc.MainWindowTitle -notmatch '^CodeThread(?:\s|$)'){throw "Window not ready"}
    $tray=[CTProbe]::Tray($proc.Id)
    Start-Sleep -Seconds 2
    # Use -Autoplay only for an explicitly configured autoplay profile.
    if($Autoplay){Measure-CodeThreadPhase 'playing' 5}
    else{Measure-CodeThreadPhase 'paused' $IdleSeconds}
    if(-not [CTProbe]::ShowWindowAsync($h,6)){throw 'Minimise failed'}
    Start-Sleep -Seconds 3
    if([CTProbe]::IsWindowVisible($h) -and !([CTProbe]::IsIconic($h))){throw 'Still visible after minimise'}
    Measure-CodeThreadPhase 'minimised' $IdleSeconds
    if(-not [CTProbe]::Send($tray,$proc.Id,6002,1,0x202)){throw 'No tray callback'}
    Start-Sleep -Seconds 2
    Measure-CodeThreadPhase 'tray-restore' 4
} finally {
    if(-not $proc.HasExited){
        if(-not [CTProbe]::IsWindowVisible($h) -or [CTProbe]::IsIconic($h)){[void][CTProbe]::Send($h,$proc.Id,0x112,0xf120,0);Start-Sleep -Milliseconds 300}
        [void][CTProbe]::Send($h,$proc.Id,0x10,0,0)
        if(-not $proc.WaitForExit(5000)){throw "Test build still open $($proc.Id)"}
    }
}
