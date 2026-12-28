# Run only on a disposable Windows test account.
param([Parameter(Mandatory)][string]$Installer, [string]$Payload)
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Hanni'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.Suprimir.Hanni_is1'
$link = Join-Path ([Environment]::GetFolderPath('Programs')) 'Hanni.lnk'
$desktop = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'Hanni.lnk'
if ((Test-Path $dir) -or (Test-Path $key) -or (Test-Path $link) -or (Test-Path $desktop)) {
    throw 'Test requires an account without a Hanni installation or shortcuts.'
}

function Run-Setup($exe, $options) {
    $process = Start-Process $exe -ArgumentList "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART $options" -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "$exe failed: $($process.ExitCode)" }
}

Run-Setup $Installer '/TASKS=desktopicon'
foreach ($file in @($link, $desktop, $key)) {
    if (!(Test-Path $file)) { throw "Missing $file" }
}
Write-Host 'PASS: installed per user and created both shortcuts'
$library = Join-Path $env:TEMP ("Hanni test " + [guid]::NewGuid())
New-Item -ItemType Directory $library | Out-Null
$sample = Join-Path $library 'sample.txt'
Set-Content $sample 'Hanni installer test book'
$catalog = Join-Path $library 'Library'
$cli = Join-Path $dir 'hanni-convert.exe'
& $cli --library $catalog import $sample
if ($LASTEXITCODE) { throw 'Import failed' }
$db = Join-Path $catalog 'library.db'
$hash = (Get-FileHash $db).Hash
$stale = @('libold.dll', 'QtWebEngineProcess.exe', 'resources\old.pak',
    'translations\qtwebengine_locales\old.pak', 'plugins\imageformats\old.dll', 'msys2-licenses\old\COPYING') | ForEach-Object { Join-Path $dir $_ }
foreach ($file in $stale) { New-Item -ItemType File -Force $file | Out-Null }
Run-Setup $Installer ''
if ((Get-FileHash $db).Hash -ne $hash) { throw 'Reinstallation changed library' }
foreach ($file in $stale) { if (Test-Path $file) { throw "Update kept $file" } }
foreach ($file in 'hanni-desktop.exe','hanni-layout.exe','hanni-pdf.exe','hanni-print.exe',
    'hanni-comic.exe','hanni-mtp.exe','plugins\platforms\qwindows.dll','LICENSE','rust-notices.zip') {
    if (!(Test-Path (Join-Path $dir $file))) { throw "Missing $file" }
}
if ($Payload) {
    $source = (Resolve-Path $Payload).Path
    $files = Get-ChildItem -LiteralPath $source -File -Recurse -Force
    foreach ($item in $files) {
        $path = Join-Path $dir $item.FullName.Substring($source.Length + 1)
        if ((Get-FileHash -LiteralPath $item.FullName).Hash -ne (Get-FileHash -LiteralPath $path).Hash) {
            throw "Installed file differs from staged file: $path"
        }
    }
    Write-Host "PASS: matched $($files.Count) staged files by SHA-256"
}
python (Join-Path $PSScriptRoot 'publisher.py') (Join-Path $dir 'hanni-layout.exe')
if ($LASTEXITCODE) { throw 'The installed helper did not show a book' }
Write-Host 'PASS: reinstalled with helpers, Qt plugins and library intact'
Run-Setup (Join-Path $dir 'unins000.exe') ''
foreach ($file in @($link, $desktop, $key, $cli)) {
    if (Test-Path $file) { throw "Left behind: $file" }
}
if ((Get-FileHash $db).Hash -ne $hash) { throw 'Uninstall changed library' }
Write-Host 'PASS: uninstalled and preserved library'
Remove-Item -LiteralPath $library -Recurse -Force
