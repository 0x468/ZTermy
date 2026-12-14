#Requires -Version 7.3
param([string]$Renderer = 'resvg')

$ErrorActionPreference = 'Stop'
$assets = [IO.Path]::GetFullPath("$PSScriptRoot/../resources/branding")
$source = Join-Path $assets 'ztermy.svg'
$work = [IO.Directory]::CreateTempSubdirectory('ztermy-icon-')
$sizes = 16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256

function Export-IconPng($Svg, $Size, $Destination) {
    & $Renderer --skip-system-fonts --width $Size $Svg $Destination
    if ($LASTEXITCODE) { throw "resvg failed at $Size px ($LASTEXITCODE)" }
}

try {
    $small = Join-Path $work.FullName 'mark.svg'
    [xml]$svg = Get-Content -Raw -LiteralPath $source
    $prompt = $svg.SelectSingleNode("//*[@id='prompt']")
    $null = $prompt.ParentNode.RemoveChild($prompt)
    $svg.Save($small)
    $mark = Join-Path $work.FullName 'mark.png'
    Export-IconPng $small 64 $mark

    # ICONDIR, one 16-byte ICONDIRENTRY per size, then the complete PNG frames.
    $stream = [IO.MemoryStream]::new()
    $writer = [IO.BinaryWriter]::new($stream)
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    $frames = foreach ($size in $sizes) {
        $file = Join-Path $work.FullName "$size.png"
        $variant = if ($size -lt 32) { $small } else { $source }
        Export-IconPng $variant $size $file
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
    Copy-Item -LiteralPath $mark -Destination $assets
} finally {
    $work.Delete($true)
}
