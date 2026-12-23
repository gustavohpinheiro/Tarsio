# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 gustavohpinheiro
#
# The app must explain a data folder it cannot open, and quit. Run against a built executable:
#   pwsh tests/startup-failure.ps1 -Exe <path to tarsio.exe>
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class Windows {
  delegate bool Each(IntPtr window, IntPtr state);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr state);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] public static extern bool IsHungAppWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  public static IntPtr Dialog(uint id) {
    var found = IntPtr.Zero;
    EnumWindows((window, state) => {
      uint owner; GetWindowThreadProcessId(window, out owner);
      var name = new StringBuilder(64); GetClassName(window, name, 64);
      if (owner == id && IsWindowVisible(window) && name.ToString() == "#32770") found = window;
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
'@
$data = Join-Path ([IO.Path]::GetTempPath()) "tarsio-unreadable-$PID"
New-Item -ItemType Directory -Force $data | Out-Null
# a file where the core expects its folder
Set-Content (Join-Path $data 'core') 'not a folder'
$env:TARSIO_DATA_DIR = $data
$app = Start-Process $Exe -PassThru
try {
    $dialog = [IntPtr]::Zero
    for ($i = 0; $i -lt 100 -and $dialog -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 200; $dialog = [Windows]::Dialog($app.Id) }
    if ($dialog -eq [IntPtr]::Zero) { throw 'no error dialog appeared' }
    Start-Sleep -Seconds 6
    if ([Windows]::IsHungAppWindow($dialog)) { throw 'the dialog does not respond' }
    [Windows]::PostMessage($dialog, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
    if (-not $app.WaitForExit(15000)) { throw 'the app did not quit after the dialog was closed' }
    if ($app.ExitCode -ne 1) { throw "exit code $($app.ExitCode)" }
    'ok: the dialog answered and the app quit with code 1'
}
finally {
    if (-not $app.HasExited) { $app.Kill() }
    Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
}
