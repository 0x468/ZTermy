#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [uint32]$RapidResizes = 6
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'ui-automation.ps1')
. (Join-Path $PSScriptRoot 'terminal-input.ps1')
. (Join-Path $PSScriptRoot 'terminal-find.ps1')
. (Join-Path $PSScriptRoot 'split-input.ps1')
. (Join-Path $PSScriptRoot 'ime-input.ps1')

function Start-Reading([string]$Variable, [string]$Prompt) {
    Send-Line ('set /p "' + $Variable + '=' + $Prompt + '"')
    $null = Wait-Text ('(?m)^' + [regex]::Escape($Prompt) + '$')
}

function Get-NihaoPanel {
    $panel = Get-CandidatePanel
    if ($panel -and $panel.FindFirst($tree::Descendants, (Named '你好'))) { $panel }
}

function Start-Pinyin([switch]$EditSpelling) {
    if ($EditSpelling) {
        [TerminalWindowInput]::PressKeys($handle, [int[]][char[]]'NIX')
        $null = Wait-For { Get-CandidatePanel } 'candidates before correcting the spelling'
        [TerminalWindowInput]::PressKeys($handle, [int[]](@(8) + [int[]][char[]]'HAO'))
    } else {
        [TerminalWindowInput]::PressKeys($handle, [int[]][char[]]'NIHAO')
    }
    Wait-For { Get-NihaoPanel } 'Microsoft Pinyin candidates for nihao'
}

