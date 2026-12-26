# Smoke-test the actual ZIP on a matching Windows host with WebView2. No login.
param([Parameter(Mandatory)][string]$Archive)
$ErrorActionPreference = 'Stop'
$Archive = (Resolve-Path -LiteralPath $Archive).Path
$zip = [IO.Compression.ZipFile]::OpenRead($Archive)
try {
    if ((($zip.Entries.FullName | Sort-Object) -join ',') -cne 'LICENSE,portable.flag,whatRust.exe' -or
        $zip.GetEntry('portable.flag').Length -ne 0) {
        throw 'Unexpected portable ZIP contents'
    }
} finally { $zip.Dispose() }

function Wait-Until($description, [scriptblock]$condition) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        if (& $condition) { return }
        Start-Sleep -Milliseconds 250
    } while ($clock.Elapsed.TotalSeconds -lt 60)
    throw "Timed out: $description"
}

function Start-Copy($dir, $profile) {
    $p = Start-Process -FilePath "$dir/whatRust.exe" -WorkingDirectory $root -PassThru
    $owned.Add($p)
    Wait-Until "startup of $profile" {
        $p.Refresh()
        if ($p.HasExited) { throw "Unexpected exit: $($p.ExitCode)" }
        $p.MainWindowHandle -ne 0 -and (Select-String -Quiet -SimpleMatch 'startup: startup account built' -LiteralPath "$dir/Data/Logs/whatrust.log" -ErrorAction SilentlyContinue) -and
            (Test-Path -LiteralPath "$dir/Data/WebView2/management/EBWebView/Local State") -and
            (Test-Path -LiteralPath "$dir/Data/WebView2/profiles/$profile/EBWebView/Local State")
    }
    return $p
}

function Close-Copy($p, $dir) {
    if (!$p.CloseMainWindow() -or !$p.WaitForExit(20000) -or $p.ExitCode -ne 0) {
        throw 'Expected a clean exit with close_to_tray disabled'
    }
    if (!(Test-Path -LiteralPath "$dir/Data/Config/.window-state.json")) { throw 'Window state not saved locally' }
    Wait-Until 'WebView2 shutdown' {
        !(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object {
            $_.CommandLine -and $_.CommandLine.Contains($dir, [StringComparison]::OrdinalIgnoreCase)
        })
    }
}

function Installed-State {
    # Inspect only app-specific paths and metadata, not any user profile contents.
    foreach ($path in @("$env:APPDATA/com.karem.whatrust*", "$env:LOCALAPPDATA/com.karem.whatrust*", "$env:LOCALAPPDATA/whatRust/logs/whatrust.log", 'HKCU:\Software\Classes\AppUserModelId\com.karem.whatrust*')) {
        Get-Item -Path $path -ErrorAction SilentlyContinue | ForEach-Object { "$($_.PSPath):$($_.LastWriteTimeUtc.Ticks)" }
    }
    (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name whatRust -ErrorAction SilentlyContinue).whatRust
}

$before = (Installed-State) -join "`n"
$root = [IO.Directory]::CreateTempSubdirectory('whatRust-').FullName
$owned = [Collections.Generic.List[Diagnostics.Process]]::new()
try {
    $a = Join-Path $root 'portable à'
    $b = Join-Path $root 'portable B'
    foreach ($dir in @($a, $b)) {
        [IO.Compression.ZipFile]::ExtractToDirectory($Archive, $dir)
        [IO.Directory]::CreateDirectory("$dir/Data/Config") | Out-Null
        [IO.File]::WriteAllText("$dir/Data/Config/settings.json", '{"close_to_tray":false,"auto_update_check":false,"hotkey_enabled":false,"autostart":true}')
    }
    [IO.File]::WriteAllText("$b/Data/Config/accounts.json", '{"accounts":[{"id":"acct-1","name":"Test","order":0}],"next_seq":2}')
    $p = Start-Copy $a 'default'
    $again = Start-Process -FilePath "$a/whatRust.exe" -WorkingDirectory $root -PassThru
    $owned.Add($again)
    if (!$again.WaitForExit(15000)) { throw 'Duplicate process did not exit within 15 seconds' }
    if ($again.ExitCode -ne 0) { throw "Duplicate process exited with code $($again.ExitCode), expected 0" }
    if ($p.HasExited) { throw 'First process exited during duplicate launch' }
    $q = Start-Copy $b 'acct-1'
    if ($p.HasExited -or (Test-Path "$a/Data/WebView2/profiles/acct-1") -or (Test-Path "$b/Data/WebView2/profiles/default")) { throw 'Copies are not isolated' }
    Close-Copy $q $b
    Close-Copy $p $a
    $moved = Join-Path $root 'moved 测试'
    [IO.Directory]::Move($a, $moved)
    $prefs = "$moved/Data/Config/settings.json"
    $hash = (Get-FileHash -LiteralPath $prefs).Hash
    $store = "$moved/Data/WebView2/profiles/default/EBWebView"
    [IO.File]::WriteAllText("$store/probe", 'keep')
    # A previous window state and old log alone are not evidence of a successful restart.
    Remove-Item -LiteralPath "$moved/Data/Config/.window-state.json"
    $oldLog = (Get-FileHash -LiteralPath "$moved/Data/Logs/whatrust.log").Hash
    [IO.Compression.ZipFile]::ExtractToDirectory($Archive, $moved, $true)
    $p = Start-Copy $moved 'default'
    Close-Copy $p $moved
    if ((Get-FileHash -LiteralPath $prefs).Hash -ne $hash -or [IO.File]::ReadAllText("$store/probe") -ne 'keep' -or (Get-FileHash -LiteralPath "$moved/Data/Logs/whatrust.previous.log").Hash -ne $oldLog) {
        throw 'Lost portable data after moving or updating'
    }
    if (((Installed-State) -join "`n") -cne $before) { throw 'Installed app state changed' }
    'PASS: concurrent copies, separate profiles, local logs and settings, move, ZIP overlay, installed state'
} finally {
    foreach ($p in $owned) {
        if (!$p.HasExited) { $p.Kill($true); $p.WaitForExit() }
        $p.Dispose()
    }
    Remove-Item -LiteralPath $root -Recurse -Force
}
