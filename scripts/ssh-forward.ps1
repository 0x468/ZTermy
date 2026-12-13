#Requires -Version 5.1

function Test-ForwardListening([Net.IPEndPoint]$Endpoint) {
    $probe = [Net.Sockets.TcpListener]::new($Endpoint)
    try {
        $probe.ExclusiveAddressUse = $true
        $probe.Start()
        return $false
    } catch [Net.Sockets.SocketException] {
        if ($_.Exception.NativeErrorCode -notin 10048,10013) { throw }
        return $true
    } finally {
        $probe.Stop()
    }
}

function Close-ForwardDialog {
    [TerminalWindowInput]::PressKeys($handle, 27)
    $null = Wait-For { !(Find-Button '启动转发') } 'forward dialog finished its exit animation'
    Focus-Terminal
}

function Start-AutoForward {
    Invoke-Button '启动转发'
    $buttons = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    Wait-For {
        foreach ($button in $window.FindAll($tree::Descendants, $buttons)) {
            if ($button.Current.Name -match '^停止转发 · \d+$') { return $button.Current.Name }
        }
    } 'allocated listening port'
}

function Test-RemoteForwardCancel {
    Click-VisibleButton '远程'
    Set-Field '监听端口' ''
    $stop = Start-AutoForward
    Click-VisibleButton $stop
    $null = Wait-For { !(Find-Button $stop) -and !$window.FindFirst($tree::Descendants, (Named '正在停止…')) } 'remote port released'

    Set-Field '监听端口' ($stop -replace '^停止转发 · ', '')
    $link.HoldReplies()
    try {
        Invoke-Button '启动转发'
        $null = Wait-For { $link.HoldingReply } 'remote listener awaiting SSH confirmation'
        Click-VisibleButton '取消启动'
        $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '正在停止…')) } 'cancel before the SSH reply'
    } finally { $link.ResumeReplies() }
    $null = Wait-For { !$window.FindFirst($tree::Descendants, (Named '正在停止…')) } 'cancelled remote listener released'
    Invoke-Button '启动转发'
    Click-VisibleButton $stop
    $null = Wait-For { !(Find-Button $stop) } 'stop after reusing the cancelled remote port'
    Click-VisibleButton '本地'
}

function Test-SshForward {
    Focus-Terminal
    Click-VisibleButton '端口转发'
    $reserved = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    try {
        $reserved.Start()
        $endpoint = $reserved.LocalEndpoint
        $stop = "停止转发 · $($endpoint.Port)"
        Set-Field '监听端口' ([string]$endpoint.Port)
        Set-Field '目标端口' ([string]$fixture.port)
        Invoke-Button '启动转发'
        $text = [System.Windows.Automation.PropertyCondition]::new($element::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
        $null = Wait-For {
            foreach ($label in $window.FindAll($tree::Descendants, $text)) {
                if ($label.Current.Name.Contains('占用')) { return $true }
            }
        } 'local address conflict'
        if (Find-Button $stop) { throw 'Forward reported running on an occupied port' }
    } finally {
        $reserved.Stop()
    }

    Invoke-Button '启动转发'
    $null = Wait-For { (Find-Button $stop) -and (Test-ForwardListening $endpoint) } 'retry on the same port'
    Close-ForwardDialog
    if (!(Test-ForwardListening $endpoint)) { throw 'Closing the dialog stopped the forward' }

    Click-VisibleButton '端口转发'
    Click-VisibleButton $stop
    $null = Wait-For { !(Find-Button $stop) -and !(Test-ForwardListening $endpoint) } 'stop released the local listener'
    Test-RemoteForwardCancel
    Set-Field '监听端口' ([string]$endpoint.Port)
    Invoke-Button '启动转发'
    $null = Wait-For { (Find-Button $stop) -and (Test-ForwardListening $endpoint) } 'reuse port after stop'
    Close-ForwardDialog
    $endpoint
}

function Test-ForwardIsolation([Net.IPEndPoint]$Endpoint) {
    # A second terminal on the same SSH transport must not own the first one's listener.
    Click-VisibleButton '端口转发'
    $null = Wait-For { Find-Button '启动转发' } 'new terminal forward dialog'
    if (Find-Button "停止转发 · $($Endpoint.Port)") { throw 'A new terminal inherited the original forward' }
    if (!(Test-ForwardListening $Endpoint)) { throw 'Changing SSH channels stopped the original listener' }
    Close-ForwardDialog
}

function Close-TabDuringForwardOpen {
    Click-VisibleButton '端口转发'
    Set-Field '目标端口' ([string]$fixture.port)
    $stop = Start-AutoForward
    $endpoint = [Net.IPEndPoint]::new([Net.IPAddress]::Loopback, [int]($stop -replace '^停止转发 · ', ''))
    Close-ForwardDialog

    $client = [Net.Sockets.TcpClient]::new()
    try {
        $link.HoldReplies()
        $client.Connect($endpoint)
        $null = Wait-For { $link.HoldingReply } 'direct channel awaiting confirmation'
        Invoke-Button '关闭标签页'
        $null = Wait-For { !(Test-ForwardListening $endpoint) } 'local listener released on tab close'
        $null = Wait-For { $link.Completion.IsCompleted } 'last owner released SSH without waiting for channel confirmation'
    } finally {
        $client.Dispose()
        $link.ResumeReplies()
    }
}
