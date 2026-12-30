# CapsLockX installer for Windows
# Usage: irm https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.ps1 | iex
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue" # it slows the download down a lot

$Repo = "snolab/CapsLockX"
$InstallDir = "$env:LOCALAPPDATA\CapsLockX"
$BinName = "clx.exe"

# The packages of a release arrive one by one, so take the newest release that has
# the file for Windows. Releases come newest first.
$Api = "https://api.github.com/repos/$Repo"
if ($env:CLX_VERSION) { $Releases = Invoke-RestMethod "$Api/releases/tags/$env:CLX_VERSION" }
else { $Releases = Invoke-RestMethod "$Api/releases?per_page=20" }
$Asset = $Releases | ForEach-Object { $_.assets } |
    Where-Object { $_.name -like "*-portable-windows-x86_64.zip" } | Select-Object -First 1
if (-not $Asset) { throw "No CapsLockX package for Windows was found" }
$Tag = $Asset.browser_download_url.Split("/")[-2]
Write-Host "Installing CapsLockX $Tag for Windows..."

$TmpZip = Join-Path $env:TEMP "capslockx.zip"
Invoke-WebRequest -UseBasicParsing -Uri $Asset.browser_download_url -OutFile $TmpZip

# Windows does not replace a program that runs. `clx quit` also removes the keyboard
# hook, which a kill does not. An old clx that stays is killed after 5 seconds.
$Exe = Join-Path $InstallDir $BinName
$Do = Join-Path $InstallDir "clx-do.exe"
function Get-Installed { @(Get-Process clx -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe }) }
# A script loses its connection. An agent that listens for CLX+M finds the new clx by itself.
$Running = @(Get-CimInstance Win32_Process -Filter "Name = 'clx-do.exe'" | Where-Object { $_.ExecutablePath -eq $Do })
$Scripts = @($Running | Where-Object { $_.CommandLine -notmatch " --listen" })
if ($Scripts) { throw "clx-do is running a script (process $($Scripts.ProcessId -join ', ')). Wait until it is done, or stop it, and install again. Nothing was changed." }
if (Get-Installed) {
    Start-Process $Exe "quit" -WindowStyle Hidden
    for ($i = 0; $i -lt 20 -and (Get-Installed); $i++) { Start-Sleep -Milliseconds 250 }
    Get-Installed | Stop-Process -Force
}

# A program that runs can be renamed, but not deleted. The next start of clx does that. Windows
# goes on to call it by its old name, so the file can be gone already.
if ($Running -and (Test-Path $Do)) { Rename-Item $Do "clx-do.exe.old-$([DateTime]::Now.Ticks)" }
function Get-Old { @(Get-ChildItem $InstallDir -Force -ErrorAction SilentlyContinue | Where-Object { $_.Name -notlike "clx-do.exe.old-*" }) }
# Windows can hold the file for a moment after the program ended.
for ($i = 1; Get-Old; $i++) {
    try { Get-Old | Remove-Item -Recurse -Force }
    catch { if ($i -eq 20) { throw }; Start-Sleep -Milliseconds 500 }
}
Expand-Archive -Path $TmpZip -DestinationPath $InstallDir -Force
Remove-Item $TmpZip

# Add to PATH if not already there
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath -notlike "*$InstallDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$InstallDir;$UserPath", "User")
    Write-Host "Added $InstallDir to PATH (restart terminal to take effect)."
}

# Create Start Menu shortcut
$StartMenu = [Environment]::GetFolderPath("StartMenu")
$ShortcutPath = Join-Path $StartMenu "CapsLockX.lnk"
$WScriptShell = New-Object -ComObject WScript.Shell
$Shortcut = $WScriptShell.CreateShortcut($ShortcutPath)
$Shortcut.TargetPath = Join-Path $InstallDir $BinName
$Shortcut.WorkingDirectory = $InstallDir
$Shortcut.Description = "CapsLockX keyboard productivity tool"
$Shortcut.Save()

Write-Host "Installed to $InstallDir ($Tag)"
Write-Host "Run 'clx' to start CapsLockX."
