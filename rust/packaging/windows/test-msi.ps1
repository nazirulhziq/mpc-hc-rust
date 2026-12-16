param(
    [Parameter(Mandatory)][string]$MsiPath,
    [Parameter(Mandatory)][string]$StagePath
)

$ErrorActionPreference = 'Stop'
$msi = Get-Item -LiteralPath $MsiPath
$msiexec = Join-Path $env:SystemRoot 'System32\msiexec.exe'
$installDir = Join-Path $env:ProgramW6432 'MPC-HC Rust'
$exe = Join-Path $installDir 'mpc-app.exe'
$programs = [Environment]::GetFolderPath('CommonPrograms')
$link = Join-Path $programs 'MPC-HC Rust.lnk'
$uninstallKeys = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'

function Get-MachineUninstallEntry {
    Get-ItemProperty -Path $uninstallKeys | Where-Object {
        $_.DisplayName -eq 'MPC-HC Rust' -and $_.WindowsInstaller -eq 1
    }
}

function Invoke-Installer([string]$Action, [string]$LogName) {
    $log = Join-Path $msi.DirectoryName $LogName
    $process = Start-Process -FilePath $msiexec `
        -ArgumentList "$Action `"$($msi.FullName)`" /qn /norestart /l*v `"$log`"" -PassThru -Wait
    if ($process.ExitCode -ne 0) {
        throw "msiexec $Action exited $($process.ExitCode); see $LogName"
    }
    Write-Host "msiexec $Action exited 0"
}

if ((Test-Path -LiteralPath $installDir) -or (Test-Path -LiteralPath $link) -or (Get-MachineUninstallEntry)) {
    throw 'MSI smoke test requires a clean machine (install directory, shortcut, and ARP entry absent)'
}

Invoke-Installer /i msi-install.log
try {
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing installed exe: $exe" }
    $dlls = @(Get-ChildItem -LiteralPath $installDir -Filter '*.dll' -File)
    $expected = @(Get-ChildItem -LiteralPath $StagePath -Filter '*.dll' -File)
    if ($dlls.Count -lt 7 -or (Compare-Object $expected.Name $dlls.Name)) {
        throw 'Installed FFmpeg DLLs do not match the portable payload (at least seven required)'
    }
    foreach ($name in (@('mpc-app.exe') + $dlls.Name)) {
        $installedHash = (Get-FileHash -LiteralPath (Join-Path $installDir $name)).Hash
        $stagedHash = (Get-FileHash -LiteralPath (Join-Path $StagePath $name)).Hash
        if ($installedHash -ne $stagedHash) { throw "Installed file does not match portable payload: $name" }
    }
    Write-Host "Found $exe and $($dlls.Count) FFmpeg DLLs: $($dlls.Name -join ', '); all hashes match portable payload"

    $entry = @(Get-MachineUninstallEntry)
    if ($entry.Count -ne 1) { throw 'Expected exactly one machine-wide Add/Remove Programs entry' }
    Write-Host "Found machine-wide Add/Remove Programs entry: $($entry[0].DisplayName) $($entry[0].DisplayVersion)"

    if (!(Test-Path -LiteralPath $link -PathType Leaf)) { throw "Missing Start Menu shortcut: $link" }
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath
    if ($target -ne $exe) { throw "Wrong Start Menu shortcut target: $target" }
    Write-Host "Common Start Menu shortcut points to $target"

<<<<<<< HEAD
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.WorkingDirectory = $installDir
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    # Keep the runner's FFmpeg SDK out of the DLL search path.
    $start.Environment['PATH'] = "$env:SystemRoot\System32;$env:SystemRoot"
    $app = [Diagnostics.Process]::Start($start)
    try {
        $stdout = $app.StandardOutput.ReadToEndAsync()
        $stderr = $app.StandardError.ReadToEndAsync()
        if (!$app.WaitForExit(30000)) {
            $app.Kill()
            throw 'Installed app did not exit within 30 seconds'
        }
        $output = $stdout.GetAwaiter().GetResult(), $stderr.GetAwaiter().GetResult() -join "`n"
        Write-Host $output.Trim()
        if ($app.ExitCode -ne 2 -or $output -notmatch 'usage: mpc-app <media-file>') {
            throw "Installed app exited $($app.ExitCode); expected usage line and exit 2"
        }
        Write-Host 'Installed app printed usage and exited 2'
    } finally {
        $app.Dispose()
    }
=======
    & (Join-Path $PSScriptRoot 'smoke-launch.ps1') -Exe $exe -Installed
>>>>>>> origin/rust/m4-winui
} finally {
    Invoke-Installer /x msi-uninstall.log
    if ((Test-Path -LiteralPath $installDir) -or (Test-Path -LiteralPath $link) -or (Get-MachineUninstallEntry)) {
        throw 'Uninstall did not remove the installation directory, Start Menu shortcut, and ARP entry'
    }
    Write-Host 'Uninstall removed installation directory, Start Menu shortcut, and ARP entry'
}
