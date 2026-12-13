#Requires -Version 7.0
$ErrorActionPreference = 'Stop'
$patterns = @('*.rs', '*.ps1', '*.psm1', '*.sh', '*.bash', '*.py', '*.js', '*.ts', '*.c', '*.h', '*.cpp', '*.hpp', '*.yml', '*.yaml', '*.rc', '*.wxs', '*.hbs')
$paths = git ls-files -z --cached --others --exclude-standard -- @patterns
if ($LASTEXITCODE -ne 0) { throw 'Cannot enumerate project source files' }
foreach ($path in ($paths -split "\x00" | Where-Object { $_ })) {
    if ($path -match '^(vendor|third_party)/' -or -not [IO.File]::Exists($path)) { continue }
    $lines = [IO.File]::ReadAllLines((Join-Path $PWD $path)).Length
    if ($lines -gt 600) { throw "$path has $lines lines (limit 600)" }
}
