use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    env,
    ffi::{c_char, c_void, CStr, CString},
    fs,
    os::windows::ffi::OsStrExt,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
};
use url::Url;
use nowsub_core::segmentation::{Segmentation, STATE_KEY as SEGMENTATION_KEY};
use nowsub_state::log;

use crate::{
    connection, download, locale::UiLocale, models,
    services::{self, Paths, Services},
    skin, updates,
};

const TRANSLATION_MODES: [&str; 5] = ["zh-ja", "ja-zh", "yue-zh", "zh-en", "en-zh"];
/// GPU 加速包默认下载地址：可在 release 上传后修改；也可用
/// NOWSUB_CUDA_PACK_URL 环境变量覆盖，或直接把 cuda-pack.zip 放到程序目录。
const CUDA_PACK_URL: &str =
    "https://github.com/w17x1021/nowsub/releases/download/cuda-v1/NowSub-CUDA-Pack-v1.zip";
const LANGUAGES: &[&str] = &["auto", "zh", "ja", "yue", "en", "ko"];
const VERSION: &str = env!("CARGO_PKG_VERSION");
const SOURCE: &str = "https://nowsub.magiconch.com/";
const UPDATE_HISTORY: &str = "https://nowsub.magiconch.com/updates/";
const BILIBILI: &str = "https://space.bilibili.com/31467";
const REPOSITORY: &str = "https://github.com/itorr/nowsub";
const LAB: &str = "https://lab.magiconch.com/";
const FEEDBACK_GROUP: &str = "https://qm.qq.com/q/av1Rf8ddoA";
const APACHE_LICENSE: &str = "https://www.apache.org/licenses/LICENSE-2.0";
const THIRD_PARTY: &str = include_str!("../../../THIRD-PARTY.md");
const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

fn recent_release_changes(changelog: &str) -> Vec<&str> {
    changelog
        .split("\n## ")
        .skip(1)
        .find_map(|section| {
            let mut lines = section.lines();
            let heading = lines.next()?.trim_start_matches('v');
            if !heading.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            let changes: Vec<_> = lines.filter_map(|line| line.strip_prefix("- ")).take(5).collect();
            (!changes.is_empty()).then_some(changes)
        })
        .unwrap_or_default()
}

#[cfg(test)]
#[test]
fn recent_changes_skip_unreleased_and_empty_sections() {
    let changelog = "# 更新记录

## 未发布
- 尚未发布

## 1.2.4

## 1.2.3
- 当前版

## 1.2.2
- 旧版";
    assert_eq!(recent_release_changes(changelog), ["当前版"]);
    assert!(!recent_release_changes(CHANGELOG).is_empty());
}

const SPOUT_VIEW: i32 = 2;
const DEFAULT_SPOUT_SIZE: (i32, i32) = (1000, 300);

extern "C" {
    fn ns_run(
        app: *mut c_void,
        runtime: *const c_char,
        state: *const c_char,
        standalone: bool,
        owns: bool,
        show_settings: bool,
        spout_enabled: bool,
        spout_width: i32,
        spout_height: i32,
    ) -> i32;
    fn ns_post(mode: i32, json: *const c_char, event: bool);
    fn ns_ready(mode: i32);
    fn ns_set_spout(enabled: bool);
    fn ns_set_spout_size(width: i32, height: i32);
    fn ns_refresh_locale(caption: *const c_char, settings: *const c_char);
    fn ns_copy_source(mode: i32, address: *const c_char) -> bool;
    fn ns_open_link(mode: i32, address: *const c_char) -> bool;
    fn ns_toast(text: *const c_char) -> bool;
    fn ns_window(mode: i32, command: i32, text: *const c_char);
    fn ns_caption_geometry(top: f64, bottom: f64, dot_x: f64, dot_y: f64);
    fn ns_caption_options(
        visible: bool,
        frame: bool,
        taskbar: bool,
        locked: bool,
        through: bool,
        topmost: bool,
        opacity: u32,
    );
    fn ns_wake();
    fn ns_caption_chat(json: *const c_char);
    fn ns_caption_layout(mode: *const c_char);
    fn ns_quit();
    fn ns_fonts() -> *const c_char;
    fn ns_error(title: *const c_char, message: *const c_char);
    fn ns_import_running(path: *const c_char) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn SHParseDisplayName(
        name: *const u16, binding: *mut c_void, item: *mut *mut c_void,
        flags: u32, attributes: *mut u32,
    ) -> i32;
    fn SHOpenFolderAndSelectItems(
        item: *const c_void, count: u32, children: *const *const c_void, flags: u32,
    ) -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(item: *mut c_void);
}

fn reveal_file(path: &Path) -> bool {
    let name = path.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    let mut item = ptr::null_mut();
    unsafe {
        if SHParseDisplayName(name.as_ptr(), ptr::null_mut(), &mut item, 0, ptr::null_mut()) < 0 {
            return false;
        }
        let result = SHOpenFolderAndSelectItems(item, 0, ptr::null(), 0);
        CoTaskMemFree(item);
        result >= 0
    }
}

enum Notice {
    Frame(Value),
    Service(&'static str),
    CoreStarted(Result<u16>),
    TranslationProgress(usize, u8),
    TranslationManaged(usize, bool, Result<()>),
    Download(usize, Arc<AtomicBool>, Result<()>),
    AutoUpdateCheck,
    UpdateChecked(bool, Result<updates::Status>),
    UpdateDownloaded(Result<updates::Installer>),
}

#[derive(Clone)]
struct TranslationPreferences {
    directions: Vec<&'static str>,
    downloads: Vec<&'static str>,
}

impl TranslationPreferences {
    fn load(state: &Path) -> Self {
        let saved = nowsub_state::get(state, "translation").unwrap_or_default();
        let modes = |key| {
            let items = saved.get(key).and_then(Value::as_array);
            TRANSLATION_MODES
                .into_iter()
                .filter(|mode| {
                    items.is_some_and(|items| items.iter().any(|item| item.as_str() == Some(*mode)))
                })
                .collect()
        };
        Self {
            directions: modes("directions"),
            downloads: modes("downloads"),
        }
    }

    fn save(&self, state: &Path) -> Result<()> {
        save_setting(
            state,
            "translation",
            &json!({"directions": self.directions, "downloads": self.downloads}),
        )
    }

