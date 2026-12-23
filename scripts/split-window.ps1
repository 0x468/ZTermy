#Requires -Version 5.1
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Executable, [switch]$Measure)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')

function Measure-SplitInput {
    . (Join-Path $PSScriptRoot 'terminal-load.ps1')
    # Measure-Echo reads the first document. Keep its sibling visible and busy.
    $panes = $window.FindAll($tree::Descendants, $documents)
    $writer = $panes[1]
    $writer.SetFocus()
    $null = Wait-For { $writer.Current.HasKeyboardFocus } 'writer focused'
    Send-Line '$block=("01234567"*8+[Environment]::NewLine)*7; $i=0; while(1){$i++; [Console]::Write(($block+"LOG-$i-Z"+[Environment]::NewLine)*8)}'
    $readBatch = {
        $text = $writer.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
        if ($text -match '(?m)^LOG-(\d+)-Z\r?$') { [int]$Matches[1] }
    }
    $null = Wait-For $readBatch 'continuous output in the second pane'
    $panes[0].SetFocus()
    Focus-Terminal
    $usage = Measure-IdleProcess $process
    $before = & $readBatch
    $duration = [Diagnostics.Stopwatch]::StartNew()
    $results = @(Measure-Echo 'split_writing' 'PANE')
    $after = & $readBatch
    if (!$before -or $after -le $before) { throw 'Output stalled in the visible pane' }
    $usage['lines_per_second'] = [math]::Round(64 * ($after - $before) / $duration.Elapsed.TotalSeconds)
    $usage | ConvertTo-Json -Compress
    foreach ($result in $results) { $result | ConvertTo-Json -Compress }
    if ($results | Where-Object { $_.p95_ms -gt 50 }) { throw 'Input P95 exceeded 50 ms' }
}

function Wait-SplitFocus([int]$Side, [string]$Title) {
    $null = Wait-For {
        $panes = Get-SplitPanes
        $panes -and $panes[$Side].Current.HasKeyboardFocus -and $window.Current.Name -ceq "$Title — ztermy"
    } "keyboard focus and window title for $Title"
}

function Start-ShellDraft([string]$Mark) {
    $null = Wait-Text '>\s*$'
    Send-Line ('$task="' + $Mark + '"; "READY-$task-$PID"')
    $id = (Wait-Text "(?m)^READY-$Mark-(\d+)\s*$").Groups[1].Value
    [TerminalWindowInput]::Text($handle, ('"DRAFT-' + $Mark + '-'))
    $null = Wait-Text "DRAFT-$Mark-\s*$"
    $shell = [Diagnostics.Process]::GetProcessById([int]$id)
    $null = $shell.Handle
    $shell
}

function Complete-ShellDraft([int]$Side, [string]$Mark, [int]$ExpectedPid) {
    Send-Line '$task-$PID"'
    $null = Wait-For {
        $pane = (Get-SplitPanes)[$Side]
        $text = $pane.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty)
        $text -match "(?m)^DRAFT-$Mark-$Mark-$ExpectedPid\s*$"
    } "original draft, variable and process in pane $Mark"
}

