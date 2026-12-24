# Issue #249 repro, as the reporter ran it: start the debug app in smoke mode
# with a local debugging port, run window.open() through CDP with a user
# gesture, then probe every top-level window of the process with
# SendMessageTimeout(WM_NULL). Exit code 1 when the app froze.
param([string]$Exe, [string]$Dir)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", SetLastError=true)] public static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  public static List<IntPtr> Of(uint pid) {
    var l = new List<IntPtr>();
    EnumWindows((h, _) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) l.Add(h); return true; }, IntPtr.Zero);
    return l;
  }
}
'@
function Probe($pid_) {
  $wins = [W]::Of([uint32]$pid_); $bad = 0
  foreach ($h in $wins) {
    $r = [IntPtr]::Zero
    $ok = [W]::SendMessageTimeout($h, 0, [IntPtr]::Zero, [IntPtr]::Zero, 2, 3000, [ref]$r)
    if ($ok -eq [IntPtr]::Zero) { $bad++ }
  }
  [pscustomobject]@{ windows = $wins.Count; unresponsive = $bad }
}
$report = Join-Path $Dir 'popup.json'
$env:WHATRUST_SMOKE = '1'; $env:WHATRUST_SMOKE_POPUP = '1'; $env:WHATRUST_SMOKE_POPUP_EXTERNAL = '1'
$env:WHATRUST_SMOKE_REPORT = $report
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=29222'
$p = Start-Process $Exe -PassThru
$frozen = $false
try {
  for ($i = 0; $i -lt 240 -and -not (Test-Path ([IO.Path]::ChangeExtension($report, 'ready'))); $i++) { Start-Sleep 1 }
  if (-not (Test-Path ([IO.Path]::ChangeExtension($report, 'ready')))) { throw 'app never became ready' }
  "before window.open: " + (Probe $p.Id | ConvertTo-Json -Compress)
  $targets = Invoke-RestMethod 'http://127.0.0.1:29222/json'
  $t = $targets | Where-Object { $_.type -eq 'page' -and $_.url -like 'https://web.whatsapp.com/*' } | Select-Object -First 1
  if (-not $t) { throw 'no web.whatsapp.com target' }
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $ws.ConnectAsync([Uri]$t.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait()
  $msg = '{"id":1,"method":"Runtime.evaluate","params":{"expression":"window.open(''about:blank'',''calltest'',''popup,width=900,height=600'');1","userGesture":true}}'
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  $ws.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, [Threading.CancellationToken]::None).Wait()
  $buf = New-Object byte[] 65536
  $rx = $ws.ReceiveAsync([ArraySegment[byte]]::new($buf), [Threading.CancellationToken]::None)
  $answered = $rx.Wait(15000)
  "window.open answered: $answered"
  if (-not $answered) { $frozen = $true }
  Start-Sleep 3
  $after = Probe $p.Id
  "after window.open: " + ($after | ConvertTo-Json -Compress)
  if ($after.unresponsive -gt 0) { $frozen = $true }
} finally {
  $exited = $p.WaitForExit(20000)
  if (-not $exited) { 'app did not exit by itself (frozen?)'; $frozen = $true; $p.Kill() }
  '--- app log ---'
  $log = [IO.Path]::ChangeExtension($report, 'log')
  if (Test-Path $log) { Get-Content $log }
}
if ($frozen) { 'RESULT: FROZEN'; exit 1 }
'RESULT: responsive'
