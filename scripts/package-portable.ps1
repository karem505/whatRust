# Package the release binary, never the build tree or an existing Data folder.
param(
    [Parameter(Mandatory)][ValidateSet('x64','arm64')][string]$Arch,
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$OutputDir
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$version = (Get-Content -Raw -LiteralPath "$repo/src-tauri/tauri.conf.json" | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+([+-][A-Za-z0-9.-]+)?$') { throw 'Invalid release version' }
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Exe))
try {
    if ($reader.ReadUInt16() -ne 0x5a4d) { throw 'Missing DOS signature' }
    $reader.BaseStream.Position = 0x3c
    $reader.BaseStream.Position = $reader.ReadUInt32()
    if ($reader.ReadUInt32() -ne 0x4550) { throw 'Missing PE signature' }
    $machine = $reader.ReadUInt16()
    if ($machine -ne @{x64=0x8664; arm64=0xaa64}[$Arch]) { throw "Not a Windows $Arch executable" }
} finally { $reader.Dispose() }

$dir = [IO.Directory]::CreateDirectory($OutputDir).FullName
$file = Join-Path $dir "whatRust_${version}_${Arch}-portable.zip"
$zip = [IO.Compression.ZipFile]::Open($file, [IO.Compression.ZipArchiveMode]::Create)
try {
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $Exe, 'whatRust.exe')
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, "$repo/LICENSE", 'LICENSE')
    [void]$zip.CreateEntry('portable.flag')
} finally { $zip.Dispose() }

$zip = [IO.Compression.ZipFile]::OpenRead($file)
try {
    $stream = $zip.GetEntry('whatRust.exe').Open()
    try { $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
    finally { $stream.Dispose() }
    if ($hash -ne (Get-FileHash -LiteralPath $Exe).Hash) { throw 'ZIP executable mismatch' }
} finally { $zip.Dispose() }
$file
