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
$cli = Join-Path $root 'node_modules/@tauri-apps/cli/tauri.js'
$zig = Join-Path $root 'scripts/run-with-zig.mjs'
$id = [guid]::NewGuid().ToString('N').Substring(0, 12)
$product = "Reverie Trial $id"
$install = Join-Path $env:LOCALAPPDATA $product
$registry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$product"
$uninstall = Join-Path $install 'uninstall.exe'
$marker = Join-Path $install 'reverie-hosts.lock'
$payloads = @(
    'reverie-desktop.exe', 'ghostty-vt.dll', 'reverie-bridge.exe',
    'reverie-bridge-preturn-hook.exe', 'reverie-codex-hook.exe', 'reverie-peer.exe'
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
    $options = @('build', '--ci', '--bundles', 'nsis', '--config', $config)
    if ($Unsigned) { $options += '--no-sign' }
    & node $zig node $cli @options | Out-Host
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
    $entry = Get-ItemProperty -LiteralPath $registry
    if ($entry.DisplayVersion -ne $Version -or $entry.ReverieHostProtocol -ne 1 -or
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

if ((Test-Path -LiteralPath $install) -or (Test-Path -LiteralPath $registry)) {
    throw "Trial identity already installed: $product"
}
Write-Host "Rehearsing $product"
Push-Location $desktop
try {
    New-Item -ItemType Directory -Path target -Force | Out-Null
    $first = Build-Trial '0.0.1'
    $next = Build-Trial '0.0.2'
    Invoke-Setup $first '/S /NS' 0
    $before = Read-Installation '0.0.1'
    foreach ($name in $payloads) {
        $lock = [IO.File]::OpenRead((Join-Path $install $name))
        try {
            Invoke-Setup $next '/S /NS /UPDATE' 2
            $after = Read-Installation '0.0.1'
            foreach ($file in $payloads) {
                if ($before[$file] -ne $after[$file]) { throw "$file changed while $name was busy" }
            }
        } finally { $lock.Dispose() }
    }

    # Simulate a compatible host retaining its marker during replacement.
    $hostLock = [IO.File]::OpenRead($marker)
    try {
        Invoke-Setup $next '/S /NS /UPDATE' 0
        $updated = Read-Installation '0.0.2'
        if ($updated['reverie-desktop.exe'] -eq $before['reverie-desktop.exe']) {
            throw 'The desktop executable did not change.'
        }
        # Run in place to observe the uninstaller's actual exit code.
        Invoke-Setup $uninstall "/S _?=$install" 2
        Read-Installation '0.0.2' | Out-Null
    } finally { $hostLock.Dispose() }

    Invoke-Setup $uninstall '/S' 0
    if ((Test-Path -LiteralPath $registry) -or (Test-Path -LiteralPath $install)) {
        throw 'Trial installation remains after uninstall.'
    }
    Write-Host "Passed $product installer rehearsal."
} finally { Pop-Location }