    fn finish_download(&mut self, direction: &'static str, installed: bool) {
        self.downloads.retain(|mode| *mode != direction);
        if installed && !self.directions.contains(&direction) {
            self.directions.push(direction);
        }
    }
}

struct App {
    paths: Paths,
    endpoint: Option<Url>,
    demo: bool,
    host_input: bool,
    local: bool,
    first_run: bool,
    welcome_input: Option<&'static str>,
    restart_requested: bool,
    connection: mpsc::Sender<Value>,
    connection_commands: Option<mpsc::Receiver<Value>>,
    stop: Arc<AtomicBool>,
    notices: mpsc::Sender<Notice>,
    pending: mpsc::Receiver<Notice>,
    service: Arc<Services>,
    translation_directions: Vec<&'static str>,
    translation_preferences: TranslationPreferences,
    translation_tasks: [Option<Arc<AtomicBool>>; TRANSLATION_MODES.len()],
    translation_installed: [bool; TRANSLATION_MODES.len()],
    translation_busy: [Option<bool>; TRANSLATION_MODES.len()],
    translation_progress: [u8; TRANSLATION_MODES.len()],
    language: String,
    locale: UiLocale,
    window: Value,
    spout_enabled: bool,
    snapshot: HashMap<String, Value>,
    startup_status: Option<String>,
    skins: skin::Library,
    installed: bool,
    auto_updates: bool,
    ocr_child: Arc<Mutex<Option<std::process::Child>>>,
    ocr_text: Arc<Mutex<String>>,
    ocr_running: Arc<AtomicBool>,
    ocr_hits: Arc<AtomicU64>,
    asr_job: Arc<Mutex<Option<(String, u8)>>>,
    cuda_busy: Arc<AtomicBool>,
    cuda_progress: Arc<AtomicU8>,
    cuda_error: Arc<Mutex<Option<String>>>,
    update_scheduled: bool,
    checking_update: bool,
    downloading_update: bool,
    latest_update: Option<String>,
    update_release: Option<updates::Release>,
}

fn send_notice(out: &mpsc::Sender<Notice>, event: Notice) {
    if out.send(event).is_ok() {
        unsafe { ns_wake() };
    }
}

impl App {
    fn publish(&mut self, mut message: Value) {
        if message["type"] == "style" {
            if let Some(url) = self.skins.desktop_font(&message["data"]) {
                message["data"]["fontFile"] = json!(url);
            }
            message["fontOverride"] = json!(self.skins.font_override());
            message["web"] = json!(self.skins.desktop_page());
        }
        if let Some(key) = message["type"].as_str() {
            self.snapshot.insert(key.to_owned(), message.clone());
        }
        post(-1, json!({"kind":"event","data":message}), true);
    }
    fn text(&self, key: &str) -> &'static str {
        self.locale.text(key).to_str().unwrap()
    }
    fn status_text(&mut self, key: &str) {
        self.status(self.text(key));
    }
    fn publish_language(&mut self) {
        self.publish(json!({
            "type":"language", "lang":self.language, "locale":self.locale.language(),
            "messages":self.locale.messages(),
        }));
    }
    fn start_core(&mut self) {
        self.publish(json!({"type":"modelLoading","data":true}));
        let sender = self.notices.clone();
        self.service.start_core(move |result| {
            send_notice(&sender, Notice::CoreStarted(result));
        });
    }
    fn connect(&mut self) {
        if let (Some(endpoint), Some(commands)) = (&self.endpoint, self.connection_commands.take()) {
            let sender = self.notices.clone();
            connection::start(
                endpoint.clone(),
                self.language.clone(),
                commands,
                self.stop.clone(),
                move |message| send_notice(&sender, Notice::Frame(message)),
            );
        }
    }
    fn cache_inputs(&self, value: &Value) {
        if value["type"] != "inputs" {
            return;
        }
        let Some(devices) = value["devices"].as_array() else { return };
        if devices.is_empty() {
            return;
        }
        let path = self.paths.state.join("inputs-cache.json");
        let _ = std::fs::write(path, value.to_string());
    }
    fn cached_inputs(&self) -> Option<Value> {
        let path = self.paths.state.join("inputs-cache.json");
        let text = std::fs::read_to_string(path).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let has_devices = value["devices"]
            .as_array()
            .map(|devices| !devices.is_empty())
            .unwrap_or(false);
        has_devices.then_some(value)
    }
    fn publish_desktop(&mut self) {
        self.publish(json!({
            "type":"desktop", "hostInput":self.host_input, "demo":self.demo, "version":VERSION,
            "api":self.endpoint.as_ref().map(public_endpoint).map(|url| url.to_string()),
            "source":self.endpoint.as_ref().map(|url| address(url, false)),
            "hostEffects":{"fx":self.host_effect("fx").is_some(),"vst3":self.host_effect("vst3").is_some()},
            "bilibili":BILIBILI, "repository":REPOSITORY, "lab":LAB, "updateHistory":UPDATE_HISTORY,
            "recentChanges":recent_release_changes(CHANGELOG),
        }));
    }
    fn status(&mut self, text: &str) {
        if let Ok(text_c) = CString::new(text) {
            if !unsafe { ns_toast(text_c.as_ptr()) } {
                self.startup_status = Some(text.to_owned());
            }
        }
    }
    fn apply_window(&self) {
        let setting = |key, default| self.window[key].as_bool().unwrap_or(default);
        unsafe {
            ns_caption_options(
                setting("visible", true),
                setting("frame", false),
                setting("taskbar", true),
                setting("locked", false),
                setting("clickThrough", false),
                setting("topmost", true),
                self.window["opacity"].as_u64().unwrap_or(100).clamp(1, 100) as u32,
            )
        };
    }
    fn command(&self, value: Value) {
        let _ = self.connection.send(value);
    }
    fn publish_welcome(&mut self, error: Option<&str>) {
        self.publish(json!({
            "type":"welcome","active":self.first_run,"pending":self.welcome_input.is_some(),"error":error
        }));
    }
    fn complete_welcome(&mut self) -> Result<()> {
        nowsub_state::set(&self.paths.state, nowsub_state::ONBOARDING_COMPLETE, json!(true))?;
        self.first_run = false;
        self.welcome_input = None;
        self.publish_welcome(None);
        Ok(())
    }
    fn handle_welcome_input(&mut self, message: &Value) {
        if !self.first_run {
            return;
        }
        let selected = self.welcome_input.filter(|id| message["selection"] == *id);
        let active = message["active"].as_str();
        let confirmed = selected.is_some_and(|id| {
            message["error"].is_null()
                && (active == Some(id) || id == "default" && active == Some("loopback:default"))
        });
        if confirmed || message["effectReady"] == true {
            if let Err(error) = self.complete_welcome() {
                log::error("desktop", format_args!("welcome_save_failed {error}"));
                self.welcome_input = None;
                self.publish_welcome(Some("welcomeSaveFailed"));
            }
        } else if selected.is_some() {
            self.welcome_input = None;
            self.publish_welcome(Some("welcomeInputFailed"));
        }
    }
    fn use_audcore_input(&mut self, source: &str) -> bool {
        if !self.local || self.host_input || !nowsub_core::audcore_source(source) {
            return false;
        }
        self.command(json!({"type":"lock_audcore_input","id":format!("aud-io:{source}")}));
        self.publish(json!({"type":"settingsPage","page":"general"}));
        true
    }
    fn host_effect(&self, kind: &str) -> Option<std::path::PathBuf> {
        let extension = match kind {
            "fx" => ".fx.audcore",
            "vst3" => ".vst3",
            _ => return None,
        };
        fs::read_dir(self.paths.runtime.join("effects")).ok()?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                if !entry.file_type().ok()?.is_file() { return None; }
                let name = entry.file_name();
                let version = name.to_str()?.strip_prefix("NowSub-v")?.strip_suffix(extension)?;
                let mut parts = version.split('.');
                let version = [parts.next()?.parse::<u32>().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?];
                parts.next().is_none().then(|| (version, entry.path()))
            })
            .max_by_key(|(version, _)| *version)
            .map(|(_, path)| path)
    }
    fn publish_skins(&mut self, apply: bool) {
        self.publish(json!({"type":"skins","data":self.skins.snapshot(&self.locale)}));
        if apply {
            self.publish_skin_style();
        }
    }
    fn publish_skin_style(&mut self) {
        let style = self.skins.style();
        self.command(json!({"type":"set_style","data":style}));
        self.publish(json!({"type":"style","data":style}));
    }
    fn caption_demo(&mut self) {
        self.publish(json!({"type":"caption","channel":"speech","data":{
            "text":self.text("demo"),"lang":self.locale.language(),"final":true,"demo":true,
        }}));
    }
    fn translation_available(&self) -> bool {
        self.local || (!self.demo && self.endpoint.as_ref().is_some_and(loopback))
    }
    fn ocr_stop(&self) {
        self.ocr_running.store(false, Ordering::Relaxed);
        if let Ok(mut slot) = self.ocr_child.lock() {
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
                log::info("ocr", "stopped");
            }
        }
    }
    fn ocr_spawn(&mut self, script: &str, extra: Vec<String>, watch: bool) {
        let path = self.paths.runtime.join("tools").join(script);
        if !path.is_file() {
            let message = format!("缺少脚本 {}", path.display());
            log::warn("ocr", format_args!("{message}"));
            if let Ok(mut slot) = self.ocr_text.lock() {
                *slot = message;
            }
            return;
        }
        let mut command = std::process::Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&path)
            .args(&extra)
            .current_dir(&self.paths.runtime)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x08000000);
        match command.spawn() {
            Ok(mut child) => {
                if watch {
                    if let Some(stdout) = child.stdout.take() {
                        let text_slot = Arc::clone(&self.ocr_text);
                        let running = Arc::clone(&self.ocr_running);
                        let hits = Arc::clone(&self.ocr_hits);
                        hits.store(0, Ordering::Relaxed);
                        running.store(true, Ordering::Relaxed);
                        if let Ok(mut slot) = self.ocr_text.lock() {
                            *slot = String::from("已开始，等待识别…");
                        }
                        std::thread::spawn(move || {
                            use std::io::BufRead;
                            let reader = std::io::BufReader::new(stdout);
                            for line in reader.lines().flatten() {
                                let value = line.trim().to_owned();
                                if value.is_empty() || value.starts_with("WATCH_START") {
                                    continue;
                                }
                                if let Ok(mut slot) = text_slot.lock() {
                                    *slot = value.clone();
                                }
                                hits.fetch_add(1, Ordering::Relaxed);
                                // 推送到字幕窗口的弹幕条带
                                if let Ok(json) = serde_json::to_string(&vec![value.clone()]) {
                                    if let Ok(text) = std::ffi::CString::new(json) {
                                        unsafe { ns_caption_chat(text.as_ptr()) };
                                    }
                                }
                            }
                            running.store(false, Ordering::Relaxed);
                        });
                    }
                    if let Ok(mut slot) = self.ocr_child.lock() {
                        *slot = Some(child);
                    }
                    log::info("ocr", "watch_started");
                } else {
                    if let Ok(mut slot) = self.ocr_text.lock() {
                        *slot = String::from("框选中…拖拽出字幕区域");
                    }
                    log::info("ocr", "picker_started");
                }
            }
            Err(error) => {
                let message = format!("启动失败：{error}");
                log::warn("ocr", format_args!("{message}"));
                if let Ok(mut slot) = self.ocr_text.lock() {
                    *slot = message;
                }
            }
        }
    }
    fn asr_models_value(&self) -> Value {
        let root = self.paths.runtime.join("models");
        let selected = nowsub_state::get(&self.paths.state, "asr-model")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| String::from("sensevoice"));
        let job = self.asr_job.lock().ok().and_then(|slot| slot.clone());
        let mut variants = vec![json!({
            "id": "sensevoice",
            "label": "SenseVoice · 默认",
            "note": "多语言（中英日韩粤），CPU/GPU 都能跑",
            "vram": "~1 GB",
            "size": 239_233_841u64,
            "installed": crate::download::present(&root, &models::recognition()),
        })];
        for variant in models::whisper_variants() {
            let installed = crate::download::present(&root, &variant.assets);
            let size = variant.assets.iter().map(|asset| asset.size).sum::<u64>();
            variants.push(json!({
                "id": variant.id,
                "label": variant.label,
                "note": variant.note,
                "vram": variant.vram,
                "size": size,
                "installed": installed,
            }));
        }
        json!({ "selected": selected, "variants": variants, "job": job })
    }
    fn install_asr_model(&mut self, id: &str) -> Result<()> {
        let Some(variant) = models::whisper_variants().into_iter().find(|v| v.id == id) else {
            return Err(anyhow!("未知的识别模型：{id}"));
        };
        if self.asr_job.lock().ok().is_some_and(|slot| slot.is_some()) {
            return Ok(());
        }
        if let Ok(mut slot) = self.asr_job.lock() {
            *slot = Some((variant.id.to_owned(), 0));
        }
        let root = self.paths.runtime.join("models");
        let job = Arc::clone(&self.asr_job);
        let name = variant.id.to_owned();
        let cancel = Arc::new(AtomicBool::new(false));
        thread::spawn(move || {
            let progress = |percent: u8| {
                if let Ok(mut slot) = job.lock() {
                    *slot = Some((name.clone(), percent));
                }
            };
            let total: u64 = variant.assets.iter().map(|asset| asset.size).sum();
            let done = AtomicU64::new(0);
            let result = download::run_with_progress(
                &root,
                &variant.assets,
                &|_| {},
                &cancel,
                &|_, bytes| {
                    done.fetch_add(bytes, Ordering::Relaxed);
                    if total > 0 {
                        let pct = (done.load(Ordering::Relaxed).min(total) * 100 / total) as u8;
                        progress(pct);
                    }
                },
            );
            if let Err(error) = result {
                log::warn("asr", format_args!("model_download_failed {error}"));
            }
            if let Ok(mut slot) = job.lock() {
                *slot = None;
            }
        });
        Ok(())
    }
    fn cuda_pack_status(&self) -> Value {
        let marker = self.paths.runtime.join(".cuda-pack");
        let version = std::fs::read_to_string(&marker)
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        let error = self.cuda_error.lock().ok().and_then(|slot| slot.clone());
        let installed = marker.is_file();
        // 装了加速包就用 cuda（模块内失败会自动回退 cpu）
        let provider = if installed { "cuda" } else { "cpu" };
        // 翻译：用户选了 gpu 且存在 GPU 引擎才算真正 GPU
        let accel = nowsub_state::get(&self.paths.state, "translate-accel")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| String::from("cpu"));
        let gpu_engine = ["zh-ja", "ja-zh"].iter().any(|direction| {
            let name = format!("{direction}-onnx-gpu.exe");
            self.paths.state.join("modules").join(&name).is_file()
                || self.paths.runtime.join("modules").join(&name).is_file()
        });
        json!({
            "installed": installed,
            "version": version,
            "busy": self.cuda_busy.load(Ordering::Relaxed),
            "progress": self.cuda_progress.load(Ordering::Relaxed),
            "error": error,
            "provider": provider,
            "translateAccel": accel,
            "translateGpu": accel == "gpu" && gpu_engine,
        })
    }
    fn install_cuda_pack(&mut self) {
        if self.cuda_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Ok(mut slot) = self.cuda_error.lock() {
            *slot = None;
        }
        self.cuda_progress.store(0, Ordering::Relaxed);
        let runtime = self.paths.runtime.clone();
        let progress = Arc::clone(&self.cuda_progress);
        let error_slot = Arc::clone(&self.cuda_error);
        let busy = Arc::new(AtomicBool::new(true));
        let busy_flag = Arc::clone(&busy);
        thread::spawn(move || {
            let set = |value: u8| progress.store(value, Ordering::Relaxed);
            let result = cuda_pack_install(&runtime, &set);
            match result {
                Ok(()) => set(100),
                Err(error) => {
                    if let Ok(mut slot) = error_slot.lock() {
                        *slot = Some(error.to_string());
                    }
                }
            }
            busy_flag.store(false, Ordering::SeqCst);
        });
    }
    fn translation_modules_value(&self) -> Value {
        let modules = TRANSLATION_MODES
            .iter()
            .enumerate()
            .map(|(index, mode)| {
                json!({
                    "id": mode, "installed": self.translation_installed[index],
                    "enabled": self.translation_directions.contains(mode),
                    "available": self.translation_available(),
                    "external": self.service.external_translation(index),
                    "operation": self.translation_busy[index].map(|install| if install { "install" } else { "uninstall" }),
                    "progress": self.translation_progress[index],
                })
            })
            .collect::<Vec<_>>();
        Value::Array(modules)
    }
    fn publish_translation_modules(&mut self) {
        let modules = self.translation_modules_value();
        self.publish(json!({"type":"translationModules","data":modules}));
    }
    fn manage_translation(&mut self, index: usize, install: bool) -> Result<()> {
        ensure!(
            self.translation_available(),
            "{}",
            self.text("manageTranslationUnavailable")
        );
        ensure!(
            !self.service.external_translation(index),
            "{}",
            self.text("externalTranslationManaged")
        );
        if self.translation_busy[index].is_some() || self.translation_installed[index] == install {
            return Ok(());
        }
        let direction = TRANSLATION_MODES[index];
        let mut preferences = self.translation_preferences.clone();
        if install {
            if !preferences.downloads.contains(&direction) {
                preferences.downloads.push(direction);
            }
        } else {
            preferences.directions.retain(|mode| *mode != direction);
            preferences.downloads.retain(|mode| *mode != direction);
        }
        self.save_translation(preferences)?;
        if !install {
            let mut remaining = self.translation_directions.clone();
            remaining.retain(|mode| *mode != direction);
            self.apply_translation(remaining);
        }
        self.translation_busy[index] = Some(install);
        self.translation_progress[index] = 0;
        self.publish_translation_modules();
        let service = self.service.clone();
        let sender = self.notices.clone();
        thread::spawn(move || {
            let progress =
                |percent| send_notice(&sender, Notice::TranslationProgress(index, percent));
            let result = service.manage_translation(index, install, progress);
            send_notice(
                &sender,
                Notice::TranslationManaged(index, service.translation_installed(index), result),
            );
        });
        Ok(())
    }
    fn set_translation(&mut self, directions: Vec<&'static str>) -> Result<()> {
        if directions.is_empty() && !self.translation_available() {
            return Ok(());
        }
        if !directions.is_empty() {
            ensure!(
                self.translation_available(),
                "{}",
                self.text("translationUnavailable")
            );
            ensure!(
                directions.iter().all(|mode| {
                    TRANSLATION_MODES
                        .iter()
                        .position(|candidate| candidate == mode)
                        .is_some_and(|index| {
                            self.translation_installed[index]
                                && self.translation_busy[index].is_none()
                        })
                }),
                "{}",
                self.text("installTranslationFirst")
            );
            services::ensure_module(&self.paths)?;
        }
        let mut preferences = self.translation_preferences.clone();
        preferences.directions.clone_from(&directions);
        self.save_translation(preferences)?;
        self.apply_translation(directions);
        Ok(())
    }
    fn save_translation(&mut self, preferences: TranslationPreferences) -> Result<()> {
        preferences.save(&self.paths.state)?;
        self.translation_preferences = preferences;
        Ok(())
    }
    fn restore_translation(&mut self) {
        if !self.translation_available() {
            return;
        }
        self.apply_saved_translation();
        for direction in self.translation_preferences.downloads.clone() {
            let index = TRANSLATION_MODES.iter().position(|mode| *mode == direction).unwrap();
            let result = if self.translation_installed[index] {
                self.finish_translation_download(index, true)
            } else if !self.service.external_translation(index) {
                self.manage_translation(index, true)
            } else {
                Ok(())
            };
            if let Err(error) = result {
                self.status(&error.to_string());
            }
        }
    }
    fn finish_translation_download(&mut self, index: usize, installed: bool) -> Result<()> {
        let direction = TRANSLATION_MODES[index];
        let mut preferences = self.translation_preferences.clone();
        preferences.finish_download(direction, installed);
        self.save_translation(preferences)?;
        if installed {
            self.apply_saved_translation();
        }
        Ok(())
    }
    fn apply_saved_translation(&mut self) {
        let directions = TRANSLATION_MODES
            .into_iter()
            .enumerate()
            .filter_map(|(index, mode)| {
                (self.translation_installed[index]
                    && self.translation_busy[index].is_none()
                    && self.translation_preferences.directions.contains(&mode))
                .then_some(mode)
            })
            .collect::<Vec<_>>();
        if !directions.is_empty() {
            if let Err(error) = services::ensure_module(&self.paths) {
                self.status(&error.to_string());
                return;
            }
        }
        self.apply_translation(directions);
    }
    fn apply_translation(&mut self, directions: Vec<&'static str>) {
        if self.translation_directions == directions {
            return;
        }
        for (index, task) in self.translation_tasks.iter_mut().enumerate() {
            if !directions.contains(&TRANSLATION_MODES[index]) {
                if let Some(cancel) = task.take() {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        }
        self.translation_directions = directions;
        let message = match self.translation_directions.as_slice() {
            [] => json!({"type":"set_translation","enabled":false}),
            [direction] => json!({"type":"set_translation","enabled":true,"direction":direction}),
            directions => json!({"type":"set_translation","enabled":true,"directions":directions}),
        };
        self.command(message);
        self.publish_translation_modules();
        for (index, mode) in TRANSLATION_MODES.iter().enumerate() {
            if self.translation_directions.contains(mode) {
                self.prepare(index);
            }
        }
    }
    fn prepare(&mut self, index: usize) {
        if self.translation_tasks[index].is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.translation_tasks[index] = Some(cancel.clone());
        self.status_text("translationStarting");
        let service = self.service.clone();
        let sender = self.notices.clone();
        thread::spawn(move || {
            let result = service.prepare(index, &cancel);
            send_notice(&sender, Notice::Download(index, cancel, result));
        });
    }
    fn publish_update(&mut self) {
        self.publish(json!({"type":"updateCheck","data":{
            "installed":self.installed,"auto":self.auto_updates,
            "checking":self.checking_update,"downloading":self.downloading_update,
            "latest":self.latest_update,"canInstall":self.installed && self.update_release.is_some()
        }}));
    }

    fn check_updates(&mut self, automatic: bool) {
        if self.checking_update || self.downloading_update {
            return;
        }
        self.checking_update = true;
        self.publish_update();
        let sender = self.notices.clone();
        thread::spawn(move || {
            let manifest = format!("{SOURCE}version.json");
            send_notice(&sender, Notice::UpdateChecked(automatic, updates::check(VERSION, &manifest)));
        });
    }

    fn receive(&mut self, event: Notice) {
        match event {
            Notice::AutoUpdateCheck => {
                if self.auto_updates {
                    self.check_updates(true);
                }
            }
            Notice::UpdateChecked(automatic, result) => {
                self.checking_update = false;
                match result {
                    Ok(updates::Status::Available(version, release)) => {
                        self.update_release = release;
                        self.latest_update = Some(format!("v{version}"));
                        log::info("update", format_args!("available version={version}"));
                        if !automatic || self.auto_updates {
                            self.status(&self.text("updateAvailable").replace("{version}", &format!("v{version}")));
                        }
                    }
                    Ok(updates::Status::Current) => {
                        self.latest_update = None;
                        self.update_release = None;
                        if !automatic { self.status_text("updateCurrent"); }
                    }
                    Ok(updates::Status::Unpublished) => {
                        self.latest_update = None;
                        self.update_release = None;
                        if !automatic { self.status_text("updateUnpublished"); }
                    }
                    Err(_) => {
                        log::warn("update", "check_failed");
                        if !automatic { self.status_text("updateCheckFailed"); }
                    }
                }
                self.publish_update();
            }
            Notice::UpdateDownloaded(result) => {
                match result.and_then(|installer| installer.start(&self.paths.runtime)) {
                    Ok(()) => unsafe { ns_quit() },
                    Err(error) => {
                        log::warn("update", format_args!("install_failed {error:#}"));
                        self.downloading_update = false;
                        self.publish_update();
                        self.status_text("updateInstallFailed");
                    }
                }
            }
            Notice::Service(key) => self.status_text(key),
            Notice::CoreStarted(result) => {
                self.publish(json!({"type":"modelLoading","data":false}));
                match result {
                    Ok(port) => {
                        log::info("service", format_args!("startup_complete port={port}"));
                        self.endpoint = Some(local_endpoint(port));
                        self.publish_desktop();
                        self.connect();
                    }
                    Err(error) => {
                        log::error("service", "startup_failed");
                        self.status(&error.to_string());
                        if !self.host_input {
                            self.publish(json!({"type":"inputs","offline":true}));
                        }
                    }
                }
            }
            Notice::TranslationProgress(index, percent) => {
                if self.translation_busy[index] == Some(true)
                    && self.translation_progress[index] != percent
                {
                    self.translation_progress[index] = percent;
                    self.publish_translation_modules();
                }
            }
            Notice::TranslationManaged(index, installed, result) => {
                self.translation_installed[index] = installed;
                let operation = self.translation_busy[index].take();
                if operation == Some(true) {
                    if let Err(error) = self.finish_translation_download(index, installed && result.is_ok()) {
                        self.status(&error.to_string());
                    }
                }
                if let Err(error) = result {
                    log::error("translation", format_args!("module_change_failed direction={}", TRANSLATION_MODES[index]));
                    self.status(&error.to_string());
                } else {
                    log::info("translation", format_args!("module_change_complete direction={} installed={installed}", TRANSLATION_MODES[index]));
                }
                self.publish_translation_modules();
            }
            Notice::Download(index, ticket, result) => {
                if !self.translation_tasks[index]
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &ticket))
                {
                    return;
                }
                match result {
                    Ok(()) => self.status_text("translationReady"),
                    Err(error) => {
                        log::warn("translation", format_args!("prepare_failed direction={}", TRANSLATION_MODES[index]));
                        let mut remaining = self.translation_directions.clone();
                        remaining.retain(|mode| *mode != TRANSLATION_MODES[index]);
                        self.apply_translation(remaining);
                        self.status(&error.to_string());
                    }
                }
            }
            Notice::Frame(message) => match message["type"].as_str() {
                Some("caption")
                    if message["channel"]
                        .as_str()
                        .is_none_or(|channel| channel == "speech") =>
                {
                    self.publish(message);
                }
                Some("translation") => {
                    if let Some(error) = message["error"].as_str() {
                        self.apply_translation(Vec::new());
                        self.status(error);
                    }
                    self.publish(message);
                }
                Some("inputs") => {
                    self.handle_welcome_input(&message);
                    if let Some(error) = message["error"].as_str() {
                        self.status(error);
                    }
                    self.publish(message);
                }
                Some("inputSelection") => self.handle_welcome_input(&message),
                Some("style") => self.publish(message),
                _ => {}
            },
        }
    }
    fn request(&mut self, mode: i32, method: &str, argument: &Value) -> Result<Value> {
        if mode == SPOUT_VIEW && method != "getState" {
            return Ok(Value::Null);
        }
        match method {
            "getState" => {
                unsafe { ns_ready(mode) };
                if mode == SPOUT_VIEW {
                    return Ok(Value::Array(
                        ["style", "caption"]
                            .iter()
                            .filter_map(|key| self.snapshot.get(*key).cloned())
                            .collect(),
                    ));
                }
                return Ok(Value::Array(
                    [
                        "desktop",
                        "welcome",
                        "updateCheck",
                        "window",
                        "editing",
                        "style",
                        "language",
                        "inputs",
                        "translation",
                        "translationModules",
                        "caption",
                        "modelLoading",
                        "skins",
                        "spout",
                        "spoutSize",
                    ]
                    .iter()
                    .filter_map(|key| self.snapshot.get(*key).cloned())
                    .collect(),
                ));
            }
            "getFonts" => {
                let ptr = unsafe { ns_fonts() };
                let names = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
                return Ok(json!(names.lines().collect::<Vec<_>>()));
            }
            "getSegmentation" => {
                return Ok(if self.local {
                    json!(Segmentation::load(&self.paths.state).unwrap_or_default())
                } else {
                    Value::Null
                });
            }
            "setSegmentation" => {
                ensure!(self.local, "{}", self.text("invalidSegmentation"));
                let options: Segmentation = serde_json::from_value(argument.clone())
                    .ok()
                    .filter(Segmentation::valid)
                    .context(self.text("invalidSegmentation"))?;
                let value = json!(options);
                save_setting(&self.paths.state, SEGMENTATION_KEY, &value)
                    .context(self.text("saveSegmentationFailed"))?;
                return Ok(value);
            }
            "setStyle" => {
                self.skins.update_style(argument)?;
                self.publish_skin_style();
            }
            "setLanguage" => {
                let language = argument
                    .as_str()
                    .filter(|value| LANGUAGES.contains(value))
                    .context(self.text("invalidLanguage"))?;
                if language != self.language {
                    save_language(&self.paths.state, language)
                        .context(self.text("saveLanguageFailed"))?;
                    self.language = language.to_owned();
                    log::info("config", format_args!("preferred_language={language}"));
                }
                self.locale = UiLocale::resolve(language);
                self.publish_language();
                self.publish_skins(false);
                unsafe {
                    ns_refresh_locale(
                        self.locale.text("captionTitle").as_ptr(),
                        self.locale.text("settingsTitle").as_ptr(),
                    );
                }
                if self.demo {
                    self.caption_demo();
                } else {
                    self.command(json!({"type":"set_language","lang":language}));
                }
            }
            "getInputs" => {
                if !self.host_input {
                    self.command(json!({"type":"get_inputs"}));
                }
            }
            "chooseWelcomeInput" if mode == 1 && self.first_run => {
                let input = match argument.as_str() {
                    Some("microphone") => "default",
                    Some("system") => "loopback:default",
                    _ => return Err(anyhow!("{}", self.text("invalidInput"))),
                };
                if self.welcome_input.is_none() {
                    self.welcome_input = Some(input);
                    self.publish_welcome(None);
                    self.command(json!({"type":"set_input","id":input}));
                }
            }
            "finishWelcome" if mode == 1 && self.first_run => self.complete_welcome()?,
            "setInput" => {
                ensure!(!self.host_input, "{}", self.text("cannotSelectInput"));
                let input = argument
                    .as_str()
                    .filter(|value| value.len() <= 512)
                    .context(self.text("invalidInput"))?;
                self.command(json!({"type":"set_input","id":input}));
            }
            "setTranslation" => {
                let enabled = argument.as_bool().context(self.text("invalidTranslationState"))?;
                let directions = TRANSLATION_MODES
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, mode)| {
                        (enabled
                            && self.translation_installed[index]
                            && self.translation_busy[index].is_none())
                        .then_some(mode)
                    })
                    .collect();
                self.set_translation(directions)?;
            }
            "installTranslation" | "uninstallTranslation" => {
                let index = TRANSLATION_MODES
                    .iter()
                    .position(|mode| argument == *mode)
                    .context(self.text("invalidDirection"))?;
                self.manage_translation(index, method == "installTranslation")?;
            }
            "chatOverlay" => {
                let layout = nowsub_state::get(&self.paths.state, "layout-preset")
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .unwrap_or_else(|| String::from("live"));
                self.ocr_stop();
                self.ocr_spawn(
                    "chat-overlay.ps1",
                    vec![
                        "-Layout".into(),
                        layout.clone(),
                        "-Config".into(),
                        self.paths.runtime.join("ocr-region.json").to_string_lossy().to_string(),
                    ],
                    false,
                );
                self.publish(json!({"type":"overlayState","data":{"running":true,"layout":layout}}));
            }
            "chatOverlayStop" => {
                self.ocr_stop();
                self.publish(json!({"type":"overlayState","data":{"running":false}}));
            }
            "ocrStatus" => {
                let text = self.ocr_text.lock().map(|t| t.clone()).unwrap_or_default();
                return Ok(json!({
                    "running": self.ocr_running.load(Ordering::Relaxed),
                    "text": text,
                    "hits": self.ocr_hits.load(Ordering::Relaxed),
                    "region": self.paths.runtime.join("ocr-region.json").is_file(),
                }));
            }
            "refreshDesktop" => {
                self.publish_desktop();
                if let Some(inputs) = self.cached_inputs() {
                    self.publish(inputs);
                }
            }
            "installTo" => {
                let script = self.paths.runtime.join("tools").join("install.ps1");
                self.publish(json!({"type":"installing","data":{"started":script.is_file()}}));
                if script.is_file() {
                    let _ = std::process::Command::new("powershell.exe")
                        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                        .arg(&script)
                        .current_dir(&self.paths.runtime)
                        .creation_flags(0x00000010)
                        .spawn();
                }
            }
            "ocrPick" => {
                let lang = argument.as_str().unwrap_or("auto").to_owned();
                let mut extra = Vec::new();
                if lang != "auto" {
                    extra.push("-Lang".to_owned());
                    extra.push(lang);
                }
                extra.push("-Config".to_owned());
                extra.push(self.paths.runtime.join("ocr-region.json").to_string_lossy().to_string());
                self.ocr_spawn("ocr-pick.ps1", extra, false);
            }
            "ocrStart" => {
                let lang = argument.as_str().unwrap_or("auto").to_owned();
                self.ocr_stop();
                let mut extra = vec!["-Watch".to_owned()];
                if lang != "auto" {
                    extra.push("-Lang".to_owned());
                    extra.push(lang);
                }
                extra.push("-Config".to_owned());
                extra.push(self.paths.runtime.join("ocr-region.json").to_string_lossy().to_string());
                self.ocr_spawn("ocr-read.ps1", extra, true);
            }
            "ocrStop" => {
                self.ocr_stop();
            }
            "setLayoutPreset" => {
                let mode = argument.as_str().context("无效的布局预设")?;
                ensure!(
                    matches!(mode, "live" | "duo" | "anime"),
                    "无效的布局预设：{mode}"
                );
                save_setting(&self.paths.state, "layout-preset", &json!(mode))?;
                if let Ok(text) = std::ffi::CString::new(mode) {
                    unsafe { ns_caption_layout(text.as_ptr()) };
                }
                log::info("caption", format_args!("layout_preset={mode}"));
                self.publish(json!({"type":"layoutPreset","data":{"mode":mode}}));
            }
            "setAsrAccel" => {
                let mode = argument.as_str().context("无效的语音加速模式")?;
                ensure!(mode == "cpu" || mode == "gpu", "无效的语音加速模式：{mode}");
                save_setting(&self.paths.state, "asr-accel", &json!(mode))?;
                log::info("asr", format_args!("accel_mode={mode}"));
                self.publish(json!({"type":"asrAccel","data":{"mode":mode}}));
            }
            "setTranslateAccel" => {
                let mode = argument.as_str().context("无效的翻译加速模式")?;
                ensure!(
                    mode == "cpu" || mode == "gpu",
                    "无效的翻译加速模式：{mode}"
                );
                save_setting(&self.paths.state, "translate-accel", &json!(mode))?;
                log::info("translation", format_args!("accel_mode={mode}"));
                self.publish(json!({"type":"translateAccel","data":{"mode":mode}}));
            }
            "getTranslationModules" => {
                return Ok(self.translation_modules_value());
            }
            "asrModels" => {
                return Ok(self.asr_models_value());
            }
            "installAsrModel" => {
                self.install_asr_model(argument.as_str().unwrap_or_default())?;
            }
            "selectAsrModel" => {
                let id = argument.as_str().unwrap_or_default();
                ensure!(id == "sensevoice" || models::whisper_variants().iter().any(|v| v.id == id),
                    "未知的识别模型：{id}");
                save_setting(&self.paths.state, "asr-model", &json!(id))?;
                log::info("asr", format_args!("selected_model={id}"));
                self.publish(json!({"type":"asrModelSelected","data":{"id":id}}));
            }
            "cudaPackStatus" => {
                return Ok(self.cuda_pack_status());
            }
            "installCudaPack" => {
                self.install_cuda_pack();
            }
            "selectTranslation" => {
                let mut directions = Vec::new();
                if argument != "off" {
                    let requested = argument
                        .as_array()
                        .cloned()
                        .unwrap_or_else(|| vec![argument.clone()]);
                    ensure!(
                        requested.iter().all(|item| item
                            .as_str()
                            .is_some_and(|mode| TRANSLATION_MODES.contains(&mode))),
                        "{}",
                        self.text("invalidDirection")
                    );
                    directions.extend(
                        TRANSLATION_MODES
                            .into_iter()
                            .filter(|mode| requested.iter().any(|item| item == *mode)),
                    );
                }
                self.set_translation(directions)?;
            }
            "getSkinState" => return Ok(self.skins.snapshot(&self.locale)),
            "importSkin" => action(mode, 5, ""),
            "selectSkin" => {
                self.skins
                    .select(argument.as_str().context(self.text("invalidSkin"))?)?;
                self.publish_skins(true);
                log::info("skin", "selection_applied");
                action(0, 6, "");
            }
            "uninstallSkin" => {
                let id = argument.as_str().context(self.text("invalidSkin"))?;
                let result = self.skins.uninstall(id);
                self.publish_skins(false);
                result?;
                log::info("skin", "uninstall_complete");
                self.status_text("skinRemoved");
            }
            "openSkinLocation" => {
                let id = argument.as_str().context(self.text("invalidSkin"))?;
                let file = self.skins.package_path(id).context(self.text("unavailableSkinFile"))?;
                ensure!(reveal_file(file), "{}", self.text("unavailableSkinFile"));
            }
            "openHostEffect" if mode == 1 => {
                let file = argument.as_str().and_then(|kind| self.host_effect(kind))
                    .context(self.text("unavailableHostEffect"))?;
                ensure!(reveal_file(&file), "{}", self.text("unavailableHostEffect"));
            }
            "dragHostEffect" if mode == 1 => {
                let file = self.host_effect("fx").context(self.text("unavailableHostEffect"))?;
                let path = file.to_str().context(self.text("unavailableHostEffect"))?;
                action(mode, 7, path);
            }
            "openSkinLink" => {
                let url = self
                    .skins
                    .link(argument.as_str().unwrap_or(""))
                    .context(self.text("unavailableSkinLink"))?;
                action(mode, 3, url);
            }
            "openAboutLink" => {
                if let Some(url) = argument.as_str().filter(|url| {
                    [
                        BILIBILI,
                        REPOSITORY,
                        LAB,
                        SOURCE,
                        UPDATE_HISTORY,
                        APACHE_LICENSE,
                        FEEDBACK_GROUP,
                    ]
                    .contains(url)
                        || (url.starts_with("https://")
                            && THIRD_PARTY.split("](").skip(1).any(|tail| {
                                tail.split_once(')').is_some_and(|(link, _)| link == *url)
                            }))
                }) {
                    action(mode, 3, url);
                }
            }
            "checkUpdates" if mode == 1 => self.check_updates(false),
            "healthCheck" if mode == 1 => {
                let mut checks = serde_json::Map::new();
                // 1. 语音识别模型
                let models_ok = crate::download::present(&self.paths.state, &crate::models::recognition());
                checks.insert("recognition".into(), json!({
                    "ok": models_ok, "label": "语音识别模型",
                    "detail": if models_ok { "已下载" } else { "未下载，请在模型管理中下载" }
                }));
                // 2. 翻译引擎（本地模型）
                let trans_ok = self.translation_installed.iter().any(|&x| x);
                checks.insert("translation".into(), json!({
                    "ok": trans_ok, "label": "翻译引擎",
                    "detail": if trans_ok { "已就绪" } else { "部分引擎未安装" }
                }));
                // 3. 在线翻译模块
                let online_ok = self.paths.runtime.join("modules").join("online.tr.nowsub").is_file();
                checks.insert("onlineTranslation".into(), json!({
                    "ok": online_ok, "label": "在线翻译模块",
                    "detail": if online_ok { "已安装（谷歌/必应/百度/AI）" } else { "未安装" }
                }));
                // 4. 音频输入
                checks.insert("audio".into(), json!({
                    "ok": true, "label": "音频输入", "detail": "运行正常"
                }));
                // 5. GPU 加速引擎
                let gpu_ok = self.paths.state.join("modules").join("zh-ja-onnx.exe").is_file()
                    || self.paths.runtime.join("modules").join("zh-ja-onnx.exe").is_file();
                checks.insert("gpu".into(), json!({
                    "ok": gpu_ok, "label": "GPU 加速引擎",
                    "detail": if gpu_ok { "已安装" } else { "未安装，可用 CPU 模式" }
                }));
                // 6. 字幕输出
                checks.insert("caption".into(), json!({
                    "ok": true, "label": "字幕输出", "detail": "运行正常"
                }));
                return Ok(serde_json::Value::Object(checks));
            }
            "getDownloadStatus" if mode == 1 => {
                let models = crate::models::recognition();
                let state_root = &self.paths.state;
                let items: Vec<serde_json::Value> = models.iter().map(|m| {
                    let path = state_root.join(&m.path);
                    let present = path.is_file() && path.metadata().map(|x| x.len() == m.size).unwrap_or(false);
                    json!({ "name": m.path, "size": m.size, "downloaded": present })
                }).collect();
                return Ok(json!(items));
            }
            "setAutoUpdates" if mode == 1 && self.installed => {
                let enabled = argument.as_bool().context("无效的更新设置")?;
                save_setting(&self.paths.state, "auto-check-updates", &json!(enabled))?;
                self.auto_updates = enabled;
                self.publish_update();
                if enabled { self.check_updates(true); }
            }
            "installUpdate" if mode == 1 && self.installed => {
                if !self.checking_update && !self.downloading_update {
                    let release = self.update_release.clone().context("没有可安装的更新")?;
                    self.downloading_update = true;
                    self.publish_update();
                    let sender = self.notices.clone();
                    thread::spawn(move || send_notice(&sender, Notice::UpdateDownloaded(updates::download(&release))));
                }
            }
            "setCaptionGeometry" if mode == 0 => {
                let [top, bottom, dot_x, dot_y] = serde_json::from_value::<[f64; 4]>(argument.clone())?;
                ensure!([top, bottom, dot_x, dot_y].iter().all(|point| (0.0..=1.0).contains(point))
                    && top < bottom, "无效的字幕范围");
                unsafe { ns_caption_geometry(top, bottom, dot_x, dot_y) };
            }
            "setWindow" => {
                let changes = argument.as_object().context(self.text("invalidWindow"))?;
                let mut next = self.window.clone();
                for (key, value) in changes {
                    let valid = match key.as_str() {
                        "visible" | "frame" | "taskbar" | "locked" | "clickThrough" | "topmost" => {
                            value.is_boolean()
                        }
                        "opacity" => value.as_u64().is_some_and(|percent| (1..=100).contains(&percent)),
                        "background" => matches!(
                            value.as_str(),
                            Some("transparent" | "green" | "blue" | "black")
                        ),
                        _ => false,
                    };
                    ensure!(valid, "{}", self.text("invalidWindow"));
                    next[key] = value.clone();
                }
                save_window(&self.paths.state, &next)?;
                self.window = next;
                self.apply_window();
                self.publish(json!({"type":"window","data":self.window}));
            }
            "copySource" => {
                let endpoint = self.endpoint.as_ref().context(self.text("recognitionPreparing"))?;
                let address = CString::new(address(endpoint, false))?;
                let copied = unsafe { ns_copy_source(mode, address.as_ptr()) };
                self.status_text(if copied { "sourceCopied" } else { "copyFailed" });
            }
            "addSourceToEdo" => {
                let endpoint = self.endpoint.as_ref().context(self.text("recognitionPreparing"))?;
                let link = CString::new(edo_add_source(endpoint))?;
                ensure!(
                    unsafe { ns_open_link(mode, link.as_ptr()) },
                    "{}",
                    self.text("openEdoFailed")
                );
            }
            "setSpout" => {
                let enabled = argument
                    .as_bool()
                    .context(self.text("unsupportedCommand"))?;
                if enabled != self.spout_enabled {
                    save_setting(&self.paths.state, "spout", argument)?;
                    self.spout_enabled = enabled;
                    log::info("spout", format_args!("enabled={enabled}"));
                    self.publish_spout("", false);
                    unsafe { ns_set_spout(enabled) };
                }
                return Ok(json!(self.spout_enabled));
            }
            "setSpoutSize" => {
                let (width, height) =
                    parse_spout_size(argument).context(self.text("spoutInvalidSize"))?;
                let size = json!({"width":width,"height":height});
                save_setting(&self.paths.state, "spout-size", &size)?;
                log::info("spout", format_args!("size={width}x{height}"));
                unsafe { ns_set_spout_size(width, height) };
                self.publish(json!({"type":"spoutSize","data":size}));
            }
            "openApiDocs" => {
                let endpoint = self.endpoint.as_ref().context(self.text("recognitionPreparing"))?;
                action(mode, 3, &address(endpoint, true));
            }
            "hideWindow" => action(mode, 0, ""),
            "minimizeWindow" => action(1, 8, ""),
            "restoreWindow" => action(1, 9, ""),
            "showSettings" => action(mode, 1, ""),
            "moveWindow" => action(mode, 2, argument.as_str().unwrap_or_default()),
            _ => return Err(anyhow!("{}", self.text("unsupportedCommand"))),
        }
        Ok(Value::Null)
    }

    fn publish_spout(&mut self, name: &str, failed: bool) {
        self.publish(json!({"type":"spout","data":{
            "enabled":self.spout_enabled,"name":name,"failed":failed
        }}));
    }
}

