# Linux OpenSSH lab with external sftp-server and /proc/<pid>/fd counts.
function Test-DirectoryLoad([string]$Directory, [SshTestLink]$Link) {
    $servers = 'pgrep -u $(id -u) -x sftp-server || true'
    $previous = @(Invoke-FixtureCommand $servers)
    $data = "$Directory/data"
    Invoke-FixtureCommand "mkdir -- '$data'"
    try {
        Invoke-FixtureCommand "cd '$data' && seq -w 1 3000 | sed 's/.*/entry-&.log/' | xargs touch --"
        Focus-Terminal
        $Link.HoldReplies()
        try {
            [TerminalWindowInput]::Chord($handle, @(17,16,69))
            $null = Wait-For { $Link.HoldingReply -and $window.FindFirst($tree::Descendants, (Named '读取中…')) } 'initial SFTP read'
            Edit-RemoteAddress
            [TerminalWindowInput]::PressKeys($handle, 27)
            $null = Wait-For { $window.FindFirst($tree::Descendants, (Named '读取中…')) } 'Escape resumed the initial read'
            Invoke-Button '编辑远端路径'
            $null = Wait-RemoteAddress
            $initial = Read-Field '远端路径'
            Set-Field '远端路径' "~/$Directory"
            [TerminalWindowInput]::Chord($handle, @(17,16,69))
            Focus-Terminal
            [TerminalWindowInput]::Chord($handle, @(17,16,69))
            Open-RemoteAddress $initial
            Submit-RemoteAddress "~/$Directory"
        } finally { $Link.ResumeReplies() }
        Wait-FileRow 'data'
        Write-Output 'PASS Escape and terminal focus cancelled the pending address before explicit navigation'

        # Measure from Enter to a usable row. The relay delays each TCP read.
        foreach ($ms in @(0,12)) {
            $Link.PacketDelayMs = $ms
            $times = foreach ($n in 1..5) {
                Edit-RemoteAddress
                Set-Field '远端路径' 'data'
                $clock = [Diagnostics.Stopwatch]::StartNew()
                [TerminalWindowInput]::PressKeys($handle, 13)
                Wait-FileRow 'entry-0001.log'
                $clock.Stop()
                [TerminalWindowInput]::PressKeys($handle, 35)
                Wait-FileRow 'entry-3000.log'
                [TerminalWindowInput]::Chord($handle, @(18,38))
                Wait-FileRow 'data'
                $clock.ElapsedMilliseconds
            }
            Write-Output "SFTP entries=3000 delay_ms=$ms open_ms=$($times -join ',')"
        }
        $Link.PacketDelayMs = 0

        $server = @(Invoke-FixtureCommand $servers | Where-Object { $_ -notin $previous })
        if ($server.Count -ne 1) { throw 'Expected one new sftp-server for the file panel' }
        $probe = "stat -c%s /proc/$($server[0])/fd"
        $baseline = [int](Invoke-FixtureCommand $probe)
        if (!$baseline) { throw 'Linux lab must expose the descriptor count in procfs' }
        foreach ($stop in @(2,3,5,7,10,'timeout')) {
            $pass = if ($stop -eq 'timeout') { 2 } else { $stop }
            Edit-RemoteAddress
            $Link.HoldReplies($pass)
            try {
                Submit-RemoteAddress 'data'
                $null = Wait-For { $Link.HoldingReply } 'paused directory response'
                if ([int](Invoke-FixtureCommand $probe) -ne $baseline + 1) {
                    throw "Expected an open directory after $pass relay reads"
                }
                if ($stop -eq 5) {
                    [TerminalWindowInput]::Chord($handle, @(17,16,69))
                    Focus-Terminal
                    $null = Wait-For { Find-Button '编辑远端路径' } 'blur cancelled a manual directory request'
                    [TerminalWindowInput]::Chord($handle, @(17,16,69))
                } else {
                    [TerminalWindowInput]::PressKeys($handle, 27)
                }
                Wait-FileRow 'data'
                if ($stop -eq 'timeout') {
                    # The client times out requests at ten seconds.
                    Start-Sleep -Seconds 11
                }
            } finally { $Link.ResumeReplies() }
            $null = Wait-For { [int](Invoke-FixtureCommand $probe) -eq $baseline } 'directory handle released' 3
        }
        Invoke-Button 'data'
        Wait-FileRow 'entry-0001.log'
        Write-Output "PASS directory cancellation including late open reply, descriptors=$baseline, retry on same session"
    } finally {
        $Link.PacketDelayMs = 0
        Invoke-FixtureCommand "find '$data' -maxdepth 1 -type f -name 'entry-*.log' -delete && rmdir -- '$data'"
    }
}
