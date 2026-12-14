#Requires -Version 5.1
param([Parameter(Mandatory)][string]$ReadyFile, [switch]$Ansi, [ConsoleKey]$EchoKey = 'F7')

$ErrorActionPreference = 'Stop'
$esc = [char]27
$cols = [Console]::WindowWidth
$rows = [Console]::WindowHeight
$column = [int]($cols / 2) - 10
$row = [int]($rows / 2) - 3
$tile = -join (0..5 | ForEach-Object { "$esc[$($row + $_);${column}H" + (' ' * 20) })
# The ANSI case must also render an inverse foreground as the expected tile.
$second = if ($Ansi) { '7;38' } else { '48' }
$frames = @("$esc[48;2;38;147;201m$tile$esc[0m", "$esc[$second;2;209;111;36m$tile$esc[0m")
$lines = [Text.StringBuilder]::new()
foreach ($index in 1..2048) {
    if ($Ansi) {
        $level = if ($index % 5) { "$esc[36mINFO" } else { "$esc[33mWARN" }
        $null = $lines.Append("$esc[38;5;110m$index $level$esc[0m size=$($index * 197) $esc[38;2;223;80;84mnetwork$esc[0m connect /tmp/files/report-$index.log").AppendLine()
    } else {
        $null = $lines.Append($index.ToString('D4')).Append(' ').Append('0123456789abcdef' * 4).AppendLine()
    }
}
$burst = "$esc[$($rows);1H" + $lines.ToString()
$streamBursts = 32
$frame = 0
try {
    [Console]::Write("$esc[2J$esc[?25l" + $frames[$frame])
    $burstBytes = [Text.Encoding]::UTF8.GetByteCount($burst)
    $info = @{ columns = $cols; rows = $rows; burst_bytes = $burstBytes; stream_bytes = $burstBytes * $streamBursts }
    [IO.File]::WriteAllText("$ReadyFile.new", ($info | ConvertTo-Json -Compress))
    [IO.File]::Move("$ReadyFile.new", $ReadyFile)
    while ($true) {
        $key = [Console]::ReadKey($true).Key
        if ($key -eq [ConsoleKey]::Escape) { break }
        if ($key -eq [ConsoleKey]::F8) {
            [Console]::Write($burst)
        } elseif ($key -eq [ConsoleKey]::F9) {
            for ($i = 0; $i -lt $streamBursts; $i++) { [Console]::Write($burst) }
        } elseif ($key -ne $EchoKey) {
            continue
        }
        $frame = 1 - $frame
        [Console]::Write($frames[$frame])
    }
} finally {
    [Console]::Write("$esc[0m$esc[?25h")
}
