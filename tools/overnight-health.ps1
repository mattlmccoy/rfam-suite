<#
  overnight-health.ps1 - watches the running lab programs overnight. Read-only.

  It NEVER starts, stops, restarts, reloads or commands anything. It only sends the same kind of
  local GET requests RFAM Suite already makes, and reads Windows' own process and disk figures.
  Closing this window ends the watching and changes nothing else.

  Run (nothing to install, no administrator rights):
    powershell -NoProfile -ExecutionPolicy Bypass -File overnight-health.ps1
  Phone alerts through ntfy (optional):  add  -NtfyUrl https://ntfy.sh/your-topic

  Files, in %LOCALAPPDATA%\RFAM Overnight Health:
    alerts.log   what changed and when (read this in the morning)
    samples.csv  every check: answering, response time, memory, state
#>
param(
  [int]$IntervalSeconds = 30,
  [int]$Samples = 0,                 # 0 = until the window is closed
  [int]$MissesBeforeAlert = 3,
  [double]$GrowthAlertMBPerHour = 40,
  [double]$TrendMinutes = 60,
  [string]$NtfyUrl = '',
  [string]$LogDir = (Join-Path $env:LOCALAPPDATA 'RFAM Overnight Health'),
  [int]$PrinterPort = 8020,
  [int]$RfPort = 8010,
  [int]$FlirPort = 8000,
  [int]$HeatrPort = 8080,
  [int]$SlicerPort = 8765,
  [int]$ChromePort = 39222
)

$ErrorActionPreference = 'Stop'
[Net.WebRequest]::DefaultWebProxy = $null
New-Item -ItemType Directory -Force $LogDir | Out-Null
$AlertFile = Join-Path $LogDir 'alerts.log'
$CsvFile = Join-Path $LogDir 'samples.csv'
if (-not (Test-Path $CsvFile)) { 'time,program,answering,response_ms,pid,memory_mb,state' | Set-Content $CsvFile }

$Tools = @(
  @{ Name = 'Printerface';  Port = $PrinterPort; Health = '/api/health';         Status = '/api/status' },
  @{ Name = 'RF generator'; Port = $RfPort;      Health = '/api/health';         Status = '/api/status' },
  @{ Name = 'FLIR studio';  Port = $FlirPort;    Health = '/api/health';         Status = '/api/recording/status' },
  @{ Name = 'HEATR';        Port = $HeatrPort;   Health = '/api/engine-version'; Status = '' },
  @{ Name = 'RFAM Slicer';  Port = $SlicerPort;  Health = '/';                   Status = '' }
)
$Memory = @{}     # program -> list of (time, MB)
$Known = @{}      # condition -> last value
$Misses = @{}     # condition -> consecutive bad checks

function Write-Event([string]$Message, [string]$Level = 'INFO') {
  $line = '{0} {1,-5} {2}' -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $Level, $Message
  try { Add-Content -Path $AlertFile -Value $line } catch { }
  $color = 'Gray'
  if ($Level -eq 'ALERT') { $color = 'Red' } elseif ($Level -eq 'OK') { $color = 'Green' }
  Write-Host $line -ForegroundColor $color
  if ($Level -eq 'ALERT') { try { [Console]::Beep(880, 400) } catch { } }
  if ($NtfyUrl -and $Level -ne 'INFO') {
    try { [void](Invoke-WebRequest -UseBasicParsing -TimeoutSec 10 -Method Post -Uri $NtfyUrl -Headers @{ Title = 'RFAM overnight' } -Body $Message) } catch { }
  }
}

# A condition that is bad for $Need checks in a row alerts once; when it clears it says so once.
function Test-Condition([string]$Key, [bool]$Bad, [string]$BadText, [string]$GoodText, [int]$Need = $MissesBeforeAlert) {
  if ($Bad) {
    $Misses[$Key] = [int]$Misses[$Key] + 1
    if ($Misses[$Key] -eq $Need) { Write-Event $BadText 'ALERT' }
  } else {
    if ([int]$Misses[$Key] -ge $Need) { Write-Event $GoodText 'OK' }
    $Misses[$Key] = 0
  }
}

