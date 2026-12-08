use anyhow::{ensure, Context, Result};
use libloading::Library;
use nowsub_module_api::{Bytes, Handle, ABI};
use std::{mem::size_of, path::PathBuf};

pub fn folder(args: &crate::cli::Args) -> Result<PathBuf> {
    match &args.runtime {
        Some(path) => Ok(path.canonicalize()?),
        None => Ok(std::env::current_exe()?
            .parent()
            .context("没有程序目录")?
            .to_path_buf()),
    }
}

/// 只从显式的本机运行目录加载，远程 API 不能指定 DLL 路径。
pub unsafe fn load<T>(
    args: &crate::cli::Args,
    name: &str,
    category: &str,
    symbol: &[u8],
) -> Result<(Library, *const T)> {
    ensure!(
        !name.is_empty()
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "无效模块名"
    );
    let runtime = folder(args)?;
    let filename = format!("{name}.{category}.nowsub");
    let bundled = runtime.join("modules").join(&filename);
    let path = if category == "tr" && name == "local" && bundled.is_file() {
        bundled
    } else if category == "tr" {
        std::env::var_os("NOWSUB_STATE_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or(runtime)
            .join("modules")
            .join(filename)
    } else {
        runtime.join("modules").join(filename)
    };
    let library =
        Library::new(&path).with_context(|| format!("无法加载模块 {}", path.display()))?;
    let entry = library.get::<unsafe extern "C" fn() -> *const T>(symbol)?;
    let api = entry();
    ensure!(!api.is_null(), "缺少模块描述");
    let head = api.cast::<usize>();
    let version = head.add(1).cast::<u32>();
    ensure!(
        *head >= size_of::<T>() && *version == ABI,
        "模块接口版本不兼容"
    );
    Ok((library, api))
}

/// 模块输出由调用方复制，模块不向调用方移交内存所有权。
pub unsafe extern "C" fn collect(context: Handle, bytes: Bytes) {
    if bytes.len <= 64 * 1024 && (bytes.len == 0 || !bytes.data.is_null()) {
        (*(context.cast::<Vec<u8>>())).extend_from_slice(bytes.as_slice());
    }
}