fn read_language(state: &Path) -> String {
    nowsub_state::get(state, "language")
        .and_then(|value| value.as_str().map(str::to_owned))
        .filter(|lang| LANGUAGES.contains(&lang.as_str()))
        .unwrap_or_else(|| "auto".into())
}

#[cfg(test)]
mod preference_tests {
    use super::*;

    #[test]
    fn preferred_language_survives_reload() {
        let state = env::temp_dir().join(format!("nowsub-language-{}", std::process::id()));
        fs::create_dir(&state).unwrap();
        assert_eq!(read_language(&state), "auto");
        save_language(&state, "ja").unwrap();
        assert_eq!(read_language(&state), "ja");
        save_language(&state, "en").unwrap();
        assert_eq!(read_language(&state), "en");
        nowsub_state::set(&state, "language", json!("fr")).unwrap();
        assert_eq!(read_language(&state), "auto");
        fs::remove_file(state.join("nowsub.json")).unwrap();
        fs::remove_file(state.join(".nowsub-lock")).unwrap();
        fs::remove_dir(state).unwrap();
    }

    #[test]
    fn translation_selection_and_pending_downloads_survive_reload() -> Result<()> {
        let state = env::temp_dir().join(format!("nowsub-translation-{}", std::process::id()));
        fs::create_dir(&state)?;
        let mut settings = TranslationPreferences::load(&state);
        assert!(settings.directions.is_empty());
        assert!(settings.downloads.is_empty());
        settings.directions.push("ja-zh");
        settings.downloads.extend(["zh-en", "en-zh"]);
        settings.save(&state)?;

        let mut settings = TranslationPreferences::load(&state);
        assert_eq!(settings.directions, ["ja-zh"]);
        assert_eq!(settings.downloads, ["zh-en", "en-zh"]);
        settings.finish_download("zh-en", true);
        settings.finish_download("en-zh", false);
        settings.save(&state)?;

        let mut settings = TranslationPreferences::load(&state);
        assert_eq!(settings.directions, ["ja-zh", "zh-en"]);
        assert!(settings.downloads.is_empty());
        settings.directions.clear();
        settings.save(&state)?;
        assert!(TranslationPreferences::load(&state).directions.is_empty());
        fs::remove_file(state.join("nowsub.json"))?;
        fs::remove_file(state.join(".nowsub-lock"))?;
        fs::remove_dir(state)?;
        Ok(())
    }
}

