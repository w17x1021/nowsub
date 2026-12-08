use anyhow::{anyhow, bail, ensure, Result};
use md5::Md5;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    net::ToSocketAddrs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Condvar, Mutex,
    },
    thread,
    time::Duration,
};
use url::Url;

use crate::models::Asset;
use nowsub_state::log;

const BLOCK: u64 = 4 * 1024 * 1024;
pub type Report<'a> = &'a (dyn Fn(String) + Sync);
pub type Progress<'a> = &'a (dyn Fn(&'static str, u64) + Sync);

pub fn present(root: &Path, models: &[Asset]) -> bool {
    models
        .iter()
        .all(|item| fs::metadata(root.join(item.path)).is_ok_and(|x| x.len() == item.size))
}

pub fn run(root: &Path, models: &[Asset], report: Report<'_>, cancel: &AtomicBool) -> Result<()> {
    run_with_progress(root, models, report, cancel, &|_, _| {})
}

pub fn run_with_progress(
    root: &Path,
    models: &[Asset],
    report: Report<'_>,
    cancel: &AtomicBool,
    progress: Progress<'_>,
) -> Result<()> {
    fs::create_dir_all(root)?;
    let guard = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(".download.lock"))?;
    fs2::FileExt::try_lock_exclusive(&guard)
        .map_err(|_| anyhow!("模型正在由另一个 NowSub 实例下载"))?;
    download_batch(root, models, report, cancel, progress, None)
}

pub fn cached_path(state: &Path, model: &Asset) -> Option<PathBuf> {
    if model.hash.is_empty() {
        return None;
    }
    let index = nowsub_state::get(state, "assets")?;
    let md5 = index[model.hash].as_str()?;
    if md5.len() != 32 || !md5.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let path = state.join("assets").join(md5);
    fs::metadata(&path)
        .is_ok_and(|entry| entry.is_file() && entry.len() == model.size)
        .then_some(path)
}

pub fn present_cached(state: &Path, models: &[Asset]) -> bool {
    models.iter().all(|asset| cached_path(state, asset).is_some())
}

fn cache_lock(state: &Path, cancel: &AtomicBool) -> Result<File> {
    fs::create_dir_all(state.join("assets"))?;
    let guard = OpenOptions::new().create(true).truncate(false).read(true).write(true)
        .open(state.join(".assets-lock"))?;
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), "模型下载已取消");
        match fs2::FileExt::try_lock_exclusive(&guard) {
            Ok(()) => return Ok(guard),
            Err(error) if error.kind() == fs2::lock_contended_error().kind() => {
                thread::sleep(Duration::from_millis(30));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub fn run_cached(
    state: &Path, models: &[Asset], report: Report<'_>,
    cancel: &AtomicBool, progress: Progress<'_>,
) -> Result<()> {
    let _guard = cache_lock(state, cancel)?;
    download_batch(&state.join("assets"), models, report, cancel, progress, Some(state))
}

pub fn remove_cached(state: &Path, models: &[Asset], cancel: &AtomicBool) -> Result<()> {
    let _guard = cache_lock(state, cancel)?;
    for model in models {
        if let Some(path) = cached_path(state, model) {
            fs::remove_file(path)?;
        }
    }
    nowsub_state::edit(state, |config| {
        let Some(index) = config.get_mut("assets").and_then(Value::as_object_mut) else {
            return false;
        };
        let old = index.len();
        for model in models {
            index.remove(model.hash);
        }
        index.len() != old
    })?;
    Ok(())
}

fn save_cached(state: &Path, source: &Path, model: &Asset, md5: &str) -> Result<()> {
    let path = state.join("assets").join(md5);
    if source != path {
        fs::rename(source, &path)?;
    }
    nowsub_state::edit(state, |config| {
        let index = config.entry("assets").or_insert_with(|| json!({}));
        if !index.is_object() {
            *index = json!({});
        }
        let index = index.as_object_mut().unwrap();
        if index.get(model.hash).and_then(Value::as_str) == Some(md5) {
            return false;
        }
        index.insert(model.hash.into(), json!(md5));
        true
    })?;
    Ok(())
}

fn download_batch(
    root: &Path, models: &[Asset], report: Report<'_>, cancel: &AtomicBool,
    progress: Progress<'_>, cached: Option<&Path>,
) -> Result<()> {
    for batch in models.chunks(2) {
        thread::scope(|scope| {
            let work: Vec<_> = batch
                .iter()
                .map(|asset| scope.spawn(move || install(root, asset, report, cancel, progress, cached)))
                .collect();
            for worker in work {
                worker.join().map_err(|_| anyhow!("模型下载任务中断"))??;
            }
            Ok::<_, anyhow::Error>(())
        })?;
    }
    Ok(())
}

fn verified_md5(path: &Path, model: &Asset, cancel: &AtomicBool) -> Result<Option<String>> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if file.metadata()?.len() != model.size {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    let mut md5 = Md5::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), "模型下载已取消");
        let size = file.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        hash.update(&buffer[..size]);
        md5.update(&buffer[..size]);
    }
    let digest = format!("{:x}", hash.finalize());
    let ok = model.hash.is_empty() || digest == model.hash;
    Ok(ok.then(|| format!("{:x}", md5.finalize())))
}

