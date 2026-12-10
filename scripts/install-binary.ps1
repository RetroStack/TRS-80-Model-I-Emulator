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
    # A real 32-bit Windows (ARCHITEW6432 is only set for a 32-bit process on 64-bit
    # Windows) cannot run the x86_64 build it was being given.
    default { throw "Unsupported architecture $hostArch: the release is 64-bit only. Build from source: cargo build --release" }
}
$target = "$arch-pc-windows-msvc"

# An HTTP error is a release or asset that is not there; anything else is the network.
# Both used to surface as a raw WebException.
function Get-Asset($from, $to) {
    try {
        Invoke-WebRequest -Uri $from -OutFile $to -UseBasicParsing
        return 'ok'
    } catch [System.Net.WebException] {
        if ($_.Exception.Response) { return 'missing' }
        Write-Host "Could not reach $from ($($_.Exception.Message)): the network, a proxy or TLS, not a missing release."
        throw 'Check the connection and any proxy setting, then try again.'
    }
}

$version = if ($env:TRS80_VERSION) { $env:TRS80_VERSION } else { 'latest' }
if ($version -eq 'latest') {
    # Resolved once, to a tag, so the archive and its checksums come from the same release.
    $latest = "https://github.com/$repo/releases/latest"
    try {
        $request = [System.Net.WebRequest]::Create($latest)
        $request.AllowAutoRedirect = $false
        $response = $request.GetResponse()
        $location = $response.Headers['Location']
        $response.Close()
    } catch {
        throw "Could not reach $latest ($($_.Exception.Message)). Name a release with TRS80_VERSION, e.g. v0.2.0."
    }
    $version = ($location -split '/tag/')[-1]
    if (-not $version -or $version -eq $location) {
        throw 'Could not tell which release is the latest. Name one with TRS80_VERSION, e.g. v0.2.0.'
    }
}
$url = "https://github.com/$repo/releases/download/$version/trs80-$target.zip"

Write-Host "Fetching $url"
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ([System.Guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $zip = Join-Path $tmp 'trs80.zip'
    # Progress rendering makes Invoke-WebRequest an order of magnitude slower.
    $prior = $ProgressPreference
    $ProgressPreference = 'SilentlyContinue'
    if ((Get-Asset $url $zip) -ne 'ok') {
        throw "No release asset for $target at $url. Either that platform is not published, or the release does not exist yet. See https://github.com/$repo/releases, or build from source: cargo build --release"
    }
    $ProgressPreference = $prior

    # Check the archive against the release's own SHA256SUMS before unpacking it, for
    # the reasons, and with the limit, the shell script gives at the same point. A release with none is
    # refused unless TRS80_ALLOW_UNVERIFIED=1; a file that is present and disagrees is
    # fatal, and so is one that could not be fetched for any other reason.
    $sumsUrl = ($url -replace '/[^/]+$', '/SHA256SUMS')
    $sums = Join-Path $tmp 'SHA256SUMS'
    $ProgressPreference = 'SilentlyContinue'
    $haveSums = (Get-Asset $sumsUrl $sums) -eq 'ok'
    $ProgressPreference = $prior
    if (-not $haveSums) {
        if (-not $env:TRS80_ALLOW_UNVERIFIED -or $env:TRS80_ALLOW_UNVERIFIED -eq '0') {
            throw "Release $version publishes no SHA256SUMS, so the download cannot be verified. Set TRS80_ALLOW_UNVERIFIED=1 to install it anyway."
        }
        Write-Warning "Release $version publishes no SHA256SUMS; installing unverified, as TRS80_ALLOW_UNVERIFIED asked."
    }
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
if ($LASTEXITCODE -ne 0) {
    throw "$dest\trs80.exe is installed but does not run on this system. Build from source: cargo build --release"
}