function Test-KeyboardSplits([int]$ExpectedPid) {
    $value = [System.Windows.Automation.ValuePattern]::ValueProperty
    [TerminalWindowInput]::Text($handle, '"KEY-')
    $null = Wait-Text 'KEY-\s*$'
    [TerminalWindowInput]::Chord($handle, @(18,16,187))
    Wait-SplitFocus 1 'PowerShell · 2'
    $right = (Get-SplitPanes)[1]
    $null = Wait-For { $right.GetCurrentPropertyValue($value) -match '>\s*$' } 'right shell prompt'
    [TerminalWindowInput]::Chord($handle, @(18,16,189))
    $left, $top, $bottom = Wait-For {
        $panes = $window.FindAll($tree::Descendants, $documents)
        if ($panes.Count -eq 3) {
            $panes | Sort-Object { $_.Current.BoundingRectangle.Left }, { $_.Current.BoundingRectangle.Top }
        }
    } 'three terminals after the two split shortcuts'
    $a = $left.Current.BoundingRectangle
    $b = $top.Current.BoundingRectangle
    $c = $bottom.Current.BoundingRectangle
    if ($a.Right -ge $b.Left -or $b.Left -ne $c.Left -or $b.Bottom -ge $c.Top) {
        throw "Expected a left terminal and two stacked on its right ($a, $b, $c)"
    }
    $null = Wait-For {
        $bottom.Current.HasKeyboardFocus -and $bottom.GetCurrentPropertyValue($value) -match '>\s*$'
    } 'focused lower-right shell prompt'
    [TerminalWindowInput]::Chord($handle, @(17,18,38))
    $null = Wait-For { $top.Current.HasKeyboardFocus } 'Up selects the upper-right terminal'
    [TerminalWindowInput]::Chord($handle, @(17,18,40))
    $null = Wait-For { $bottom.Current.HasKeyboardFocus } 'Down returns to the lower-right terminal'
    # Queue real keystrokes after Down so a stale focus reading cannot hide wraparound.
    [TerminalWindowInput]::Chord($handle, @(17,18,40))
    [TerminalWindowInput]::PressKeys($handle, @(52,50,13))
    $null = Wait-For {
        $bottom.Current.HasKeyboardFocus -and $bottom.GetCurrentPropertyValue($value) -match '(?m)^42\s*$'
    } 'Down at the edge keeps input in the lower-right shell'

    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $null = Wait-TabSwitcher
    [TerminalWindowInput]::PressKeys($handle, 50)
    $row = [System.Windows.Automation.ControlType]::ListItem
    $null = Wait-For {
        (Find-Control 'PowerShell · 2' $row) -and !(Find-Control 'PowerShell · 3' $row)
    } 'only the upper-right shell matches 2'
    # Clear the filter, step from the lower-right pane and type without waiting for a redraw.
    [TerminalWindowInput]::PressKeys($handle, @(8,38,13,56,56,13))
    $null = Wait-For {
        $top.Current.HasKeyboardFocus -and $top.GetCurrentPropertyValue($value) -match '(?m)^88\s*$'
    } 'clearing tab search navigates from the active pane and sends input to its neighbor'
    [TerminalWindowInput]::Chord($handle, @(17,18,40))
    $null = Wait-For { $bottom.Current.HasKeyboardFocus } 'back to the lower-right shell'

    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    Wait-SplitFocus 1 'PowerShell · 2'
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    Wait-SplitFocus 0 'PowerShell'
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    Wait-SplitFocus 1 'PowerShell · 2'
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    Wait-Tab 'PowerShell'
    # With the final sibling gone, zoom must still leave the draft untouched.
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    [TerminalWindowInput]::TypeAndConfirm($handle, '$task-$PID"')
    $null = Wait-Text "(?m)^KEY-A-$ExpectedPid\s*$"
    Write-Output 'PASS keyboard splits, four directions, edge input and original shell draft'
}

function Invoke-SplitDoubleClick([int]$X, [int]$Y) {
    [TerminalWindowInput]::MovePointer($handle, $X, $Y)
    foreach ($click in 1..2) {
        [TerminalWindowInput]::LeftButton($true)
        [TerminalWindowInput]::LeftButton($false)
    }
}

function Test-SplitZoom {
    $a, $b = Get-SplitPanes
    $left = $a.Current.BoundingRectangle
    $right = $b.Current.BoundingRectangle
    $full = [System.Windows.Rect]::Union($left, $right)
    function Wait-ZoomedPane([string]$Title = 'PowerShell') {
        $null = Wait-For {
            $panes = $window.FindAll($tree::Descendants, $documents)
            $panes.Count -eq 1 -and $panes[0].Current.HasKeyboardFocus -and
                $panes[0].Current.BoundingRectangle -eq $full -and
                $window.Current.Name -ceq "$Title — ztermy" -and (Find-Button "还原窗格 $Title")
        } "only $Title fills the split area and has keyboard focus"
    }
    $restored = {
        $a, $b = Get-SplitPanes
        $b -and $b.Current.HasKeyboardFocus -and $a.Current.BoundingRectangle -eq $left -and
            $b.Current.BoundingRectangle -eq $right
    }

    Click-VisibleButton '放大窗格 PowerShell'
    Wait-ZoomedPane
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    Wait-ZoomedPane 'PowerShell · 2'
    Click-VisibleButton '关闭标签页'
    $null = Wait-For { Find-Button '全部关闭' } 'closing the entire split tab'
    [TerminalWindowInput]::PressKeys($handle, 27)
    Wait-ZoomedPane 'PowerShell · 2'
    [TerminalWindowInput]::Chord($handle, @(18,115))
    Wait-WindowClosePrompt 2
    # During rapid reopen the previous dialog can still expose a second Cancel button.
    $null = Wait-For { $element::FocusedElement.Current.Name -eq '取消' } 'cancel is the safe default'
    [TerminalWindowInput]::PressKeys($handle, 13)
    Wait-ZoomedPane 'PowerShell · 2'
    $null = Wait-Text 'DRAFT-B-\s*$'
    [TerminalWindowInput]::Chord($handle, @(17,18,39))
    Wait-ZoomedPane
    Click-VisibleButton '还原窗格 PowerShell'
    $null = Wait-For $restored 'restore button retained the unequal split and right focus'

    $button = (Find-Button '放大窗格 PowerShell').Current.BoundingRectangle
    $y = $button.Top + $button.Height / 2
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    Wait-ZoomedPane
    Invoke-SplitDoubleClick ($full.Left + $full.Width / 2) $y
    $null = Wait-For $restored 'double-click on the title restored both pane rectangles'
    Invoke-SplitDoubleClick ($right.Left + $right.Width / 2) $y
    Wait-ZoomedPane
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    $null = Wait-For $restored 'Ctrl+Shift+Enter restored both pane rectangles'
    Write-Output 'PASS pane zoom by button, title and keyboard, directional switching and exact restoration'
}

