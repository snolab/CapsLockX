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

# Windows does not replace a program that runs.
Get-Process clx -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -like "$InstallDir\*" } | Stop-Process -Force -PassThru | Wait-Process

# Extract
if (Test-Path $InstallDir) { Remove-Item -Recurse -Force $InstallDir }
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
