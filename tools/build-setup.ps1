$ErrorActionPreference = "Stop"
$stage = "D:\valorant-danmaku\nowsub-0.2.29\installer-sfx"
$out = "D:\valorant-danmaku\NowSub-Setup-0.2.29.exe"
$sed = Join-Path $env:TEMP "nowsub-setup.sed"

$files = @("setup.cmd", "install.ps1", "payload.zip")

$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine("[Version]")
[void]$sb.AppendLine("Class=IEXPRESS")
[void]$sb.AppendLine("SEDVersion=3")
[void]$sb.AppendLine("[Options]")
[void]$sb.AppendLine("PackagePurpose=InstallApp")
[void]$sb.AppendLine("ShowInstallProgramWindow=0")
[void]$sb.AppendLine("HideExtractAnimation=1")
[void]$sb.AppendLine("UseLongFileName=1")
[void]$sb.AppendLine("InsideCompressed=1")
[void]$sb.AppendLine("CAB_FixedSize=0")
[void]$sb.AppendLine("CAB_ResvCodeSigning=0")
[void]$sb.AppendLine("RebootMode=N")
[void]$sb.AppendLine("InstallPrompt=")
[void]$sb.AppendLine("DisplayLicense=")
[void]$sb.AppendLine("FinishMessage=")
[void]$sb.AppendLine("TargetName=$out")
[void]$sb.AppendLine("FriendlyName=NowSub 安装程序")
[void]$sb.AppendLine("AppLaunched=setup.cmd")
[void]$sb.AppendLine("PostInstallCmd=<None>")
[void]$sb.AppendLine("AdminQuietInstCmd=")
[void]$sb.AppendLine("UserQuietInstCmd=")
[void]$sb.AppendLine("SourceFiles=SourceFiles")
[void]$sb.AppendLine("[Strings]")
for ($i = 0; $i -lt $files.Count; $i++) {
    [void]$sb.AppendLine("FILE$i=$($files[$i])")
}
[void]$sb.AppendLine("[SourceFiles]")
[void]$sb.AppendLine("SourceFiles0=$stage\")
[void]$sb.AppendLine("[SourceFiles0]")
for ($i = 0; $i -lt $files.Count; $i++) {
    [void]$sb.AppendLine("%FILE$i%=")
}

[System.IO.File]::WriteAllText($sed, $sb.ToString(), (New-Object System.Text.ASCIIEncoding))
Write-Output "SED 已生成: $sed"
Get-Content $sed | Select-Object -First 6

if (Test-Path $out) { Remove-Item $out -Force }
$ie = Join-Path $env:SystemRoot "System32\iexpress.exe"
& $ie /N /Q $sed
Write-Output "iexpress exit=$LASTEXITCODE"
if (Test-Path $out) {
    $f = Get-Item $out
    Write-Output ("生成成功: {0}  {1:N1} MB" -f $f.FullName, ($f.Length / 1MB))
} else {
    Write-Output "生成失败：未找到输出文件"
}
