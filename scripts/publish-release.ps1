param(
    [Parameter(Mandatory)][string]$Installer,
    [string]$SigningKey = (Join-Path $env:USERPROFILE '.nowsub-release/key.pem')
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Split-Path -Parent $PSScriptRoot
$setup = Get-Item -LiteralPath $Installer
if ($setup.Name -notmatch '^NowSub-v(\d+\.\d+\.\d+)-setup\.exe$' -or ([string]$setup.VersionInfo.ProductVersion).Trim() -ne $Matches[1]) {
    throw '安装包的文件名与实际版本不一致。'
}
$version = $Matches[1]
if (!(Select-String -LiteralPath (Join-Path $root 'web/updates/index.html') -SimpleMatch "v$version <time" -Quiet)) {
    throw "更新记录缺少 v$version。"
}
$id = [guid]::NewGuid().ToString('N')
$stage = Join-Path $root "build/publish-$id"
$site = Join-Path $stage 'web'
$archive = Join-Path $stage 'web.tar.gz'
$remote = "/tmp/nowsub-release-$id"
$server = 'root@www.utae.cn'
$sshArgs = @('-o', 'BatchMode=yes', '-o', 'ConnectTimeout=10', '-p', '2', $server)
$siteManifest = Join-Path $site 'version.json'

New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item -LiteralPath (Join-Path $root 'web') -Destination $site -Recurse
& node (Join-Path $PSScriptRoot 'release-manifest.mjs') $setup.FullName $SigningKey $siteManifest
$release = Get-Content -LiteralPath $siteManifest -Raw | ConvertFrom-Json
& tar.exe -czf $archive -C $site .
& ssh.exe @sshArgs "mkdir -m 700 $remote"
try {
    & scp.exe -q -P 2 $setup.FullName $archive "${server}:$remote/"
    $publish = @'
set -eu
stage="$1"
name="$2"
url="$3"
sha256="$4"
cd "$stage"
. /root/.acme.sh/account.conf
export CLOUDFLARE_ACCOUNT_ID=b5a5afb3d1889d128ef7a19dc86c22b4
export CLOUDFLARE_API_KEY="$SAVED_CF_Key"
export CLOUDFLARE_EMAIL="$SAVED_CF_Email"
export CI=1 WRANGLER_SEND_METRICS=false
printf '%s  %s\n' "$sha256" "$name" | sha256sum -c -
status="$(curl --silent --show-error --max-time 30 --output /dev/null --write-out '%{http_code}' --head "$url")"
case "$status" in
  200) ;;
  404)
    timeout 240 npx --yes wrangler@4.141.0 r2 object put "magiconch-nowsub-models/releases/$name" --remote --file "$name" --content-type application/octet-stream --content-disposition "attachment; filename=$name" --cache-control 'public, max-age=31536000, immutable'
    ;;
  *) echo "Installer request returned HTTP $status" >&2; exit 1 ;;
esac
curl --fail --silent --show-error --retry 3 --retry-all-errors --max-time 120 -o setup-check.exe "$url?sha256=$sha256"
printf '%s  setup-check.exe\n' "$sha256" | sha256sum -c -
mkdir web
tar -xzf web.tar.gz -C web --warning=no-timestamp
timeout 240 npx --yes wrangler@4.141.0 pages deploy web --project-name magiconch-nowsub --branch main
'@
    $publish | & ssh.exe @sshArgs "tr -d '\r' | bash -s -- '$remote' '$($setup.Name)' '$($release.installer.url)' '$($release.installer.sha256)'"
} finally {
    & ssh.exe @sshArgs "rm -rf -- '$remote'"
}
Copy-Item -LiteralPath $siteManifest -Destination (Join-Path $root 'web/version.json')
Write-Output $release.installer.url
