function Test-SixelWindow {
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

    try {
        # Anchor the prompt below the sample while editing commands in the real shell.
        Remote-Frame '\e[2J'
        Wait-Ink 5 6 $false
        $bands = (@('!120~') * 12) -join '-'
        Remote-Frame ('\e[5;6H\eP9;1q"1;1;120;72#1;2;100;40;0#1' + $bands + '\e\\')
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

        Invoke-Button '新建标签页'
        $null = Wait-For { Find-Button '连接' } 'new SSH form'
        Wait-Ink 4 6 $false
        Invoke-Button '关闭标签页'
        Focus-Terminal
        Wait-Ink 4 6 $true
        Remote-Frame '\e[2J'
        Wait-Ink 4 6 $false
        Write-Output 'PASS SSH Sixel pixels, partial erase, text overwrite, scroll, tab switch and clear'
    } finally {
        $capture.Dispose()
        $pixel.Dispose()
    }
}