function Test-Changed([string]$Key, $Value) {
  $had = $Known.ContainsKey($Key)
  $old = $Known[$Key]
  $Known[$Key] = $Value
  return ($had -and ("$old" -ne "$Value"))
}

function Get-Local([int]$Port, [string]$Path) {
  $watch = [Diagnostics.Stopwatch]::StartNew()
  try {
    $r = Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 "http://127.0.0.1:$Port$Path"
    $json = $null
    try { $json = $r.Content | ConvertFrom-Json } catch { }
    return @{ Ok = $true; Ms = [int]$watch.ElapsedMilliseconds; Json = $json }
  } catch {
    return @{ Ok = $false; Ms = [int]$watch.ElapsedMilliseconds; Json = $null }
  }
}

function Get-Listener([int]$Port) {
  $c = Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($c) { return [int]$c.OwningProcess }
  return 0
}

function Get-MemoryMB([int]$ProcessId) {
  $p = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
  if ($p) { return [math]::Round($p.PrivateMemorySize64 / 1MB, 1) }
  return $null
}

# Steady growth is what ended the IDS tab on 2026-12-18 (about 60 MB an hour for 11 hours).
# Compares the averages of the first and last quarter of the window, so one spike doesn't count.
function Test-MemoryTrend([string]$Name, $MB) {
  if ($null -eq $MB) { return }
  if (-not $Memory.ContainsKey($Name)) { $Memory[$Name] = New-Object Collections.ArrayList }
  $list = $Memory[$Name]
  [void]$list.Add(@((Get-Date), [double]$MB))
  while ($list.Count -gt 2 -and ((Get-Date) - $list[0][0]).TotalMinutes -gt ($TrendMinutes * 1.1)) { $list.RemoveAt(0) }
  $span = ($list[$list.Count - 1][0] - $list[0][0]).TotalHours
  if ($span * 60 -lt $TrendMinutes -or $list.Count -lt 8) { return }
  $q = [math]::Floor($list.Count / 4)
  $first = ($list[0..($q - 1)] | ForEach-Object { $_[1] } | Measure-Object -Average).Average
  $last = ($list[($list.Count - $q)..($list.Count - 1)] | ForEach-Object { $_[1] } | Measure-Object -Average).Average
  $rate = ($last - $first) / ($span * 0.75)
  Test-Condition "$Name memory" ($rate -ge $GrowthAlertMBPerHour) `
    ("$Name memory is climbing about {0:N0} MB an hour (now {1:N0} MB)" -f $rate, $MB) "$Name memory is steady again"
}

function Save-Sample([string]$Name, [bool]$Ok, $Ms, $ProcessId, $MB, [string]$State) {
  $row = '{0},{1},{2},{3},{4},{5},"{6}"' -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $Name, $Ok, $Ms, $ProcessId, $MB, $State.Replace('"', "'")
  try { Add-Content -Path $CsvFile -Value $row } catch { }
}

function Test-Printer($s) {
  $state = [string]$s.print.state
  if (Test-Changed 'print state' $state) {
    $level = 'ALERT'; if ($state -eq 'finished' -or $state -eq 'done') { $level = 'OK' }
    Write-Event "Printerface: the print is now '$state' (layer $($s.print.layer) of $($s.print.n_layers)). $($s.print.reason)" $level
  }
  if ($Known['printer link'] -eq 'connected' -or $s.controller.state -eq 'connected') {
    $Known['printer link'] = 'connected'
    Test-Condition 'printer motion' ($s.controller.state -ne 'connected') "Printerface: motion controller is '$($s.controller.state)'. $($s.controller.fault_reasons -join '; ')" 'Printerface: motion controller is connected again' 1
  }
  Test-Condition 'printer read' ([bool]$s.controller.read_error) "Printerface can't read the motion controller: $($s.controller.read_error)" 'Printerface reads the motion controller again'
  Test-Condition 'printer estop' ([bool]$s.controller.telemetry.estop_triggered) 'Printerface: E-STOP is triggered' 'Printerface: E-STOP is cleared' 1
  if (Test-Changed 'heater' $s.controller.heater.on) { Write-Event "Printerface: heater is now $(if ($s.controller.heater.on) { 'on' } else { 'off' })" }
  return "print $state; motion $($s.controller.state)"
}

function Test-Rf($s) {
  if (Test-Changed 'rf' $s.controller.telemetry.rf_on) { Write-Event "RF generator: RF output is now $(if ($s.controller.telemetry.rf_on) { 'ON' } else { 'off' })" 'ALERT' }
  Test-Condition 'rf fault' ($s.controller.state -eq 'fault') "RF generator fault: $($s.controller.fault_reasons -join '; ')" 'RF generator fault cleared' 1
  $age = $s.controller.link.last_ok_age_s
  Test-Condition 'rf link' ($null -ne $age -and $age -gt 30 -and $s.controller.state -ne 'disconnected') 'RF generator: no reading from the generator for over 30 s' 'RF generator readings are back'
  return "$($s.controller.state); rf_on $($s.controller.telemetry.rf_on)"
}

function Test-Ids {
  # The IDS screen reports to Printerface about once a second (Printerface 0.78 and later).
  $r = Get-Local $PrinterPort '/api/ids/status'
  if ($r.Ok -and $r.Json -and $null -ne $r.Json.age_s) {
    $st = $r.Json.status
    $Known['ids seen'] = $true
    Test-Condition 'ids report' ($r.Json.age_s -gt 30) "IDS screen stopped reporting ($([int]$r.Json.age_s) s ago). Check its Chrome window." 'IDS screen is reporting again'
    if ($r.Json.age_s -le 30) {
      if (Test-Changed 'ids connection' $st.connection) { Write-Event "IDS: controller link is now $($st.connection)" 'ALERT' }
      if (Test-Changed 'ids run' $st.run) { Write-Event "IDS: Run is now $(if ($st.run -eq 1) { 'ON' } else { 'OFF' })" 'ALERT' }
      if ((Test-Changed 'ids alarm' $st.alarm) -and $st.alarm -and $st.alarm -notmatch 'NO_ERROR$') { Write-Event "IDS alarm: $($st.alarm)" 'ALERT' }
    }
  }
  $tabs = Get-Local $ChromePort '/json/list'
  $tab = $null
  if ($tabs.Ok) { $tab = $tabs.Json | Where-Object { $_.type -eq 'page' -and $_.url -like '*/ids-gui/*' } | Select-Object -First 1 }
  if ($tab) { $Known['ids tab'] = $true }
  if ($Known['ids tab']) { Test-Condition 'ids window' (-not $tab) 'The IDS window is gone from the RFAM Suite Chrome' 'The IDS window is open again' }
  if (-not $tabs.Ok) { return }
  # Every page of that Chrome, so a leak in any tool's window shows up.
  $owner = Get-Listener $ChromePort
  if (-not $owner) { return }
  $pages = Get-CimInstance Win32_Process -Filter "ParentProcessId=$owner AND Name='chrome.exe'" |
    Where-Object { $_.CommandLine -like '*--type=renderer*' -and $_.CommandLine -notlike '*--extension-process*' }
  foreach ($p in $pages) {
    $mb = Get-MemoryMB $p.ProcessId
    $name = "Chrome page (process $($p.ProcessId))"
    Save-Sample $name $true '' $p.ProcessId $mb ''
    Test-MemoryTrend $name $mb
  }
}

function Test-Computer {
  $disk = Get-CimInstance Win32_LogicalDisk -Filter "DeviceID='$env:SystemDrive'"
  $freeGB = [math]::Round($disk.FreeSpace / 1GB, 1)
  Test-Condition 'disk' ($freeGB -lt 10) "Only $freeGB GB free on $env:SystemDrive" "Disk space is fine again ($freeGB GB free)" 1
  $os = Get-CimInstance Win32_OperatingSystem
  $freePct = [int](100 * $os.FreePhysicalMemory / $os.TotalVisibleMemorySize)
  Test-Condition 'ram' ($freePct -lt 8) "The computer has only $freePct % of its memory free" "Computer memory is fine again ($freePct % free)"
  $reboot = (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired') -or
            (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending')
  Test-Condition 'reboot' $reboot 'Windows is waiting to restart for an update. Pause updates in Settings > Windows Update so it does not restart overnight.' 'Windows no longer needs a restart' 1
  foreach ($exe in 'MetPrint', 'MetIndustrial') {
    $running = [bool](Get-Process -Name $exe -ErrorAction SilentlyContinue)
    if ($running) { $Known["$exe seen"] = $true }
    if ($Known["$exe seen"]) { Test-Condition $exe (-not $running) "$exe has closed" "$exe is running again" 1 }
  }
  Save-Sample 'Computer' $true '' '' '' "disk free $freeGB GB; memory free $freePct %; restart pending $reboot"
}

function Test-Sleep {
  # Reads the current plan's "sleep after" on mains power; changes nothing.
  try {
    $hex = (powercfg /query SCHEME_CURRENT SUB_SLEEP STANDBYIDLE | Select-String '0x[0-9a-fA-F]+' | Select-Object -Last 2 | Select-Object -First 1).Matches[0].Value
    $min = [Convert]::ToInt32($hex, 16) / 60
    if ($min -gt 0) { Write-Event "This computer is set to sleep after $min min on mains power. Set Sleep to Never for tonight." 'ALERT' }
  } catch { Write-Event 'Could not read the sleep setting; check Settings > Power yourself.' }
}

function Test-Tool($t) {
  $name = $t.Name
  $owner = Get-Listener $t.Port
  $h = Get-Local $t.Port $t.Health
  if (-not $h.Ok -and -not $Known["$name seen"]) { return }     # not in use tonight
  if ($h.Ok -and -not $Known["$name seen"]) { $Known["$name seen"] = $true; Write-Event "Watching $name (port $($t.Port), process $owner)" }
  if ($owner -and (Test-Changed "$name pid" $owner)) { Write-Event "$name was restarted (new process $owner)" 'ALERT' }
  $why = 'is running but not answering'; if (-not $owner) { $why = 'has stopped' }
  Test-Condition "$name up" (-not $h.Ok) "$name $why" "$name is answering again"
  $state = ''
  if ($h.Ok -and $t.Status) {
    $s = Get-Local $t.Port $t.Status
    if ($s.Json) {
      if ($name -eq 'Printerface') { $state = Test-Printer $s.Json }
      elseif ($name -eq 'RF generator') { $state = Test-Rf $s.Json }
      elseif ($name -eq 'FLIR studio') {
        $state = "recording $($s.Json.state)"
        if (Test-Changed 'flir recording' $s.Json.state) { Write-Event "FLIR studio: recording is now '$($s.Json.state)'" }
      }
    }
  }
  $mb = $null; if ($owner) { $mb = Get-MemoryMB $owner }
  Save-Sample $name $h.Ok $h.Ms $owner $mb $state
  Test-MemoryTrend $name $mb
}

Write-Event "Overnight health check started (every $IntervalSeconds s, read-only). Log: $LogDir"
Test-Sleep
$n = 0
while ($true) {
  $n++
  foreach ($t in $Tools) { try { Test-Tool $t } catch { Write-Event "Could not finish checking $($t.Name): $($_.Exception.Message)" } }
  try { Test-Ids } catch { Write-Event "Could not finish checking the IDS: $($_.Exception.Message)" }
  try { Test-Computer } catch { Write-Event "Could not finish checking the computer: $($_.Exception.Message)" }
  if ($n -eq 1) {
    $seen = @($Tools | Where-Object { $Known["$($_.Name) seen"] } | ForEach-Object { $_.Name })
    if ($Known['ids seen'] -or $Known['ids tab']) { $seen += 'IDS' }
    if ($seen.Count) { Write-Event "First check done. Watching: $($seen -join ', ')." }
    else { Write-Event 'First check found none of the lab programs running.' 'ALERT' }
  }
  if ($Samples -gt 0 -and $n -ge $Samples) { break }
  Write-Host ("`r{0}  check {1} done   " -f (Get-Date -Format 'HH:mm:ss'), $n) -NoNewline
  Start-Sleep -Seconds $IntervalSeconds
}
