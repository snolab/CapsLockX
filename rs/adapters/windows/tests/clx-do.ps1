# Can a program use Windows through clx-do, and only as far as the user allows it?
#
# usage: powershell -ExecutionPolicy Bypass -File clx-do.ps1 <folder with clx.exe and clx-do.exe>
#
# Opens a small window, starts clx, and lets clx-do read the window and fill it in. It needs
# the desktop for itself, because it types and clicks. A clx that runs is asked to quit, and
# the settings of clx are put back at the end. With -Lock it also locks the screen.

param([Parameter(Mandatory)][string]$Programs, [switch]$Lock)

$ErrorActionPreference = 'Stop'
$folder = (Resolve-Path $Programs).Path
$settings = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'CapsLockX\config.json'
$before = if (Test-Path $settings) { [IO.File]::ReadAllText($settings) }
$work = Join-Path ([IO.Path]::GetTempPath()) "clx-do-test-$PID"
New-Item -ItemType Directory $work | Out-Null
$saved = Join-Path $work 'saved.json'
$script:failed = @()

function Check([string]$what, $got, $want) {
    if ("$got" -ceq "$want") {
        Write-Host "ok   $what"
        return
    }
    Write-Host "BAD  $what"
    Write-Host "       got   $got"
    Write-Host "       want  $want"
    $script:failed += $what
}

# Asks until there is an answer, or for 10 seconds.
function Wait-For([scriptblock]$what) {
    $until = (Get-Date).AddSeconds(10)
    do {
        $got = & $what
        if ($got) { return $got }
        Start-Sleep -Milliseconds 50
    } until ((Get-Date) -gt $until)
}

function Start-Quietly([string]$program, [string]$arguments, [bool]$talks) {
    $start = New-Object Diagnostics.ProcessStartInfo $program, $arguments
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    if ($talks) {
        $start.RedirectStandardInput = $true
        $start.RedirectStandardOutput = $true
        $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    }
    [Diagnostics.Process]::Start($start)
}

# Performs the lines, and gives an object for each. `$script:status` is how clx-do ended.
function Invoke-Lines([string]$lines) {
    $file = Join-Path $work 'lines.clx'
    [IO.File]::WriteAllText($file, $lines)
    $run = Start-Quietly (Join-Path $folder 'clx-do.exe') "--json -f `"$file`"" $true
    $run.StandardInput.Close()
    $said = $run.StandardOutput.ReadToEndAsync()
    if (-not $run.WaitForExit(60000)) {
        $run.Kill()
        throw "clx-do does not end: $lines"
    }
    $script:status = $run.ExitCode
    foreach ($line in $said.Result.Trim() -split "`n") {
        if ($line) { ConvertFrom-Json $line }
    }
}

# What came of the last line: ok, or the code of its failure.
function Get-End($answers) {
    $last = @($answers)[-1]
    if ($last.ok) { 'ok' } else { $last.code }
}

# All of it has to go well. If not, tells what is in the window.
function Check-Lines([string]$what, [string]$lines) {
    $answers = Invoke-Lines $lines
    $why = (@($answers)[-1]).why
    Check $what "$(Get-End $answers) $why".Trim() 'ok'
    if (-not (@($answers)[-1]).ok) {
        $seen = @(Invoke-Lines 'find')[-1]
        Write-Host "       in front: $($seen.app), $($seen.window)"
        $seen.elements | ForEach-Object { Write-Host "       $($_ | ConvertTo-Json -Compress)" }
    }
}

# As the user does it in the preferences. Everything else in the file stays.
function Set-Switches([bool]$act, [bool]$read, [bool]$capture, [bool]$outside) {
    $now = if (Test-Path $settings) { [IO.File]::ReadAllText($settings) | ConvertFrom-Json }
    if (-not $now) { $now = New-Object PSObject }
    $now | Add-Member -Force clx_do_act $act
    $now | Add-Member -Force clx_do_read $read
    $now | Add-Member -Force clx_do_capture $capture
    $now | Add-Member -Force clx_do_whole_screen $outside
    # For Press-M. Without it the keys would go to the window.
    $now | Add-Member -Force use_capslock $true
    New-Item -ItemType Directory -Force (Split-Path $settings) | Out-Null
    [IO.File]::WriteAllText($settings, ($now | ConvertTo-Json -Depth 20))
}

