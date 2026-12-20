# Executed by the installed app with no profile. No user-supplied script text.
$ErrorActionPreference = 'Stop'
$parent = [Diagnostics.Process]::GetProcessById([int]$env:CODETHREAD_PARENT_PID)
$folder = $env:CODETHREAD_UPDATE_FOLDER
$msi = [IO.Path]::Combine($folder, 'CodeThread.msi')
$program = $env:CODETHREAD_UPDATE_PROGRAM
$installer = [IO.Path]::Combine([Environment]::SystemDirectory, 'msiexec.exe')
$token = [IO.Path]::GetFileName($folder)
$exitCode = -1
# Keep a read lock on the exact verified file until the installer exits.
$stream = [IO.File]::Open($msi, 'Open', 'Read', 'Read')
try {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $actual = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '')
    } finally {
        $sha.Dispose()
    }
    if ($actual -ne $env:CODETHREAD_UPDATE_HASH) { throw 'Package changed' }
    [IO.File]::WriteAllText([IO.Path]::Combine($folder, 'ready'), 'ready')
    $parent.WaitForExit()
    if (![IO.File]::Exists([IO.Path]::Combine($folder, 'confirmed'))) { exit 1 }
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $installer
    $info.Arguments = '/i ' + [char]34 + $msi + [char]34 + ' /norestart'
    $info.UseShellExecute = $false
    $process = [Diagnostics.Process]::Start($info)
    $process.WaitForExit()
    $exitCode = $process.ExitCode
} catch {
    if (!$parent.HasExited) { throw }
} finally {
    $stream.Dispose()
}
$env:CODETHREAD_UPDATE_RESULT = [string]$exitCode
$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $program
$start.WorkingDirectory = [IO.Path]::GetDirectoryName($program)
$start.Arguments = '--resume-update ' + $token
$start.UseShellExecute = $false
[void][Diagnostics.Process]::Start($start)