function Select-Candidate($Panel, [int]$Index = 0) {
    # TextInputHost reuses the panel. A cancelled spelling can briefly show
    # its old list, then the candidates for "niha", before "nihao" settles.
    $item = [System.Windows.Automation.PropertyCondition]::new(
        $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
    $last = [ref]$null
    $choice = Wait-For {
        $names = @($Panel.FindAll($tree::Descendants, $item) | ForEach-Object { $_.Current.Name })
        $current = if ($names -ccontains '你好') { $names[$Index] }
        if ($current -ceq $last.Value) { $current }
        $last.Value = $current
    } 'stable nihao candidate before selection'
    $key = if ($Index -eq 0) { 0x20 } else { 0x31 + $Index }
    [TerminalWindowInput]::PressKeys($handle, $key)
    $null = Wait-For { -not (Get-CandidatePanel) } 'committed candidate closes'
    $choice
}

function Commit-Candidate($Panel, [int]$Index, [string]$Variable) {
    $choice = Select-Candidate $Panel $Index
    [TerminalWindowInput]::PressKeys($handle, 13)
    $null = Wait-Text '(?m)^ZT>\s*$'
    # Display the variable directly. Its value is never interpreted as a command.
    Send-Line ('set ' + $Variable)
    $null = Wait-Text ('(?m)^' + $Variable + '=' + [regex]::Escape($choice) + '$')
}

function Restart-Pinyin {
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { -not (Get-CandidatePanel) } 'cancel after resizing'
    Start-Pinyin
}

function Test-HostPickerPinyin {
    [TerminalWindowInput]::Chord($handle, @(17,16,72))
    $field = Wait-For {
        $edit = Find-Control '搜索已保存主机' ([System.Windows.Automation.ControlType]::Edit)
        if ($edit -and $edit.Current.HasKeyboardFocus) { $edit }
    } 'focused host picker'
    $query = $field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $null = Start-Pinyin
    $null = Wait-For { Find-Button 'SFTP · ime@nihao.example.invalid' } 'matching host during composition'
    # Microsoft Pinyin commits the spelling on Enter. SSH must not take that key.
    [TerminalWindowInput]::PressKeys($handle,13)
    $null = Wait-For {
        !(Get-CandidatePanel) -and $field.Current.HasKeyboardFocus -and $query.Current.Value -ceq 'nihao'
    } 'Enter committed the spelling and kept the host picker open'
    $null = Start-Pinyin
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For {
        !(Get-CandidatePanel) -and $field.Current.HasKeyboardFocus -and $query.Current.Value -ceq 'nihao'
    } 'Escape cancelled only the second composition'
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { !$query.Current.Value -and $field.Current.HasKeyboardFocus } 'Escape cleared the host query'
    [TerminalWindowInput]::PressKeys($handle,27)
    Focus-Terminal
    Write-Output 'PASS Pinyin Enter kept the matching SSH host closed, Escape cancelled composition, cleared search and restored the terminal'
}

function Test-CompositionResize([int]$Trial) {
    $variable = "ZTERMY_IME_B$Trial"
    $prompt = "IME-B$Trial>"
    Send-Line ('for /L %i in (1,1,80) do @echo IME-HISTORY-' + $Trial + '-%i')
    $null = Wait-Text "(?m)^IME-HISTORY-$Trial-80\s*$"
    Start-Reading $variable $prompt
    $liveTop = (Start-Pinyin).Current.BoundingRectangle.Top
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { -not (Get-CandidatePanel) } 'cancelled live-row reference closes'
    $area = $document.Current.BoundingRectangle
    [ImeKeyboard]::ScrollUp($handle, [int]($area.X + $area.Width / 2), [int]($area.Y + $area.Height / 2))
    $null = Wait-For {
        $screen = Read-Terminal
        $screen.Contains("IME-HISTORY-$Trial-") -and !$screen.Contains($prompt)
    } 'history with the input line offscreen'

    if ($Trial -eq 0) {
        $first = (Start-Pinyin).Current.BoundingRectangle.Top
        if ([math]::Abs($first - $liveTop) -gt 2) {
            throw "First candidate opened at y=$first, live input row was y=$liveTop"
        }
        $null = Wait-Text "(?m)^$prompt$" 3
    } else {
        # Waiting for the candidate list here would miss the last preedit updates.
        $delay = 10 + ($Trial % 12) * 2
        [TerminalWindowInput]::PressKeys($handle, [int[]][char[]]'NIHAO')
        Start-Sleep -Milliseconds $delay
    }
    [TerminalWindowInput]::Resize($handle, [int]($frame.Width - 100), [int]($frame.Height - 135))
    $null = Wait-For { $document.Current.BoundingRectangle.Height -lt $area.Height } 'smaller terminal'
    $null = Wait-Text "(?m)^$prompt$" 3
    $positions = [Collections.Generic.HashSet[int]]::new()
    try {
        $panel, $moved = Wait-For {
            $current = Get-NihaoPanel
            if ($current) {
                $top = $current.Current.BoundingRectangle.Top
                $null = $positions.Add([int]$top)
                if (($liveTop - $top) -gt 70) { $current, $top }
            }
        } 'candidate following the live input line after resize'
    } catch {
        $failure = "$($_.Exception.Message). Trial $Trial, before y=$liveTop, after y=[$($positions -join ', ')]."
        if ($positions.Count -eq 0) { throw $failure }
        $fresh = (Restart-Pinyin).Current.BoundingRectangle.Top
        throw "$failure Fresh candidate y=$fresh."
    }
    if ($Trial -gt 0) {
        # ConPTY may reflow the prompt by a row. Compare on that same prompt.
        $panel = Restart-Pinyin
        $reference = $panel.Current.BoundingRectangle.Top
        if ([math]::Abs($moved - $reference) -gt 2) {
            throw "Trial $Trial, delay $delay ms, candidate y=$moved, fresh candidate y=$reference"
        }
    }
    Commit-Candidate $panel 0 $variable
    Write-Output "PASS Pinyin resize $Trial from scrollback, candidate y=$liveTop to y=$moved"
}

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Executable).ProviderPath)
$start.UseShellExecute = $false
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$stageName = 'ztermy-ime-' + [guid]::NewGuid().ToString('N')
$stage = [IO.Directory]::CreateDirectory((Join-Path $tempRoot $stageName)).FullName
$start.EnvironmentVariables['ZTERMY_DATA_DIR'] = $stage
$start.EnvironmentVariables['ZTERMY_TEST_ISOLATED_SHELLS'] = '1'
$start.EnvironmentVariables['PROMPT'] = 'ZT$G'
$process = $null
$previous = $null
try {
    $entry = @{
        endpoint = @{ host = 'nihao.example.invalid'; port = 22; user = 'ime' }
        group = "ni'hao"
        auth = @{ method = 'password' }
    }
    $catalog = @{ version = 1; connections = @($entry) } | ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText((Join-Path $stage 'connections.json'), $catalog)
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-ForSshWindow
    $handle = [IntPtr]$window.Current.NativeWindowHandle
    Select-Shell '命令提示符'
    $null = Wait-Text '(?m)^ZT>\s*$'
    $document = $window.FindFirst($tree::Descendants, (Named '终端'))
    $previous = [TerminalWindowInput]::Layout($handle)
    $chinese = [ImeKeyboard]::ChineseLayout()
    if ($previous -ne $chinese) {
        [ImeKeyboard]::RequestLayout($handle, $chinese)
        $null = Wait-For { [TerminalWindowInput]::Layout($handle) -eq $chinese } 'Chinese layout on the test window'
    }

    $promptA = 'IME-A========================>'
    Start-Reading ZTERMY_IME_A $promptA
    $panel = Start-Pinyin
    $left = $panel.Current.BoundingRectangle.Left
    $area = $document.Current.BoundingRectangle
    foreach ($i in 1..3) {
        [TerminalWindowInput]::ControlWheel($handle, [int]($area.Left + 24), [int]($area.Bottom - 24), 120)
    }
    $null = Wait-Text ('(?m)^' + $promptA + '$')
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { -not (Get-CandidatePanel) } 'cancelled candidate closes'
    $null = Wait-Text ('(?m)^' + $promptA + '$')
    $panel = Start-Pinyin -EditSpelling
    $zoomed = $panel.Current.BoundingRectangle.Left
    if ($zoomed -le $left + 15) { throw "After composition ended the next candidate stayed at x=$zoomed (original x=$left)" }
    Commit-Candidate $panel 1 ZTERMY_IME_A
    [TerminalWindowInput]::Chord($handle, [int[]](17,48))
    Write-Output "PASS Ctrl+wheel during real Pinyin: next composition at x=$zoomed (original $left), Escape, corrected spelling and exact committed value"

    $frame = $window.Current.BoundingRectangle
    $height = $document.Current.BoundingRectangle.Height
    Test-CompositionResize 0
    for ($trial = 1; $trial -le $RapidResizes; $trial++) {
        [TerminalWindowInput]::Resize($handle, [int]$frame.Width, [int]$frame.Height)
        $null = Wait-For { $document.Current.BoundingRectangle.Height -eq $height } 'original terminal height'
        Test-CompositionResize $trial
    }

    Send-Line 'powershell.exe -NoProfile -NonInteractive -Command "[Console]::WriteLine(''GRID-{0}'',[Console]::WindowWidth)"'
    $width = [int](Wait-Text '(?m)^GRID-(\d+)\s*$').Groups[1].Value
    $edge = 'EDGE' + ('=' * ($width - 7)) + '>'
    Start-Reading ZTERMY_IME_EDGE $edge
    $panel = Start-Pinyin
    $null = Wait-Text ('(?m)^' + [regex]::Escape($edge) + '$')
    Commit-Candidate $panel 0 ZTERMY_IME_EDGE
    Write-Output "PASS Space commits the exact candidate two cells from the right edge ($width columns)"

    [TerminalWindowInput]::Chord($handle, [int[]](17,16,82))
    $nameField = Wait-For { Find-Control '标签页名称' ([System.Windows.Automation.ControlType]::Edit) } 'inline tab name'
    $null = Start-Pinyin
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { -not (Get-CandidatePanel) -and $nameField.Current.HasKeyboardFocus } 'Escape cancels composition while keeping the tab editor'
    [TerminalWindowInput]::Chord($handle,[int[]](17,65))
    $candidate = Select-Candidate (Start-Pinyin)
    $null = Wait-For { $nameField.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value -ceq $candidate } 'candidate committed inside the tab'
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab $candidate
    Focus-Terminal
    Write-Output 'PASS real Pinyin candidate cancellation and commit inside the tab name, then keyboard focus back in cmd.exe'

    [TerminalWindowInput]::Chord($handle, @(17,16,114))
    $search = (Wait-FindField).GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $null = Start-Pinyin
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { -not (Get-CandidatePanel) } 'cancelled search composition'
    $null = Wait-FindField
    $candidate = Select-Candidate (Start-Pinyin)
    $null = Wait-For { $search.Current.Value -ceq $candidate } 'candidate committed in search'
    [TerminalWindowInput]::PressKeys($handle,27)
    Focus-Terminal
    Write-Output 'PASS Escape dismisses Pinyin before search and restores the terminal after commit'

    [TerminalWindowInput]::Chord($handle, @(17,188))
    $settings = Wait-For {
        $inputField = Find-Control '搜索设置' ([System.Windows.Automation.ControlType]::Edit)
        if ($inputField -and $inputField.Current.HasKeyboardFocus) { $inputField }
    } 'settings search focus'
    $null = Start-Pinyin
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { !(Get-CandidatePanel) -and $settings.Current.HasKeyboardFocus } 'cancelled settings composition'
    $value = $settings.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $candidate = Select-Candidate (Start-Pinyin)
    $null = Wait-For { $value.Current.Value -ceq $candidate } 'settings query committed'
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { !$value.Current.Value -and $settings.Current.HasKeyboardFocus } 'Escape cleared the settings query'
    [TerminalWindowInput]::PressKeys($handle,27)
    Focus-Terminal
    Write-Output 'PASS Escape cancels Pinyin, clears the committed settings query and restores the terminal in order'

    [TerminalWindowInput]::Chord($handle, @(17,16,80))
    $switcher = (Wait-TabSwitcher).GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $null = Start-Pinyin
    [TerminalWindowInput]::PressKeys($handle,27)
    $null = Wait-For { -not (Get-CandidatePanel) } 'cancelled composition in tab search'
    $null = Wait-TabSwitcher
    $candidate = Select-Candidate (Start-Pinyin)
    $null = Wait-For { $switcher.Current.Value -ceq $candidate } 'candidate committed in tab search'
    [TerminalWindowInput]::PressKeys($handle,13)
    Wait-Tab $candidate
    Focus-Terminal
    Write-Output 'PASS tab search leaves composing Escape to Pinyin and confirms the committed tab name'

    Test-HostPickerPinyin

    Invoke-LayoutItem '在右侧新建终端'
    $left, $right = Wait-For { Get-SplitPanes } 'two terminals'
    $null = Wait-For { $right.Current.HasKeyboardFocus } 'new terminal focused'
    Invoke-Button '查找终端内容'
    $search = (Wait-FindField).GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $panel = Start-Pinyin
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    [TerminalWindowInput]::Chord($handle, @(17,16,13))
    $candidate = Select-Candidate $panel
    $null = Wait-For { $search.Current.Value -ceq $candidate -and (Get-SplitPanes) } 'composed query still in the right pane'
    [TerminalWindowInput]::Chord($handle, @(17,18,37))
    $null = Wait-For { $left.Current.HasKeyboardFocus } 'navigation after Pinyin commit'
    Write-Output 'PASS pane navigation and zoom leave Pinyin in the query until commit'
} finally {
    try {
        if ($previous -and -not $process.HasExited -and [TerminalWindowInput]::Layout($handle) -ne $previous) {
            [ImeKeyboard]::RequestLayout($handle, $previous)
            $null = Wait-For { [TerminalWindowInput]::Layout($handle) -eq $previous } 'previous test-window input profile restored'
        }
    } finally {
        if ($process) {
            if (-not $process.HasExited -and (-not $process.CloseMainWindow() -or -not $process.WaitForExit(5000))) {
                $process.Kill()
                $process.WaitForExit()
            }
            $process.Dispose()
        }
        $owned = Get-Item -LiteralPath $stage
        if ($owned.Parent.FullName -eq $tempRoot -and $owned.Name -eq $stageName) {
            Remove-Item -LiteralPath $owned.FullName -Recurse -Force
        }
    }
}