# The colour at a point of the screen, as a picture has it that begins at (x, y).
function Get-Colour([string]$picture, [int]$x, [int]$y, $point) {
    $image = [Drawing.Bitmap]::FromFile($picture)
    try {
        $colour = $image.GetPixel($point[0] - $x, $point[1] - $y)
        "$($colour.R) $($colour.G) $($colour.B)"
    } finally { $image.Dispose() }
}

$source = @'
param([string]$Saved)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$api = Add-Type -PassThru -Name Api -Namespace ClxTest -MemberDefinition @"
[DllImport("user32.dll")]
public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")]
public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint how);
"@
[void]$api::SetProcessDPIAware()
$form = New-Object Windows.Forms.Form
$form.Text = 'clx-do test'
$form.StartPosition = 'Manual'
$form.Location = New-Object Drawing.Point 80, 80
$form.ClientSize = New-Object Drawing.Size 420, 340
$form.KeyPreview = $true
$form.TopMost = $true

function Put([string]$kind, [int]$top, [int]$height, [string]$text) {
    $control = New-Object "Windows.Forms.$kind"
    if ($text) { $control.Text = $text }
    $control.SetBounds(20, $top, 380, $height)
    $form.Controls.Add($control)
    $control
}
$name = Put TextBox 20 24
$name.AccessibleName = 'Name'
$notes = Put TextBox 60 80
$notes.AccessibleName = 'Notes'
$notes.Multiline = $true
$notes.AcceptsReturn = $true
$notes.Height = 80
$remember = Put CheckBox 150 24 'Remember me'
$later = Put Button 180 28 'Later'
$later.Enabled = $false
$save = Put Button 215 28 'Save'
$more = Put Button 250 28 'More'
$status = Put Label 290 24 'Nothing yet'
$status.Width = 190
$size = Put ComboBox 286 24
$size.SetBounds(220, 286, 180, 24)
$size.AccessibleName = 'Size'
$size.DropDownStyle = 'DropDownList'
$size.Items.AddRange(@('Small', 'Medium', 'Large'))
$size.SelectedIndex = 0

$long = Put TextBox 312 16
$long.Width = 150
$long.BorderStyle = 'None'
$long.AccessibleName = 'Long'
$long.MaxLength = 0
$long.Text = 'word ' * 2500

# F8 asks something, in a window of its own.
$form.Add_KeyDown({
    if ($_.KeyCode -ne 'F8') { return }
    $said = [Windows.Forms.MessageBox]::Show($form, 'All of it?', 'Really?', 'OKCancel')
    $status.Text = "Said $said"
})
$save.Add_Click({
    $all = @{ name = $name.Text; notes = $notes.Text; remember = $remember.Checked; size = $size.Text }
    [IO.File]::WriteAllText($Saved, ($all | ConvertTo-Json))
    $status.Text = 'Saved'
})
$menu = New-Object Windows.Forms.ContextMenuStrip
$menu.Items.Add('Details').Add_Click({ $status.Text = 'Details' })
$more.Add_Click({ $menu.Show($more, 0, $more.Height) })
# Something that lies on it and does not belong to it. The window comes to the top with every
# click, so this has to come back.
$patch = New-Object Windows.Forms.Form
$patch.FormBorderStyle = 'None'
$patch.ShowInTaskbar = $false
$patch.StartPosition = 'Manual'
$patch.BackColor = [Drawing.Color]::Red
$patch.TopMost = $true
$form.Add_Shown({
    $at = $form.PointToScreen((New-Object Drawing.Point 200, 318))
    $patch.Location = $at
    $patch.Show()
    $patch.Size = New-Object Drawing.Size 40, 16
    $form.Activate()
    # Neither its place nor its size, and not the focus.
    $again = { [void]$api::SetWindowPos($patch.Handle, [IntPtr]::Zero, 0, 0, 0, 0, 0x13) }
    $timer.Add_Tick($again)
    $timer.Start()
})
$timer = New-Object Windows.Forms.Timer
$timer.Interval = 100
[Windows.Forms.Application]::Run($form)
'@