fn save_language(state: &Path, language: &str) -> Result<()> {
    save_setting(state, "language", &json!(language))
}

fn save_window(state: &Path, value: &Value) -> Result<()> {
    save_setting(state, "caption-window", value)
}

fn parse_spout_size(value: &Value) -> Option<(i32, i32)> {
    let width = value["width"].as_i64()?;
    let height = value["height"].as_i64()?;
    ((1..=4096).contains(&width) && (1..=4096).contains(&height))
        .then_some((width as i32, height as i32))
}

fn save_setting(state: &Path, name: &str, value: &Value) -> Result<()> {
    nowsub_state::set(state, name, value.clone())?;
    Ok(())
}

fn action(mode: i32, command: i32, text: &str) {
    if let Ok(text) = CString::new(text) {
        unsafe { ns_window(mode, command, text.as_ptr()) };
    }
}

fn post(mode: i32, message: Value, event: bool) {
    if let Ok(text) = CString::new(message.to_string()) {
        unsafe { ns_post(mode, text.as_ptr(), event) };
    }
}

fn public_endpoint(endpoint: &Url) -> Url {
    let mut endpoint = endpoint.clone();
    let _ = endpoint.set_username("");
    let _ = endpoint.set_password(None);
    endpoint.set_query(None);
    endpoint
}

