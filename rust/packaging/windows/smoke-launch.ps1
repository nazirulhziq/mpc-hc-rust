param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Clip,
    [string]$Screenshot,
    [switch]$Installed
)

$ErrorActionPreference = 'Stop'
$binary = Get-Item -LiteralPath $Exe
if ($binary.VersionInfo.ProductName -cne 'MPC-HC Rust' -or
    $binary.VersionInfo.FileDescription -cne 'MPC-HC Rust Media Player' -or
    $binary.VersionInfo.ProductVersion -notmatch '^\d+\.\d+\.\d+') {
    throw 'Expected MPC-HC Rust version information in release EXE'
}
$pe = [IO.BinaryReader]::new([IO.File]::OpenRead($binary.FullName))
try {
    $pe.BaseStream.Position = 0x3c # DOS e_lfanew field.
    $offset = $pe.ReadUInt32()
    $pe.BaseStream.Position = $offset
    if ($pe.ReadUInt32() -ne 0x4550) { throw 'Invalid PE signature' }
    $pe.BaseStream.Position = $offset + 24 + 68 # PE optional header, Subsystem.
    if ($pe.ReadUInt16() -ne 2) { throw 'Expected Windows GUI subsystem (no console)' }
} finally {
    $pe.Dispose()
}
$log = Join-Path $env:LOCALAPPDATA 'mpc-app\mpc-app.log'
$previousLines = @(Get-Content -LiteralPath $log -ErrorAction SilentlyContinue).Count
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
Write-Host "Desktop: UserInteractive=$([Environment]::UserInteractive), SessionId=$session"
if (![Environment]::UserInteractive -or $session -eq 0) {
    throw 'No interactive desktop; cannot verify an MPC-HC window or capture a screenshot.'
}

$start = [Diagnostics.ProcessStartInfo]::new($binary.FullName)
$start.WorkingDirectory = $binary.DirectoryName
$start.UseShellExecute = $false
if ($Clip) { $start.ArgumentList.Add((Resolve-Path -LiteralPath $Clip).Path) }
if ($Installed) {
    # Only the DLLs installed next to the executable may satisfy its FFmpeg imports.
    $start.Environment['PATH'] = "$env:SystemRoot\System32;$env:SystemRoot"
}
$app = [Diagnostics.Process]::Start($start)
try {
    Start-Sleep -Seconds 4
    $app.Refresh()
    if ($app.HasExited) { throw "mpc-app exited early ($($app.ExitCode))" }
    $title = (Get-Process -Id $app.Id).MainWindowTitle
    $expected = if ($Clip) { '*MPC-HC Rust*' + [IO.Path]::GetFileName($Clip) + '*' } else { 'MPC-HC Rust' }
    if ($title -notlike $expected) {
        throw "Expected MPC-HC window '$expected', got '$title'. Runner desktop may be unavailable; smoke not verified."
    }
    Write-Host "Found window: $title"

    $lines = @(Get-Content -LiteralPath $log | Select-Object -Skip $previousLines)
    if (!($lines -cmatch '^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d start args=')) { throw 'Missing timestamped start line' }
    if (!($lines -cmatch ' window ready$')) { throw 'Window has not presented successfully' }
    if ($Clip -and !($lines -cmatch ' first video frame presented$')) { throw 'No video frame was presented' }

    if ($Screenshot) {
        Add-Type -AssemblyName System.Windows.Forms, System.Drawing
        $bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
        $image = [Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
        try {
            $graphics = [Drawing.Graphics]::FromImage($image)
            try {
                $shell = New-Object -ComObject WScript.Shell
                if (!$shell.AppActivate($app.Id)) { throw 'Could not activate MPC-HC' }
                Start-Sleep -Milliseconds 250
                $graphics.CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
                $image.Save($Screenshot, [Drawing.Imaging.ImageFormat]::Png)
            } catch {
                throw "Desktop screenshot not verified: $_"
            } finally {
                $graphics.Dispose()
            }
        } finally {
            $image.Dispose()
        }
    }
} finally {
    if (!$app.HasExited) {
        $app.Kill()
        $app.WaitForExit()
    }
    $app.Dispose()
    Get-Content -LiteralPath $log -ErrorAction SilentlyContinue | Select-Object -Skip $previousLines | Write-Host
}
