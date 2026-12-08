param(
    [string]$Out = "D:\valorant-danmaku\NowSub-0.2.29-custom.zip"
)
$ErrorActionPreference = "Stop"
$dist = "D:\valorant-danmaku\nowsub-0.2.29\dist\runtime"
$stage = Join-Path $env:TEMP "nowsub-package"

if (Test-Path $stage) { Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

# 只打包"程序本体"，模型/GPU库/翻译引擎都走下载
$files = @("NowSub.exe", "启动NowSub.bat", "LICENSE", "NOTICE", "THIRD-PARTY.md")
foreach ($f in $files) {
    $src = Join-Path $dist $f
    if (Test-Path $src) { Copy-Item $src $stage -Force }
}

$coreModules = @(
    "sensevoice.asr.nowsub", "volcengine.asr.nowsub",
    "device.in.nowsub", "pcm.in.nowsub", "aud-io.in.nowsub",
    "local.tr.nowsub", "online.tr.nowsub", "gpu.tr.nowsub"
)
New-Item -ItemType Directory -Force -Path (Join-Path $stage "modules") | Out-Null
foreach ($m in $coreModules) {
    $src = Join-Path $dist "modules\$m"
    if (Test-Path $src) { Copy-Item $src (Join-Path $stage "modules") -Force }
}

foreach ($d in @("bundled-skins", "effects", "tools", "licenses")) {
    $src = Join-Path $dist $d
    if (Test-Path $src) { Copy-Item $src $stage -Recurse -Force }
}

$size = (Get-ChildItem $stage -Recurse -File | Measure-Object Length -Sum).Sum
Write-Output ("PAYLOAD_SIZE {0:N1} MB" -f ($size / 1MB))

if (Test-Path $Out) { Remove-Item $Out -Force -ErrorAction SilentlyContinue }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $Out -CompressionLevel Optimal
$zip = Get-Item $Out
Write-Output ("ZIP {0} {1:N1} MB" -f $zip.FullName, ($zip.Length / 1MB))

Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