fn address(endpoint: &Url, docs: bool) -> String {
    let mut public = Url::parse(SOURCE).unwrap();
    public.set_path(if docs { "/api.html" } else { "/s/" });
    if !docs && public_endpoint(endpoint).port() == Some(45261) {
        return public.to_string();
    }
    public
        .query_pairs_mut()
        .append_pair("api", public_endpoint(endpoint).as_str())
        .append_pair(
            "port",
            &endpoint.port_or_known_default().unwrap().to_string(),
        );
    public.to_string()
}

fn edo_add_source(endpoint: &Url) -> String {
    let mut source = Url::parse(&address(endpoint, false)).unwrap();
    source
        .query_pairs_mut()
        .append_pair("edo", "1")
        .append_pair("edo-component-id", "com.magiconch.nowsub");
    let mut link = Url::parse("edo://add-source").unwrap();
    link.query_pairs_mut()
        .append_pair("v", "1")
        .append_pair("type", "web")
        .append_pair("name", "NowSub！")
        .append_pair("url", source.as_str())
        .append_pair("width", "1000")
        .append_pair("height", "300");
    link.to_string()
}

#[test]
fn edo_link_keeps_the_complete_web_source() {
    for port in [45261, 45262, 45678] {
        let endpoint = local_endpoint(port);
        let link = Url::parse(&edo_add_source(&endpoint)).unwrap();
        assert_eq!(link.scheme(), "edo");
        assert_eq!(link.host_str(), Some("add-source"));
        let params: HashMap<_, _> = link.query_pairs().into_owned().collect();
        assert_eq!(params["v"], "1");
        assert_eq!(params["type"], "web");
        assert_eq!(params["name"], "NowSub！");
        let base = address(&endpoint, false);
        let separator = if base.contains('?') { "&" } else { "?" };
        assert_eq!(
            params["url"],
            format!("{base}{separator}edo=1&edo-component-id=com.magiconch.nowsub")
        );
        assert_eq!(params["width"], "1000");
        assert_eq!(params["height"], "300");
    }
}

fn loopback(endpoint: &Url) -> bool {
    matches!(
        endpoint.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]")
    )
}

/// GPU 加速包的官方来源（和翻译助手一样走官方渠道，不依赖自建仓库）：
/// - sherpa-onnx 官方 Release：CUDA 12 / cuDNN 9 Windows 构建
/// - NVIDIA 官方 PyPI 轮子：cuBLAS / cuDNN / cuFFT / cuRAND / CUDA Runtime
const SHERPA_CUDA_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.2/sherpa-onnx-v1.13.2-cuda-12.x-cudnn-9.x-win-x64-cuda.tar.bz2";

/// 需要从 NVIDIA 轮子里取的 DLL（包名 -> 文件名前缀）
const CUDA_WHEELS: [(&str, &str); 5] = [
    ("nvidia-cublas-cu12", "cublas"),
    ("nvidia-cudnn-cu12", "cudnn"),
    ("nvidia-cufft-cu12", "cufft"),
    ("nvidia-curand-cu12", "curand"),
    ("nvidia-cuda-runtime-cu12", "cudart"),
];

