# Updates a released app from inside, as people do: the old release is installed on a throw-away Windows machine and
# started, Enter answers its own update prompt, and the new release has to come up by itself. Pictures of the screen
# are kept. Not part of the product; only on a try/ branch, which is deleted afterwards.
param(
  [Parameter(Mandatory = $true)] [ValidateSet('editor', 'photo')] [string] $App,
  [Parameter(Mandatory = $true)] [ValidateSet('user', 'machine', 'portable')] [string] $Kind,
  [Parameter(Mandatory = $true)] [string] $Old,
  [Parameter(Mandatory = $true)] [string] $New)
$ErrorActionPreference = 'Stop'
$repo = $env:GITHUB_REPOSITORY
$name = if ($App -eq 'editor') { 'Editor' } else { 'Photo' }
$stem = "pixeldigital-$App"; $product = "Pixel Digital $name"; $folder = "PixelDigital$name"
$work = Join-Path $env:RUNNER_TEMP 'trial'; $out = "$work\out"
New-Item -ItemType Directory -Force -Path $work, $out, "$work\old", "$work\new" | Out-Null
$began = Get-Date
$clock = [Diagnostics.Stopwatch]::StartNew()
$script:failed = New-Object System.Collections.Generic.List[string]
function Say([string] $text) { Write-Host ('[{0,5:0}s] {1}' -f $clock.Elapsed.TotalSeconds, $text) }
function Check([bool] $ok, [string] $what) { if ($ok) { Say "PASS $what" } else { Say "FAIL $what"; $script:failed.Add($what) } }

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Win -Name Api -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, System.Text.StringBuilder s, int n);
[DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint code, uint kind);
[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
'@
$script:picture = 0
function Take-Picture([string] $what) {
  try {
    $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = New-Object Drawing.Bitmap $size.Width, $size.Height
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.CopyFromScreen($size.Location, [Drawing.Point]::Empty, $size.Size)
    $script:picture++
    $file = '{0}-{1}-{2:00}-{3}.png' -f $App, $Kind, $script:picture, $what
    $bitmap.Save("$out\$file"); $g.Dispose(); $bitmap.Dispose()
    Say "picture $file"
  } catch { Say "no picture ($what): $($_.Exception.Message)" }
}
# the keys go down in the given order and come up in the opposite one
function Press([byte[]] $keys) {
  foreach ($k in $keys) { [Win.Api]::keybd_event($k, [byte][Win.Api]::MapVirtualKeyW($k, 0), 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
  for ($i = $keys.Count - 1; $i -ge 0; $i--) { [Win.Api]::keybd_event($keys[$i], [byte][Win.Api]::MapVirtualKeyW($keys[$i], 0), 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60 }
}
function Key-Down([byte] $k) { [Win.Api]::keybd_event($k, [byte][Win.Api]::MapVirtualKeyW($k, 0), 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150 }
function Key-Up([byte] $k) { [Win.Api]::keybd_event($k, [byte][Win.Api]::MapVirtualKeyW($k, 0), 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150 }
# the arrows are extended keys
function Arrow([byte] $k, [int] $times) { foreach ($i in 1..$times) { $scan = [byte][Win.Api]::MapVirtualKeyW($k, 0); [Win.Api]::keybd_event($k, $scan, 1, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80; [Win.Api]::keybd_event($k, $scan, 3, [UIntPtr]::Zero); Start-Sleep -Milliseconds 250 } }
function Move-To([int] $x, [int] $y) { [void][Win.Api]::SetCursorPos($x, $y); [Win.Api]::mouse_event(1, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 400 }
function Click-At([int] $x, [int] $y) { Move-To $x $y; [Win.Api]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 120; [Win.Api]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 300 }
# $at: a name for a picture taken before the button is let go
function Drag([int] $x1, [int] $y1, [int] $x2, [int] $y2, [string] $at = '') {
  Move-To $x1 $y1; [Win.Api]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 300
  foreach ($i in 1..24) { [void][Win.Api]::SetCursorPos($x1 + [int](($x2 - $x1) * $i / 24), $y1 + [int](($y2 - $y1) * $i / 24)); Start-Sleep -Milliseconds 90 }
  Start-Sleep -Milliseconds 900
  if ($at) { Take-Picture $at }
  [Win.Api]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 400
}
function Wheel([int] $notches) { foreach ($i in 1..[Math]::Abs($notches)) { $d = [BitConverter]::ToUInt32([BitConverter]::GetBytes([int](120 * [Math]::Sign($notches))), 0); [Win.Api]::mouse_event(0x800, 0, 0, $d, [UIntPtr]::Zero); Start-Sleep -Milliseconds 350 } }
# As a double-click in Explorer starts it: with Explorer's environment, not the one of this script (PowerShell 7's
# module path would reach the update helper, which runs in Windows PowerShell, and break its Expand-Archive).
function Start-App([string] $path) { Start-Process -FilePath "$env:SystemRoot\explorer.exe" -ArgumentList "`"$path`"" }
function Front {
  $h = [Win.Api]::GetForegroundWindow(); $id = [uint32]0; [void][Win.Api]::GetWindowThreadProcessId($h, [ref]$id)
  $text = New-Object Text.StringBuilder 300; [void][Win.Api]::GetWindowTextW($h, $text, 300)
  "$((Get-Process -Id $id -ErrorAction SilentlyContinue).ProcessName) '$text'"
}
$shell = New-Object -ComObject WScript.Shell
function Bring-Up($process) { [void]$shell.AppActivate($process.Id); Start-Sleep -Milliseconds 700; Say "in front: $(Front)" }
# the app's process with a window; $after: only one started later than that
function Wait-App([int] $seconds, [datetime] $after) {
  $until = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $until) {
    $p = Get-Process -Name $stem -ErrorAction SilentlyContinue | Where-Object { $_.StartTime -gt $after -and $_.MainWindowHandle -ne [IntPtr]::Zero } | Select-Object -First 1
    if ($p) { return $p }
    Start-Sleep -Milliseconds 500
  }
}
function Get-Entries {
  foreach ($root in 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall') {
    foreach ($key in @(Get-ChildItem $root -ErrorAction SilentlyContinue)) {
      $p = Get-ItemProperty -LiteralPath $key.PSPath
      if ($p.PSObject.Properties['DisplayName'] -and $p.DisplayName -eq $product) { [pscustomobject]@{ Hive = $root.Substring(0, 4); Version = $p.DisplayVersion } }
    }
  }
}
function Check-Sums([string] $dir, [string] $tag) {
  $lines = @(Get-Content "$dir\SHA256SUMS.txt" | Where-Object { $_ })
  $files = @(Get-ChildItem $dir -File | Where-Object { $_.Name -ne 'SHA256SUMS.txt' })
  Check ($lines.Count -eq $files.Count) "${tag}: every file of the release is in its checksum list ($($files.Count) files)"
  foreach ($line in $lines) {
    $sum, $file = $line -split '  ', 2
    Check ((Get-FileHash -LiteralPath "$dir\$file" -Algorithm SHA256).Hash.ToLowerInvariant() -eq $sum) "${tag}: $file matches its checksum"
  }
}

try { Set-DisplayResolution -Width 1366 -Height 768 -Force | Out-Null } catch { Say "the screen keeps its size: $($_.Exception.Message)" }
Say "screen $([Windows.Forms.Screen]::PrimaryScreen.Bounds.Size)"

# ---- the two releases
gh release download "$App-pixel-v$Old" --repo $repo --dir "$work\old"
gh release download "$App-pixel-v$New" --repo $repo --dir "$work\new"
Check-Sums "$work\old" "$Old"
Check-Sums "$work\new" "$New"
Expand-Archive (Get-ChildItem "$work\new\*-portable.zip")[0].FullName "$work\new-files"
$newExe = (Get-ChildItem "$work\new-files" -Recurse -Filter "$stem.exe")[0].FullName
$info = (Get-Item $newExe).VersionInfo
Say "new program: $($info.ProductName) | $($info.CompanyName) | file $($info.FileVersion) | product $($info.ProductVersion)"
Check ($info.FileVersion -like "$New*" -and $info.ProductVersion -like "$New*") "$New is stamped in the program"

# ---- the old one, as people have it
if ($Kind -eq 'portable') {
  Expand-Archive (Get-ChildItem "$work\old\*-portable.zip")[0].FullName "$work\my portable app"
  $exe = (Get-ChildItem "$work\my portable app" -Recurse -Filter "$stem.exe")[0].FullName
} else {
  $context = if ($Kind -eq 'user') { 'ALLUSERS=2 MSIINSTALLPERUSER=1' } else { 'ALLUSERS=1' }
  $msi = (Get-ChildItem "$work\old\*.msi")[0].FullName
  $p = Start-Process -FilePath "$env:SystemRoot\System32\msiexec.exe" -ArgumentList "/i `"$msi`" /passive /norestart $context /l*v `"$out\install-old.log`"" -PassThru -Wait
  Check ($p.ExitCode -eq 0) "$Old installs ($($p.ExitCode))"
  $exe = Join-Path (Get-ItemProperty $(if ($Kind -eq 'user') { "HKCU:\Software\$folder" } else { "HKLM:\Software\$folder" })).InstallDir "$stem.exe"
}
Say "program: $exe"
Check ((Get-Item $exe).VersionInfo.FileVersion -like "$Old*") "$Old is on the machine"
$listedBefore = (@(Get-Entries) | ForEach-Object { $_.Hive }) -join ', '
Say "Windows lists it under: $listedBefore"

# ---- its own update prompt
$updated = $null
foreach ($try in 1..4) {
  # the app asks GitHub without a sign-in; machines that share an address share 60 questions an hour
  try { $limit = (Invoke-RestMethod 'https://api.github.com/rate_limit').rate; Say "questions left at this address: $($limit.remaining) of $($limit.limit)" } catch { Say "rate limit: $($_.Exception.Message)" }
  $before = Get-Date
  Start-App $exe
  $app1 = Wait-App 90 $before.AddSeconds(-2)
  Check ([bool]$app1) "$Old opens a window (start $try)"
  if (-not $app1) { Take-Picture "old-no-window"; continue }
  Start-Sleep -Seconds 12; Take-Picture "old-start$try"
  Start-Sleep -Seconds 8; Bring-Up $app1; Take-Picture "old-start$try-later"
  $asked = Get-Date
  # Photo first says that there is no graphics card here; its Enter comes before the one for the update
  if ($App -eq 'photo' -and $try -eq 1) { Press 0x0D; Start-Sleep -Seconds 4; Take-Picture "old-start$try-prompt" }
  Press 0x0D
  Start-Sleep -Seconds 1; Take-Picture "old-start$try-after-enter"
  foreach ($i in 1..60) { if ($app1.HasExited) { break }; Start-Sleep -Seconds 2; if ($i -in 2, 5, 15, 30) { Take-Picture "old-start$try-waiting" } }
  if (-not $app1.HasExited) { Say 'the old version did not close: no update prompt, or it was not answered'; $app1.Kill(); Start-Sleep -Seconds 45; continue }
  Say "the old version closed $([int]((Get-Date) - $asked).TotalSeconds) s after Enter"
  Take-Picture 'installing'
  $updated = Wait-App 300 $asked
  Check ([bool]$updated) "the app opens again by itself"
  if ($updated) { Say "opened again $([int]($updated.StartTime - $asked).TotalSeconds) s after Enter" }
  break
}
Check ([bool]$updated) "$Old updated itself to $New"
Start-Sleep -Seconds 4; Take-Picture 'new-at-once'
Start-Sleep -Seconds 15; Take-Picture 'new-later'

# ---- what is on the machine now
$now = Get-Item $exe
Check ($now.VersionInfo.FileVersion -like "$New*") "the program in the folder is $New (it says $($now.VersionInfo.FileVersion))"
foreach ($file in "$stem.exe", "$stem-cli.exe") {
  $there = Join-Path (Split-Path $exe) $file; $wanted = Join-Path (Split-Path $newExe) $file
  Check ((Test-Path -LiteralPath $there) -and (Get-FileHash -LiteralPath $there).Hash -eq (Get-FileHash -LiteralPath $wanted).Hash) "$file is the published one, byte for byte"
}
$entries = @(Get-Entries)
$listed = ($entries | ForEach-Object { "$($_.Hive) $($_.Version)" }) -join ', '
if ($Kind -eq 'portable') { Check ($entries.Count -eq 0) "Windows lists no installed copy ($listed)" }
else { Check ($entries.Count -eq 1 -and $entries[0].Version -eq $New -and $entries[0].Hive -eq $listedBefore) "Windows lists one copy, $New, where the old one was ($listed)" }
$said = & (Join-Path (Split-Path $exe) "$stem-cli.exe") --version 2>&1
Check ($LASTEXITCODE -eq 0 -and "$said" -like "*$New*") "the command line program says $New ($said)"

# ---- a little work in the new one
if ($updated -and -not $updated.HasExited) {
  Bring-Up $updated
  Press 0x1B; Start-Sleep -Seconds 1; Take-Picture 'new-after-esc'
  if ($App -eq 'photo') {
    Press 0x11, 0x4E; Start-Sleep -Seconds 3                                               # Ctrl+N
    Press 0x0D; Start-Sleep -Seconds 4; Take-Picture 'new-document'
    Press 0x42; Start-Sleep -Seconds 1                                                     # B: the brush
    Drag 400 300 640 420; Start-Sleep -Seconds 3; Take-Picture 'painted'
    Press 0x11, 0x54; Start-Sleep -Seconds 4; Take-Picture 'ctrl-t-on-background'          # Ctrl+T: not on Background
    Press 0x42; Start-Sleep -Seconds 1
    Press 0x11, 0x4A; Start-Sleep -Seconds 3; Take-Picture 'ctrl-j'                        # Ctrl+J: a copy of the layer
    Press 0x56; Start-Sleep -Seconds 1                                                     # V: Move
    Move-To 545 520
    Key-Down 0x12; Wheel 1; Key-Up 0x12; Start-Sleep -Seconds 3; Take-Picture 'alt-wheel'  # zoom, then Alt is let go
    Key-Down 0x10; Arrow 0x28 6; Key-Up 0x10; Start-Sleep -Seconds 2; Take-Picture 'arrows-after-alt-wheel'
    Press 0x11, 0x30; Start-Sleep -Seconds 3                                               # Ctrl+0: the whole picture
    Press 0x11, 0x54; Start-Sleep -Seconds 3; Take-Picture 'free-transform'
    Drag 545 520 645 470; Start-Sleep -Seconds 2; Take-Picture 'free-transform-moved'
    Press 0x0D; Start-Sleep -Seconds 3; Take-Picture 'free-transform-entered'
    Press 0x43; Start-Sleep -Seconds 3; Take-Picture 'crop'                                # C: Crop
    Drag 84 128 330 270; Start-Sleep -Seconds 2; Take-Picture 'crop-frame'
    Press 0x0D; Start-Sleep -Seconds 4; Take-Picture 'crop-entered'
  } else {
    Click-At 702 190; Start-Sleep -Seconds 9; Take-Picture 'demo'                          # the demo project's card
    Move-To 850 560
    Wheel -2; Start-Sleep -Seconds 2; Take-Picture 'wheel'
    Key-Down 0x12; Wheel 3; Key-Up 0x12; Start-Sleep -Seconds 2; Take-Picture 'alt-wheel-in'
    Key-Down 0x12; Wheel -4; Key-Up 0x12; Start-Sleep -Seconds 2; Take-Picture 'alt-wheel-out'
    Press 0x20; Start-Sleep -Seconds 4; Take-Picture 'playing'
    Press 0x20; Start-Sleep -Seconds 1
    Drag 118 55 1000 230 'panel-dragged'; Start-Sleep -Seconds 2; Take-Picture 'panel-docked'
    Arrow 0x25 3; Start-Sleep -Seconds 1; Take-Picture 'arrows-after-docking'
  }
  $updated.Refresh()
  Check (-not $updated.HasExited -and $updated.Responding) "$New still runs and answers after that"
  if (-not $updated.HasExited) { $updated.Kill(); $updated.WaitForExit() }
}
# ---- a second start: nothing newer to offer
$before = Get-Date
Start-App $exe
$again = Wait-App 90 $before.AddSeconds(-2)
Check ([bool]$again) "$New opens again"
Start-Sleep -Seconds 15; Take-Picture 'new-second-start'
if ($again) {
  [void]$again.CloseMainWindow()
  $gone = $again.WaitForExit(20000)
  if (-not $gone) { Take-Picture 'new-asks-before-closing'; $again.Kill() }
  Say "closing: $(if ($gone) { "ended with $($again.ExitCode)" } else { 'it asked first' })"
}

# ---- what the machine and the apps noted
$crashes = @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $began } -ErrorAction SilentlyContinue | Where-Object { $_.ProviderName -in 'Application Error', 'Application Hang', 'Windows Error Reporting' -and $_.Message -like "*$stem*" })
foreach ($c in $crashes) { Say "Windows noted: $($c.ProviderName): $(($c.Message -split "`n")[0..3] -join ' | ')" }
Check (-not $crashes) 'Windows noted no crash of the app'
$logs = @(Get-ChildItem $env:APPDATA, $env:LOCALAPPDATA, "$work\my portable app", $env:TEMP -Recurse -File -ErrorAction SilentlyContinue |
  Where-Object { $_.LastWriteTime -gt $began -and $_.Extension -in '.log', '.json' -and $_.FullName -match 'pixeldigital|filmcraft|photocraft' })
foreach ($l in $logs) {
  Say "log $($l.FullName) ($($l.Length))"
  Copy-Item -LiteralPath $l.FullName -Destination (Join-Path $out ("log-" + ($l.FullName -replace '^.*?(AppData|trial|Temp)\\', '' -replace '[\\ :]+', '_'))) -ErrorAction SilentlyContinue
  if ($l.Name -like 'crash*') { Check $false "a crash log: $($l.Name)"; Get-Content -LiteralPath $l.FullName -TotalCount 40 | ForEach-Object { Write-Host "    $_" } }
  elseif ($l.Extension -eq '.log' -and $l.Name -ne 'msiexec.log') { Select-String -LiteralPath $l.FullName -Pattern '\b(ERROR|WARN|panick)' | Select-Object -Last 15 | ForEach-Object { Write-Host "    $($_.Line)" } }
}
Write-Host ''
if ($script:failed.Count) { Write-Host "$($script:failed.Count) checks FAILED:"; $script:failed | ForEach-Object { Write-Host "  $_" }; exit 1 }
Write-Host "every check passed in $([int]$clock.Elapsed.TotalSeconds) s"
