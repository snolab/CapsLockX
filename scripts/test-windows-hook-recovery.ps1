# Deliberately removes the deployed hook, verifies recovery, then relaunches normally.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$exe = Join-Path $repo 'clx.exe'
$log = Join-Path $env:TEMP 'capslockx_hook.log'
$oldDrop = $env:CLX_TEST_DROP_HOOK_MS
try {
    & $exe quit
    Start-Sleep -Seconds 2
    $offset = if (Test-Path $log) { (Get-Item $log).Length } else { 0 }
    $env:CLX_TEST_DROP_HOOK_MS = '3000'
    $testProcess = Start-Process -FilePath $exe -WorkingDirectory $repo -WindowStyle Hidden -PassThru
    Remove-Item Env:CLX_TEST_DROP_HOOK_MS
    $deadline = (Get-Date).AddSeconds(25)
    $passed = $false
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 500
        $stream = [System.IO.File]::Open($log, 'Open', 'Read', 'ReadWrite')
        try {
            [void]$stream.Seek($offset, 'Begin')
            $reader = [System.IO.StreamReader]::new($stream)
            $recent = $reader.ReadToEnd()
        } finally { $stream.Dispose() }
        if ($recent -match 'replacement probe: Some\(true\)' -and $recent -match 'gen 1 superseded') {
            $passed = $true
            break
        }
    }
    $recent -split "`n" | Where-Object { $_ -match '^\[hook\]' }
    if (-not $passed) { throw 'Hook recovery did not acknowledge replacement and retire gen 1 within 25 seconds' }
    Write-Output 'PASS: dropped hook recovered; replacement acknowledged; old thread retired.'
} finally {
    Remove-Item Env:CLX_TEST_DROP_HOOK_MS -ErrorAction SilentlyContinue
    & $exe quit
    Start-Sleep -Seconds 2
    Start-Process -FilePath $exe -WorkingDirectory $repo -WindowStyle Hidden
    if ($null -ne $oldDrop) { $env:CLX_TEST_DROP_HOOK_MS = $oldDrop }
}
