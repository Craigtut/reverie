# Run only in a disposable x64 Windows login with a clean checkout.
# Nothing is uploaded. Signing uses a certificate already in CurrentUser\My.
[CmdletBinding(DefaultParameterSetName = 'Unsigned')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Unsigned')]
    [switch] $Unsigned,
    [Parameter(Mandatory, ParameterSetName = 'Signed')]
    [ValidatePattern('^[a-fA-F0-9]{40}$')]
    [string] $Thumbprint,
    [Parameter(Mandatory, ParameterSetName = 'Signed')]
    [ValidatePattern('^https://[^\s]+$')]
    [string] $TimestampUrl
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT' -or (rustc --print host-tuple) -ne 'x86_64-pc-windows-msvc') {
    throw 'Use native x64 Windows with the MSVC Rust toolchain.'
}
if ($env:CARGO_TARGET_DIR -or $env:TAURI_CONFIG -or $env:TAURI_SIGNING_PRIVATE_KEY) {
    throw 'Use default build directories and remove Tauri config overrides and updater keys.'
}
if ($Unsigned) {
    $signing = @{}
} else {
    if (!$Thumbprint -or !(Get-Item "Cert:\CurrentUser\My\$Thumbprint").HasPrivateKey) {
        throw 'The selected signing certificate needs its private key.'
    }
    $signing = @{
        certificateThumbprint = $Thumbprint
        digestAlgorithm = 'sha256'
        timestampUrl = $TimestampUrl
        tsp = $true
    }
}

$root = Split-Path -Parent $PSScriptRoot
$desktop = Join-Path $root 'apps/desktop/src-tauri'
$contract = Select-String -LiteralPath (Join-Path $desktop 'native/installer.nsh') -Pattern '^!define\s+REVERIE_HOST_PROTOCOL\s+([1-9]\d*)\s*$'
$hostProtocol = [int]$contract.Matches[0].Groups[1].Value
$newerProtocol = $hostProtocol + 1
$cli = Join-Path $root 'node_modules/@tauri-apps/cli/tauri.js'
$zig = Join-Path $root 'scripts/run-with-zig.mjs'
$id = [guid]::NewGuid().ToString('N').Substring(0, 12)
$product = "Reverie Trial $id"
$install = Join-Path $env:LOCALAPPDATA $product
$registry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
$locationKey = "HKCU:\Software\muselab\$product"
$uninstall = Join-Path $install 'uninstall.exe'
$marker = Join-Path $install 'reverie-hosts.lock'
$payloads = @(
    'reverie-desktop.exe', 'ghostty-vt.dll', 'reverie-bridge.exe',
    'reverie-bridge-preturn-hook.exe', 'reverie-codex-hook.exe'
)

function Assert-Signature([string] $Path) {
    if ($Unsigned) { return }
    $sig = Get-AuthenticodeSignature -LiteralPath $Path
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Thumbprint -ne $Thumbprint -or
        !$sig.TimeStamperCertificate) {
        throw "Expected a valid, timestamped signature from the selected certificate on $Path"
    }
}

function Build-Trial([string] $Version) {
    $overlay = @{
        productName = $product
        identifier = "com.muselab.reverie.trial$id.dev"
        version = $Version
        bundle = @{ windows = $signing; createUpdaterArtifacts = $false }
    }
    $config = Join-Path $desktop "target/$id-$Version.json"
    $overlay | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $config -Encoding ascii
    # Only the rehearsal feature can enter the isolated updater fixture.
    $env:REVERIE_WINDOWS_TRIAL = @{
        product = $product
        installer = $installer
        publicKey = $publicKey
        version = $Version
    } | ConvertTo-Json -Compress
    $options = @('build', '--ci', '--features', 'update-rehearsal', '--bundles', 'nsis', '--config', $config)
    if ($Unsigned) { $options += '--no-sign' }
    try { & node $zig node $cli @options | Out-Host }
    finally { $env:REVERIE_WINDOWS_TRIAL = $null }
    if ($LASTEXITCODE -ne 0) { throw "Tauri build failed for $Version" }
    $files = @(Get-ChildItem 'target/release/bundle/nsis' -File -Filter "*$id*_$Version*setup.exe")
    if ($files.Count -ne 1) { throw "Expected one new NSIS installer for $Version" }
    $path = $files[0].FullName
    Assert-Signature $path
    Write-Host "Installer $Version SHA256 $((Get-FileHash -LiteralPath $path).Hash)"
    return $path
}

function Invoke-Setup([string] $Path, [string] $Options, [int] $Expected) {
    $process = Start-Process -FilePath $Path -ArgumentList $Options -PassThru -Wait
    if ($process.ExitCode -ne $Expected) {
        throw "Expected setup exit $Expected, got $($process.ExitCode) for $Path $Options"
    }
}

