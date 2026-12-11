#Requires -Version 5.1
param([Parameter(Mandatory)][string]$ReadyFile)

$ErrorActionPreference = 'Stop'
$esc = [char]27
$cols = [Console]::WindowWidth
$rows = [Console]::WindowHeight
$column = [int]($cols / 2) - 10
$row = [int]($rows / 2) - 3
$tile = -join (0..5 | ForEach-Object { "$esc[$($row + $_);${column}H" + (' ' * 20) })
$frames = foreach ($rgb in '38;147;201', '209;111;36') { "$esc[48;2;${rgb}m$tile$esc[0m" }
$lines = [Text.StringBuilder]::new()
foreach ($index in 1..2048) {
    $null = $lines.Append($index.ToString('D4')).Append(' ').Append('0123456789abcdef' * 4).AppendLine()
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
        } elseif ($key -ne [ConsoleKey]::F7) {
            continue
        }
        $frame = 1 - $frame
        [Console]::Write($frames[$frame])
    }
} finally {
    [Console]::Write("$esc[0m$esc[?25h")
}
