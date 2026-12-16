# Windows PowerShell 5.1 or newer. Pass only disposable, distinct test books.
param(
    [Parameter(Mandatory)][string]$Bin,
    [Parameter(Mandatory)][string]$Samples,
    [switch]$AllTargets
)
$ErrorActionPreference = 'Stop'
$cli = (Resolve-Path (Join-Path $Bin 'hanni-convert.exe')).Path
$folder = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$library = Join-Path $folder ("Biblioteca de Jos" + [char]0xe9)
function Invoke-Hanni {
    $output = & $cli --library $library --json @args
    if ($LASTEXITCODE -ne 0) { throw "Command failed: $args" }
    $value = ($output -join "`n") | ConvertFrom-Json
    foreach ($item in $value) { $item }
}
$files = @(Get-ChildItem -LiteralPath $Samples -File)
if (!$files.Count) { throw 'Missing samples' }
$routes = 0
$expected = @{}
New-Item -ItemType Directory $folder | Out-Null
try {
    foreach ($source in $files) {
        $hash = (Get-FileHash -LiteralPath $source.FullName).Hash
        $book = Invoke-Hanni import $source.FullName
        if (!$book.added) { throw "Duplicate: $source" }
        $original = @(Invoke-Hanni assets $book.id)[0]
        $expected[$original.id] = $hash
        $format = $original.format
        $targets = @(Invoke-Hanni routes $format)
        if (!$AllTargets) {
            $targets = switch ($format) {
                'epub' { 'azw3' }
                'txt' { 'pdf' }
                'cbz' { 'pdf' }
                'cbr' { 'pdf' }
                default { 'epub' }
            }
        }
        if (!$targets.Count) { throw "No routes for $format" }
        foreach ($target in $targets) {
            $report = Invoke-Hanni convert $book.id --target $target
            $asset = @(Invoke-Hanni assets $book.id)[-1]
            if (!$report.asset -or $asset.id -ne $report.asset -or $asset.original -or
                $asset.format -ne $target -or $asset.size -le 0 -or
                $asset.info.source_sha256 -ne $hash) { throw "Invalid output: $format -> $target" }
            $routes++
        }
        if ((Get-FileHash -LiteralPath $source.FullName).Hash -ne $hash) { throw 'Changed input' }
        Write-Output "$format : $($targets.Count) routes"
    }
    $count = 0
    foreach ($sidecar in Get-ChildItem -LiteralPath $library -Recurse -Filter metadata.json) {
        $data = Get-Content -Raw -Encoding UTF8 -LiteralPath $sidecar.FullName | ConvertFrom-Json
        foreach ($asset in $data.files) {
            $path = Join-Path $sidecar.DirectoryName $asset.filename
            $digest = (Get-FileHash -LiteralPath $path).Hash
            if ($digest -ne $asset.sha256) { throw "Hash mismatch: $path" }
            if ($expected.ContainsKey($asset.asset_id)) {
                if ($expected[$asset.asset_id] -ne $digest) { throw "Changed original: $path" }
                $expected.Remove($asset.asset_id)
            }
            $count++
        }
    }
    if ($expected.Count -or $count -ne ($files.Count + $routes)) { throw 'Asset count mismatch' }
    Write-Output "$routes conversions, $count files verified"
} finally {
    Remove-Item -LiteralPath $folder -Recurse -Force
}