function Read-Installation([string] $Version) {
    if (Test-Path -LiteralPath (Join-Path $install 'reverie-peer.exe')) {
        throw 'Unexpected legacy relay in the installation.'
    }
    $entry = Get-ItemProperty -LiteralPath $registry
    if ($entry.DisplayVersion -ne $Version -or $entry.ReverieHostProtocol -ne $hostProtocol -or
        !(Test-Path -LiteralPath $marker -PathType Leaf)) {
        throw "Expected a registered $Version installation with the session host marker."
    }
    $hashes = @{}
    foreach ($name in $payloads) {
        $path = Join-Path $install $name
        $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($path))
        try {
            if ($reader.ReadUInt16() -ne 0x5a4d) { throw "Invalid DOS header in $name" }
            $reader.BaseStream.Position = 0x3c
            $reader.BaseStream.Position = $reader.ReadUInt32()
            if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
                throw "Expected x64 PE image for $name"
            }
        } finally { $reader.Dispose() }
        Assert-Signature $path
        $hashes[$name] = (Get-FileHash -LiteralPath $path).Hash
    }
    Assert-Signature $uninstall
    return $hashes
}

function Build-SessionTest {
    $artifacts = & node $zig cargo test --release --test session_host --no-run --message-format=json-render-diagnostics
    if ($LASTEXITCODE -ne 0) { throw 'Session host test build failed.' }
    $tests = @($artifacts | ForEach-Object {
        $item = $_ | ConvertFrom-Json
        if ($item.reason -eq 'compiler-artifact' -and $item.target.name -eq 'session_host' -and $item.executable) {
            $item.executable
        }
    })
    if ($tests.Count -ne 1) { throw 'Expected one session_host test binary.' }
    return $tests[0]
}

function Assert-Payloads([hashtable] $Before, [string] $Version) {
    $after = Read-Installation $Version
    foreach ($file in $payloads) {
        if ($Before[$file] -ne $after[$file]) { throw "Unexpected hash for $file in $Version." }
    }
}

function Invoke-Update([bool] $Relaunch) {
    $reopened = Join-Path $install 'reopened'
    $failed = Join-Path $install 'failed'
    $quit = Join-Path $install 'quit'
    if (!$Relaunch) { New-Item -ItemType File -Path $quit | Out-Null }
    # Start-Process -Wait also waits for the installer and relaunched desktop.
    $owner = Start-Process -FilePath (Join-Path $install 'reverie-desktop.exe') -Wait -PassThru
    if (Test-Path $failed) { throw (Get-Content -Raw -LiteralPath $failed) }
    if ($owner.ExitCode -ne 0) { throw "Updater failed with exit code $($owner.ExitCode)." }
    $deadline = [DateTime]::UtcNow.AddSeconds(45)
    while ((Get-ItemProperty -LiteralPath $registry).DisplayVersion -ne '0.0.2' -or
            ($Relaunch -and !(Test-Path $reopened))) {
        if ([DateTime]::UtcNow -ge $deadline) { throw 'Windows update or restart timed out.' }
        Start-Sleep -Milliseconds 200
    }
    if ($Relaunch) {
        if ([IO.File]::ReadAllText($reopened) -ne '0.0.2') { throw 'Wrong desktop restarted.' }
        Remove-Item -LiteralPath $reopened
    } else {
        if (Test-Path $reopened) { throw 'Explicit Quit relaunched the desktop.' }
        Remove-Item -LiteralPath $quit
    }
    Write-Host "Signed Windows update passed (relaunch = $Relaunch)."
}

