use std::{
    fmt::Display,
    fs::{self, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};
use time::OffsetDateTime;

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const RETAIN_BYTES: u64 = 1024 * 1024;
static SINK: OnceLock<(PathBuf, &'static str)> = OnceLock::new();

pub fn init(root: &Path, process: &'static str) {
    if fs::create_dir_all(root).is_ok()
        && SINK.set((root.join("nowsub.log"), process)).is_ok()
    {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            if let Some(location) = panic.location() {
                let name = Path::new(location.file()).file_name().and_then(|file| file.to_str()).unwrap_or("?");
                error("lifecycle", format_args!("panic file={name} line={}", location.line()));
            } else {
                error("lifecycle", "panic");
            }
            previous(panic);
        }));
    }
}

pub fn info(area: &'static str, message: impl Display) {
    record("INFO", area, message);
}

pub fn warn(area: &'static str, message: impl Display) {
    record("WARN", area, message);
}

pub fn error(area: &'static str, message: impl Display) {
    record("ERROR", area, message);
}

fn record(level: &str, area: &str, message: impl Display) {
    let Some((path, process)) = SINK.get() else { return };
    let now = OffsetDateTime::now_utc();
    let message = message.to_string().replace(['\r', '\n'], " ");
    let line = format!(
        "{}T{:02}:{:02}:{:02}.{:03}Z {level} {process}/{} {area} {message}\n",
        now.date(), now.hour(), now.minute(), now.second(), now.millisecond(), std::process::id()
    );
    // 日志不可写时不能影响识别和界面，不在音频回调或逐帧渲染里调用。
    let _ = append(path, line.as_bytes());
}

fn append(path: &Path, line: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    // 桌面和识别服务都写同一文件，追加和容量回收共用文件锁。
    fs2::FileExt::lock_exclusive(&file)?;
    let len = file.seek(SeekFrom::End(0))?;
    if len.saturating_add(line.len() as u64) > MAX_BYTES {
        file.seek(SeekFrom::Start(len.saturating_sub(RETAIN_BYTES)))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        let start = tail.iter().position(|byte| *byte == b'\n').map_or(tail.len(), |i| i + 1);
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&tail[start..])?;
        file.set_len((tail.len() - start) as u64)?;
    }
    file.write_all(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_log_compacts_and_preserves_complete_lines() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("nowsub-log-{}.log", std::process::id()));
        let initial = "过往记录\n".repeat(MAX_BYTES as usize / "过往记录\n".len() + 1);
        fs::write(&path, initial)?;
        std::thread::scope(|scope| {
            let desktop = scope.spawn(|| append(&path, b"desktop: started\n"));
            let service = scope.spawn(|| append(&path, b"service: started\n"));
            desktop.join().unwrap()?;
            service.join().unwrap()
        })?;
        let contents = fs::read_to_string(&path)?;
        fs::remove_file(&path)?;
        assert!(contents.len() > 100 && contents.len() < MAX_BYTES as usize);
        assert!(contents.lines().all(|line| matches!(line, "过往记录" | "desktop: started" | "service: started")));
        assert_eq!(contents.lines().filter(|line| line.ends_with(": started")).count(), 2);
        Ok(())
    }
}
