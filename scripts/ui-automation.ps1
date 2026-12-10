Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$tree = [System.Windows.Automation.TreeScope]
$element = [System.Windows.Automation.AutomationElement]

function Named([string]$Name) {
    [System.Windows.Automation.PropertyCondition]::new($element::NameProperty, $Name)
}

function Wait-For([scriptblock]$Read, [string]$Description) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($process.HasExited) { throw "Application exited before $Description (code $($process.ExitCode))" }
        $result = & $Read
        if ($result) { return $result }
        Start-Sleep -Milliseconds 40
    } while ($timer.Elapsed.TotalSeconds -lt 12)
    $process.Refresh()
    throw "Timed out waiting for $Description (window '$($process.MainWindowTitle)', handle $($process.MainWindowHandle), responding $($process.Responding))"
}

function Button-Condition([string]$Name) {
    $role = [System.Windows.Automation.PropertyCondition]::new(
        $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    [System.Windows.Automation.AndCondition]::new((Named $Name), $role)
}

function Wait-ForSshWindow {
    $owner = [System.Windows.Automation.PropertyCondition]::new($element::ProcessIdProperty, [int]$process.Id)
    $match = [System.Windows.Automation.AndCondition]::new($owner, (Named 'ztermy'))
    $ready = Button-Condition '连接'
    Wait-For {
        $candidate = $element::RootElement.FindFirst($tree::Children, $match)
        if ($candidate -and $candidate.FindFirst($tree::Descendants, $ready)) { $candidate }
    } 'an application window with its SSH form'
}

function Find-Button([string]$Name) {
    $window.FindFirst($tree::Descendants, (Button-Condition $Name))
}

function Invoke-Button([string]$Name) {
    $button = Wait-For {
        $candidate = Find-Button $Name
        if ($candidate -and $candidate.Current.IsEnabled -and -not $candidate.Current.IsOffscreen) { $candidate }
    } "$Name (visible and enabled)"
    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}