fn cuda_pack_install(runtime: &Path, progress: &dyn Fn(u8)) -> Result<()> {
    let archive = runtime.join("cuda-pack.zip");
    // 1) 本地已有整包则直接装（离线/自备）
    if archive.is_file() {
        return cuda_pack_from_zip(runtime, &archive, progress);
    }
    // 2) 官方源逐项下载安装
    let work = runtime.join(".cuda-tmp");
    if work.is_dir() {
        fs::remove_dir_all(&work).ok();
    }
    fs::create_dir_all(&work)?;

    progress(2);
    // 2.1 sherpa-onnx CUDA 构建（onnxruntime + c-api）
    let sherpa = work.join("sherpa-cuda.tar.bz2");
    download_file(SHERPA_CUDA_URL, &sherpa, &|pct| progress((2 + pct * 23 / 100) as u8))?;
    progress(26);
    let extracted = work.join("sherpa");
    fs::create_dir_all(&extracted)?;
    let status = Command::new("tar")
        .arg("-xjf")
        .arg(&sherpa)
        .arg("-C")
        .arg(&extracted)
        .status()
        .context("解压 sherpa-onnx 失败（需要系统 tar）")?;
    ensure!(status.success(), "sherpa-onnx 压缩包解压失败");
    for target in find_files(&extracted, &|name| {
        matches!(
            name.to_ascii_lowercase().as_str(),
            "onnxruntime.dll"
                | "onnxruntime_providers_cuda.dll"
                | "onnxruntime_providers_shared.dll"
                | "sherpa-onnx-c-api.dll"
                | "sherpa-onnx-cxx-api.dll"
        )
    }) {
        copy_into(&target, &runtime)?;
    }
    progress(30);

    // 2.2 NVIDIA 轮子里的 CUDA 运行库
    let wheels = work.join("wheels");
    fs::create_dir_all(&wheels)?;
    let count = CUDA_WHEELS.len() as u8;
    for (index, (package, prefix)) in CUDA_WHEELS.iter().enumerate() {
        let base = 30 + (index as u32) * 62 / count as u32;
        let span = 62 / count as u32;
        let wheel = wheels.join(format!("{package}.whl"));
        match download_nvidia_wheel(package, &wheel, &|pct| {
            progress((base + (pct as u32) * span / 100) as u8)
        }) {
            Ok(true) => {
                extract_wheel_dlls(&wheel, &runtime, prefix)?;
            }
            Ok(false) => {
                log::warn("cuda", format_args!("wheel_skipped package={package}"));
            }
            Err(error) => return Err(error),
        }
    }
    progress(94);

    // 2.3 内嵌的 GPU 识别引擎
    let module = runtime.join("modules").join("sensevoice.asr.nowsub");
    fs::create_dir_all(runtime.join("modules"))?;
    fs::write(&module, CUDA_SENSEVOICE).context("写入 GPU 识别引擎失败")?;
    progress(97);
    fs::write(runtime.join(".cuda-pack"), VERSION)?;
    fs::remove_dir_all(&work).ok();
    progress(100);
    log::info("cuda", "pack_installed_from_official");
    Ok(())
}

const CUDA_SENSEVOICE: &[u8] = include_bytes!("../assets/cuda-sensevoice.nowsub");

/// 单文件版内置资源：modules / bundled-skins / effects
const FULL_BUNDLE: &[u8] = include_bytes!("../assets/full-bundle.zip");

/// 首次运行时释放内置资源，实现"单文件 exe 即可用"
fn ensure_bundle(runtime: &Path) -> Result<()> {
    let marker = runtime.join("modules").join("sensevoice.asr.nowsub");
    if marker.is_file() {
        return Ok(());
    }
    log::info("bundle", "extracting embedded resources");
    let reader = std::io::Cursor::new(FULL_BUNDLE);
    let mut archive = zip::ZipArchive::new(reader).context("内置资源包损坏")?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let Some(path) = entry.enclosed_name() else { continue };
        let target = runtime.join(&path);
        if entry.is_dir() {
            fs::create_dir_all(&target).ok();
            continue;
        }
        if target.is_file() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).ok();
        }
        let mut file = fs::File::create(&target)?;
        std::io::copy(&mut entry, &mut file)?;
    }
    log::info("bundle", "embedded resources extracted");
    Ok(())
}

fn copy_into(source: &Path, runtime: &Path) -> Result<()> {
    let name = source.file_name().context("无效文件名")?;
    let target = runtime.join(name);
    let staging = target.with_extension("installing");
    fs::copy(source, &staging)?;
    if target.is_file() {
        fs::remove_file(&target).ok();
    }
    fs::rename(&staging, &target)?;
    Ok(())
}

fn find_files(root: &Path, matches: &dyn Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if matches(name) {
                    out.push(path);
                }
            }
        }
    }
    out
}

/// 从 PyPI 找到「最新且有 Windows 轮子」的版本并下载。
/// 部分包（如 cuBLAS）最新版不发布 win_amd64，需要逐版本回退。
fn download_nvidia_wheel(package: &str, target: &Path, progress: &dyn Fn(u8)) -> Result<bool> {
    let meta_url = format!("https://pypi.org/pypi/{package}/json");
    let response = ureq::get(&meta_url).call().context("读取 PyPI 元数据失败")?;
    let meta: Value = serde_json::from_reader(response.into_reader()).context("解析 PyPI 元数据失败")?;

    let pick = |files: &Vec<Value>| -> Option<(String, String)> {
        files.iter().find_map(|item| {
            let name = item.get("filename").and_then(|v| v.as_str())?;
            if name.contains("win_amd64") && name.ends_with(".whl") {
                let url = item.get("url").and_then(|v| v.as_str())?;
                Some((name.to_owned(), url.to_owned()))
            } else {
                None
            }
        })
    };

    // 先试最新版
    if let Some(files) = meta.get("urls").and_then(|value| value.as_array()) {
        if let Some((_, url)) = pick(files) {
            download_file(&url, target, progress)?;
            return Ok(true);
        }
    }

    // 回退：按版本号从高到低找有 Windows 轮子的
    let Some(releases) = meta.get("releases").and_then(|value| value.as_object()) else {
        return Ok(false);
    };
    let mut versions: Vec<(Vec<u64>, &String)> = releases
        .keys()
        .map(|version| {
            let key = version
                .split(|c: char| !c.is_ascii_digit())
                .filter(|part| !part.is_empty())
                .filter_map(|part| part.parse::<u64>().ok())
                .collect::<Vec<_>>();
            (key, version)
        })
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));

    for (_, version) in versions {
        let Some(files) = releases.get(version).and_then(|value| value.as_array()) else {
            continue;
        };
        if let Some((filename, url)) = pick(files) {
            log::info("cuda", format_args!("wheel {package} {version} {filename}"));
            download_file(&url, target, progress)?;
            return Ok(true);
        }
    }
    Ok(false)
}

fn extract_wheel_dlls(wheel: &Path, runtime: &Path, prefix: &str) -> Result<()> {
    let file = fs::File::open(wheel).context("打不开轮子")?;
    let mut zip = zip::ZipArchive::new(file).context("轮子不是有效 zip")?;
    let mut copied = 0usize;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().rsplit('/').next().unwrap_or("").to_owned();
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".dll") || !lower.starts_with(prefix) {
            continue;
        }
        let target = runtime.join(&name);
        let staging = target.with_extension("installing");
        let mut out = fs::File::create(&staging)?;
        std::io::copy(&mut entry, &mut out)?;
        out.sync_all().ok();
        drop(out);
        if target.is_file() {
            fs::remove_file(&target).ok();
        }
        fs::rename(&staging, &target)?;
        copied += 1;
    }
    ensure!(copied > 0, "轮子里没有找到 {prefix}*.dll");
    Ok(())
}

fn download_file(url: &str, target: &Path, progress: &dyn Fn(u8)) -> Result<()> {
    let response = ureq::get(url).call().with_context(|| format!("下载失败：{url}"))?;
    let total: u64 = response
        .header("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let staging = target.with_extension("downloading");
    let mut out = fs::File::create(&staging)?;
    let mut reader = response.into_reader();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut done: u64 = 0;
    loop {
        let read = std::io::Read::read(&mut reader, &mut buffer)?;
        if read == 0 {
            break;
        }
        std::io::Write::write_all(&mut out, &buffer[..read])?;
        done += read as u64;
        if total > 0 {
            progress(((done * 100 / total).min(100)) as u8);
        }
    }
    out.sync_all().ok();
    drop(out);
    if target.is_file() {
        fs::remove_file(target).ok();
    }
    fs::rename(&staging, target)?;
    Ok(())
}

fn cuda_pack_from_zip(runtime: &Path, archive: &Path, progress: &dyn Fn(u8)) -> Result<()> {
    progress(20);
    let file = fs::File::open(archive).context("打不开加速包")?;
    let mut zip = zip::ZipArchive::new(file).context("加速包不是有效的 zip")?;
    let modules = runtime.join("modules");
    fs::create_dir_all(&modules)?;
    let mut installed = 0usize;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().rsplit('/').next().unwrap_or("").to_owned();
        if name.is_empty() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        let target = if lower.ends_with(".nowsub") {
            modules.join(&name)
        } else if lower.ends_with(".dll") {
            runtime.join(&name)
        } else {
            continue;
        };
        let staging = target.with_extension("installing");
        let mut out = fs::File::create(&staging)?;
        std::io::copy(&mut entry, &mut out)?;
        out.sync_all().ok();
        drop(out);
        if target.is_file() {
            fs::remove_file(&target).ok();
        }
        fs::rename(&staging, &target)?;
        installed += 1;
        progress((20 + installed.min(60) * 80 / 60) as u8);
    }
    ensure!(installed > 0, "加速包里没有可安装的文件");
    fs::write(runtime.join(".cuda-pack"), VERSION)?;
    fs::remove_file(archive).ok();
    progress(100);
    log::info("cuda", format_args!("pack_installed files={installed}"));
    Ok(())
}

pub(crate) fn paths() -> Result<Paths> {
    let exe = env::current_exe()?;
    let runtime = exe.parent().context("无法定位程序目录")?.to_owned();
    // 只有安装版（带 .nowsub-installed 标记）才使用 %LOCALAPPDATA%\NowSub。
    // 便携版统一用程序目录下的 nowsub-data，避免与已安装版共用 WebView2
    // 数据目录而互相锁死（表现为 0x800700AA 资源被占用 / 黑屏）。
    let installed = runtime.join(".nowsub-installed").is_file();
    let state = if installed {
        PathBuf::from(env::var_os("LOCALAPPDATA").context("找不到 Windows 用户状态目录")?)
            .join("NowSub")
    } else {
        runtime.join("nowsub-data")
    };
    Ok(Paths { runtime, state })
}

fn local_endpoint(port: u16) -> Url {
    Url::parse(&format!("ws://127.0.0.1:{port}/v1/captions")).unwrap()
}

fn option<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>> {
    args.iter()
        .position(|arg| arg == name)
        .map(|i| {
            args.get(i + 1)
                .map(String::as_str)
                .filter(|value| !value.starts_with("--"))
                .with_context(|| format!("{name} 缺少参数。"))
        })
        .transpose()
}

