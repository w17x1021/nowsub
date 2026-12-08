param(
    [string]$Dir = "",
    [switch]$NoShortcut
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms

$here = $PSScriptRoot
$zip = Join-Path $here "payload.zip"
if (-not (Test-Path $zip)) {
    [System.Windows.Forms.MessageBox]::Show("安装包损坏：缺少 payload.zip", "NowSub 安装") | Out-Null
    exit 2
}

if (-not $Dir) {
    $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
    $dialog.Description = "选择 NowSub 的安装位置（会在该目录下创建 NowSub 文件夹）"
    $dialog.ShowNewFolderButton = $true
    $dialog.SelectedPath = [Environment]::GetFolderPath("ProgramFiles")
    if ($dialog.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) {
        Write-Output "CANCELLED"
        exit 0
    }
    $Dir = $dialog.SelectedPath
}
if (-not $Dir) { Write-Output "NO_DIR"; exit 2 }

$target = Join-Path $Dir "NowSub"
Write-Output ("INSTALL {0}" -f $target)
New-Item -ItemType Directory -Force -Path $target | Out-Null

# 解压（覆盖）
Expand-Archive -Path $zip -DestinationPath $target -Force

# 去掉"已安装"标记，保持自包含（数据存安装目录）
$marker = Join-Path $target ".nowsub-installed"
if (Test-Path $marker) { Remove-Item $marker -Force -ErrorAction SilentlyContinue }

$exe = Join-Path $target "NowSub.exe"
if (-not (Test-Path $exe)) {
    [System.Windows.Forms.MessageBox]::Show("安装失败：未找到 NowSub.exe", "NowSub 安装") | Out-Null
    exit 4
}

if (-not $NoShortcut) {
    $shell = New-Object -ComObject WScript.Shell
    $desktop = [Environment]::GetFolderPath("Desktop")
    $lnk = $shell.CreateShortcut((Join-Path $desktop "NowSub!.lnk"))
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $target
    $lnk.IconLocation = $exe
    $lnk.Description = "NowSub 实时字幕"
    $lnk.Save()

    $startMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
    $lnk2 = $shell.CreateShortcut((Join-Path $startMenu "NowSub!.lnk"))
    $lnk2.TargetPath = $exe
    $lnk2.WorkingDirectory = $target
    $lnk2.IconLocation = $exe
    $lnk2.Save()
}

$size = (Get-ChildItem $target -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
Write-Output ("DONE {0:N0} MB" -f ($size / 1MB))

$answer = [System.Windows.Forms.MessageBox]::Show(
    "NowSub 已安装到：`n$target`n`n是否现在启动？",
    "安装完成",
    [System.Windows.Forms.MessageBoxButtons]::YesNo,
    [System.Windows.Forms.MessageBoxIcon]::Information
)
if ($answer -eq [System.Windows.Forms.DialogResult]::Yes) {
    Start-Process -FilePath $exe -WorkingDirectory $target
}
