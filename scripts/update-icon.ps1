#Requires -Version 7.3
param([string]$Renderer = 'resvg')

$ErrorActionPreference = 'Stop'
$assets = [IO.Path]::GetFullPath("$PSScriptRoot/../resources/branding")
$source = Join-Path $assets 'ztermy.svg'
$work = [IO.Directory]::CreateTempSubdirectory('ztermy-icon-')
$sizes = 16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256

try {
    # ICONDIR, one 16-byte ICONDIRENTRY per size, then the complete PNG frames.
    $stream = [IO.MemoryStream]::new()
    $writer = [IO.BinaryWriter]::new($stream)
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    $frames = foreach ($size in $sizes) {
        $file = Join-Path $work.FullName "$size.png"
        & $Renderer --skip-system-fonts --width $size $source $file
        if ($LASTEXITCODE) { throw "resvg failed at $size px ($LASTEXITCODE)" }
        $bytes = [IO.File]::ReadAllBytes($file)
        $side = [byte]($size % 256)
        $writer.Write([byte[]]($side, $side, 0, 0))
        $writer.Write([uint16]1)
        $writer.Write([uint16]32)
        $writer.Write($bytes.Length)
        $writer.Write($offset)
        $offset += $bytes.Length
        ,$bytes
    }
    foreach ($frame in $frames) { $writer.Write($frame) }
    $writer.Dispose()
    [IO.File]::WriteAllBytes((Join-Path $assets 'ztermy.ico'), $stream.ToArray())
    # GPUI shares the largest frame between the title bar and About.
    [IO.File]::WriteAllBytes((Join-Path $assets 'mark.png'), $frames[-1])
} finally {
    $work.Delete($true)
}
