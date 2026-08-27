# Fetch the trs80 binary for this machine into bin\.
#
# The Windows half of scripts/install-binary.sh. Uses only what ships with Windows
# PowerShell, since this runs before anything else is installed.
$ErrorActionPreference = 'Stop'

$repo = if ($env:TRS80_REPO) { $env:TRS80_REPO } else { 'RetroStack/TRS-80-Model-I-Emulator' }
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$dest = Join-Path $root 'bin'

# PROCESSOR_ARCHITECTURE reports the architecture of the *process*, so a 32-bit
# PowerShell on 64-bit Windows says x86 and puts the real answer in ARCHITEW6432.
$hostArch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
$arch = switch ($hostArch) {
    'AMD64' { 'x86_64' }
    # There is no aarch64-pc-windows-msvc release. Windows on ARM runs x64 binaries
    # under emulation, so ask for the one that exists rather than 404 on one that
    # never will.
    'ARM64' { 'x86_64' }
    'x86'   { 'x86_64' }
    default { throw "Unsupported architecture $hostArch. Build from source: cargo build --release" }
}
$target = "$arch-pc-windows-msvc"

$version = if ($env:TRS80_VERSION) { $env:TRS80_VERSION } else { 'latest' }
$url = if ($version -eq 'latest') {
    "https://github.com/$repo/releases/latest/download/trs80-$target.zip"
} else {
    "https://github.com/$repo/releases/download/$version/trs80-$target.zip"
}

Write-Host "Fetching $url"
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ([System.Guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $zip = Join-Path $tmp 'trs80.zip'
    # Progress rendering makes Invoke-WebRequest an order of magnitude slower.
    $prior = $ProgressPreference
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    $ProgressPreference = $prior

    # Check the archive against the release's own SHA256SUMS before unpacking it, for
    # the reasons the shell script gives at the same point. A release published before
    # that file existed has none, and installing from one is still allowed with a
    # warning; a file that is present and disagrees is fatal.
    $sumsUrl = ($url -replace '/[^/]+$', '/SHA256SUMS')
    $sums = Join-Path $tmp 'SHA256SUMS'
    $haveSums = $true
    $ProgressPreference = 'SilentlyContinue'
    try {
        Invoke-WebRequest -Uri $sumsUrl -OutFile $sums -UseBasicParsing
    } catch {
        $haveSums = $false
        Write-Warning 'This release publishes no SHA256SUMS; the download was not verified.'
    }
    $ProgressPreference = $prior
    if ($haveSums) {
        # Each line is "<hex>  <name>". Split on whitespace and match the name exactly
        # rather than with a regex, so nothing in the target string needs escaping.
        $asset = "trs80-$target.zip"
        $want = $null
        foreach ($line in Get-Content $sums) {
            $parts = $line -split '\s+' | Where-Object { $_ -ne '' }
            if ($parts.Count -ge 2 -and $parts[-1] -eq $asset) { $want = $parts[0]; break }
        }
        if (-not $want) { throw "SHA256SUMS does not list $asset." }
        # sha256sum writes lowercase and Get-FileHash returns uppercase, so both sides
        # are folded rather than trusting -ne to be the case-insensitive operator.
        $got = (Get-FileHash -Path $zip -Algorithm SHA256).Hash
        if ($want.ToLowerInvariant() -ne $got.ToLowerInvariant()) {
            throw "Checksum mismatch - refusing to install.`n  expected $want`n  got      $got"
        }
        Write-Host 'Checksum OK'
    }

    Expand-Archive -Path $zip -DestinationPath $tmp -Force
    $bin = Get-ChildItem -Path $tmp -Filter 'trs80.exe' -Recurse | Select-Object -First 1
    if (-not $bin) { throw 'No trs80.exe in the archive.' }

    New-Item -ItemType Directory -Path $dest -Force | Out-Null
    Move-Item -Path $bin.FullName -Destination (Join-Path $dest 'trs80.exe') -Force
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

Write-Host "Installed $dest\trs80.exe"
& (Join-Path $dest 'trs80.exe') --version