function Test-SplitResize {
    if (Get-GridHints) { throw 'Dropping a tab should not show grid dimensions' }
    $left, $right = Get-SplitPanes
    $l = $left.Current.BoundingRectangle
    $r = $right.Current.BoundingRectangle
    if ($l.Right -gt $r.Left -or [Math]::Abs($l.Width - $r.Width) -gt 2) {
        throw "Expected equal, non-overlapping panes ($l and $r)"
    }
    $x = [int](($l.Right + $r.Left) / 2)
    $y = [int]($l.Top + $l.Height / 2)
    $delta = [int]($l.Width / 5)
    Move-SplitItem $x $y ($x + $delta) $y -QuickRelease
    $grip = Wait-For {
        $a, $b = Get-SplitPanes
        $first = $a.Current.BoundingRectangle
        $second = $b.Current.BoundingRectangle
        $position = [int](($first.Right + $second.Left) / 2)
        if ([Math]::Abs($position - ($x + $delta)) -le 1) { $position }
    } 'divider at the release position'
    $null = Wait-For {
        $a, $b = Get-GridHints | Sort-Object Left
        $a -and $b -and $a.Left -lt $grip -and $b.Left -gt $grip -and
            $a.Columns -gt $b.Columns -and $a.Rows -eq $b.Rows
    } 'separate terminal dimensions in both resized panes' 2
    $null = Wait-For { !(Get-GridHints) } 'both grid hints dismissed without input' 2
    Test-SplitZoom
    Invoke-SplitDoubleClick $grip $y
    $null = Wait-For {
        $a, $b = Get-SplitPanes
        $a.Current.BoundingRectangle.Width -eq $l.Width -and $b.Current.BoundingRectangle.Width -eq $r.Width
    } 'double click restored both default pane widths'
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$stage = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N'))
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$process = [Diagnostics.Process]::Start($start)
try {
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    [TerminalWindowInput]::Resize($handle, 1100, 650)
    Select-Shell 'PowerShell'
    $firstShell = Start-ShellDraft 'A'
    [TerminalWindowInput]::Chord($handle, @(17,16,68))
    Wait-Tab 'PowerShell · 2'
    $secondShell = Start-ShellDraft 'B'

    $source = (Find-Tab 'PowerShell').Current.BoundingRectangle
    $target = $window.FindFirst($tree::Descendants, $documents).Current.BoundingRectangle
    $drop = @{
        X = $source.Left + $source.Width / 2
        Y = $source.Top + $source.Height / 2
        ToX = $target.Left + $target.Width * 0.85
        ToY = $target.Top + $target.Height / 2
    }
    Move-SplitItem @drop -Cancel
    Wait-Tab 'PowerShell · 2'
    Focus-Terminal
    $null = Wait-Text 'DRAFT-B-\s*$'
    Move-SplitItem @drop
    Wait-SplitFocus 1 'PowerShell'
    Test-SplitFind
    # Cancelling a pane drag must leave the other shell ready to finish its draft.
    $a, $b = Get-SplitPanes
    $from = $a.Current.BoundingRectangle
    $to = $b.Current.BoundingRectangle
    $button = (Find-Button '放大窗格 PowerShell · 2').Current.BoundingRectangle
    Move-SplitItem ($from.Left + $from.Width / 2) ($button.Top + $button.Height / 2) ($to.Left + $to.Width / 2) ($to.Top + $to.Height * 0.8) -Cancel
    Wait-SplitFocus 1 'PowerShell'
    Complete-ShellDraft 1 'A' $firstShell.Id
    Test-SplitResize

    $left = (Get-SplitPanes)[0].Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, $left.Left + $left.Width / 2, $left.Top + $left.Height / 2)
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
    Wait-SplitFocus 0 'PowerShell · 2'
    Complete-ShellDraft 0 'B' $secondShell.Id
    [TerminalWindowInput]::Chord($handle, @(17,16,87))
    Wait-Tab 'PowerShell'
    if (!$secondShell.WaitForExit(5000)) { throw 'Closing the left pane left its shell running' }
    $null = Wait-For {
        $panes = $window.FindAll($tree::Descendants, $documents)
        $panes.Count -eq 1 -and $panes[0].Current.BoundingRectangle.Width -eq $target.Width
    } 'surviving shell fills the workspace'
    Focus-Terminal
    Send-Line '"SURVIVED-$task-$PID"'
    $null = Wait-Text "(?m)^SURVIVED-A-$($firstShell.Id)\s*$"

    Invoke-LayoutItem '在下方新建终端'
    Wait-SplitFocus 1 'PowerShell · 2'
    $top, $bottom = Get-SplitPanes
    if ($top.Current.BoundingRectangle.Bottom -ge $bottom.Current.BoundingRectangle.Top) {
        throw 'New shell was not placed below the existing shell'
    }
    if ($Measure) {
        Measure-SplitInput
        if (!$process.CloseMainWindow()) { throw 'The busy window rejected the close request' }
        Wait-WindowClosePrompt 2
        Invoke-Button '全部关闭'
        if (!$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
            throw 'Application did not close normally under load'
        }
        return
    }
    # Wait for the new shell to settle. Only resize vertically, without moving the
    # pointer or typing into either shell to trigger an unrelated workspace redraw.
    $null = Wait-For {
        $bottom.GetCurrentPropertyValue([System.Windows.Automation.ValuePattern]::ValueProperty) -match '>\s*$'
    } 'lower shell prompt'
    $frame = $window.Current.BoundingRectangle
    $middle = $top.Current.BoundingRectangle.Bottom
    $edge = $bottom.Current.BoundingRectangle.Bottom
    foreach ($change in -100, 0) {
        [TerminalWindowInput]::Resize($handle, $frame.Width, ($frame.Height + $change))
        $null = Wait-For {
            $a, $b = Get-SplitPanes
            [Math]::Abs($a.Current.BoundingRectangle.Bottom - $middle - $change / 2) -le 2 -and
                [Math]::Abs($b.Current.BoundingRectangle.Bottom - $edge - $change) -le 2
        } "split divider and lower pane following the height change ($change px)"
    }
    Write-Output 'PASS stacked panes followed height-only shrink and restore without input'
    [TerminalWindowInput]::Chord($handle, @(17,18,16,84))
    $null = Wait-For {
        (Find-Tab 'PowerShell') -and $window.FindAll($tree::Descendants, $documents).Count -eq 1
    } 'separated the lower pane into a second shell tab'
    Wait-Tab 'PowerShell · 2'
    Invoke-Button '关闭标签页'
    Wait-Tab 'PowerShell'
    Test-KeyboardSplits $firstShell.Id

    $tab = (Find-Tab 'PowerShell').Current.BoundingRectangle
    $x = [int]($tab.Left + $tab.Width / 2)
    $y = [int]($tab.Top + $tab.Height / 2)
    [TerminalWindowInput]::MovePointer($handle, $x, $y)
    [TerminalWindowInput]::Pointer($handle, 0x020A, $x, $y, (120 -shl 16))
    Send-Line '"WHEEL-$PID"'
    $null = Wait-Text "(?m)^WHEEL-$($firstShell.Id)\s*$"
    $process.Refresh()
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(5000) -or $process.ExitCode -ne 0) {
        throw 'Application did not close normally'
    }
    if (!$firstShell.WaitForExit(5000)) { throw 'Window close left the surviving shell running' }
    Write-Output 'PASS cancel, split two running shells, focus, drafts, resize, reset, close one pane and wheel without switching shells'
} finally {
    if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
    if ($firstShell) { $firstShell.Dispose() }
    if ($secondShell) { $secondShell.Dispose() }
    Remove-TestWindowState $stage -RemoveDirectory
}
