#Requires -Version 5.1
$documents = [System.Windows.Automation.PropertyCondition]::new(
    $element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Document)

function Invoke-LayoutItem([string]$Name) {
    Invoke-Button '自定义布局'
    $item = Wait-For { Find-Control $Name ([System.Windows.Automation.ControlType]::MenuItem) } "layout menu item $Name"
    $rect = $item.Current.BoundingRectangle
    [TerminalWindowInput]::MovePointer($handle, ($rect.Left + $rect.Width / 2), ($rect.Top + $rect.Height / 2))
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
}

function Invoke-ButtonDoubleClick([string]$Name) {
    Click-VisibleButton $Name
    [TerminalWindowInput]::LeftButton($true)
    [TerminalWindowInput]::LeftButton($false)
}

function Invoke-FileSort([string]$Side, [string]$Column) {
    $header = '{0}按{1}排序' -f $Side, $Column
    if (Find-Button $header) {
        Invoke-Button $header
        return
    }
    Click-VisibleButton ('{0}排序方式' -f $Side)
    $item = Wait-For { Find-Control $Column ([System.Windows.Automation.ControlType]::MenuItem) } "$Side sort menu item $Column"
    Click-VisibleControl $item
}

function Move-SplitItem([int]$X, [int]$Y, [int]$ToX, [int]$ToY, [switch]$Cancel, [switch]$QuickRelease) {
    [TerminalWindowInput]::MovePointer($handle, $X, $Y)
    [TerminalWindowInput]::LeftButton($true)
    try {
        foreach ($step in 0.1, 0.4, 0.75, 1) {
            [TerminalWindowInput]::MovePointer($handle, $X + ($ToX - $X) * $step, $Y + ($ToY - $Y) * $step)
            if ($step -lt 1 -or !$QuickRelease) { Start-Sleep -Milliseconds 25 }
        }
        if ($Cancel) { [TerminalWindowInput]::PressKeys($handle, 27) }
    } finally {
        [TerminalWindowInput]::LeftButton($false)
    }
}

function Get-SplitPanes {
    # UIA traversal order can change when a pane is moved.
    $panes = $window.FindAll($tree::Descendants, $documents)
    if ($panes.Count -eq 2) {
        $panes | Sort-Object { $_.Current.BoundingRectangle.Left }, { $_.Current.BoundingRectangle.Top }
    }
}