fn install(
    root: &Path,
    model: &Asset,
    report: Report<'_>,
    cancel: &AtomicBool,
    progress: Progress<'_>,
    cached: Option<&Path>,
) -> Result<()> {
    let advance = |bytes| progress(model.path, bytes);
    let asset = model.path;
    let tag = model.hash.get(..12).unwrap_or("no-hash");
    let target = if let Some(state) = cached {
        if let Some(path) = cached_path(state, model) {
            if let Some(md5) = verified_md5(&path, model, cancel)? {
                save_cached(state, &path, model, &md5)?;
                advance(model.size);
                log::info("download", format_args!("cache_verified asset={asset} sha256_prefix={tag}"));
                return Ok(());
            }
        }
        root.join(model.hash)
    } else {
        root.join(model.path)
    };
    if cached.is_none() && verified_md5(&target, model, cancel)?.is_some() {
        advance(model.size);
        log::info("download", format_args!("cache_verified asset={asset} sha256_prefix={tag}"));
        report(format!("模型已通过校验：{}", model.path));
        return Ok(());
    }
    log::info("download", format_args!("started asset={asset} sha256_prefix={tag} bytes={} sources={}", model.size, model.sources.len()));
    ensure!(
        !model.sources.is_empty(),
        "缺少匹配的模型下载源：{}",
        model.path
    );
    fs::create_dir_all(target.parent().unwrap())?;
    let stage = target.with_file_name(format!(
        ".{}.partial",
        target.file_name().unwrap().to_string_lossy()
    ));
    let started = std::time::Instant::now();
    let finish = |md5: &str, mode: &str| {
        if let Some(state) = cached {
            save_cached(state, &stage, model, md5)?;
        } else {
            fs::rename(&stage, &target)?;
        }
        advance(model.size);
        log::info("download", format_args!("verified asset={asset} sha256_prefix={tag} mode={mode} elapsed_ms={}", started.elapsed().as_millis()));
        Ok::<_, anyhow::Error>(())
    };
    let result = (|| {
        if ranges(model, &stage, report, cancel, &advance)? {
            if let Some(md5) = verified_md5(&stage, model, cancel)? {
                return finish(&md5, "range");
            }
            log::warn("download", format_args!("range_checksum_failed asset={asset} sha256_prefix={tag}"));
        }
        log::info("download", format_args!("full_file_fallback asset={asset} sha256_prefix={tag}"));
        // 校验失败时用同一来源重取整份，避免继续混用有误的分块。
        for url in &model.sources {
            ensure!(!cancel.load(Ordering::Relaxed), "模型下载已取消");
            advance(0);
            if whole(model, url, &stage, cancel, &advance).is_ok() {
                if let Some(md5) = verified_md5(&stage, model, cancel)? {
                    return finish(&md5, "whole");
                }
            }
        }
        bail!("所有下载源均未能提供通过校验的模型：{}", model.path);
    })();
    if result.is_err() {
        let _ = fs::remove_file(stage);
        if cancel.load(Ordering::Relaxed) {
            log::info("download", format_args!("cancelled asset={asset} sha256_prefix={tag}"));
        } else {
            log::error("download", format_args!("failed asset={asset} sha256_prefix={tag}"));
        }
    }
    result
}

pub(crate) fn configured_proxy(url: &Url) -> Option<ureq::Proxy> {
    let host = url.host_str()?;
    let direct = std::env::var("NO_PROXY").unwrap_or_default();
    if direct.split(',').map(str::trim).any(|rule| {
        rule == "*" || host.eq_ignore_ascii_case(rule) || (rule.starts_with('.') && host.ends_with(rule))
    }) {
        return None;
    }
    ["HTTPS_PROXY", "ALL_PROXY"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find_map(|value| ureq::Proxy::new(&value).ok())
}

fn agent(slot: usize, time: Duration, source: &str) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout(time)
        .timeout_connect(Duration::from_secs(5))
        .redirects(5)
        .resolver(move |host: &str| {
            let mut choices: Vec<_> = host.to_socket_addrs()?.collect();
            let count = choices.len();
            if count > 0 {
                choices.rotate_left(slot % count);
            }
            Ok(choices)
        });
    if let Some(proxy) = Url::parse(source).ok().as_ref().and_then(configured_proxy) {
        builder = builder.proxy(proxy);
    }
    builder.build()
}

fn range(agent: &ureq::Agent, source: &str, size: u64, start: u64, len: u64) -> Result<Vec<u8>> {
    let end = start + len - 1;
    let mut url = Url::parse(source)?;
    url.set_query(Some(&format!("nowsub_range={start}-{end}")));
    let response = agent
        .get(url.as_str())
        .set("Range", &format!("bytes={start}-{end}"))
        .call()?;
    let full = start == 0 && len == size && response.status() == 200;
    let partial = response.status() == 206
        && response.header("Content-Range") == Some(&format!("bytes {start}-{end}/{size}"));
    ensure!(full || partial, "下载源未返回请求的字节范围");
    let mut bytes = Vec::with_capacity(len as usize);
    response
        .into_reader()
        .take(len + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == len, "下载块长度不符");
    Ok(bytes)
}