function Invoke-LiveUpgrade([string] $TestBinary) {
    $trial = New-Item -ItemType Directory -Path (Join-Path $desktop "target/session-$id")
    [IO.File]::WriteAllText((Join-Path $trial 'install.txt'), $install)
    $test = Start-Process -FilePath $TestBinary -WorkingDirectory $trial.FullName -NoNewWindow -PassThru `
        -ArgumentList '--ignored --exact installed_session_survives_upgrade --nocapture'
    try {
        # Keep the original process handle for ExitCode in Windows PowerShell 5.1.
        $null = $test.Handle
        $deadline = [DateTime]::UtcNow.AddSeconds(60)
        while (!(Test-Path -LiteralPath (Join-Path $trial 'disconnected'))) {
            if ($test.HasExited -or [DateTime]::UtcNow -ge $deadline) {
                throw 'The installed session did not reach viewer disconnect.'
            }
            Start-Sleep -Milliseconds 100
        }
        # NSIS RunAsUser needs an interactive Windows session. Service
        # runners can exercise download and replacement without a desktop.
        $interactive = [Diagnostics.Process]::GetCurrentProcess().SessionId -ne 0
        if (!$interactive) { Write-Warning 'Session 0 cannot verify desktop relaunch.' }
        Invoke-Update $interactive
        $updated = Read-Installation '0.0.2'
        if ($updated['reverie-desktop.exe'] -eq $before['reverie-desktop.exe']) {
            throw 'The desktop executable did not change.'
        }

        # Simulate a newer host contract only on this trial's registry entry.
        try {
            Set-ItemProperty -LiteralPath $registry -Name ReverieHostProtocol -Value $newerProtocol
            Invoke-Setup $first '/S /NS /UPDATE' 2
            if ((Get-ItemProperty -LiteralPath $registry).ReverieHostProtocol -ne $newerProtocol) {
                throw 'Blocked downgrade changed the registered protocol.'
            }
        } finally {
            Set-ItemProperty -LiteralPath $registry -Name ReverieHostProtocol -Value $hostProtocol
        }
        Assert-Payloads $updated '0.0.2'
        # Run in place to observe the uninstaller's actual exit code.
        Invoke-Setup $uninstall "/S _?=$install" 2
        Assert-Payloads $updated '0.0.2'
        New-Item -ItemType File -Path (Join-Path $trial 'updated') | Out-Null
        if (!$test.WaitForExit(60000) -or $test.ExitCode -ne 0) {
            throw 'Live session recovery failed.'
        }
    } finally {
        if (!$test.HasExited) {
            New-Item -ItemType File -Path (Join-Path $trial 'abort') | Out-Null
            if (!$test.WaitForExit(30000)) { $test.Kill() }
        }
        $test.Dispose()
    }
    Remove-Item -LiteralPath $trial.FullName -Recurse -Force
}

if ((Test-Path -LiteralPath $install) -or (Test-Path -LiteralPath $registry) -or
    (Test-Path -LiteralPath $locationKey)) {
    throw "Trial identity already installed: $product"
}
Write-Host "Rehearsing $product"
Push-Location $desktop
try {
    New-Item -ItemType Directory -Path target -Force | Out-Null
    $updates = New-Item -ItemType Directory -Path (Join-Path $desktop "target/update-$id")
    $key = Join-Path $updates.FullName 'key'
    $installer = Join-Path $updates.FullName "Reverie_0.0.2_x64_host${hostProtocol}-setup.exe"
    $password = [guid]::NewGuid().ToString('N')
    try {
        & node $cli signer generate --ci -p $password -w $key | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'Could not create a temporary signing key.' }
        $publicKey = [IO.File]::ReadAllText("$key.pub").Trim()
        $first = Build-Trial '0.0.1'
        $next = Build-Trial '0.0.2'
        Copy-Item -LiteralPath $next -Destination $installer
        & node $cli signer sign -f $key -p $password --app-version 0.0.2 $installer | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'Could not sign the trial installer.' }
    } finally {
        if (Test-Path $key) { Remove-Item -LiteralPath $key }
    }
    $testBinary = Build-SessionTest
    Invoke-Setup $first '/S /NS' 0
    $before = Read-Installation '0.0.1'
    foreach ($name in $payloads) {
        $lock = [IO.File]::OpenRead((Join-Path $install $name))
        try {
            Invoke-Setup $next '/S /NS /UPDATE' 2
            Assert-Payloads $before '0.0.1'
        } finally { $lock.Dispose() }
    }

    # Represent the previous development install. A busy relay must block
    # replacement and a successful upgrade must remove it.
    $legacy = Join-Path $install 'reverie-peer.exe'
    [IO.File]::WriteAllText($legacy, 'retired fixture')
    $lock = [IO.File]::OpenRead($legacy)
    try {
        Invoke-Setup $next '/S /NS /UPDATE' 2
        if ([IO.File]::ReadAllText($legacy) -ne 'retired fixture') {
            throw 'Setup changed the locked legacy fixture.'
        }
    } finally { $lock.Dispose() }
    Invoke-LiveUpgrade $testBinary
    $retired = @(Get-ChildItem -LiteralPath $updates.FullName -Directory -Filter 'payload-*')
    if ($retired.Count -ne 1 -or
        (Get-FileHash (Join-Path $retired[0].FullName 'reverie-bridge.exe')).Hash -ne $before['reverie-bridge.exe']) {
        throw 'The running bridge image was not preserved.'
    }

    # The same original package must be able to restore the complete payload.
    Invoke-Setup $first '/S /NS /UPDATE' 0
    Assert-Payloads $before '0.0.1'
    Invoke-Update $false
    if (Test-Path -LiteralPath $retired[0].FullName) { throw 'Stopped bridge was not reclaimed.' }
    Read-Installation '0.0.2' | Out-Null
    Invoke-Setup $uninstall '/S' 0
    if ((Test-Path -LiteralPath $registry) -or (Test-Path -LiteralPath $install)) {
        throw 'Trial installation remains after uninstall.'
    }
    # NSIS remembers the last install location even after a normal uninstall.
    if (Test-Path -LiteralPath $locationKey) {
        $key = Get-Item -LiteralPath $locationKey
        if ($key.SubKeyCount -ne 0 -or $key.ValueCount -ne 1 -or $key.GetValue('') -ne $install) {
            throw 'Unexpected data under the trial install location key.'
        }
        Remove-Item -LiteralPath $locationKey
    }
    Remove-Item -LiteralPath $updates.FullName -Recurse -Force
    Write-Host "Passed $product installer rehearsal."
} finally { Pop-Location }
