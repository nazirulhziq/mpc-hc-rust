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

function Get-RegistryBase([string]$Hive) {
    switch ($Hive) {
        'HKLM' { [Microsoft.Win32.Registry]::LocalMachine }
        'HKCR' { [Microsoft.Win32.Registry]::ClassesRoot }
        default { throw "Unsupported registry hive: $Hive" }
    }
}

function Get-RegistryValue([string]$Hive, [string]$SubKey, [string]$Name = '') {
    $base = Get-RegistryBase $Hive
    $key = $base.OpenSubKey($SubKey)
    if ($null -eq $key) { return $null }
    try {
        return $key.GetValue($Name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    } finally {
        $key.Dispose()
    }
}

function Test-RegistryKey([string]$Hive, [string]$SubKey) {
    $base = Get-RegistryBase $Hive
    $key = $base.OpenSubKey($SubKey)
    if ($null -eq $key) { return $false }
    $key.Dispose()
    return $true
}

$videoExtensions = @('mp4','mkv','avi','mov','wmv','webm','m4v','mpg','mpeg','ts','m2ts','flv','ogm','3gp')
$audioExtensions = @('mp3','flac','wav','aac','m4a','ogg','opus','wma')
$capabilitiesKey = 'SOFTWARE\MPC-HC Rust\Capabilities'
$expectedOpenCommand = "`"$exe`" `"%1`""

function Assert-AssociationsInstalled {
    if ((Get-RegistryValue 'HKLM' 'SOFTWARE\RegisteredApplications' 'MPC-HC Rust') -ne $capabilitiesKey) {
        throw 'RegisteredApplications entry for MPC-HC Rust is missing or wrong'
    }
    if ((Get-RegistryValue 'HKLM' $capabilitiesKey 'ApplicationName') -ne 'MPC-HC Rust') {
        throw 'Missing capability ApplicationName'
    }
    foreach ($ext in $videoExtensions) {
        $value = Get-RegistryValue 'HKLM' "$capabilitiesKey\FileAssociations" ".$ext"
        if ($value -ne 'MPC-HCRust.Video') { throw "Missing capability association for .$ext (got '$value')" }
    }
    foreach ($ext in $audioExtensions) {
        $value = Get-RegistryValue 'HKLM' "$capabilitiesKey\FileAssociations" ".$ext"
        if ($value -ne 'MPC-HCRust.Audio') { throw "Missing capability association for .$ext (got '$value')" }
    }
    foreach ($progId in @('MPC-HCRust.Video', 'MPC-HCRust.Audio')) {
        $command = Get-RegistryValue 'HKCR' "$progId\shell\open\command"
        if ($command -ne $expectedOpenCommand) { throw "Wrong open command for $progId`: '$command'" }
        $icon = Get-RegistryValue 'HKCR' "$progId\DefaultIcon"
        if ($icon -ne "$exe,0") { throw "Wrong DefaultIcon for $progId`: '$icon'" }
    }
    if ((Get-RegistryValue 'HKCR' 'Applications\mpc-app.exe\shell\open\command') -ne $expectedOpenCommand) {
        throw 'Missing or wrong OpenWith command for mpc-app.exe'
    }
    if ((Get-RegistryValue 'HKCR' 'Applications\mpc-app.exe' 'FriendlyAppName') -ne 'MPC-HC Rust') {
        throw 'Missing FriendlyAppName for mpc-app.exe OpenWith registration'
    }
    foreach ($ext in @('mp4', 'mkv', 'flac')) {
        if ($null -eq (Get-RegistryValue 'HKCR' 'Applications\mpc-app.exe\SupportedTypes' ".$ext")) {
            throw "OpenWith SupportedTypes is missing .$ext"
        }
    }
    if ((Get-RegistryValue 'HKCR' '*\shell\MPC-HCRust') -ne 'Play with MPC-HC Rust') {
        throw 'Missing context-menu verb "Play with MPC-HC Rust"'
    }
    if ((Get-RegistryValue 'HKCR' '*\shell\MPC-HCRust\command') -ne $expectedOpenCommand) {
        throw 'Wrong context-menu command for MPC-HCRust'
    }
    foreach ($ext in @('mp4', 'mkv', 'flac')) {
        $default = Get-RegistryValue 'HKCR' ".$ext"
        if ($default -in @('MPC-HCRust.Video', 'MPC-HCRust.Audio')) {
            throw "Installer hijacked the default handler for .$ext"
        }
    }
    Write-Host "Verified associations: $($videoExtensions.Count) video + $($audioExtensions.Count) audio capabilities, ProgIds, OpenWith entry, context-menu verb; defaults untouched"
}

function Assert-AssociationsRemoved {
    if (Test-RegistryKey 'HKLM' 'SOFTWARE\MPC-HC Rust') {
        throw 'Uninstall left HKLM\SOFTWARE\MPC-HC Rust behind'
    }
    if ($null -ne (Get-RegistryValue 'HKLM' 'SOFTWARE\RegisteredApplications' 'MPC-HC Rust')) {
        throw 'Uninstall left RegisteredApplications entry behind'
    }
    foreach ($subKey in @('MPC-HCRust.Video', 'MPC-HCRust.Audio', 'Applications\mpc-app.exe', '*\shell\MPC-HCRust')) {
        if (Test-RegistryKey 'HKCR' $subKey) { throw "Uninstall left HKCR\$subKey behind" }
    }
    Write-Host 'Uninstall removed all association and OpenWith registry keys'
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

    Assert-AssociationsInstalled

    $entry = @(Get-MachineUninstallEntry)
    if ($entry.Count -ne 1) { throw 'Expected exactly one machine-wide Add/Remove Programs entry' }
    Write-Host "Found machine-wide Add/Remove Programs entry: $($entry[0].DisplayName) $($entry[0].DisplayVersion)"

    if (!(Test-Path -LiteralPath $link -PathType Leaf)) { throw "Missing Start Menu shortcut: $link" }
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath
    if ($target -ne $exe) { throw "Wrong Start Menu shortcut target: $target" }
    Write-Host "Common Start Menu shortcut points to $target"

    & (Join-Path $PSScriptRoot 'smoke-launch.ps1') -Exe $exe -Installed
} finally {
    Invoke-Installer /x msi-uninstall.log
    if ((Test-Path -LiteralPath $installDir) -or (Test-Path -LiteralPath $link) -or (Get-MachineUninstallEntry)) {
        throw 'Uninstall did not remove the installation directory, Start Menu shortcut, and ARP entry'
    }
    Assert-AssociationsRemoved
    Write-Host 'Uninstall removed installation directory, Start Menu shortcut, and ARP entry'
}
