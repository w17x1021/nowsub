use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    net::ToSocketAddrs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

const PUBLIC_KEY: &str = include_str!("release-public-key.txt");
const MAX_INSTALLER: u64 = 512 * 1024 * 1024;

pub enum Status {
    Unpublished,
    Current,
    Available(String, Option<Release>),
}

#[derive(Clone)]
pub struct Release {
    version: String,
    url: Url,
    bytes: u64,
    sha256: String,
}

pub struct Installer(PathBuf);

impl Installer {
    pub fn start(mut self, runtime: &Path) -> Result<()> {
        let mut destination = std::ffi::OsString::from("/DIR=");
        destination.push(runtime);
        Command::new(&self.0)
            .args(["/SILENT", "/NOCANCEL", "/NORESTART", "/SUPPRESSMSGBOXES"])
            .arg(format!("/UPDATEPID={}", std::process::id()))
            .arg(destination)
            .spawn()?;
        self.0.clear();
        Ok(())
    }
}

impl Drop for Installer {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}

fn number(version: &str) -> Option<[u32; 3]> {
    let mut fields = version.split('.');
    let major = fields.next()?.parse().ok()?;
    let minor = fields.next()?.parse().ok()?;
    let patch = fields.next()?.parse().ok()?;
    (fields.next().is_none() && version == format!("{major}.{minor}.{patch}"))
        .then_some([major, minor, patch])
}

fn installer(version: &str, data: &Value, key: &[u8]) -> Result<Release> {
    let name = format!("NowSub-v{version}-setup.exe");
    let url = data["url"].as_str().context("缺少安装包地址")?;
    let target = Url::parse(url)?;
    ensure!(
        target.scheme() == "https"
            && target.username().is_empty()
            && target.password().is_none()
            && target.fragment().is_none()
            && target.path_segments().and_then(|mut path| path.next_back()) == Some(&name),
        "安装包地址无效"
    );
    let bytes = data["bytes"]
        .as_u64()
        .filter(|size| (1..=MAX_INSTALLER).contains(size))
        .context("安装包大小无效")?;
    let sha256 = data["sha256"]
        .as_str()
        .filter(|hash| {
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
        })
        .context("安装包摘要无效")?;
    let signature = URL_SAFE_NO_PAD.decode(data["signature"].as_str().context("缺少更新签名")?)?;
    let message = format!("NowSub setup\n{version}\n{bytes}\n{sha256}\n{url}\n");
    ensure!(
        UnparsedPublicKey::new(&ED25519, key)
            .verify(message.as_bytes(), &signature)
            .is_ok(),
        "更新签名验证失败"
    );
    Ok(Release {
        version: version.into(),
        url: target,
        bytes,
        sha256: sha256.into(),
    })
}

fn compare(current: &str, feed: &[u8]) -> Result<Status> {
    let payload: Value = serde_json::from_slice(feed)?;
    match payload.get("version") {
        Some(Value::Null) => Ok(Status::Unpublished),
        Some(Value::String(latest)) => {
            let installed = number(current).context("当前版本号无效")?;
            let release = number(latest).context("官网版本号无效")?;
            if release <= installed {
                return Ok(Status::Current);
            }
            let setup = payload
                .get("installer")
                .filter(|data| !data.is_null())
                .map(|data| installer(latest, data, &URL_SAFE_NO_PAD.decode(PUBLIC_KEY.trim())?))
                .transpose()?;
            Ok(Status::Available(latest.clone(), setup))
        }
        _ => anyhow::bail!("官网版本信息无效"),
    }
}

fn request(
    url: &Url,
    redirects: u32,
    timeout: Duration,
    read_timeout: Duration,
    header: (&'static str, &'static str),
) -> Result<ureq::Response> {
    let send = move |builder: ureq::AgentBuilder, url: &Url| {
        builder
            .try_proxy_from_env(false)
            .redirects(redirects)
            .timeout(timeout)
            .timeout_connect(timeout.min(Duration::from_secs(10)))
            .timeout_read(read_timeout)
            .build()
            .get(url.as_str())
            .set(header.0, header.1)
            .call()
    };
    let builder = ureq::AgentBuilder::new();
    if let Some(proxy) = crate::download::configured_proxy(url) {
        return Ok(send(builder.proxy(proxy), url)?);
    }
    let addresses = url.socket_addrs(|| None)?;
    if addresses.len() <= 1 {
        return Ok(send(builder, url)?);
    }
    let origin = format!("{}:{}", url.host_str().context("更新地址没有域名")?,
        url.port_or_known_default().context("更新地址没有端口")?);
    let (tx, rx) = mpsc::channel();
    for address in addresses.into_iter().take(4) {
        let tx = tx.clone();
        let origin = origin.clone();
        let url = url.clone();
        thread::spawn(move || {
            let agent = ureq::AgentBuilder::new().resolver(move |host: &str| {
                if host == origin { Ok(vec![address]) } else { Ok(host.to_socket_addrs()?.collect()) }
            });
            let _ = tx.send(send(agent, &url));
        });
    }
    drop(tx);
    let mut failure = None;
    for result in rx {
        match result {
            Ok(response) => return Ok(response),
            Err(error) => {
                if failure.is_none() || matches!(error, ureq::Error::Status(_, _)) {
                    failure = Some(error);
                }
            }
        }
    }
    Err(failure.context("没有可用的更新线路")?.into())
}

