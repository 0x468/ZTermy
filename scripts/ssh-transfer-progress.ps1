function Wait-TransferPercent([string]$Name) {
    Wait-For {
        $bar = Find-Control $Name ([System.Windows.Automation.ControlType]::ProgressBar)
        if ($bar -and !$bar.Current.IsOffscreen) {
            $range = $null
            if ($bar.TryGetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern, [ref]$range)) {
                $value = $range.Current.Value
                if ($value -gt 0 -and $value -lt 100) { $value }
            }
        }
    } "measured progress for $Name"
}

function Test-DownloadLocation([string]$Saved) {
    $label = "在文件夹中显示 · $Saved"
    $button = Wait-For { Find-Button $label } 'saved name in the file panel'
    Assert-VisibleControl $button
    $button.SetFocus()
    $null = Wait-For { (Find-Button $label).Current.HasKeyboardFocus } 'download location button focused'
    $shell = New-Object -ComObject Shell.Application
    $parent = [IO.Path]::GetDirectoryName($Saved)
    Invoke-Button $label
    $folder = Wait-For {
        foreach ($view in $shell.Windows()) {
            if ($view.Document.Folder.Self.Path -eq $parent) { return $view }
        }
    } 'Explorer opened the test directory'
    try {
        $null = Wait-For {
            $items = $folder.Document.SelectedItems()
            $items.Count -eq 1 -and $items.Item(0).Path -eq $Saved
        } 'Explorer selected the renamed download'
    } finally { $folder.Quit() }
    $null = Wait-For { [TerminalWindowInput]::GetForegroundWindow() -eq $handle } 'return from Explorer'
}

function Test-DownloadHistory([string]$Saved) {
    $label = "在文件夹中显示 · $Saved"
    $null = Wait-For { !(Find-Button $label) } 'download footer dismissed'
    Invoke-LayoutItem '文件传输'
    Assert-VisibleControl (Wait-For { Find-Button $label } 'saved path in transfer history')
    [IO.File]::Delete($Saved)
    Invoke-Button $label
    $missing = Named '找不到已下载的文件，请检查保存位置'
    $null = Wait-For { $window.FindFirst($tree::Descendants, $missing) } 'missing download reported in the invoking window'
    Invoke-Button '清除记录'
    $null = Wait-For { !(Find-Button $label) -and !(Find-Button '清除记录') } 'download removed from history'
    # The notification slides over the caption buttons on its way into the window.
    $null = Wait-For { !$window.FindFirst($tree::Descendants, $missing) } 'download notification dismissed'
    Invoke-LayoutItem '文件传输'
    $null = Wait-For { !(Find-Button '关闭文件传输面板') } 'transfer history closed'
}

function Test-TransferProgress([string]$Directory, [string]$StagePath, [string]$Payload, [string]$Saved, [SshTestLink]$Link) {
    $root = "$Directory/progress"
    $name = 'nightly-构建产物-windows-x86_64-debug-symbols.bin'
    $local = Join-Path $StagePath $name
    $wide = $window.Current.BoundingRectangle
    [IO.File]::Copy($Payload, $local)
    try {
        Invoke-FixtureCommand "mkdir -- '$root' && printf old > '$root/current.log' && ln -s '$name' '$root/latest.bin'"
        [TerminalWindowInput]::Resize($handle, 540, 510)
        Invoke-Button '远端文件'
        Invoke-Button '编辑远端路径'
        $null = Wait-RemoteAddress
        Submit-RemoteAddress "~/$root"
        Wait-FileRow 'current.log'
        $upload = Find-Button '上传'
        if ($upload.Current.BoundingRectangle.Right -gt $window.Current.BoundingRectangle.Right) {
            throw 'Long remote path pushed the upload button past the window edge'
        }
        $Link.PacketDelayMs = 16

        Select-Upload $local
        $uploadPercent = Wait-TransferPercent "上传 $name"
        $cancel = Find-Button '取消传输'
        if (!$cancel -or !$window.Current.BoundingRectangle.Contains($cancel.Current.BoundingRectangle)) {
            throw 'Cancel button is outside the narrow panel'
        }
        Invoke-Button '关闭标签页'
        $null = Wait-For { Find-Button '中断并关闭' } 'closing a transfer requires a decision'
        [TerminalWindowInput]::PressKeys($handle, 27)
        $null = Wait-For { !(Find-Button '中断并关闭') } 'keep uploading after dismissing close'
        Invoke-Button '收起文件'
        Focus-Terminal
        Send-Line "printf 'TRANSFER-%s\n' SHELL"
        $null = Wait-Text '(?m)^TRANSFER-SHELL\s*$'
        Invoke-Button '远端文件'
        $null = Wait-For { $row = Find-Button $name; $row -and $row.Current.IsEnabled } 'uploaded file after returning to its panel'

        Invoke-Button 'latest.bin · 符号链接'
        Complete-FilePicker $saved -Save -ExpectedName 'latest.bin'
        $downloadPercent = Wait-TransferPercent '下载 progress-download.bin'
        $process.Refresh()
        if (!$process.CloseMainWindow()) { throw 'Window did not receive the close request' }
        $null = Wait-For { Find-Button '中断并关闭' } 'closing the window with an active download'
        Invoke-Button '取消'
        $null = Wait-For { !(Find-Button '中断并关闭') } 'window stayed open with the download'
        Invoke-Button '取消传输'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '传输已取消')) } 'cancelled download'
        if ([IO.File]::Exists($saved)) { throw 'Cancelling installed a partial download' }
        if (Find-Button "在文件夹中显示 · $saved") { throw 'Cancelled download offered a local file' }

        Invoke-FixtureCommand "cp -- '$root/$name' '$root/current.log'"
        Invoke-Button 'current.log'
        Complete-FilePicker $saved -Save
        $null = Wait-For {
            $bar = Find-Control '下载 progress-download.bin' ([System.Windows.Automation.ControlType]::ProgressBar)
            $range = $null
            $bar -and !$bar.TryGetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern, [ref]$range)
        } 'download exceeding the listed length stops claiming a percentage'
        $null = Wait-For { [IO.File]::Exists($saved) } 'complete grown file'
        if ((Get-FileHash -LiteralPath $saved).Hash -ne (Get-FileHash -LiteralPath $local).Hash) { throw 'Grown download differs from its source' }
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named 'progress-download.bin · 2.0 MiB 已完成')) } 'actual saved size'
        Test-DownloadLocation $saved
        Edit-RemoteAddress
        Submit-RemoteAddress '~'
        $null = Wait-For { Find-Button $Directory } 'account home before removing the transfer fixture'
        if ($window.FindFirst($tree::Descendants, (Named 'progress-download.bin · 2.0 MiB 已完成'))) {
            throw 'A completed download is still shown in a different directory'
        }
        Invoke-Button '收起文件'
        Test-DownloadHistory $saved
        Write-Output ("PASS narrow transfer: upload {0:F1}%, linked download {1:F1}%, cancellation, grown file and Shell during upload" -f $uploadPercent,$downloadPercent)
    } finally {
        $Link.PacketDelayMs = 0
        [TerminalWindowInput]::Resize($handle, [int]$wide.Width, [int]$wide.Height)
        [IO.File]::Delete($local)
        Invoke-FixtureCommand "find '$root' -depth -delete"
    }
}
