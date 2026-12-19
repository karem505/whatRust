# whatRust one-line installer — Windows.
#
#   irm https://raw.githubusercontent.com/karem505/whatRust/master/install.ps1 | iex
#
# Downloads the latest published GitHub release installer (NSIS .exe, falling back
# to the .msi) and runs it.
$ErrorActionPreference = 'Stop'
$repo = 'karem505/whatRust'
$app  = 'whatRust'

Write-Host "Installing $app (latest)..." -ForegroundColor Green

try {
  $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" `
    -Headers @{ 'User-Agent' = 'whatrust-installer' }
} catch {
  throw "Couldn't reach the GitHub release. Is $repo public with a published release? ($_)"
}

# ARM64 Windows gets the ARM64 installer (PROCESSOR_ARCHITEW6432 covers an
# x64 PowerShell running emulated on ARM64); x64 builds run there too if a
# release has no ARM64 one.
$arch = if ($env:PROCESSOR_ARCHITEW6432 -eq 'ARM64' -or $env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
$asset = $rel.assets | Where-Object { $_.name -match "_$arch-setup\.exe$" } | Select-Object -First 1
if (-not $asset) { $asset = $rel.assets | Where-Object { $_.name -match '_x64-setup\.exe$' } | Select-Object -First 1 }
if (-not $asset) { $asset = $rel.assets | Where-Object { $_.name -match '\.msi$' } | Select-Object -First 1 }
if (-not $asset) { throw "No .exe/.msi installer in the latest release (the build may still be running)." }

$out = Join-Path $env:TEMP $asset.name
Write-Host "Downloading $($asset.name)..."
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $out -UseBasicParsing

# GitHub publishes a SHA-256 digest for each release asset; refuse a mismatch.
$expected = if ($asset.digest -match '^sha256:(?<h>[0-9a-fA-F]{64})$') { $Matches.h } else { $null }
$actual = (Get-FileHash -Algorithm SHA256 -Path $out).Hash
if ($expected) {
  if ($actual -ne $expected) {
    Remove-Item -Force $out
    throw "Checksum mismatch for $($asset.name): expected $expected, got $actual. Aborting."
  }
  Write-Host "SHA-256 verified: $actual"
} else {
  Write-Warning "GitHub published no digest for this asset; SHA-256 is $actual. Compare it with the release notes before trusting the installer."
}

function Get-WebView2Version {
  $guid = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
  $keys = @(
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$guid",
    "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$guid",
    "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$guid"
  )
  foreach ($key in $keys) {
    try {
      $version = (Get-ItemProperty -Path $key -Name 'pv' -ErrorAction Stop).pv
      if ($version -and $version -ne '0.0.0.0') { return $version }
    } catch {
      # Try the next registry location.
    }
  }
  return $null
}

# The app cannot start without the WebView2 Evergreen Runtime. Check the
# registry up front and bootstrap it when missing so locked-down machines get
# an actionable message instead of a silent launch failure.
$webview2 = Get-WebView2Version
if (-not $webview2) {
  Write-Warning "Microsoft Edge WebView2 Runtime was not found; $app requires it to launch."
  $bootstrapper = Join-Path $env:TEMP 'MicrosoftEdgeWebview2Setup.exe'
  try {
    Write-Host "Downloading Microsoft Edge WebView2 Evergreen Bootstrapper..."
    Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $bootstrapper -UseBasicParsing
    Write-Host "Installing Microsoft Edge WebView2 Runtime..."
    $proc = Start-Process -FilePath $bootstrapper -ArgumentList '/silent', '/install' -Wait -PassThru
    $webview2 = Get-WebView2Version
    if (-not $webview2) {
      throw "Bootstrapper exited with code $($proc.ExitCode) but the runtime still reports as missing."
    }
    Write-Host "WebView2 Runtime installed: $webview2"
  } catch {
    throw "Microsoft Edge WebView2 Runtime is required to run $app, but it could not be installed automatically ($($_.Exception.Message)). On an offline or locked-down machine, install the Evergreen Runtime from https://developer.microsoft.com/microsoft-edge/webview2/ (or the Evergreen Standalone Installer) and re-run this script."
  }
} else {
  Write-Host "WebView2 Runtime detected: $webview2"
}

Write-Host "Launching installer..."
if ($asset.name -match '\.msi$') {
  Start-Process msiexec.exe -ArgumentList "/i `"$out`"" -Wait
} else {
  Start-Process -FilePath $out -Wait
}
Write-Host "Done. Launch '$app' from the Start menu." -ForegroundColor Green