Add-Type -AssemblyName System.Drawing
$api = Add-Type -PassThru -Name Test -Namespace ClxTest -MemberDefinition @'
[DllImport("user32.dll")]
public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")]
public static extern void keybd_event(byte key, byte scan, uint how, UIntPtr extra);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr FindWindowW(string kind, string title);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern int GetWindowTextW(IntPtr window, System.Text.StringBuilder into, int most);
'@
# Else this counts in other pixels than clx if the display is scaled.
[void]$api::SetProcessDPIAware()

# As by hand: CapsLock, and M while it is down.
function Press-M([switch]$Shift) {
    $keys = (0x14, 0x3a, 0), (0x4d, 0x32, 0), (0x4d, 0x32, 2), (0x14, 0x3a, 2)
    if ($Shift) { $keys = @(, (0x10, 0x2a, 0)) + $keys + @(, (0x10, 0x2a, 2)) }
    foreach ($key in $keys) {
        $api::keybd_event($key[0], $key[1], $key[2], [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 60
    }
}

# The words that clx shows for a moment.
function Get-Note {
    # Not $null, of which PowerShell makes an empty title.
    $note = $api::FindWindowW('CapsLockXNote', [NullString]::Value)
    $text = New-Object Text.StringBuilder 200
    if ($api::GetWindowTextW($note, $text, 200)) { "$text" }
}

$window = $null
$clx = $null
$stream = $null
$agent = $null
try {
    Set-Switches $false $false
    $clx = Start-Quietly (Join-Path $folder 'clx.exe') '' $false
    $until = (Get-Date).AddSeconds(60)
    do {
        Start-Sleep -Milliseconds 300
        $hello = Invoke-Lines '? ping'
    } until ($script:status -eq 0 -or (Get-Date) -gt $until)
    Check 'clx answers' $script:status 0
    Write-Host "     $($hello.data)"

    $file = Join-Path $work 'window.ps1'
    [IO.File]::WriteAllText($file, $source)
    $how = "-NoProfile -STA -ExecutionPolicy Bypass -File `"$file`" `"$saved`""
    $window = Start-Quietly 'powershell.exe' $how $false

    # -- Off until the user turns it on
    $caps = (Invoke-Lines '? caps').data
    Write-Host "     $($caps | ConvertTo-Json -Compress)"
    foreach ($line in 'find', 'k a', 'm 10 10', 'click button "Save"', '? tree', '? ocr') {
        Check "off at first: $line" (Get-End (Invoke-Lines $line)) 'not_allowed'
    }
    Check 'and that is a failure' $script:status 1

    # -- Reading only
    Set-Switches $false $true
    Check-Lines 'reading is on at once' 'wait window "clx-do test" 30s'
    $button = (Invoke-Lines 'find button "Save"').elements
    Check 'finds one button' "$(@($button).Count) $($button.role) $($button.name)" '1 Button Save'
    foreach ($line in 'k a', 'm 10 10', 'click button "Save"', 'fill inputbox "Name" with "x"') {
        Check "still off: $line" (Get-End (Invoke-Lines $line)) 'not_allowed'
    }
    Check 'nothing was clicked' (Test-Path $saved) 'False'

    # -- Both
    Set-Switches $true $true
    $odd = -join [char[]](0x4f60, 0x597d, 0x20, 0xe9, 0x20, 0x25, 0x20, 0x7b)
    Check-Lines 'fills in the window' @"
fill inputbox "Name" with "$odd"
fill inputbox "Notes" with "one\ntwo"
type ", three" into inputbox "Notes"
assert checkbox "Remember me" off
click checkbox "Remember me"
wait checkbox "Remember me" on 3s
turn on checkbox "Remember me"
choose "Large" in popupbutton "Size"
assert button "Later" disabled
click button "Save"
wait text "Saved" 5s
"@
    if (Test-Path $saved) {
        $got = [IO.File]::ReadAllText($saved) | ConvertFrom-Json
        Check 'the text has arrived' $got.name $odd
        Check 'both lines too' ($got.notes -replace "`r`n", '|') 'one|two, three'
        Check 'and the choices' "$($got.remember) $($got.size)" 'True Large'
    }
    $answer = Invoke-Lines 'click button "Later"'
    Check 'does not click what is disabled' (Get-End $answer) 'disabled'
    $answer = Invoke-Lines 'choose "Huge" in popupbutton "Size"'
    Check 'nor chooses what is not there' (Get-End $answer) 'not_found'
    $answer = Invoke-Lines 'click button "Nowhere" 300ms'
    Check 'the time runs out' "$($answer.code) $($answer.cause) $($script:status)" 'timeout not_found 3'
    Check-Lines 'an open menu belongs to the window' @'
click button "More"
click menuitem "Details" 5s
wait text "Details" 5s
'@
    Check-Lines 'a question is a dialog' @'
k f8
wait dialog "Really?" 5s
assert text "All of it?" in dialog "Really?"
click button "Cancel" in dialog "Really?"
wait not dialog "Really?" 5s
wait text "Said Cancel" 5s
'@
    $long = (Invoke-Lines '? tree').data.items | Where-Object { $_.label -eq 'Long' }
    Check 'a long text says how long it is' "$($long.value.Length) $($long.length)" '10000 12500'
    Check-Lines 'keys go where the focus is' @'
click inputbox "Name"
k home
k s-end
k "typed"
wait inputbox "Name" value "typed" 3s
k backspace
k "D"
wait inputbox "Name" value "typeD" 3s
'@
    Check-Lines 'like a hand' @'
mode=human
fill inputbox "Name" with "by hand"
assert inputbox "Name" value "by hand"
'@
    Check 'the pointer goes to its point' (@(Invoke-Lines "m 300 200`n? pos")[-1]).data '300 200'
    $texts = Invoke-Lines '? ocr'
    Write-Host "     ? ocr: $(Get-End $texts) $($texts.why)"
    if ($texts.ok) {
        $words = ($texts.data.items | ForEach-Object { $_.text }) -join ' '
        Check 'reads a picture of the window' ($words -match 'Remember me') 'True'
    }

    # -- Pictures
    $picture = Join-Path $work 'a.png'
    $take = "capture to `"$picture`""
    Check 'no pictures yet' (Get-End (Invoke-Lines $take)) 'not_allowed'
    Check 'nor a file' (Test-Path $picture) 'False'
    Set-Switches $false $true $true $false
    $answer = Invoke-Lines $take
    Check 'a picture of the window' "$(Get-End $answer) $($answer.why) $($answer.window)" 'ok  clx-do test'
    if ($answer.ok) {
        $red = '255 0 0'
        $x, $y, $w, $h = $answer.frame
        $image = [Drawing.Bitmap]::FromFile($picture)
        Check 'as large as it is' "$($image.Width) $($image.Height)" "$w $h"
        $image.Dispose()
        # A picture of the screen by somebody else, for as long as the sign is there.
        $screen = New-Object Drawing.Bitmap 700, 600
        [Drawing.Graphics]::FromImage($screen).CopyFromScreen(0, 0, 0, 0, $screen.Size)
        $edge = $screen.GetPixel($x + 1, $y + [int]($h / 2))
        Check 'the user sees it' "$($edge.R) $($edge.G) $($edge.B)" '255 149 0'
        $patch = foreach ($row in $y..($y + $h - 1)) {
            foreach ($column in ($x + 150)..($x + 260)) {
                $at = $screen.GetPixel($column, $row)
                if ("$($at.R) $($at.G) $($at.B)" -eq $red) { , ($column, $row); break }
            }
        }
        $patch = @($patch)[4]
        Write-Host "     frame $x $y $w $h, something red lies on it at $patch"
        if (-not $patch) { throw 'the test cannot see its own red window' }
        Check 'without what lies on it' ((Get-Colour $picture $x $y $patch) -ne $red) 'True'
        $colours = @()
        foreach ($at in ($x + 12), ($x + 30), ($x + $w - 12)) {
            $colours += Get-Colour $picture $x $y ($at, ($y + $h - 8))
        }
        Check 'and with what is in it' ($colours -join ', ') '240 240 240, 240 240 240, 240 240 240'
        $part = Invoke-Lines "capture $x $y 60 40 to `"$picture`""
        Check 'a part of it' "$(Get-End $part) $($part.frame)" "ok $x $y 60 40"
        $button = Invoke-Lines "capture button `"Save`" to `"$picture`""
        Check 'one element' "$(Get-End $button) $($button.frame[3])" 'ok 28'
        $wide = "capture $($x - 9) $y 60 40 to `"$picture`""
        foreach ($line in $wide, "capture screen to `"$picture`"", "? ocr $($x - 9) $y 60 40", '? ocr screen') {
            Check "not beyond it: $($line -replace ' to .*')" (Get-End (Invoke-Lines $line)) 'not_allowed'
        }
        Set-Switches $false $true $true $true
        # The first one leaves its sign, which must not be in the second.
        $answers = Invoke-Lines "$take`ncapture screen to `"$picture`""
        Check 'the whole screen' (Get-End $answers) 'ok'
        $x, $y, $null = @($answers)[-1].frame
        Check 'with what lies there' (Get-Colour $picture $x $y $patch) $red
        $edge = ($answer.frame[0] + 1), ($answer.frame[1] + [int]($h / 2))
        Check 'but not the sign' ((Get-Colour $picture $x $y $edge) -ne '255 149 0') 'True'
    }
    Set-Switches $true $true

    # -- Line by line, and turned off meanwhile
    $stream = Start-Quietly (Join-Path $folder 'clx-do.exe') '--json -' $true
    function Ask([string]$line) {
        $stream.StandardInput.WriteLine($line)
        $stream.StandardInput.Flush()
        $answer = $stream.StandardOutput.ReadLineAsync()
        if (-not $answer.Wait(20000)) { throw "no answer to: $line" }
        ConvertFrom-Json $answer.Result
    }
    Check 'an answer for a line' (Ask 'click checkbox "Remember me"').ok 'True'
    Set-Switches $false $true
    Check 'off at once' (Ask 'click checkbox "Remember me"').code 'not_allowed'
    Check 'then nothing more' (Ask 'find button "Save"').code 'skipped'
    Check 'until' (Ask 'resume').ok 'True'
    Check 'reading goes on' (Ask 'find button "Save"').ok 'True'
    $stream.StandardInput.Close()
    Check 'the stream ends' $stream.WaitForExit(10000) 'True'

    # -- The user calls an agent
    function Start-Listening([string]$how) {
        Start-Quietly (Join-Path $folder 'clx-do.exe') "--listen $how `"Test agent`"" $true
    }
    # The next line, without the time.
    function Get-Call {
        $line = $agent.StandardOutput.ReadLineAsync()
        if (-not $line.Wait(20000)) { return 'nothing within 20 seconds' }
        $line.Result -replace '^\d{4}-\d\d-\d\d \d\d:\d\d:\d\d  '
    }
    $names = { (Invoke-Lines '? caps').data.agents }
    $shown = 'wait window "Connect an agent" 20s'
    Press-M
    Check-Lines 'without one, clx shows how to connect one' $shown
    # It has no names for `click`.
    $texts = Invoke-Lines "w 1s`n? ocr" | Select-Object -Last 1
    $copy = $texts.data.items | Where-Object { $_.text -eq 'Copy' } | Select-Object -First 1
    if ($copy) {
        Check-Lines 'and what to copy' "m $($copy.cx) $($copy.cy)`nclick"
        $copied = Wait-For { (Get-Clipboard) -match '--listen' }
        $wanted = (Join-Path $folder 'clx-do.exe') -replace '\\', '/'
        if ($wanted -match ' ') { $wanted = "`"$wanted`"" }
        Check 'with what to give to it' "$copied" "$wanted --listen --once `"your name`""
    } else {
        Write-Host "     no Copy here: $($texts.why) $($texts.data.items.text -join ' | ')"
    }
    Press-M
    Check-Lines 'the same keys close it' "$($shown -replace 'wait', 'wait not')`nwait button `"Save`" 5s"

    $agent = Start-Listening
    Check 'clx knows who listens' (Wait-For $names) 'Test agent'
    Press-M
    Check 'and the user sees who was called' (Wait-For { Get-Note }) 'Called Test agent'
    $app = @(Invoke-Lines 'find')[-1].app
    Check 'the agent hears it' (Get-Call) "CLX+M pressed, in front: `"$app`""
    Set-Switches $false $false
    Press-M
    Check 'without a look at the screen' (Get-Call) 'CLX+M pressed'
    $agent.Kill()
    Check 'it has left' (Wait-For { -not (& $names) }) 'True'
    $agent = Start-Listening '--once'
    Check 'another one' (Wait-For $names) 'Test agent'
    Press-M
    Check 'hears it too' (Get-Call) 'CLX+M pressed'
    Check 'and ends' "$($agent.WaitForExit(10000)) $($agent.ExitCode)" 'True 0'
    Set-Switches $true $true
    Press-M
    $wanted = 'Test agent was called already'
    Check 'it is at work now, and the user sees that' (Wait-For { (Get-Note) -eq $wanted }) 'True'
    Check-Lines 'and nothing else' 'assert window "clx-do test"'
    Press-M -Shift
    Check-Lines 'with Shift it always shows' $shown
    Check-Lines 'and closes as windows do' "click windowbutton `"Close`"`nwait button `"Save`" 5s"

    # -- The same page and the same lines as on macOS
    $window.Kill()
    $texts = Join-Path $PSScriptRoot '..\..\..\ipc\tests'
    Copy-Item (Join-Path $texts 'shop.html') $work
    $page = ([Uri](Join-Path $work 'shop.html')).AbsoluteUri
    Start-Process msedge -ArgumentList '--no-first-run', '--no-default-browser-check', $page
    Check-Lines 'a page in a browser' 'wait window "Tea shop*" timeout 60s'
    Check-Lines 'another program comes to the front' "open app `"notepad`"`nassert app `"Notepad`""
    $away = 'click windowbutton "Minimize"', 'wait not app "Notepad" 5s'
    Check-Lines 'also out of the taskbar' ($away + 'switch to app "Notepad"', 'assert app "Notepad"' -join "`n")
    $running = @(Get-Process notepad).Count
    Check-Lines 'and is not started again' ($away + 'open app "Notepad"', 'assert app "Notepad"' -join "`n")
    Check 'because it runs' @(Get-Process notepad).Count $running
    Check-Lines 'and its window closes' "click windowbutton `"Close`"`nwait not app `"Notepad`" timeout 5s"
    Check-Lines 'then the page again' "switch to window `"Tea shop*`"`nassert app `"Microsoft Edge`""
    Check-Lines 'the same lines as on macOS' ([IO.File]::ReadAllText((Join-Path $texts 'shop.clx')))
    Check-Lines 'its tab closes' "assert window `"Tea shop*`"`nk c-w"

    # -- Where keys would go into the password field
    if ($Lock) {
        Set-Switches $true $true
        rundll32.exe 'user32.dll,LockWorkStation'
        Start-Sleep 4
        $caps = (Invoke-Lines '? caps').data
        Write-Host "     $($caps | ConvertTo-Json -Compress)"
        Set-Switches $true $true $true $true
        foreach ($line in 'k a', 'm 10 10', 'find', '? ocr', '? capture', '? capture screen') {
            Check "not while the screen is locked: $line" (Get-End (Invoke-Lines $line)) 'locked'
        }
    }

    # -- Without clx
    (Start-Quietly (Join-Path $folder 'clx.exe') 'quit' $false).WaitForExit(10000) | Out-Null
    Check 'clx ends when it is asked to' $clx.WaitForExit(15000) 'True'
    Invoke-Lines '? ping' | Out-Null
    Check 'and clx-do says so' $script:status 2
} finally {
    foreach ($program in $stream, $agent, $window, $clx) {
        if ($program -and -not $program.HasExited) { $program.Kill() }
    }
    if ($null -ne $before) {
        [IO.File]::WriteAllText($settings, $before)
    } else {
        Remove-Item $settings -ErrorAction SilentlyContinue
    }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}

if ($script:failed) {
    Write-Host "$($script:failed.Count) of these are wrong: $($script:failed -join '; ')"
    exit 1
}
Write-Host 'all good'
