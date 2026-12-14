function Test-SixelWindow([int]$Frames) {
    Add-Type -AssemblyName System.Drawing
    Send-Line 'printf "\033[2J\033[HGRID-%s\n" "$(stty size)"'
    $size = Wait-Text '(?m)^GRID-(\d+) (\d+)\s*$'
    $surface = $window.FindFirst($tree::Descendants, (Named '终端')).Current.BoundingRectangle
    $padding = 10 * [TerminalWindowInput]::GetDpiForWindow($handle) / 96
    $width = ($surface.Width - 2 * $padding) / [int]$size.Groups[2].Value
    $height = ($surface.Height - 2 * $padding) / [int]$size.Groups[1].Value
    $pixel = [Drawing.Bitmap]::new(1, 1)
    $capture = [Drawing.Graphics]::FromImage($pixel)

    function Wait-Ink([int]$Row, [int]$Column, [bool]$Expected) {
        $x = [int]($surface.Left + $padding + ($Column - 0.5) * $width)
        $y = [int]($surface.Top + $padding + ($Row - 0.5) * $height)
        $null = Wait-For {
            $capture.CopyFromScreen($x, $y, 0, 0, $pixel.Size)
            $color = $pixel.GetPixel(0, 0)
            $orange = $color.R -ge 250 -and [math]::Abs([int]$color.G - 102) -le 3 -and $color.B -le 3
            $orange -eq $Expected
        } "Sixel pixel at row $Row, column $Column (orange=$Expected)"
    }

    function Remote-Frame([string]$Escapes) {
        Send-Line ("printf '%b' '{0}\e[15;1H'" -f $Escapes)
    }

    function Measure-Animation {
        # Prepare a single Bash printf before measuring. Only the last frame is orange.
        Send-Line ("r='{0}'" -f ((@('!512~') * 40) -join '-'))
        Send-Line 'printf -v blue ''\e[5;6H\eP9;0q"1;1;512;240#1;2;0;0;100#1%s\e\\'' "$r"'
        Send-Line 'printf -v orange ''\e[5;6H\eP9;0q"1;1;512;240#1;2;100;40;0#1%s\e\\'' "$r"'
        Send-Line ('burst=; for ((i=1; i<' + $Frames + '; i++)); do burst+=$blue; done; printf ''\e[2J%s\e[19;1H'' "$orange"')
        Wait-Ink 5 6 $true
        Remote-Frame '\e[2J'
        Wait-Ink 5 6 $false

        $command = 'printf ''\e[?2026h%s%s\e[19;1HDONE-%s\e[?2026l\n'' "$burst" "$orange" 42'
        [TerminalWindowInput]::Text($handle, $command)
        $null = Wait-Text 'DONE-%s'
        $process.Refresh()
        $before = $process.PeakPagedMemorySize64
        [TerminalWindowInput]::Enter($handle)
        $null = Wait-Text '(?m)^DONE-42\s*$'
        Wait-Ink 5 6 $true
        Wait-Ink 11 32 $true
        $process.Refresh()
        $peak = $process.PeakPagedMemorySize64
        Remote-Frame '\e[2J'
        Wait-Ink 5 6 $false
        Send-Line "printf 'ALIVE-%s\n' 43"
        $null = Wait-Text '(?m)^ALIVE-43\s*$'
        Write-Output ('PASS {0} synchronized 512x240 frames, peak commit {1:N1} -> {2:N1} MiB' -f $Frames, ($before / 1MB), ($peak / 1MB))
    }

    try {
        # Anchor the prompt below the sample while editing commands in the real shell.
        Remote-Frame '\e[2J'
        Wait-Ink 5 6 $false
        if ($Frames) {
            Measure-Animation
            return
        }
        $bands = (@('!120~') * 12) -join '-'
        $picture = '\eP9;1q"1;1;120;72#1;2;100;40;0#1' + $bands + '\e\\'
        Remote-Frame ('\e[5;6H' + $picture)
        Wait-Ink 5 6 $true
        Wait-Ink 5 7 $true
        Wait-Ink 5 8 $true

        Remote-Frame '\e[5;7H\e[X\e[5;8HZ'
        Wait-Ink 5 7 $false
        Wait-Ink 5 8 $false
        Wait-Ink 5 6 $true
        Remote-Frame '\e[S'
        Wait-Ink 4 6 $true
        Wait-Ink 4 7 $false

        Remote-Frame ('\e[?1049h\e[2J\e[4;7H' + $picture)
        Wait-Ink 4 7 $true
        Wait-Ink 4 6 $false
        Remote-Frame '\e[?1049l'
        Wait-Ink 4 6 $true
        Wait-Ink 4 7 $false

        Invoke-Button '新建标签页'
        $null = Wait-For { Find-Button '连接' } 'new SSH form'
        Wait-Ink 4 6 $false
        Invoke-Button '关闭标签页'
        Focus-Terminal
        Wait-Ink 4 6 $true
        Remote-Frame '\e[2J'
        Wait-Ink 4 6 $false
        Write-Output 'PASS SSH Sixel pixels, partial erase, text overwrite, scroll, alternate screen, tab switch and clear'
    } finally {
        $capture.Dispose()
        $pixel.Dispose()
    }
}