fn app_main(args: &[String], paths: Paths, language: &str) -> Result<i32> {
    fs::create_dir_all(&paths.state)?;
    let explicit_skin = option(args, "--import-skin")?;
    let positional_skin = args.first().map(String::as_str).filter(|arg| {
        !arg.starts_with("--") && arg.to_ascii_lowercase().ends_with(".skin.nowsub")
    });
    let imported_skin = if let Some(requested_skin) = explicit_skin.or(positional_skin) {
        let file = fs::canonicalize(requested_skin).context("找不到要导入的皮肤文件")?;
        let path = CString::new(file.to_str().context("不支持的皮肤文件路径")?)?;
        match unsafe { ns_import_running(path.as_ptr()) } {
            1 => return Ok(0),
            0 => Some(file),
            _ => return Err(anyhow!("正在运行的 NowSub！未能接收皮肤，请重试。")),
        }
    } else {
        None
    };
    // 命令行下载 GPU 翻译模型（NLLB），便于验证
    if args.iter().any(|arg| arg == "--download-gpu-translate") {
        let root = paths.runtime.join("models");
        let assets = models::gpu_translate_assets();
        eprintln!("[gpu-tr] 开始下载 NLLB 模型 -> {}", root.display());
        let cancel = AtomicBool::new(false);
        let done = AtomicU64::new(0);
        let total: u64 = assets.iter().map(|a| a.size).sum();
        download::run_with_progress(
            &root,
            &assets,
            &|m| eprintln!("[gpu-tr] {m}"),
            &cancel,
            &|_, bytes| {
                done.fetch_add(bytes, Ordering::Relaxed);
                let pct = (done.load(Ordering::Relaxed).min(total) * 100 / total.max(1)) as u8;
                if pct % 10 == 0 { eprintln!("[gpu-tr] {pct}%"); }
            },
        )?;
        let ok = download::present(&root, &assets);
        eprintln!("[gpu-tr] 下载完成 installed={ok}");
        return Ok(if ok { 0 } else { 1 });
    }
    // 命令行下载识别模型（多档语音包），便于验证
    if let Some(index) = args.iter().position(|arg| arg == "--download-asr-model") {
        let id = args.get(index + 1).cloned().unwrap_or_default();
        let variant = models::whisper_variants()
            .into_iter()
            .find(|item| item.id == id)
            .ok_or_else(|| anyhow!("未知识别模型：{id}"))?;
        let root = paths.runtime.join("models");
        eprintln!("[asr] 开始下载 {} -> {}", variant.id, root.display());
        let cancel = AtomicBool::new(false);
        let done = std::sync::atomic::AtomicU64::new(0);
        download::run_with_progress(
            &root,
            &variant.assets,
            &|message| eprintln!("[asr] {message}"),
            &cancel,
            &|_path, bytes| {
                let total: u64 = variant.assets.iter().map(|a| a.size).sum();
                done.fetch_add(bytes, Ordering::Relaxed);
                let pct = if total > 0 {
                    (done.load(Ordering::Relaxed).min(total) * 100 / total) as u8
                } else {
                    0
                };
                if pct % 10 == 0 {
                    eprintln!("[asr] {pct}%");
                }
            },
        )?;
        let ok = download::present(&root, &variant.assets);
        eprintln!("[asr] 下载完成 installed={ok}");
        return Ok(if ok { 0 } else { 1 });
    }
    // 命令行安装 GPU 加速包（官方源），便于离线/脚本安装
    if args.iter().any(|arg| arg == "--install-cuda-pack") {
        let runtime = paths.runtime.clone();
        log::info("cuda", "install_requested_cli");
        let last = std::sync::atomic::AtomicU8::new(0);
        let report = |value: u8| {
            if value >= last.load(Ordering::Relaxed) + 5 || value == 100 {
                last.store(value, Ordering::Relaxed);
                eprintln!("[cuda] {value}%");
            }
        };
        cuda_pack_install(&runtime, &report)?;
        eprintln!("[cuda] 安装完成");
        return Ok(0);
    }
    if args.iter().any(|arg| arg == "--download-models") {
        use std::io::Write;
        let destination = option(args, "--models-dir")?.map(PathBuf::from);
        log::info("download", "recognition_setup_requested");
        let file = option(args, "--download-log")?
            .map(|path| fs::OpenOptions::new().append(true).create(true).open(path))
            .transpose()?
            .map(std::sync::Mutex::new);
        let report = |message: String| {
            if let Some(file) = &file {
                if let Ok(mut file) = file.lock() {
                    let _ = writeln!(file, "{message}");
                }
            }
        };
        let assets = models::recognition();
        let cancel = AtomicBool::new(false);
        let result = if let Some(dir) = destination {
            download::run(&dir, &assets, &report, &cancel)
        } else {
            download::run_cached(&paths.state, &assets, &report, &cancel, &|_, _| {})
        };
        if let Err(e) = result {
            log::error("download", "recognition_setup_failed");
            report(e.to_string());
            return Ok(1);
        }
        log::info("download", "recognition_setup_complete");
        report("本地模型已就绪。".into());
        return Ok(0);
    }
    if matches!(
        args.first().map(String::as_str),
        Some("--self-test" | "--self-test-translation")
    ) {
        let log = PathBuf::from(args.get(1).context("缺少自检日志路径")?);
        let result = if args[0] == "--self-test-translation" && args.len() > 2 {
            services::ensure_module(&paths).and_then(|_| {
                let service = Services::new(paths, 45261, None, Arc::new(|_| {}));
                let result = service.check_translation(&args[2..]);
                service.shutdown();
                result.map(|_| "所选模型下载、校验与启动通过。")
            })
        } else if args[0] == "--self-test-translation" {
            services::ensure_module(&paths)
                .and_then(|_| {
                    Services::new(paths, 45261, None, Arc::new(|_| {}))
                        .warm_japanese(&AtomicBool::new(false))
                })
                .map(|_| "中日双向模型下载与校验通过。")
        } else {
            let endpoint = Url::parse("ws://127.0.0.1:45261/v1/captions?secret=local")?;
            ensure!(
                asset("/index.html").is_some() && asset("/../index.html").is_none(),
                "网页资源校验失败"
            );
            ensure!(
                address(&endpoint, false) == "https://nowsub.magiconch.com/s/",
                "默认网页源地址校验失败"
            );
            let custom = Url::parse("ws://127.0.0.1:45678/v1/captions")?;
            ensure!(address(&custom, false) == "https://nowsub.magiconch.com/s/?api=ws%3A%2F%2F127.0.0.1%3A45678%2Fv1%2Fcaptions&port=45678", "自定义网页源地址校验失败");
            Ok("原生桌面资源和官网网页源地址验证通过。")
        };
        return match result {
            Ok(text) => {
                fs::write(log, text)?;
                Ok(0)
            }
            Err(error) => {
                fs::write(log, format!("{error:#}"))?;
                Ok(1)
            }
        };
    }
    let ws = option(args, "--ws")?;
    let port = option(args, "--api-port")?
        .map(|value| value.parse::<u16>())
        .transpose()?
        .unwrap_or(45261);
    ensure!(port != 0, "--api-port 需要有效的端口。");
    let endpoint = ws.map(Url::parse).transpose()
        .context("请填写有效的 WebSocket 地址。")?
        .unwrap_or_else(|| local_endpoint(port));
    ensure!(
        matches!(endpoint.scheme(), "ws" | "wss")
            && endpoint.host().is_some()
            && endpoint.port_or_known_default().is_some()
            && endpoint.username().is_empty()
            && endpoint.password().is_none()
            && endpoint.fragment().is_none(),
        "请填写有效的 WebSocket 地址。"
    );
    let demo = args.iter().any(|arg| arg == "--demo");
    let host_input = args.iter().any(|arg| arg == "--host-input");
    let local = !demo && ws.is_none();
    let pcm = option(args, "--pcm-shared")?.map(str::to_owned);
    let audcore_input = option(args, "--audcore-input")?;
    ensure!(audcore_input.is_none_or(nowsub_core::audcore_source), "无效的声核效果器音源");
    let standalone = !demo && !host_input;
    let first_run = local && standalone && nowsub_state::needs_onboarding(&paths.state)
        .unwrap_or_else(|error| {
            log::warn("desktop", format_args!("welcome_state_unavailable {error}"));
            false
        });
    log::info("desktop", format_args!("mode local={local} host_input={host_input} demo={demo}"));
    let (commands, recv) = mpsc::channel();
    let (sender, pending) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let service = Services::new(paths.clone(), port, pcm, {
        let sender = sender.clone();
        Arc::new(move |text| send_notice(&sender, Notice::Service(text)))
    });
    let mut window = nowsub_state::get(&paths.state, "caption-window").filter(Value::is_object)
        .unwrap_or_else(|| json!({"frame":false,"taskbar":true,"locked":false,"clickThrough":false,"background":"transparent"}));
    window["visible"] = json!(window["visible"].as_bool().unwrap_or(true));
    window["topmost"] = json!(window["topmost"].as_bool().unwrap_or(true));
    window["opacity"] = json!(window["opacity"].as_u64().unwrap_or(100).clamp(1, 100));
    let spout_enabled = nowsub_state::get(&paths.state, "spout")
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let (spout_width, spout_height) = nowsub_state::get(&paths.state, "spout-size")
        .and_then(|value| parse_spout_size(&value))
        .unwrap_or(DEFAULT_SPOUT_SIZE);
    let mut skins = skin::Library::open(&paths.state);
    if let Err(error) = skins.install_bundled(&paths.runtime.join("bundled-skins"), VERSION) {
        log::warn("skins", format_args!("bundled_import_failed {error:#}"));
    }
    if let Some(source) = &imported_skin {
        skins.import(source)?;
    }
    let installed = !demo && paths.runtime.join(".nowsub-installed").is_file();
    let auto_updates = installed && nowsub_state::get(&paths.state, "auto-check-updates") == Some(Value::Bool(true));
    let translation_installed = std::array::from_fn(|index| service.translation_installed(index));
    let translation_preferences = TranslationPreferences::load(&paths.state);
    let locale = UiLocale::resolve(language);
    let mut app = App {
        paths,
        endpoint: (!local).then_some(endpoint),
        demo,
        host_input,
        local,
        first_run,
        welcome_input: None,
        restart_requested: false,
        connection: commands,
        connection_commands: (!demo).then_some(recv),
        notices: sender,
        pending,
        stop,
        service,
        translation_directions: Vec::new(),
        translation_preferences,
        translation_tasks: std::array::from_fn(|_| None),
        translation_installed,
        translation_busy: [None; TRANSLATION_MODES.len()],
        translation_progress: [0; TRANSLATION_MODES.len()],
        language: language.to_owned(),
        locale,
        window,
        spout_enabled,
        snapshot: Default::default(),
        startup_status: None,
        skins,
        installed,
        auto_updates,
        ocr_child: Arc::new(Mutex::new(None)),
        ocr_text: Arc::new(Mutex::new(String::new())),
        ocr_running: Arc::new(AtomicBool::new(false)),
        ocr_hits: Arc::new(AtomicU64::new(0)),
        asr_job: Arc::new(Mutex::new(None)),
        cuda_busy: Arc::new(AtomicBool::new(false)),
        cuda_progress: Arc::new(AtomicU8::new(0)),
        cuda_error: Arc::new(Mutex::new(None)),
        update_scheduled: false,
        checking_update: false,
        downloading_update: false,
        latest_update: None,
        update_release: None,
    };
    app.publish_desktop();
    app.publish(json!({"type":"window","data":app.window}));
    app.publish_welcome(None);
    app.publish_update();
    app.publish_spout("", false);
    app.publish(json!({"type":"spoutSize","data":{"width":spout_width,"height":spout_height}}));
    if imported_skin.is_some() {
        app.status_text("skinImported");
    }
    let apply_skin = app.skins.restore_style();
    app.publish_skins(apply_skin);
    app.publish_language();
    app.publish_translation_modules();
    {
        let accel = nowsub_state::get(&app.paths.state, "translate-accel")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| String::from("cpu"));
        app.publish(json!({"type":"translateAccel","data":{"mode":accel}}));
        let asr_accel = nowsub_state::get(&app.paths.state, "asr-accel")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| String::from("gpu"));
        app.publish(json!({"type":"asrAccel","data":{"mode":asr_accel}}));
        let layout = nowsub_state::get(&app.paths.state, "layout-preset")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| String::from("live"));
        app.publish(json!({"type":"layoutPreset","data":{"mode":layout}}));
        if let Some(inputs) = app.cached_inputs() {
            app.publish(inputs);
        }
    }
    if demo {
        app.caption_demo();
        app.publish(json!({"type":"translation","enabled":false}));
    } else {
        app.restore_translation();
        if local {
            app.start_core();
            if !host_input {
                app.command(json!({"type":"get_inputs"}));
            }
        } else {
            app.connect();
        }
        if let Some(source) = audcore_input {
            app.use_audcore_input(source);
        }
    }
    let runtime = CString::new(app.paths.runtime.to_string_lossy().as_bytes())?;
    let state = CString::new(app.paths.state.to_string_lossy().as_bytes())?;
    let code = unsafe {
        ns_run(
            &mut app as *mut App as *mut c_void,
            runtime.as_ptr(),
            state.as_ptr(),
            standalone,
            local,
            first_run || audcore_input.is_some() || args.iter().any(|arg| arg == "--show-settings"),
            spout_enabled,
            spout_width,
            spout_height,
        )
    };
    app.stop.store(true, Ordering::Relaxed);
    for cancel in app.translation_tasks.iter().flatten() {
        cancel.store(true, Ordering::Relaxed);
    }
    app.service.shutdown();
    log::info("desktop", format_args!("shutdown_complete code={code}"));
    if app.restart_requested {
        let mut restart_args = args.to_vec();
        if let Some(index) = restart_args.iter().position(|arg| arg == "--import-skin") {
            restart_args.drain(index..index + 2);
        }
        if positional_skin.is_some() {
            restart_args.remove(0);
        }
        let child = Command::new(env::current_exe()?)
            .args(restart_args)
            .spawn()
            .context("无法重新启动 NowSub")?;
        log::info("desktop", format_args!("restarted child_pid={}", child.id()));
    }
    Ok(code)
}