pub fn check(current: &str, feed: &str) -> Result<Status> {
    let response = request(&Url::parse(feed)?, 0, Duration::from_secs(8), Duration::from_secs(8),
        ("Accept", "application/json"));
    let response = match response {
        Err(error) if matches!(error.downcast_ref::<ureq::Error>(), Some(ureq::Error::Status(404, _))) => {
            return Ok(Status::Unpublished);
        }
        other => other?,
    };
    // 官网在版本清单部署前会把不存在的路径交给首页。
    if response.status() == 200 && response.content_type() == "text/html" {
        return Ok(Status::Unpublished);
    }
    ensure!(
        response.status() == 200 && response.content_type() == "application/json",
        "官网版本信息格式无效"
    );
    let mut bytes = Vec::new();
    response.into_reader().take(4097).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 4096, "官网版本信息过大");
    compare(current, &bytes)
}

pub fn download(release: &Release) -> Result<Installer> {
    let response = request(&release.url, 4, Duration::from_secs(600), Duration::from_secs(25),
        ("Accept-Encoding", "identity"))?;
    ensure!(
        response.status() == 200 && Url::parse(response.get_url())?.scheme() == "https",
        "下载地址无效"
    );
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!(
        "NowSub-update-{}-{stamp}-v{}-setup.exe",
        std::process::id(),
        release.version
    ));
    let mut output = File::create_new(&path)?;
    let staged = Installer(path);
    let result = verify_download(response.into_reader(), &mut output, release)
        .and_then(|()| Ok(output.sync_all()?));
    drop(output);
    result?;
    Ok(staged)
}

fn verify_download(mut input: impl Read, output: &mut impl Write, release: &Release) -> Result<()> {
    let mut input = (&mut input).take(release.bytes + 1);
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let size = input.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        count += size as u64;
        ensure!(count <= release.bytes, "安装包大小不符");
        hash.update(&buffer[..size]);
        output.write_all(&buffer[..size])?;
    }
    ensure!(count == release.bytes, "安装包下载不完整");
    ensure!(
        format!("{:x}", hash.finalize()) == release.sha256,
        "安装包校验失败"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn compares_the_public_release_without_changing_local_version() {
        assert!(matches!(
            compare("0.2.18", br#"{"version":null}"#).unwrap(),
            Status::Unpublished
        ));
        assert!(matches!(
            compare("0.2.18", br#"{"version":"0.2.18"}"#).unwrap(),
            Status::Current
        ));
        assert!(matches!(
            compare("0.2.18", br#"{"version":"0.2.9"}"#).unwrap(),
            Status::Current
        ));
        assert!(
            matches!(compare("0.2.18", br#"{"version":"0.2.100"}"#).unwrap(),
            Status::Available(version, None) if version == "0.2.100")
        );
        assert!(compare("0.2.18", br#"{"version":"0.2.18-dev"}"#).is_err());
        assert!(compare("0.2.18", b"{}").is_err());
    }

    #[test]
    fn rejects_tampered_installers_and_metadata() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let version = "0.2.19";
        let url = "https://nowsub.magiconch.com/NowSub-v0.2.19-setup.exe";
        let contents = b"setup";
        let sha256 = format!("{:x}", Sha256::digest(contents));
        let message = format!("NowSub setup\n{version}\n5\n{sha256}\n{url}\n");
        let signature = URL_SAFE_NO_PAD.encode(key.sign(message.as_bytes()));
        let mut data =
            serde_json::json!({"url":url,"bytes":5,"sha256":sha256,"signature":signature});
        let key = key.public_key().as_ref();
        let release = installer(version, &data, key).unwrap();
        assert!(verify_download(&contents[..], &mut Vec::new(), &release).is_ok());
        assert!(verify_download(&b"setux"[..], &mut Vec::new(), &release).is_err());
        assert!(verify_download(&b"setu"[..], &mut Vec::new(), &release).is_err());
        assert!(verify_download(&b"setups"[..], &mut Vec::new(), &release).is_err());
        data["bytes"] = 6.into();
        assert!(installer(version, &data, key).is_err());
    }
}