fn ranges(
    model: &Asset,
    target: &Path,
    report: Report<'_>,
    cancel: &AtomicBool,
    advance: &(dyn Fn(u64) + Sync),
) -> Result<bool> {
    let count = model.size.div_ceil(BLOCK) as usize;
    if count == 1 {
        let (sender, incoming) = std::sync::mpsc::channel();
        for source in &model.sources {
            let source = source.clone();
            let sender = sender.clone();
            let size = model.size;
            let hash = model.hash;
            thread::spawn(move || {
                let routes = agent(0, Duration::from_secs(12), &source);
                if let Ok(bytes) = range(&routes, &source, size, 0, size) {
                    if format!("{:x}", Sha256::digest(&bytes)) == hash {
                        let _ = sender.send(bytes);
                    }
                }
            });
        }
        drop(sender);
        while !cancel.load(Ordering::Relaxed) {
            match incoming.recv_timeout(Duration::from_millis(100)) {
                Ok(bytes) => {
                    fs::write(target, bytes)?;
                    return Ok(true);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        return Ok(false);
    }
    let file = File::create(target)?;
    file.set_len(model.size)?;
    let pending = Mutex::new(((0..count).collect::<VecDeque<_>>(), 0_usize));
    let changed = Condvar::new();
    let writer = Mutex::new(file);
    let completed = AtomicU64::new(0);
    let reported = Mutex::new(0);
    thread::scope(|scope| {
        let worker = |source: &str, slot| -> Result<()> {
            let agent = agent(slot, Duration::from_secs(16), source);
            let mut failures = 0;
            loop {
                let index = {
                    let mut state = pending.lock().unwrap();
                    loop {
                        if cancel.load(Ordering::Relaxed) {
                            return Ok(());
                        }
                        if let Some(index) = state.0.pop_front() {
                            state.1 += 1;
                            break index;
                        }
                        // 保留已连通的来源，接手其它来源最后退回的分块。
                        if state.1 == 0 {
                            return Ok(());
                        }
                        state = changed
                            .wait_timeout(state, Duration::from_millis(100))
                            .unwrap()
                            .0;
                    }
                };
                let start = index as u64 * BLOCK;
                let length = BLOCK.min(model.size - start);
                let bytes = match range(&agent, source, model.size, start, length) {
                    Ok(bytes) => bytes,
                    _ => {
                        let mut state = pending.lock().unwrap();
                        state.0.push_back(index);
                        state.1 -= 1;
                        changed.notify_all();
                        failures += 1;
                        if failures == 2 {
                            return Ok(());
                        }
                        continue;
                    }
                };
                failures = 0;
                let written = {
                    let mut file = writer.lock().unwrap();
                    file.seek(SeekFrom::Start(start))
                        .and_then(|_| file.write_all(&bytes))
                };
                pending.lock().unwrap().1 -= 1;
                changed.notify_all();
                written?;
                let bytes = completed.fetch_add(length, Ordering::Relaxed) + length;
                let mut last = reported.lock().unwrap();
                if bytes > *last && (bytes == model.size || bytes - *last >= 8 * BLOCK) {
                    *last = bytes;
                    advance(bytes);
                    let done = bytes.div_ceil(BLOCK);
                    report(format!("{} {done}/{count} 块", model.path));
                }
            }
        };
        let mut workers = Vec::new();
        for source in &model.sources {
            for slot in 0..2 {
                workers.push(scope.spawn(move || worker(source, slot)));
            }
        }
        for work in workers {
            work.join().map_err(|_| anyhow!("下载线程中断"))??;
        }
        Ok::<_, anyhow::Error>(())
    })?;
    Ok(completed.load(Ordering::Relaxed) == model.size)
}

fn whole(
    model: &Asset,
    source: &str,
    target: &Path,
    cancel: &AtomicBool,
    advance: &dyn Fn(u64),
) -> Result<()> {
    let agent = agent(0, Duration::from_secs(240), source);
    let mut url = Url::parse(source)?;
    url.set_query(Some("nowsub_download=complete"));
    let response = agent.get(url.as_str()).call()?;
    ensure!(response.status() == 200, "未返回完整模型");
    let mut reader = response.into_reader().take(model.size + 1);
    let mut file = File::create(target)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut total = 0;
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), "模型下载已取消");
        let size = reader.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        let last = total;
        total += size as u64;
        ensure!(total <= model.size, "模型超过预期大小");
        file.write_all(&buffer[..size])?;
        if total / (8 * BLOCK) > last / (8 * BLOCK) {
            advance(total);
        }
    }
    ensure!(total == model.size, "模型长度不符");
    Ok(())
}