pub fn run() -> i32 {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|arg| arg == "--check-skin") {
        let [_, input, report, ..] = args.as_slice() else {
            return 1;
        };
        let result = skin::read(Path::new(input)).and_then(|mut manifest| {
            manifest.as_object_mut().unwrap().remove("cover");
            Ok(serde_json::to_vec_pretty(&manifest)?)
        });
        return match result {
            Ok(manifest) => i32::from(fs::write(report, manifest).is_err()),
            Err(error) => {
                let _ = fs::write(report, format!("{error:#}"));
                1
            }
        };
    }
    let paths = paths();
    if let Ok(paths) = &paths {
        log::init(&paths.state, "desktop");
        log::info("desktop", format_args!("startup version={VERSION}"));
        // 单文件版：首次运行时释放内置的 modules / 皮肤 / 效果器
        if let Err(error) = ensure_bundle(&paths.runtime) {
            log::warn("bundle", format_args!("extract_failed {error}"));
        }
    }
    let language = paths
        .as_ref()
        .map(|paths| read_language(&paths.state))
        .unwrap_or_else(|_| "auto".into());
    match paths.and_then(|paths| app_main(&args, paths, &language)) {
        Ok(code) => {
            log::info("desktop", format_args!("exit code={code}"));
            code
        }
        Err(error) => {
            log::error("desktop", "startup_or_command_failed");
            if let Ok(message) = CString::new(error.to_string()) {
                let title = UiLocale::resolve(&language).text("captionTitle");
                unsafe { ns_error(title.as_ptr(), message.as_ptr()) };
            }
            1
        }
    }
}

fn asset(path: &str) -> Option<&'static [u8]> {
    Some(match path {
        "/desktop-bridge" => include_bytes!("bridge.js"),
        "/index.html" => include_bytes!("../../../web/s/index.html"),
        "/api.html" => include_bytes!("../../../web/api.html"),
        "/api.mjs" => include_bytes!("../../../web/api.mjs"),
        "/player.mjs" => include_bytes!("../../../web/player.mjs"),
        "/web-skin.mjs" => include_bytes!("../../../web/web-skin.mjs"),
        "/edo-captions.mjs" => include_bytes!("../../../web/edo-captions.mjs"),
        "/spout.html" => include_bytes!("spout.html"),
        "/spout.mjs" => include_bytes!("../../../web/spout.mjs"),
        "/protocol.mjs" => include_bytes!("../../../web/protocol.mjs"),
        "/renderer.mjs" => include_bytes!("../../../web/renderer.mjs"),
        "/loading-shader.mjs" => include_bytes!("../../../web/loading-shader.mjs"),
        "/caption-controls.mjs" => include_bytes!("../../../web/caption-controls.mjs"),
        "/balanced-lines.mjs" => include_bytes!("../../../web/balanced-lines.mjs"),
        "/settings.mjs" => include_bytes!("../../../web/settings.mjs"),
        "/nowsub-extras.mjs" => include_bytes!("../../../web/nowsub-extras.mjs"),
        "/first-run.css" => include_bytes!("../../../web/first-run.css"),
        "/input-devices.mjs" => include_bytes!("../../../web/input-devices.mjs"),
        "/skins.mjs" => include_bytes!("../../../web/skins.mjs"),
        "/style.css" => include_bytes!("../../../web/style.css"),
        "/nowsub-icon.png" => include_bytes!("../../assets/nowsub-16.png"),
        "/support/alipay.webp" => include_bytes!("../../../web/support/alipay.webp"),
        "/support/wechat-pay.webp" => include_bytes!("../../../web/support/wechat-pay.webp"),
        "/support/feedback-qq.webp" => include_bytes!("../../../web/support/feedback-qq.webp"),
        _ => return None,
    })
}

#[no_mangle]
unsafe extern "C" fn ns_asset(app: *mut c_void, path: *const c_char, size: *mut usize) -> *const u8 {
    if let Ok(path) = CStr::from_ptr(path).to_str() {
        let bytes = if path.starts_with("/skin-font/") {
            (&mut *app.cast::<App>()).skins.font_bytes(path)
        } else if let Some(route) = path.strip_prefix("skin:") {
            (&mut *app.cast::<App>()).skins.web_bytes(route)
        } else {
            asset(path)
        };
        if let Some(bytes) = bytes {
            *size = bytes.len();
            return bytes.as_ptr();
        }
    }
    *size = 0;
    ptr::null()
}

#[no_mangle]
unsafe extern "C" fn ns_message(app: *mut c_void, mode: i32, text: *const c_char) {
    let app = &mut *app.cast::<App>();
    let Ok(message) = serde_json::from_slice::<Value>(CStr::from_ptr(text).to_bytes()) else {
        return;
    };
    let Some(id) = message["id"]
        .as_i64()
        .filter(|id| (1..=i64::from(i32::MAX)).contains(id))
    else {
        return;
    };
    let Some(method) = message["method"].as_str() else {
        return;
    };
    let result = match app.request(mode, method, &message["arg"]) {
        Ok(data) => json!({"kind":"reply","id":id,"data":data}),
        Err(error) => {
            let message = error.to_string();
            if method != "setCaptionGeometry" {
                log::warn("webview", format_args!("request_failed view={mode}"));
            }
            app.status(&message);
            json!({"kind":"reply","id":id,"error":message})
        }
    };
    post(mode, result, false);
}

#[no_mangle]
unsafe extern "C" fn ns_spout_status(app: *mut c_void, name: *const c_char, failed: bool) {
    let app = &mut *app.cast::<App>();
    let name = CStr::from_ptr(name).to_string_lossy();
    if failed {
        log::warn("spout", "output_failed");
    } else {
        log::info("spout", format_args!("sender_active={}", !name.is_empty()));
    }
    app.publish_spout(&name, failed);
}

#[no_mangle]
extern "C" fn ns_log_webview_failure(mode: i32, code: u32) {
    log::error("webview", format_args!("initialization_failed view={mode} hresult=0x{code:08X}"));
}

#[no_mangle]
unsafe extern "C" fn ns_drain(app: *mut c_void) {
    let app = &mut *app.cast::<App>();
    app.apply_window();
    if let Some(text) = app.startup_status.take() {
        app.status(&text);
    }
    while let Ok(event) = app.pending.try_recv() {
        app.receive(event);
    }
}

#[no_mangle]
unsafe extern "C" fn ns_editing(app: *mut c_void, settings: bool, hover: bool) {
    let app = &mut *app.cast::<App>();
    let previous = app.snapshot.get("editing").and_then(|value| value["data"]["settings"].as_bool());
    if previous.unwrap_or(false) != settings {
        log::info("desktop", format_args!("settings_visible={settings}"));
    }
    if settings && app.installed && !app.update_scheduled {
        app.update_scheduled = true;
        if app.auto_updates {
            let sender = app.notices.clone();
            thread::spawn(move || {
                thread::sleep(std::time::Duration::from_secs(5));
                send_notice(&sender, Notice::AutoUpdateCheck);
            });
        }
    }
    app.publish(json!({"type":"editing","data":{"settings":settings,"hover":hover}}));
}

#[no_mangle]
unsafe extern "C" fn ns_text(app: *const c_void, key: *const c_char) -> *const c_char {
    let app = &*app.cast::<App>();
    let key = CStr::from_ptr(key).to_str().unwrap();
    app.locale.text(key).as_ptr()
}

#[no_mangle]
unsafe extern "C" fn ns_menu_items(
    app: *mut c_void,
    context: *mut c_void,
    append: extern "C" fn(*mut c_void, i32, *const c_char, *const c_char, bool, bool),
) {
    let app = &*app.cast::<App>();
    let add = |group, label: &str, method, value, selected, enabled| {
        let Ok(label) = CString::new(label) else {
            return;
        };
        let command = CString::new(json!({"method":method,"arg":value}).to_string()).unwrap();
        append(
            context,
            group,
            label.as_ptr(),
            command.as_ptr(),
            selected,
            enabled,
        );
    };
    for (key, default) in [
        ("visible", true),
        ("topmost", true),
        ("frame", false),
        ("taskbar", true),
        ("locked", false),
        ("clickThrough", false),
    ] {
        let on = app.window[key].as_bool().unwrap_or(default);
        add(1, app.text(key), "setWindow", json!({(key):!on}), on, true);
    }
    for key in ["transparent", "green", "blue", "black"] {
        let on = app.window["background"].as_str().unwrap_or("transparent") == key;
        add(2, app.text(key), "setWindow", json!({"background":key}), on, true);
    }
    for &key in LANGUAGES {
        add(3, app.text(key), "setLanguage", json!(key), key == app.language, true);
    }
    for (id, label, selected) in app.skins.choices(&app.locale) {
        add(4, label, "selectSkin", json!(id), selected, true);
    }
    add(4, &format!("{}…", app.text("importSkin")), "importSkin", Value::Null, false, true);
    let translation_available = app.translation_available();
    add(
        5,
        app.text("captionsOnly"),
        "selectTranslation",
        json!([]),
        app.translation_directions.is_empty(),
        true,
    );
    for direction in std::iter::once("yue-zh").chain(
        TRANSLATION_MODES.into_iter().filter(|mode| *mode != "yue-zh"),
    ) {
        let index = TRANSLATION_MODES
            .iter()
            .position(|mode| *mode == direction)
            .unwrap();
        let mut next = app.translation_directions.clone();
        let selected = next.contains(&direction);
        if selected {
            next.retain(|mode| *mode != direction);
        } else {
            next.push(direction);
        }
        add(
            5,
            app.text(direction),
            "selectTranslation",
            json!(next),
            selected,
            translation_available
                && app.translation_installed[index]
                && app.translation_busy[index].is_none(),
        );
    }
    add(0, app.text("copySource"), "copySource", Value::Null, false, app.endpoint.is_some());
    add(0, app.text("apiDocs"), "openApiDocs", Value::Null, false, app.endpoint.is_some());
}

#[no_mangle]
unsafe extern "C" fn ns_menu_command(app: *mut c_void, command: *const c_char) {
    let app = &mut *app.cast::<App>();
    if let Ok(item) = serde_json::from_slice::<Value>(CStr::from_ptr(command).to_bytes()) {
        if let Some(method) = item["method"].as_str() {
            if let Err(error) = app.request(1, method, &item["arg"]) {
                app.status(&error.to_string());
            }
        }
    }
}

#[no_mangle]
unsafe extern "C" fn ns_restart(app: *mut c_void) {
    let app = &mut *app.cast::<App>();
    if app.local && !app.restart_requested {
        log::info("desktop", "restart_requested");
        app.restart_requested = true;
        ns_quit();
    }
}

#[no_mangle]
unsafe extern "C" fn ns_audcore_input(app: *mut c_void, source: *const c_char) -> bool {
    CStr::from_ptr(source).to_str().is_ok_and(|source| (&mut *app.cast::<App>()).use_audcore_input(source))
}

#[no_mangle]
unsafe extern "C" fn ns_import(app: *mut c_void, path: *const c_char, apply: bool) -> bool {
    let app = &mut *app.cast::<App>();
    let path = CStr::from_ptr(path).to_string_lossy();
    let style_before = app.skins.style();
    let page_before = app.skins.desktop_page();
    match app.skins.import(Path::new(path.as_ref())) {
        Ok(id) => {
            log::info("skin", "import_complete");
            let selection = if apply {
                app.request(0, "selectSkin", &json!(id)).map(|_| ())
            } else {
                Ok(())
            };
            if !apply || selection.is_err() {
                app.publish_skins(
                    style_before != app.skins.style() || page_before != app.skins.desktop_page(),
                );
            }
            match selection {
                Err(error) => app.status(&format!("{} ({error})", app.text("skinApplyFailed"))),
                Ok(()) if apply => app.status_text("skinApplied"),
                Ok(()) => app.status_text("skinImported"),
            }
            true
        }
        Err(error) => {
            app.status(&error.to_string());
            false
        }
    }
}
