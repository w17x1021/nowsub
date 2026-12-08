param(
    [string]$Dir = "",
    [switch]$Quiet,
    [switch]$NoShortcut
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms

$source = Split-Path -Parent $PSScriptRoot   # runtime 目录

if (-not $Dir) {
    $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
    $dialog.Description = "选择 NowSub 的安装目录（会在此目录下创建 NowSub 文件夹）"
    $dialog.ShowNewFolderButton = $true
    $dialog.SelectedPath = [Environment]::GetFolderPath("ProgramFiles")
    if ($dialog.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) {
        Write-Output "CANCELLED"
        exit 0
    }
    $Dir = $dialog.SelectedPath
}

if (-not $Dir) { Write-Output "NO_DIR"; exit 2 }

# 目标：<Dir>\NowSub
$target = Join-Path $Dir "NowSub"
if ((Resolve-Path $source).Path -eq (Resolve-Path $target -ErrorAction SilentlyContinue).Path) {
    Write-Output "SAME_DIR"
    exit 3
}

Write-Output ("INSTALL_START {0} -> {1}" -f $source, $target)
New-Item -ItemType Directory -Force -Path $target | Out-Null

# 复制文件（跳过用户数据目录，避免锁定文件导致失败）
$robocopy = Join-Path $env:SystemRoot "System32\robocopy.exe"
$skip = Join-Path $source "nowsub-data"
$args = @($source, $target, "/E", "/NFL", "/NDL", "/NJH", "/NJS", "/R:1", "/W:1", "/XD", $skip)
& $robocopy @args | Out-Null
$code = $LASTEXITCODE
# robocopy: 0-7 成功；8 表示部分文件被占用跳过，可接受
if ($code -ge 9) {
    Write-Output ("COPY_FAILED code={0}" -f $code)
    exit 4
}

# 去掉"已安装"标记，让数据留在安装目录内（自包含）
$marker = Join-Path $target ".nowsub-installed"
if (Test-Path $marker) { Remove-Item $marker -Force -ErrorAction SilentlyContinue }

# 快捷方式
if (-not $NoShortcut) {
    $exe = Join-Path $target "NowSub.exe"
    if (Test-Path $exe) {
        $shell = New-Object -ComObject WScript.Shell
        $desktop = [Environment]::GetFolderPath("Desktop")
        $lnk = $shell.CreateShortcut((Join-Path $desktop "NowSub!.lnk"))
        $lnk.TargetPath = $exe
        $lnk.WorkingDirectory = $target
        $lnk.IconLocation = $exe
        $lnk.Save()
        $startMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
        $lnk2 = $shell.CreateShortcut((Join-Path $startMenu "NowSub!.lnk"))
        $lnk2.TargetPath = $exe
        $lnk2.WorkingDirectory = $target
        $lnk2.IconLocation = $exe
        $lnk2.Save()
        Write-Output "SHORTCUTS_CREATED"
    }
}

$size = (Get-ChildItem $target -Recurse -File -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
Write-Output ("INSTALL_DONE {0} {1:N0} MB" -f $target, ($size / 1MB))
if (-not $Quiet) {
    [System.Windows.Forms.MessageBox]::Show(
        "NowSub 已安装到：`n$target`n`n桌面和开始菜单已创建快捷方式。",
        "安装完成",
        [System.Windows.Forms.MessageBoxButtons]::OK,
        [System.Windows.Forms.MessageBoxIcon]::Information
    ) | Out-Null
}
