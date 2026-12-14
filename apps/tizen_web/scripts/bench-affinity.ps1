param([Parameter(Mandatory=$true)][int]$RootId, [int]$Seconds = 180)
$deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
while ([DateTime]::UtcNow -lt $deadline) {
  $all = Get-CimInstance Win32_Process -Filter "Name='chrome.exe'"
  $ids = [System.Collections.Generic.HashSet[int]]::new()
  [void]$ids.Add($RootId)
  do {
    $changed = $false
    foreach ($item in $all) {
      if ($ids.Contains([int]$item.ParentProcessId) -and $ids.Add([int]$item.ProcessId)) { $changed = $true }
    }
  } while ($changed)
  foreach ($processId in $ids) {
    try {
      $p = Get-Process -Id $processId -ErrorAction Stop
      $p.ProcessorAffinity = [IntPtr]1
      $p.PriorityClass = 'Idle'
    } catch { }
  }
  Start-Sleep -Milliseconds 250
}
