// DesktopDocs · Tauri 后端
//
// 数据模型：SQLite（.desktopdocs/library.db）只存元数据，正文与附件二进制落在数据文件夹里，
// 每个文件用「库内 salt + 文件 id」派生密钥加密（与数据库密码无关，换密码不用重写文件）。
//   documents/      正文存储：<文件夹>/<文档 id>.dd（AES-256-GCM 密文）
//   attachments/    附件存储：年/月/日/<附件 id>.dd（密文）
//   .desktopdocs/   library.db、cache/（打开附件时的临时导出）；没有别的元文件

mod api;
mod brand;
mod db;
mod docfile;
mod export;
mod git;
mod settings_store;
mod tts;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use zeroize::Zeroizing;

use db::{DraftRow, Library};

/* ------------------------------- 数据结构 ------------------------------- */

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub vault_path: String,
    pub theme: String,
    pub recent_vaults: Vec<String>,
    pub last_doc: String,
    pub auto_lock_minutes: u32,
    pub lock_on_start: bool,
    pub hello_enabled: bool,
    /// 是否已经走过首次启动配置（数据文件夹 / 密钥 / 外观）
    pub onboarded: bool,
    /// 界面字体：字体库里的 id，空串 / "system" 表示跟随系统
    pub ui_font: String,
    /// 界面字号（px）
    pub ui_size: f64,
    /// 强调色：violet / blue / teal / amber / rose
    pub accent: String,
    /// 正文字体：字体库里的 id，或 "system"
    pub editor_font: String,
    /// 正文字号（px）
    pub editor_size: f64,
    /// 正文行高倍数
    pub editor_line_height: f64,
    /// 正文栏宽（px，0 表示铺满）
    pub editor_width: u32,
    /// 段间距（px）
    pub editor_para_gap: f64,
    /// 段首缩进两字（中文排版）
    pub editor_indent: bool,
    /// 代码 / 等宽字体 id
    pub editor_mono: String,
    /// 自动保存延时（秒）
    pub autosave_seconds: u32,
    /// 编辑区拼写检查
    pub spellcheck: bool,
    /// 扩展：正文公式（KaTeX）渲染
    pub math_enabled: bool,
    /// 扩展：Mermaid 图表渲染
    pub mermaid_enabled: bool,
    /// 扩展：Chart.js 统计图渲染
    pub chart_enabled: bool,
    /// 左侧导航树是否展开
    pub sidebar: bool,
    /// 左侧导航树宽度（px）
    pub side_width: u32,
    /// 右侧大纲 / 属性 / 附件栏是否展开
    pub inspector: bool,
    /// 右侧面板宽度（px）
    pub ins_width: u32,
    /// 自定义背景图（绝对路径，空串表示不启用）
    pub bg_image: String,
    /// 背景图不透明度（0–100）
    pub bg_opacity: f64,
    /// 背景模糊半径（px）
    pub bg_blur: f64,
    /// 背景蒙层浓度（0–100，越大图片越淡、文字越清楚）
    pub bg_dim: f64,
    /// 填充方式：cover / contain / tile
    pub bg_fit: String,
    /// 是否常驻托盘：关窗只隐藏、不退出
    pub close_to_tray: bool,
    /// 是否隐藏系统托盘图标（靠快捷键或再次启动唤回窗口）
    pub hide_tray_icon: bool,
    /// 显示 / 隐藏主窗口的全局快捷键（空串表示不注册），如 "Ctrl+Shift+D"
    pub hotkey_toggle: String,
    /// 截图的全局快捷键（空串表示不注册），默认 "Alt+A"
    #[serde(default = "default_hotkey_shot")]
    pub hotkey_shot: String,
    /// 截图默认去向：copy（剪贴板）/ save（另存为）/ insert（插入当前文档）
    #[serde(default = "default_shot_action")]
    pub shot_default_action: String,
    /// 导航树里展开着的文件夹（None = 还没记过，按默认展开第一层）
    #[serde(default)]
    pub open_dirs: Option<Vec<String>>,
    /// 导航树排序方式：name（名称）/ mtime（修改时间）/ usage（使用频率）/ manual（手动拖动）
    pub tree_sort: String,
    /// 手动排序：父目录 path（空串为根）→ 子项 path 的顺序
    #[serde(default)]
    pub tree_order: std::collections::HashMap<String, Vec<String>>,
    /// 导航树顺序：path → sort 值，越小越靠前；没记过的项落在同组末尾
    #[serde(default)]
    pub tree_sort_index: std::collections::HashMap<String, i64>,
    /// 是否开启 API：开了才在侧栏露出「接口」入口、才允许把文档标记成可调用
    pub api_enabled: bool,
    /// 语音朗读总开关：默认关闭，设置里打开后才显示朗读按钮
    pub tts_enabled: bool,
    /// 在线音色 id（Edge Read Aloud），如 zh-CN-XiaoxiaoNeural
    pub tts_voice: String,
    /// 朗读语速，百分比：-50 ~ +100
    pub tts_rate: i32,
    /// 朗读预加载：边读当前段，提前合成后面多少段（1 ~ 8）
    pub tts_prefetch: u32,
    /// 语音缓存上限（MB）：超过后按时间从旧到新清理
    #[serde(default = "default_tts_cache_mb")]
    pub tts_cache_mb: u32,
    /// 全文索引总开关：关掉后不再建索引，搜索直接返回空结果
    pub search_index_enabled: bool,
    /// 附件预览：音频扩展名（小写、不带点）
    #[serde(default = "default_preview_audio_ext")]
    pub preview_audio_ext: Vec<String>,
    /// 附件预览：视频扩展名
    #[serde(default = "default_preview_video_ext")]
    pub preview_video_ext: Vec<String>,
    /// 附件预览：纯文本扩展名
    #[serde(default = "default_preview_text_ext")]
    pub preview_text_ext: Vec<String>,
    /// 附件预览：代码文本扩展名
    #[serde(default = "default_preview_code_ext")]
    pub preview_code_ext: Vec<String>,
    /// 数据文件夹位置：documents（用户文档下的 DesktopDocs）/ program（程序目录下的 data）
    pub data_location: String,
    /// 这个数据文件夹是不是一个 git 仓库（关掉就是纯本地）
    pub git_enabled: bool,
    /// git 远端地址
    pub git_remote: String,
    /// 有改动就自动提交
    pub git_auto_commit: bool,
    /// 提交后再推到云端
    pub git_auto_push: bool,
    /// 保留最近多少个快照（0 = 不清理）
    pub git_keep_snapshots: u32,
    /// 自动同步间隔（分钟），0 = 只在手动点
    pub git_sync_minutes: u32,
}

/* ------------------------------- 字体库 ------------------------------- */

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FontFace {
    pub file: String,
    pub weight: u16,
    /// src 里的 format()，默认 woff2；原生 ttf 写 truetype
    #[serde(default = "face_format_default")]
    pub format: String,
}

fn face_format_default() -> String {
    "woff2".into()
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FontEntry {
    pub id: String,
    pub name: String,
    /// sans / serif / kai / mono / display
    pub kind: String,
    #[serde(default)]
    pub desc: String,
    #[serde(default)]
    pub files: Vec<FontFace>,
    /// 系统已装的字体族名：本地引用，不随安装包分发
    #[serde(default)]
    pub local: Option<String>,
}

/// 字体库目录：打包后在 exe 同级的 fonts/；开发时回落到 src-tauri/fonts
fn fonts_dir(app: &AppHandle) -> PathBuf {
    let mut candidates: Vec<PathBuf> = vec![];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("fonts"));
            // dev: target/debug/desktop-docs.exe -> src-tauri/fonts
            if let Some(up2) = dir.parent().and_then(|d| d.parent()) {
                candidates.push(up2.join("fonts"));
            }
        }
    }
    if let Ok(res) = app.path().resource_dir() {
        candidates.push(res.join("fonts"));
    }
    for c in &candidates {
        if c.is_dir() {
            return c.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("fonts"))
}

#[tauri::command]
fn list_fonts(app: AppHandle) -> Result<Vec<FontEntry>, String> {
    let dir = fonts_dir(&app);
    let manifest = dir.join("fonts.json");
    let text = match fs::read_to_string(&manifest) {
        Ok(t) => t,
        // 没有字体库（比如自己编译的版本）不算错误：返回空列表，前端回落到系统字体
        Err(_) => return Ok(vec![]),
    };
    let parsed: Vec<FontEntry> =
        serde_json::from_str(&text).map_err(|e| format!("fonts.json 解析失败：{e}"))?;
    Ok(parsed
        .into_iter()
        .filter(|f| {
            if f.files.is_empty() {
                f.local.is_some()
            } else {
                f.files.iter().all(|x| dir.join(&x.file).is_file())
            }
        })
        .collect())
}

#[tauri::command]
fn fonts_dir_path(app: AppHandle) -> String {
    fonts_dir(&app).to_string_lossy().to_string()
}

fn ext_list(items: &[&str]) -> Vec<String> {
    items.iter().map(|x| (*x).to_string()).collect()
}

fn default_preview_audio_ext() -> Vec<String> {
    ext_list(&["mp3", "wav", "m4a", "flac", "ogg", "aac", "opus", "aiff", "aif", "wma"])
}

fn default_tts_cache_mb() -> u32 {
    tts::DEFAULT_CACHE_MB
}

fn default_preview_video_ext() -> Vec<String> {
    ext_list(&["mp4", "mov", "webm", "mkv", "avi", "wmv", "flv", "m4v", "mpg", "mpeg", "3gp", "ogv"])
}

fn default_preview_text_ext() -> Vec<String> {
    ext_list(&["txt", "md", "markdown", "log", "csv", "tsv", "srt", "vtt", "nfo", "text"])
}

fn default_preview_code_ext() -> Vec<String> {
    ext_list(&[
        "css", "scss", "sass", "less", "styl", "stylus",
        "js", "jsx", "mjs", "cjs", "tsx", "cts",
        "vue", "svelte", "astro",
        "json", "json5", "jsonc", "jsonl",
        "yaml", "yml", "toml", "ini", "conf", "cfg", "env", "properties",
        "xml", "xsl", "xslt", "plist",
        "sql", "graphql", "gql", "prisma", "proto",
        "sh", "bash", "zsh", "fish", "ksh", "nsh", "ps1", "psm1", "bat", "cmd",
        "py", "pyw", "rb", "go", "rs", "java", "kt", "kts",
        "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "cs", "php", "swift", "dart",
        "lua", "r", "rmd", "scala", "groovy", "gradle", "pl", "pm",
        "ex", "exs", "erl", "hrl", "hs", "lhs", "clj", "cljs", "cljc", "edn",
        "fs", "fsi", "fsx", "vb", "zig", "nim", "cr", "v", "sol", "move",
        "asm", "s", "mk", "cmake", "tf", "hcl",
        "nginx",
    ])
}

fn default_hotkey_shot() -> String {
    "Alt+A".into()
}

fn default_shot_action() -> String {
    "copy".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            vault_path: String::new(),
            theme: "light".into(),
            recent_vaults: vec![],
            last_doc: String::new(),
            auto_lock_minutes: 5,
            lock_on_start: false,
            hello_enabled: true,
            onboarded: false,
            ui_font: "ms-yahei".into(),
            ui_size: 13.0,
            accent: "blue".into(),
            editor_font: "noto-sans-sc".into(),
            editor_size: 16.0,
            editor_line_height: 1.85,
            editor_width: 860,
            editor_para_gap: 14.0,
            editor_indent: false,
            editor_mono: "jetbrains-mono".into(),
            autosave_seconds: 2,
            spellcheck: false,
            math_enabled: false,
            mermaid_enabled: false,
            chart_enabled: false,
            sidebar: true,
            side_width: 292,
            inspector: true,
            ins_width: 306,
            bg_image: String::new(),
            bg_opacity: 80.0,
            bg_blur: 12.0,
            bg_dim: 30.0,
            bg_fit: "cover".into(),
            close_to_tray: true,
            hide_tray_icon: false,
            hotkey_toggle: "Ctrl+Shift+D".into(),
            hotkey_shot: default_hotkey_shot(),
            shot_default_action: default_shot_action(),
            open_dirs: None,
            tree_sort: "name".into(),
            tree_order: std::collections::HashMap::new(),
            tree_sort_index: std::collections::HashMap::new(),
            api_enabled: false,
            tts_enabled: false,
            tts_voice: "zh-CN-XiaoxiaoNeural".into(),
            tts_rate: 0,
            tts_prefetch: 3,
            tts_cache_mb: default_tts_cache_mb(),
            search_index_enabled: true,
            preview_audio_ext: default_preview_audio_ext(),
            preview_video_ext: default_preview_video_ext(),
            preview_text_ext: default_preview_text_ext(),
            preview_code_ext: default_preview_code_ext(),
            data_location: "documents".into(),
            git_enabled: false,
            git_remote: String::new(),
            git_auto_commit: true,
            git_auto_push: true,
            git_keep_snapshots: 30,
            git_sync_minutes: 10,
        }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DocRef {
    pub path: String,
    pub title: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TreeNode {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub children: Vec<TreeNode>,
    pub mtime: u64,
    pub size: u64,
    /// 文档标签（文件夹为空）
    #[serde(default)]
    pub tags: Vec<String>,
    /// 是否星标（文件夹恒为 false）
    #[serde(default)]
    pub starred: bool,
    /// 打开次数（文件夹为 0；前端按子树合计算文件夹权重）
    #[serde(default)]
    pub opens: u64,
    /// 是否允许外部 API 调用（文件夹恒为 false）
    #[serde(default)]
    pub api: bool,
    /// 是否允许把整篇正文拷走（只有 api = true 时才有意义）
    #[serde(default)]
    pub api_copy: bool,
    /// 是否允许下载原文件与附件（同样只在 api = true 时有意义）
    #[serde(default)]
    pub api_download: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    /// 文档里的引用形式：docimg://@<id>
    pub path: String,
    pub name: String,
    pub size: u64,
    pub kind: String,
    pub mtime: u64,
    pub rel: String,
    /// 被多少篇文档引用（0 = 没人用，可以在附件库里清掉）
    pub refs: i64,
}

/// 附件库「按文章」视图的一组：一篇引用过附件的文档，以及它用到的附件 id
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDocGroup {
    pub path: String,
    pub title: String,
    pub mtime: u64,
    pub ids: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultProbe {
    /// 配置里记着的文件夹（可能还不存在）
    pub path: String,
    /// 这个文件夹里有没有 library.db
    pub has_db: bool,
    /// 库文件状态：none / plain / encrypted / corrupt
    pub db_state: String,
    /// 加密库文件头里的 16 字节 salt（base64）；明文库为空
    pub salt: Option<String>,
    /// 这次构建是否带 SQLCipher
    pub sqlcipher: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStats {
    pub docs: u64,
    pub size: u64,
    pub attachments: u64,
    pub drafts: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub docs: u64,
    pub files: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentTransfer {
    kind: String,
    stage: String,
    done: usize,
    total: usize,
    name: String,
}

fn emit_transfer(app: &AppHandle, kind: &str, stage: &str, done: usize, total: usize, name: &str) {
    let _ = app.emit(
        "attachment-transfer",
        AttachmentTransfer {
            kind: kind.to_string(),
            stage: stage.to_string(),
            done,
            total,
            name: name.to_string(),
        },
    );
}

pub struct AppState {
    vault: Mutex<Option<PathBuf>>,
    lib: Mutex<Option<Library>>,
    /// 当前库的数据库口令（只在本次进程里留着；锁屏不清，退出应用才没）
    /// Zeroizing：被覆盖或进程退出时把内存擦掉，别留一整天明文
    db_pwd: Mutex<Option<Zeroizing<String>>>,
    /// 最近一次解密过的附件明文。视频拖动进度会连续发多个 Range 请求，
    /// 每次都从密文重新解 30MB 太浪费；只缓存一份，换附件就替换。
    att_cache: Mutex<Option<(String, String, Arc<Vec<u8>>)>>,
    /// 同一时刻只允许一个线程解附件；解 30MB 视频时别并发解好几份，
    /// 同时尽量不长时间占着 library 锁，避免保存正文被拖住。
    att_lock: Mutex<()>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            vault: Mutex::new(None),
            lib: Mutex::new(None),
            db_pwd: Mutex::new(None),
            att_cache: Mutex::new(None),
            att_lock: Mutex::new(()),
        }
    }
}

/* --------------------------- 附件引用索引 ---------------------------
 * 引用数要读全库正文，篇数一多就慢，所以不在命令线程里现算：
 * 任何会改动正文 / 附件的操作都把 REFS_DIRTY 置上，后台线程去重算，
 * 算完写进缓存并把结果 emit 给前端（附件面板据此标「未引用」）。
 */

static REFS_DIRTY: AtomicBool = AtomicBool::new(true);
static REFS_CACHE: Mutex<Option<Vec<(String, i64)>>> = Mutex::new(None);

/// 后台索引线程是否还在对账/建索引（前端只读这个状态，不参与调度）
static SEARCH_INDEX_BUILDING: AtomicBool = AtomicBool::new(true);

fn mark_refs_dirty() {
    REFS_DIRTY.store(true, Ordering::SeqCst);
}

/// 换库 / 加解锁时整份缓存作废
fn reset_refs() {
    if let Ok(mut c) = REFS_CACHE.lock() {
        *c = None;
    }
    mark_refs_dirty();
}

/// 缓存里有就直接用；第一次（或刚作废）才现算一次并填上
fn ref_counts_cached(l: &Library) -> Vec<(String, i64)> {
    if let Ok(c) = REFS_CACHE.lock() {
        if let Some(v) = c.as_ref() {
            return v.clone();
        }
    }
    let fresh = l.ref_counts();
    if let Ok(mut c) = REFS_CACHE.lock() {
        *c = Some(fresh.clone());
    }
    REFS_DIRTY.store(false, Ordering::SeqCst);
    fresh
}

/* ------------------------------- 基础工具 ------------------------------- */

fn config_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn settings_file(app: &AppHandle) -> PathBuf {
    // 设置只存数据文件夹一份：`.desktopdocs/desktopdocs.cfg`
    // 数据位置固定是「文档/DesktopDocs」，不再往 AppData/Roaming 写第二份。
    documents_dir(app)
        .join(".desktopdocs")
        .join(settings_store::file_name())
}

/// 旧版放在 AppData/Roaming/DesktopDocs 的设置文件；升级时读一次、迁走后就删掉
fn legacy_settings_files(app: &AppHandle) -> Vec<PathBuf> {
    let dir = config_dir(app);
    let mut out = vec![dir.join(settings_store::file_name())];
    out.extend(settings_store::old_file_names().iter().map(|name| dir.join(name)));
    out
}

/// 新格式解不开时尝试旧 JSON；都不行就返回 None
fn decode_settings(bytes: &[u8]) -> Option<Settings> {
    if settings_store::is_encrypted(bytes) {
        let plain = settings_store::open(bytes).ok()?;
        serde_json::from_slice(&plain).ok()
    } else {
        serde_json::from_slice(bytes).ok()
    }
}

fn read_settings(app: &AppHandle) -> Settings {
    if let Ok(bytes) = fs::read(settings_file(app)) {
        if let Some(s) = decode_settings(&bytes) {
            return s;
        }
    }

    // 旧版 AppData 设置：读出来后立刻迁到数据文件夹，并删掉旧文件
    for old in legacy_settings_files(app) {
        if let Ok(bytes) = fs::read(&old) {
            if let Some(s) = decode_settings(&bytes) {
                let _ = write_settings(app, &s);
                return s;
            }
        }
    }

    Settings::default()
}

fn remove_legacy_settings(file: &Path) {
    match fs::remove_file(file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("删除旧设置文件失败（{}）：{e}", file.display()),
    }
}

fn cleanup_legacy_config_dir(app: &AppHandle) {
    let dir = config_dir(app);
    if dir == Path::new(".") {
        return;
    }
    // 旧版窗口状态插件留下的文件；现在窗口状态存在数据文件夹里
    let _ = fs::remove_file(dir.join(".window-state.json"));
    if let Ok(mut entries) = fs::read_dir(&dir) {
        if entries.next().is_none() {
            let _ = fs::remove_dir(&dir);
        }
    }
}

fn write_settings(app: &AppHandle, s: &Settings) -> Result<(), String> {
    // 首次配置还没选数据文件夹时，不要在空目录里提前创建 `.desktopdocs`：
    // 那会让「用 Git 备份」克隆到一个非空文件夹，直接失败。
    // 选了文件夹之后（克隆完成、或选择纯本地）就要允许写配置，
    // 否则下一步「设置数据库密码」会因为后端读不到 vaultPath 而报「尚未选择文档库」。
    if !s.onboarded && s.vault_path.trim().is_empty() {
        return Ok(());
    }
    let plain = Zeroizing::new(serde_json::to_vec(s).map_err(|e| e.to_string())?);
    let body = settings_store::seal(&plain)?;

    docfile::write_atomic(&settings_file(app), &body)?;
    // 升级后只保留数据文件夹这一份，AppData 里的旧设置清掉
    for old in legacy_settings_files(app) {
        remove_legacy_settings(&old);
    }
    cleanup_legacy_config_dir(app);
    Ok(())
}

fn ensure_vault(root: &Path) -> Result<(), String> {
    if !root.exists() {
        fs::create_dir_all(root).map_err(|e| format!("创建数据文件夹失败：{e}"))?;
    }
    for sub in [
        "documents",
        "attachments",
        ".desktopdocs",
        ".desktopdocs/cache",
    ] {
        fs::create_dir_all(root.join(sub)).map_err(|e| format!("创建 {sub} 失败：{e}"))?;
    }
    Ok(())
}

fn safe_join(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim_start_matches(['/', '\\']);
    if rel.split(['/', '\\']).any(|p| p == "..") || rel.contains(':') {
        return Err("非法路径".into());
    }
    Ok(if rel.is_empty() {
        base.to_path_buf()
    } else {
        base.join(rel)
    })
}

fn vault_root(app: &AppHandle, state: &State<AppState>) -> Result<PathBuf, String> {
    if let Some(v) = state.vault.lock().map_err(|e| e.to_string())?.clone() {
        return Ok(v);
    }
    let s = read_settings(app);
    if s.vault_path.is_empty() {
        return Err("尚未选择文档库".into());
    }
    let p = PathBuf::from(&s.vault_path);
    ensure_vault(&p)?;
    *state.vault.lock().map_err(|e| e.to_string())? = Some(p.clone());
    Ok(p)
}

/// 取库连接（首次访问时打开，库为空则从 documents/ 迁移一次）
fn with_lib<T>(
    app: &AppHandle,
    state: &State<AppState>,
    f: impl FnOnce(&Library) -> Result<T, String>,
) -> Result<T, String> {
    let root = vault_root(app, state)?;
    let mut guard = state.lib.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        let meta = root.join(".desktopdocs");
        fs::create_dir_all(&meta).map_err(|e| format!("创建元数据目录失败：{e}"))?;
        let db_path = meta.join("library.db");

        #[cfg(feature = "sqlcipher")]
        let lib = {
            let pass = state.db_pwd.lock().map_err(|e| e.to_string())?.clone();
            match pass {
                Some(p) if !p.is_empty() => Library::open_with_pass(&db_path, &p)?,
                // 正式版数据库必须加密：没有口令时绝不按明文打开，也不顺手建明文库
                _ => return Err("文档库必须加密，请先设置数据库密码".to_string()),
            }
        };
        #[cfg(not(feature = "sqlcipher"))]
        let lib = Library::open(&db_path)?;

        // 老库：把还躺在 BLOB 里的附件搬到 attachments/…（新库不会有这种行）
        let _ = lib.migrate_attachments(&root);
        // 早期附件是 <id> 裸名落盘的，统一补成 <id>.dd，和正文的密文文件同名同扩展
        let _ = lib.normalize_attachment_paths(&root);
        // 早期统一放在 attachments/images/ 下，现在附件不再只有图片，去掉 images 这一层
        let _ = lib.migrate_attachment_layout(&root);
        *guard = Some(lib);
        // 新打开的库先标成「索引中」，后台线程下一轮对账后按实际结果落回 false
        SEARCH_INDEX_BUILDING.store(db::search_index_enabled(), Ordering::SeqCst);
    }
    f(guard.as_ref().unwrap())
}

fn kind_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "ico" | "avif" => "image",
        "mp4" | "mov" | "webm" | "mkv" | "ts" | "m2ts" | "mts" | "avi" | "wmv" => "video",
        "mp3" | "wav" | "m4a" | "flac" | "ogg" | "aac" => "audio",
        "pdf" => "pdf",
        "doc" | "docx" | "md" | "txt" | "rtf" | "xls" | "xlsx" | "ppt" | "pptx" => "doc",
        _ => "other",
    }
}

fn is_markdown(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// 解析单段 HTTP Range，返回闭区间 [start, end]。
/// 只支持最常见的 bytes=start-end / start- / -suffix；多段 Range 不处理。
fn parse_byte_range(raw: &str, total: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(list) = raw.trim().strip_prefix("bytes=") else {
        return Ok(None);
    };
    let Some(first) = list.split(',').next().map(str::trim) else {
        return Err(());
    };
    let Some((a, b)) = first.split_once('-') else {
        return Err(());
    };
    if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| ())?;
        if n == 0 || total == 0 {
            return Err(());
        }
        let start = total.saturating_sub(n);
        return Ok(Some((start, total - 1)));
    }
    let start: u64 = a.parse().map_err(|_| ())?;
    if start >= total {
        return Err(());
    }
    let end = if b.is_empty() {
        total - 1
    } else {
        b.parse::<u64>().map_err(|_| ())?.min(total - 1)
    };
    if end < start {
        return Err(());
    }
    Ok(Some((start, end)))
}

/// 附件明文缓存上限：单个文件 96MB，超过的就不整份进内存。
const ATT_CACHE_MAX: usize = 96 * 1024 * 1024;

fn cached_attachment(state: &State<AppState>, id: &str) -> Option<(String, Arc<Vec<u8>>)> {
    state
        .att_cache
        .lock()
        .ok()
        .and_then(|c| c.clone())
        .filter(|(cid, _, _)| cid == id)
        .map(|(_, mime, bytes)| (mime, bytes))
}

/// 在后台线程里读密文、解密并放进缓存。这里故意不长时间持有 library 锁：
/// 视频 30MB 在调试版要十几秒，如果锁着库，保存正文、列附件都会被拖住。
fn load_attachment_cached(state: &State<AppState>, id: &str) -> Option<(String, Arc<Vec<u8>>)> {
    if let Some(hit) = cached_attachment(state, id) {
        return Some(hit);
    }
    // 同一附件只解一次；并发的 Range 请求在这里排队，等缓存填好直接复用。
    let _guard = state.att_lock.lock();
    if let Some(hit) = cached_attachment(state, id) {
        return Some(hit);
    }
    let vault = state.vault.lock().ok().and_then(|v| v.clone())?;
    let info = {
        let g = state.lib.lock().ok()?;
        let l = g.as_ref()?;
        let row = l.attachment_by_id(id)?;
        let file = l.attachment_file(&vault, id);
        Some((row.mime, row.salt, file))
    };
    let Some((mime, salt, file)) = info else {
        return None;
    };
    let bytes = if let Some(p) = file {
        fs::read(&p).ok().and_then(|blob| {
            if salt.is_empty() {
                Some(blob)
            } else {
                docfile::open(docfile::ATT_DOMAIN, &salt, id, &blob).ok()
            }
        })
    } else {
        // 老库里还没迁到磁盘的附件，退回库内 BLOB
        state
            .lib
            .lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|l| l.attachment_bytes(&vault, id)))
    }?;
    let arc = Arc::new(bytes);
    if arc.len() <= ATT_CACHE_MAX {
        if let Ok(mut c) = state.att_cache.lock() {
            *c = Some((id.to_string(), mime.clone(), arc.clone()));
        }
    }
    Some((mime, arc))
}

/// 媒体预览前先把附件在后台解好；这样 docimg 协议只做内存切片，
/// 不会在 WebView 的协议线程里解密 30MB 把整个窗口卡住。
#[tauri::command]
async fn prepare_attachment(app: AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let id = attachment_id_of(&path);
        load_attachment_cached(&state, &id)
            .map(|_| ())
            .ok_or_else(|| "附件不存在或解不开".to_string())
    })
    .await
    .map_err(|e| format!("准备附件线程异常：{e}"))?
}
fn media_response(
    mime: &str,
    bytes: &[u8],
    method: &tauri::http::Method,
    range_header: Option<&str>,
) -> tauri::http::Response<Vec<u8>> {
    let total = bytes.len() as u64;
    let mut status = 200u16;
    let mut content_range: Option<String> = None;
    let mut body = Vec::new();

    if method != tauri::http::Method::HEAD {
        if let Some(raw) = range_header {
            match parse_byte_range(raw, total) {
                Ok(Some((s, e))) => {
                    status = 206;
                    content_range = Some(format!("bytes {s}-{e}/{total}"));
                    body = bytes[s as usize..=e as usize].to_vec();
                }
                _ => {
                    status = 416;
                    content_range = Some(format!("bytes */{total}"));
                }
            }
        } else {
            body = bytes.to_vec();
        }
    }

    let mut builder = tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header(
            "Access-Control-Expose-Headers",
            "Content-Range, Content-Length, Accept-Ranges",
        )
        .header("Cache-Control", "max-age=86400")
        .header(
            "Content-Length",
            if method == tauri::http::Method::HEAD {
                total.to_string()
            } else {
                body.len().to_string()
            },
        );
    if let Some(cr) = content_range {
        builder = builder.header("Content-Range", cr);
    }
    builder.body(body).unwrap()
}

fn to_attachment(a: db::AttachRow) -> Attachment {
    to_attachment_refs(a, 0)
}

fn to_attachment_refs(a: db::AttachRow, refs: i64) -> Attachment {
    let url = format!("docimg://@{}", a.id);
    let kind = kind_of(&a.name).to_string();
    Attachment {
        id: a.id,
        path: url.clone(),
        name: a.name,
        size: a.size as u64,
        kind,
        mtime: a.mtime as u64,
        rel: url,
        refs,
    }
}

fn build_tree(rel: &str, folders: &[String], docs: &[db::DocRow]) -> TreeNode {
    let name = if rel.is_empty() {
        "documents".to_string()
    } else {
        rel.rsplit('/').next().unwrap_or(rel).to_string()
    };
    let mut children: Vec<TreeNode> = vec![];
    for f in folders.iter().filter(|f| db::split_path(f).0 == rel) {
        children.push(build_tree(f, folders, docs));
    }
    for d in docs.iter().filter(|d| d.folder == rel) {
        children.push(TreeNode {
            path: d.path.clone(),
            name: d.name.clone(),
            is_dir: false,
            children: vec![],
            mtime: d.mtime as u64,
            size: d.size as u64,
            tags: serde_json::from_str::<Vec<String>>(&d.tags).unwrap_or_default(),
            starred: d.starred != 0,
            opens: d.opens.max(0) as u64,
            api: d.api != 0,
            api_copy: d.api != 0 && d.api_copy != 0,
            api_download: d.api != 0 && d.api_copy != 0 && d.api_download != 0,
        });
    }
    children.sort_by(|a, b| {
        if a.is_dir != b.is_dir {
            return if a.is_dir {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        a.name.to_lowercase().cmp(&b.name.to_lowercase())
    });
    TreeNode {
        path: rel.to_string(),
        name,
        is_dir: true,
        children,
        mtime: 0,
        size: 0,
        tags: vec![],
        starred: false,
        opens: 0,
        api: false,
        api_copy: false,
        api_download: false,
    }
}

/* ------------------------------- 设置 ------------------------------- */

#[tauri::command]
fn load_settings(app: AppHandle) -> Settings {
    read_settings(&app)
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    write_settings(&app, &settings)?;
    // 截图默认去向跟着走，覆盖层回车行为才和设置页一致
    tauri_plugin_shot::set_default_action(&settings.shot_default_action);
    // 接口开关变了就同步 api.json（开了写、关了删）
    api::sync_state(&app);
    Ok(())
}

/// 朗读前清洗 Markdown 并切片：返回纯文本片段，前端逐段合成。
#[tauri::command]
async fn tts_segments(text: String) -> Result<tts::TtsSegments, String> {
    tauri::async_runtime::spawn_blocking(move || tts::segments(&text))
        .await
        .map_err(|e| format!("语音任务异常：{e}"))?
}

/// 逐段合成：每段独立缓存、独立 mp3，播完一段接下一段。
#[tauri::command]
async fn tts_synthesize_piece(
    text: String,
    voice: String,
    rate: i32,
    limit_mb: u32,
) -> Result<tts::TtsAudio, String> {
    tauri::async_runtime::spawn_blocking(move || {
        tts::synthesize_piece(&text, &voice, rate, limit_mb)
    })
    .await
    .map_err(|e| format!("语音任务异常：{e}"))?
}

/// 语音缓存占用：只统计加密后的文件
#[tauri::command]
fn tts_cache_info() -> tts::TtsCacheStats {
    tts::cache_stats()
}

/// 清理语音缓存；返回清理前的大小
#[tauri::command]
fn tts_clear_cache() -> tts::TtsCacheStats {
    tts::clear_cache()
}

/// 按新的上限立刻裁剪一次
#[tauri::command]
fn tts_trim_cache(limit_mb: u32) -> tts::TtsCacheStats {
    tts::trim_cache(limit_mb)
}

/// 音色试听：返回 base64 音频，不落缓存。
#[tauri::command]
async fn tts_preview(text: String, voice: String, rate: i32) -> Result<tts::TtsPreview, String> {
    tauri::async_runtime::spawn_blocking(move || tts::preview(&text, &voice, rate))
        .await
        .map_err(|e| format!("语音任务异常：{e}"))?
}

/// 设置页「服务状态」用：接口是否开着、本地服务地址是多少
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub base: String,
}

#[tauri::command]
fn api_status(app: AppHandle) -> ApiStatus {
    let enabled = read_settings(&app).api_enabled;
    let port = api::port().unwrap_or(0);
    ApiStatus {
        enabled,
        running: enabled && port != 0,
        port,
        base: if port != 0 {
            format!("http://127.0.0.1:{port}")
        } else {
            String::new()
        },
    }
}

#[tauri::command]
fn default_vault_path(app: AppHandle) -> String {
    let base = app
        .path()
        .document_dir()
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("DesktopDocs").to_string_lossy().to_string()
}

/* ------------------------------ 数据位置 ------------------------------ */

/// 窗口位置只存数据文件夹里，不再往 AppData 写第二份。
/// 放在 cache 目录下：这个目录本来就被 Git 备份排除。
#[derive(Serialize, Deserialize, Default)]
struct WindowStateFile {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    #[serde(default)]
    maximized: bool,
}

fn window_state_file(app: &AppHandle) -> PathBuf {
    documents_dir(app)
        .join(".desktopdocs")
        .join("cache")
        .join("window-state.json")
}

fn read_window_state(app: &AppHandle) -> Option<WindowStateFile> {
    let bytes = fs::read(window_state_file(app)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_window_state(app: &AppHandle) {
    // 首次配置完成前不写：窗口状态会顺手建出 `.desktopdocs/cache`，
    // 导致随后的 Git 克隆因为目标文件夹非空而失败。
    if !read_settings(app).onboarded {
        return;
    }
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let size = win.inner_size().unwrap_or_default();
    if size.width == 0 || size.height == 0 {
        return;
    }
    let pos = win.outer_position().unwrap_or_default();
    let state = WindowStateFile {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        maximized: win.is_maximized().unwrap_or(false),
    };
    let Ok(bytes) = serde_json::to_vec(&state) else {
        return;
    };
    let file = window_state_file(app);
    if let Some(parent) = file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = docfile::write_atomic(&file, &bytes) {
        eprintln!("保存窗口状态失败：{e}");
    }
}

/// 数据文件夹固定一个位置：用户文档下的 DesktopDocs。程序目录不再放数据。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DataDirs {
    pub documents: String,
}

fn documents_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .document_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("DesktopDocs")
}

#[tauri::command]
fn data_dirs(app: AppHandle) -> DataDirs {
    DataDirs {
        documents: documents_dir(&app).to_string_lossy().to_string(),
    }
}

/// 把根目录建好。只建根目录——走 git 克隆时，目标必须是空的
#[tauri::command]
fn prepare_data_dir(app: AppHandle, _location: String) -> Result<String, String> {
    let dir = documents_dir(&app);
    fs::create_dir_all(&dir).map_err(|e| format!("创建数据文件夹失败：{e}"))?;
    Ok(dir.to_string_lossy().to_string())
}

fn vault_of_settings(s: &Settings) -> Result<PathBuf, String> {
    if s.vault_path.trim().is_empty() {
        return Err("还没选数据文件夹".to_string());
    }
    Ok(PathBuf::from(s.vault_path.trim()))
}

/// 提交前把 WAL 并回主库：整目录进 Git 时，library.db 必须是完整的自洽文件
fn checkpoint_lib(app: &AppHandle) {
    if let Some(st) = app.try_state::<AppState>() {
        if let Ok(g) = st.lib.lock() {
            if let Some(lib) = g.as_ref() {
                let _ = lib.checkpoint();
            }
        }
    }
}

fn machine_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "本机".to_string())
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GitSyncInfo {
    pub at: i64,
    pub ok: bool,
    pub blocked: bool,
    pub message: String,
}

static GIT_LAST: Mutex<Option<GitSyncInfo>> = Mutex::new(None);
static GIT_BUSY: AtomicBool = AtomicBool::new(false);

fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn remember_git(ok: bool, blocked: bool, message: &str) {
    if let Ok(mut g) = GIT_LAST.lock() {
        *g = Some(GitSyncInfo {
            at: epoch_ms(),
            ok,
            blocked,
            message: message.to_string(),
        });
    }
}

#[tauri::command]
fn git_probe() -> git::GitInfo {
    git::probe()
}

#[tauri::command]
fn git_repo_state(app: AppHandle, path: Option<String>) -> git::GitRepoState {
    let dir = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(read_settings(&app).vault_path),
    };
    if dir.as_os_str().is_empty() {
        return git::GitRepoState::default();
    }
    git::state(&dir)
}

/// 克隆到指定位置（私有库登录交给 git 自己的凭据窗口）
#[tauri::command]
async fn git_clone(url: String, path: String) -> Result<(), String> {
    let u = url.trim().to_string();
    if u.is_empty() {
        return Err("仓库地址不能为空".to_string());
    }
    let target = PathBuf::from(&path);
    tauri::async_runtime::spawn_blocking(move || git::clone(&u, &target))
        .await
        .map_err(|e| format!("克隆线程出错：{e}"))?
}

/// 立即备份：打一个快照（孤儿提交 + 标签）；开了自动推送就推到远端
#[tauri::command]
async fn git_snapshot_now(app: AppHandle) -> Result<git::SnapshotOutcome, String> {
    let s = read_settings(&app);
    let dir = vault_of_settings(&s)?;
    if !git::looks_syncable(&dir) {
        return Err(
            "这个数据文件夹还不是 git 仓库，先在「设置 › 备份」里配置仓库地址。".to_string(),
        );
    }
    if GIT_BUSY.swap(true, Ordering::SeqCst) {
        return Err("上一次备份还没结束，稍等一下".to_string());
    }
    // 手动点「立即备份」就当作真的要备份：配了远端就推，跟自动推送开关无关
    let push = git::has_remote(&dir);
    let keep = s.git_keep_snapshots;
    let msg = git::commit_message(&machine_name());
    checkpoint_lib(&app);
    let r = tauri::async_runtime::spawn_blocking(move || {
        // 先在本机提交一次：既清掉「未备份」提示，也是这次的变化检测
        let mut out = git::snapshot(&dir, false, keep, &msg)?;
        if push {
            match git::push_latest(&dir, keep) {
                Ok(Some(tag)) => {
                    out.pushed = true;
                    if out.skipped {
                        out.message = format!("本机没有新改动；{tag} 之前还没推，这次补推上去了");
                    } else {
                        out.tag = tag.clone();
                        out.message.push_str("；已推到远端");
                    }
                }
                Ok(None) => {
                    if !out.skipped {
                        out.message.push_str("；远端已经有这个快照");
                    }
                }
                Err(e) => return Err(e),
            }
        } else if !out.skipped {
            out.message.push_str("；只存在本机");
        }
        Ok(out)
    })
    .await;
    GIT_BUSY.store(false, Ordering::SeqCst);
    match r {
        Ok(Ok(out)) => {
            remember_git(out.ok, false, &out.message);
            Ok(out)
        }
        Ok(Err(e)) => {
            remember_git(false, false, &e);
            Err(e)
        }
        Err(e) => Err(format!("备份线程出错：{e}")),
    }
}

/// 只改仓库地址（不动工作区）
#[tauri::command]
fn git_remote_set(app: AppHandle, url: String) -> Result<(), String> {
    let s = read_settings(&app);
    let dir = vault_of_settings(&s)?;
    git::remote_set(&dir, url.trim())
}

/// 一键清空云端备份：只删远端 snap-* 标签，本地文件、本地库、本地快照一个不动；
/// also_local = true 时连本机快照一起清，下一次备份就是全新的第一份
#[tauri::command]
async fn git_purge_remote(
    app: AppHandle,
    also_local: Option<bool>,
) -> Result<git::PurgeOutcome, String> {
    let s = read_settings(&app);
    let dir = vault_of_settings(&s)?;
    if !git::looks_syncable(&dir) {
        return Err(
            "这个数据文件夹还不是 git 仓库，先在「设置 › 备份」里配置仓库地址。".to_string(),
        );
    }
    if GIT_BUSY.swap(true, Ordering::SeqCst) {
        return Err("上一次备份还没结束，稍等一下".to_string());
    }
    let with_local = also_local.unwrap_or(false);
    let r = tauri::async_runtime::spawn_blocking(move || git::purge_remote(&dir, with_local)).await;
    GIT_BUSY.store(false, Ordering::SeqCst);
    match r {
        Ok(Ok(o)) => {
            remember_git(true, false, &o.message);
            Ok(o)
        }
        Ok(Err(e)) => {
            remember_git(false, false, &e);
            Err(e)
        }
        Err(e) => Err(format!("清理线程出错：{e}")),
    }
}

#[tauri::command]
fn git_last_sync() -> Option<GitSyncInfo> {
    GIT_LAST.lock().ok().and_then(|g| g.clone())
}

/* ------------------------------- 文档库 ------------------------------- */

#[tauri::command]
fn open_vault(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    let root = PathBuf::from(&path);
    ensure_vault(&root)?;
    // 记一下原来是哪个库：重新装界面时也会走这里（路径没变，口令必须留着）
    #[cfg(feature = "sqlcipher")]
    let prev = state.vault.lock().map_err(|e| e.to_string())?.clone();
    *state.vault.lock().map_err(|e| e.to_string())? = Some(root.clone());
    // 换库：丢掉旧连接，下次访问时打开新库（库为空则自动迁移磁盘内容）
    *state.lib.lock().map_err(|e| e.to_string())? = None;
    // 加密版在没有密钥前不能打开库，等 unlock_db 再连
    #[cfg(not(feature = "sqlcipher"))]
    {
        // 密文库先不碰（当前构建可能不带 SQLCipher），等前端判断完再决定
        let dbp = root.join(".desktopdocs").join("library.db");
        let size = fs::metadata(&dbp).map(|m| m.len()).unwrap_or(0);
        if size == 0 || db::is_plain_db(&dbp) {
            with_lib(&app, &state, |_| Ok(()))?;
        }
    }
    // 换库后旧密钥对新库不适用，清掉强制重新解锁；
    // 还是同一个库（加密之后重新装界面）就绝对不能清，否则刚设好的口令当场失效
    #[cfg(feature = "sqlcipher")]
    if prev.as_ref() != Some(&root) {
        *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
    }
    // 换了库，引用索引整份作废
    reset_refs();

    let mut s = read_settings(&app);
    if s.vault_path != path {
        s.vault_path = path.clone();
        s.recent_vaults.retain(|v| v != &path);
        s.recent_vaults.insert(0, path);
        s.recent_vaults.truncate(5);
        write_settings(&app, &s)?;
    }
    Ok(())
}

#[tauri::command]
fn scan_tree(app: AppHandle, state: State<AppState>) -> Result<TreeNode, String> {
    let folders = with_lib(&app, &state, |l| Ok(l.folders()))?;
    let docs = with_lib(&app, &state, |l| Ok(l.docs()))?;
    Ok(build_tree("", &folders, &docs))
}

#[tauri::command]
fn read_doc(app: AppHandle, state: State<AppState>, path: String) -> Result<String, String> {
    with_lib(&app, &state, |l| {
        // 打开一次记一次，供导航树的「使用频率」排序
        l.bump_open(&path);
        Ok(l.doc_content(&path).unwrap_or_default())
    })
}

#[tauri::command]
fn search_docs(
    app: AppHandle,
    state: State<AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<db::SearchResponse, String> {
    let mut r = with_lib(&app, &state, |l| l.search_docs(&query, limit.unwrap_or(20)))?;
    r.indexing = r.enabled && SEARCH_INDEX_BUILDING.load(Ordering::SeqCst);
    Ok(r)
}

/// 设置页「索引」用：开关、已建 / 总数、待补建数、文件位置与大小
#[tauri::command]
fn search_index_status(
    app: AppHandle,
    state: State<AppState>,
) -> Result<db::SearchIndexStatus, String> {
    let (indexed, total, pending, stale) = with_lib(&app, &state, |l| {
        let plan = l.search_index_plan()?;
        Ok((
            l.search_indexed_count(),
            l.doc_count(),
            plan.pending.len() as i64,
            plan.stale.len() as i64,
        ))
    })?;
    let root = vault_root(&app, &state)?;
    let path = root.join(".desktopdocs").join("index").join("search.db");
    let meta = fs::metadata(&path).ok();
    let bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0)
        + fs::metadata(path.with_extension("db-wal"))
            .map(|m| m.len())
            .unwrap_or(0);
    let updated = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let enabled = db::search_index_enabled();
    Ok(db::SearchIndexStatus {
        enabled,
        indexed,
        total,
        pending,
        stale,
        building: enabled && SEARCH_INDEX_BUILDING.load(Ordering::SeqCst),
        path: path.to_string_lossy().to_string(),
        bytes,
        encrypted: meta.is_some() && !db::is_plain_db(&path),
        updated,
    })
}

#[tauri::command]
fn set_search_index_enabled(enabled: bool) {
    db::set_search_index_enabled(enabled);
    SEARCH_INDEX_BUILDING.store(enabled, Ordering::SeqCst);
}

#[tauri::command]
fn rebuild_search_index(app: AppHandle, state: State<AppState>) -> Result<i64, String> {
    if !db::search_index_enabled() {
        return Err("全文索引已关闭，先打开开关再重建".to_string());
    }
    // 只清空，真正逐篇重建交给后台线程；命令立即返回，不卡界面
    let total = with_lib(&app, &state, |l| l.clear_search_index())?;
    SEARCH_INDEX_BUILDING.store(true, Ordering::SeqCst);
    Ok(total)
}

#[tauri::command]
fn write_doc(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    content: String,
) -> Result<(), String> {
    let r = with_lib(&app, &state, |l| l.put_doc(&path, &content));
    if r.is_ok() {
        // 正文变了，引用关系可能跟着变，交给后台线程重算
        mark_refs_dirty();
    }
    r
}

#[tauri::command]
fn write_text_file(path: String, content: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if let Some(dir) = p.parent() {
        if !dir.exists() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(p, content).map_err(|e| e.to_string())
}

/// 导出进度推给前端（导出在后台线程跑，界面照常能用）
fn emit_export(app: &AppHandle, kind: &str, stage: &str, pct: u8) {
    let _ = app.emit(
        "export-progress",
        serde_json::json!({ "kind": kind, "stage": stage, "pct": pct }),
    );
}

#[derive(serde::Deserialize)]
struct MermaidSvg {
    source: String,
    svg: String,
}

/// 渲染成一份自带样式的 HTML：正文里的 docimg://@id 会解密成 base64 内联，发给别人也不掉图
fn render_doc_html(
    app: &AppHandle,
    state: &State<AppState>,
    path: &str,
    title: &str,
    md: &str,
    mermaid: &[MermaidSvg],
    kind: &str,
) -> Result<String, String> {
    let root = vault_root(app, state)?;
    emit_export(app, kind, "读取正文", 6);
    with_lib(app, state, |l| {
        let md = if md.trim().is_empty() {
            l.doc_content(path)
                .ok_or_else(|| "读不到这篇文档的正文".to_string())?
        } else {
            md.to_string()
        };
        emit_export(app, kind, "排版", 14);
        let body = export::md_to_html(&md);
        let cards = export::attachment_cards(&body, |id| {
            l.attachment_by_id(id).map(|row| export::AttachMeta {
                name: row.name.clone(),
                ext: row.ext.clone(),
                size: row.size,
                mime: row.mime.clone(),
            })
        });
        let pairs: Vec<(String, String)> = mermaid
            .iter()
            .map(|m| (m.source.clone(), m.svg.clone()))
            .collect();
        let body = export::mermaid_blocks(&cards, &pairs);
        let total = body.matches("docimg://").count().max(1) as u32;
        let mut done = 0u32;
        let body = export::inline_images(&body, |id| {
            let row = l.attachment_by_id(id)?;
            let bytes = l.attachment_bytes(&root, id)?;
            let mime = if row.mime.trim().is_empty() {
                export::mime_of(&row.name)
            } else {
                row.mime.clone()
            };
            done += 1;
            let pct = 14 + ((done * 58) / total) as u8;
            emit_export(app, kind, &format!("整理图片 {done}/{total}"), pct.min(72));
            Some((mime, bytes))
        });
        emit_export(app, kind, "套用样式", 74);
        Ok(export::page(title, &body))
    })
}

/// 导出单篇为 HTML（单文件，图片内联）
#[tauri::command]
async fn export_doc_html(
    app: AppHandle,
    path: String,
    title: String,
    dest: String,
    md: String,
    mermaid: Vec<MermaidSvg>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let html = render_doc_html(&app, &state, &path, &title, &md, &mermaid, "html")?;
        emit_export(&app, "html", "写出文件", 88);
        let p = PathBuf::from(&dest);
        if let Some(dir) = p.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        fs::write(p, html).map_err(|e| format!("写文件失败：{e}"))?;
        emit_export(&app, "html", "完成", 100);
        Ok(())
    })
    .await
    .map_err(|e| format!("导出线程异常：{e}"))?
}

/// 导出单篇为 PDF（同一份 HTML 交给本机 Edge 无头打印）
#[tauri::command]
async fn export_doc_pdf(
    app: AppHandle,
    path: String,
    title: String,
    dest: String,
    md: String,
    mermaid: Vec<MermaidSvg>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let html = render_doc_html(&app, &state, &path, &title, &md, &mermaid, "pdf")?;
        emit_export(&app, "pdf", "正在打印 PDF（十几秒）", 78);
        export::html_to_pdf(&html, Path::new(&dest))?;
        emit_export(&app, "pdf", "完成", 100);
        Ok(())
    })
    .await
    .map_err(|e| format!("导出线程异常：{e}"))?
}

#[tauri::command]
async fn write_attachment_file(app: AppHandle, id: String, dest: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let root = vault_root(&app, &state)?;
        let data = with_lib(&app, &state, |l| Ok(l.attachment_bytes(&root, &id)))?;
        let bytes = data.ok_or_else(|| format!("附件不存在：{id}"))?;
        if let Some(dir) = std::path::Path::new(&dest).parent() {
            if !dir.exists() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
        }
        std::fs::write(&dest, bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("导出附件线程异常：{e}"))?
}

#[tauri::command]
fn create_doc(
    app: AppHandle,
    state: State<AppState>,
    dir: String,
    name: String,
) -> Result<String, String> {
    let name = if is_markdown(&name) {
        name
    } else {
        format!("{name}.md")
    };
    with_lib(&app, &state, |l| {
        let path = l.unique_doc_path(&dir, &name);
        let title = {
            let (_, n) = db::split_path(&path);
            n.trim_end_matches(".md")
                .trim_end_matches(".markdown")
                .to_string()
        };
        l.put_doc(&path, &format!("# {title}\n\n"))?;
        l.ensure_chain(&dir);
        Ok(path)
    })
}

#[tauri::command]
fn create_dir(
    app: AppHandle,
    state: State<AppState>,
    dir: String,
    name: String,
) -> Result<String, String> {
    with_lib(&app, &state, |l| {
        let path = l.unique_dir_path(&dir, &name);
        l.add_folder(&path);
        Ok(path)
    })
}

#[tauri::command]
fn import_docs(
    app: AppHandle,
    state: State<AppState>,
    paths: Vec<String>,
    dir: String,
) -> Result<Vec<String>, String> {
    with_lib(&app, &state, |l| {
        l.ensure_chain(&dir);
        let mut out = vec![];
        for src in paths {
            let from = PathBuf::from(&src);
            if !from.is_file() {
                continue;
            }
            let name = match from.file_name() {
                Some(n) => n.to_string_lossy().to_string(),
                None => continue,
            };
            if !is_markdown(&name) {
                continue;
            }
            let content = fs::read_to_string(&from).unwrap_or_default();
            let path = l.unique_doc_path(&dir, &name);
            l.put_doc(&path, &content)?;
            out.push(path);
        }
        Ok(out)
    })
}

#[tauri::command]
fn rename_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    new_name: String,
) -> Result<String, String> {
    let new_name = new_name.trim().to_string();
    if new_name.is_empty() || new_name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err("名称包含不允许的字符".into());
    }
    with_lib(&app, &state, |l| {
        if l.folder_exists(&path) {
            l.rename_folder(&path, &new_name)
        } else {
            l.rename_doc(&path, &new_name)
        }
    })
}

#[tauri::command]
fn set_doc_tags(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    tags: Vec<String>,
) -> Result<(), String> {
    let json = serde_json::to_string(&tags).map_err(|e| format!("标签格式错误：{e}"))?;
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_tags(&path, &json)
    })
}

#[tauri::command]
fn set_doc_star(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    starred: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_star(&path, starred)
    })
}

#[tauri::command]
fn set_doc_api(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    api: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_api(&path, api)
    })
}

#[tauri::command]
fn set_doc_api_download(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    download: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_api_download(&path, download)
    })
}

#[tauri::command]
fn set_doc_api_copy(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    copy: bool,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        if !l.doc_exists(&path) {
            return Err("文档不存在".into());
        }
        l.set_api_copy(&path, copy)
    })
}

#[tauri::command]
fn api_clients(app: AppHandle, state: State<AppState>) -> Result<Vec<db::ApiClientRow>, String> {
    with_lib(&app, &state, |l| Ok(l.api_clients()))
}

/// 新建一条接口连接：返回整行（含令牌，前端负责展示与复制）
#[tauri::command]
fn api_client_new(
    app: AppHandle,
    state: State<AppState>,
    name: Option<String>,
) -> Result<db::ApiClientRow, String> {
    with_lib(&app, &state, |l| {
        l.api_client_new(name.as_deref().unwrap_or(""))
    })
}

#[tauri::command]
fn api_client_rename(
    app: AppHandle,
    state: State<AppState>,
    id: String,
    name: String,
) -> Result<(), String> {
    with_lib(&app, &state, |l| l.api_client_rename(&id, &name))
}

#[tauri::command]
fn api_client_delete(app: AppHandle, state: State<AppState>, id: String) -> Result<(), String> {
    with_lib(&app, &state, |l| l.api_client_delete(&id))
}

#[tauri::command]
fn move_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    target_dir: String,
) -> Result<String, String> {
    with_lib(&app, &state, |l| {
        if l.folder_exists(&path) {
            l.move_folder(&path, &target_dir)
        } else {
            l.move_doc(&path, &target_dir)
        }
    })
}

#[tauri::command]
fn delete_path(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<Vec<String>, String> {
    let root = vault_root(&app, &state)?;
    with_lib(&app, &state, |l| {
        let affected = if l.folder_exists(&path) {
            l.doc_paths_under(&path)
        } else {
            vec![path.clone()]
        };
        // 删之前先记下这些文档引用过哪些附件
        let contents = affected
            .iter()
            .filter_map(|p| l.doc_content(p))
            .collect::<Vec<_>>()
            .join("\n");
        let atts = l.attachments();
        let ids: Vec<String> = atts
            .iter()
            .filter(|a| db::Library::refers_to(&contents, a))
            .map(|a| a.id.clone())
            .collect();

        if l.folder_exists(&path) {
            l.delete_folder(&path);
        } else {
            l.delete_doc(&path);
        }
        // 只删「除了刚删掉的文档之外没人再引用」的，还被别处用着的留在库里
        let gone = l.purge_unused(&root, &ids);
        // 文档和附件都可能少了，引用索引要重算
        mark_refs_dirty();
        Ok(gone)
    })
}

/// 附件被引用情况：{ id → 被多少篇文档引用 }
#[tauri::command]
fn attachment_refs(app: AppHandle, state: State<AppState>) -> Result<Vec<(String, i64)>, String> {
    with_lib(&app, &state, |l| Ok(ref_counts_cached(l)))
}

/// 这个附件都被哪些文档引用了：返回 [{ path, title }]，点一下能直接跳过去
#[tauri::command]
fn attachment_docs(
    app: AppHandle,
    state: State<AppState>,
    id: String,
    name: String,
) -> Result<Vec<DocRef>, String> {
    with_lib(&app, &state, |l| {
        Ok(l.ref_docs(&id, &name)
            .into_iter()
            .map(|(path, title)| DocRef { path, title })
            .collect())
    })
}

/// 附件库「按文章」视图：只返回真正引用了附件的文档，以及每篇用到的附件 id
#[tauri::command]
fn attachment_groups(
    app: AppHandle,
    state: State<AppState>,
) -> Result<Vec<AttachmentDocGroup>, String> {
    with_lib(&app, &state, |l| {
        Ok(l.attachment_groups()
            .into_iter()
            .map(|(path, title, mtime, ids)| AttachmentDocGroup {
                path,
                title,
                mtime,
                ids,
            })
            .collect())
    })
}

/// 一键清理：删掉所有没有任何文档引用的附件（含磁盘文件），返回清掉的名称
#[tauri::command]
fn purge_orphan_attachments(app: AppHandle, state: State<AppState>) -> Result<Vec<String>, String> {
    let root = vault_root(&app, &state)?;
    let r = with_lib(&app, &state, |l| Ok(l.purge_orphans(&root)));
    mark_refs_dirty();
    r
}

/* ------------------------------- 附件 ------------------------------- */

/// 附件密文落盘：加密与写文件都在库锁外面做，调用方通常已在 spawn_blocking 里。
fn seal_attachment_file(
    root: &Path,
    rel: &str,
    id: &str,
    salt: &[u8],
    data: &[u8],
) -> Result<(), String> {
    let abs = root.join(rel);
    if let Some(p) = abs.parent() {
        fs::create_dir_all(p).map_err(|e| format!("创建附件目录失败：{e}"))?;
    }
    let blob = docfile::seal(docfile::ATT_DOMAIN, salt, id, data)
        .map_err(|e| format!("加密附件失败：{e}"))?;
    docfile::write_atomic(&abs, &blob).map_err(|e| format!("写入附件失败：{e}"))?;
    Ok(())
}

#[tauri::command]
fn list_attachments(app: AppHandle, state: State<AppState>) -> Result<Vec<Attachment>, String> {
    with_lib(&app, &state, |l| {
        let counts: std::collections::HashMap<String, i64> =
            ref_counts_cached(l).into_iter().collect();
        Ok(l.attachments()
            .into_iter()
            .map(|a| {
                let n = counts.get(&a.id).copied().unwrap_or(0);
                to_attachment_refs(a, n)
            })
            .collect())
    })
}

#[tauri::command]
async fn import_attachments(app: AppHandle, paths: Vec<String>) -> Result<Vec<Attachment>, String> {
    let total = paths.len();
    // 读文件 + AES 加密 + 落盘都放到阻塞线程池里，文件大 / 网络盘慢时也不堵 UI。
    let task_app = app.clone();
    let out = tauri::async_runtime::spawn_blocking(move || {
        let state = task_app.state::<AppState>();
        let result: Result<Vec<Attachment>, String> = (|| {
            let root = vault_root(&task_app, &state)?;
            let mut added = vec![];
            for (i, src) in paths.into_iter().enumerate() {
                let from = PathBuf::from(&src);
                let name = from
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| src.clone());
                emit_transfer(&task_app, "import", "读取并加密", i, total, &name);
                if !from.is_file() {
                    continue;
                }
                let data = fs::read(&from).map_err(|e| format!("读取 {name} 失败：{e}"))?;
                let mime = db::mime_of(&name);
                // 只拿 id / 唯一名 / 路径，随后在锁外加密写盘；
                // 否则 30MB 附件的 AES 会把 list_attachments 一起堵十几秒。
                let (id, uname, rel) =
                    with_lib(&task_app, &state, |l| Ok(l.reserve_attachment(&name)))?;
                let salt = docfile::new_salt();
                seal_attachment_file(&root, &rel, &id, &salt, &data)?;
                let row = with_lib(&task_app, &state, |l| {
                    Ok(l.commit_attachment(
                        &id,
                        &uname,
                        mime,
                        data.len() as i64,
                        &salt,
                        &rel,
                    ))
                })?;
                added.push(to_attachment(row));
                emit_transfer(&task_app, "import", "读取并加密", i + 1, total, &name);
            }
            Ok(added)
        })();
        emit_transfer(&task_app, "import", "完成", total, total, "");
        result
    })
    .await
    .map_err(|e| format!("导入线程异常：{e}"))??;
    mark_refs_dirty();
    Ok(out)
}

/// 剪贴板里的图片：前端把字节传进来，落盘到 attachments/…，库里只留路径
#[tauri::command]
async fn import_attachment_bytes(
    app: AppHandle,
    name: String,
    data: Vec<u8>,
) -> Result<Attachment, String> {
    if data.is_empty() {
        return Err("图片内容为空".into());
    }
    if data.len() > 64 * 1024 * 1024 {
        return Err("图片太大（超过 64MB）".into());
    }
    let name = clean_attach_name(&name);
    let total = 1usize;
    let task_app = app.clone();
    let task_name = name.clone();
    let out = tauri::async_runtime::spawn_blocking(move || {
        let state = task_app.state::<AppState>();
        emit_transfer(&task_app, "import", "加密图片", 0, total, &task_name);
        let result: Result<Attachment, String> = (|| {
            let root = vault_root(&task_app, &state)?;
            let mime = db::mime_of(&task_name);
            let (id, uname, rel) =
                with_lib(&task_app, &state, |l| Ok(l.reserve_attachment(&task_name)))?;
            let salt = docfile::new_salt();
            seal_attachment_file(&root, &rel, &id, &salt, &data)?;
            let row = with_lib(&task_app, &state, |l| {
                Ok(l.commit_attachment(
                    &id,
                    &uname,
                    mime,
                    data.len() as i64,
                    &salt,
                    &rel,
                ))
            })?;
            Ok(to_attachment(row))
        })();
        emit_transfer(&task_app, "import", "完成", total, total, "");
        result
    })
    .await
    .map_err(|e| format!("保存图片线程异常：{e}"))??;
    mark_refs_dirty();
    Ok(out)
}

/// 附件名只保留安全字符，空名给个兜底
fn clean_attach_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\r' | '\n' => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "粘贴图片.png".to_string()
    } else {
        cleaned
    }
}

fn attachment_id_of(rel: &str) -> String {
    rel.trim_start_matches("docimg://@")
        .trim_start_matches("docimg://")
        .trim_start_matches("attachments/")
        .to_string()
}

#[tauri::command]
fn delete_attachment(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let key = attachment_id_of(&path);
    let r = with_lib(&app, &state, |l| {
        let id = if l.attachment_by_id(&key).is_some() {
            key.clone()
        } else {
            l.attachment_by_name(&key)
                .map(|a| a.id)
                .unwrap_or(key.clone())
        };
        l.delete_attachment(&root, &id);
        Ok(())
    });
    mark_refs_dirty();
    r
}

/// 把库里的附件导出到缓存目录再用系统默认程序打开
#[tauri::command]
async fn open_attachment(app: AppHandle, path: String) -> Result<(), String> {
    // 解密 + 写临时缓存也在后台线程，别让「打开附件」把编辑窗口卡住。
    tauri::async_runtime::spawn_blocking(move || {
        emit_transfer(&app, "open", "准备打开", 0, 1, "");
        let result: Result<(), String> = (|| {
            let state = app.state::<AppState>();
            let root = vault_root(&app, &state)?;
            let key = attachment_id_of(&path);
            let (name, data) = with_lib(&app, &state, |l| {
                let id = if l.attachment_by_id(&key).is_some() {
                    key.clone()
                } else {
                    l.attachment_by_name(&key)
                        .map(|a| a.id)
                        .unwrap_or(key.clone())
                };
                let row = l
                    .attachment_by_id(&id)
                    .ok_or_else(|| "附件不存在".to_string())?;
                let data = l
                    .attachment_bytes(&root, &id)
                    .ok_or_else(|| "附件文件缺失".to_string())?;
                Ok((row.name, data))
            })?;
            emit_transfer(&app, "open", "写入临时文件", 0, 1, &name);

            let cache = root.join(".desktopdocs").join("cache");
            fs::create_dir_all(&cache).map_err(|e| format!("创建缓存目录失败：{e}"))?;
            let abs = cache.join(&name);
            fs::write(&abs, data).map_err(|e| format!("写入缓存失败：{e}"))?;

            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                let mut cmd = std::process::Command::new("explorer.exe");
                cmd.raw_arg(format!("\"{}\"", abs.to_string_lossy()));
                let _ = cmd.spawn();
            }
            #[cfg(target_os = "macos")]
            {
                let _ = std::process::Command::new("open").arg(&abs).spawn();
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                let _ = std::process::Command::new("xdg-open").arg(&abs).spawn();
            }
            Ok(())
        })();
        emit_transfer(&app, "open", "完成", 1, 1, "");
        result
    })
    .await
    .map_err(|e| format!("打开附件线程异常：{e}"))?
}

/// 把附件解密后另存到用户选择的位置
#[tauri::command]
async fn save_attachment(app: AppHandle, path: String, dest: String) -> Result<(), String> {
    // 解密 + 写盘都在后台线程，30MB 以上的附件也不会把窗口噎住。
    let task_app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        emit_transfer(&task_app, "save", "读取附件", 0, 1, "");
        let result: Result<(), String> = (|| {
            let state = task_app.state::<AppState>();
            let root = vault_root(&task_app, &state)?;
            let key = attachment_id_of(&path);
            let (name, data) = with_lib(&task_app, &state, |l| {
                let id = if l.attachment_by_id(&key).is_some() {
                    key.clone()
                } else {
                    l.attachment_by_name(&key)
                        .map(|a| a.id)
                        .unwrap_or(key.clone())
                };
                let row = l
                    .attachment_by_id(&id)
                    .ok_or_else(|| "附件不存在".to_string())?;
                let data = l
                    .attachment_bytes(&root, &id)
                    .ok_or_else(|| "附件文件缺失".to_string())?;
                Ok((row.name, data))
            })?;
            emit_transfer(&task_app, "save", "解密并写入", 0, 1, &name);

            let mut target = PathBuf::from(dest);
            if target.as_os_str().is_empty() {
                return Err("没有选择保存位置".into());
            }
            if target.is_dir() {
                return Err("保存位置是一个文件夹，请指定文件名".into());
            }
            // 用户如果删掉了扩展名，沿用附件原名里的扩展名，避免存成无类型文件
            if target.extension().is_none() {
                if let Some(ext) = Path::new(&name).extension() {
                    target.set_extension(ext);
                }
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建保存目录失败：{e}"))?;
            }
            fs::write(&target, data).map_err(|e| format!("写入附件失败：{e}"))?;
            Ok(())
        })();
        emit_transfer(&task_app, "save", "完成", 1, 1, "");
        result
    })
    .await
    .map_err(|e| format!("保存附件线程异常：{e}"))?
}

/// 导出成可读 Markdown：正文解密成 <dest>/<原路径>.md，附件解密成 <dest>/attachments/<id><扩展名>
#[tauri::command]
fn export_docs(app: AppHandle, state: State<AppState>, dest: String) -> Result<SyncReport, String> {
    let dest = PathBuf::from(dest);
    if dest.as_os_str().is_empty() {
        return Err("没有选择导出目录".into());
    }
    let (docs, files) = with_lib(&app, &state, |l| l.export_bundle(&dest))?;
    Ok(SyncReport {
        docs: docs as u64,
        files: files as u64,
    })
}

/// 只导出一个文件夹：<dest>/<文件夹名>/<文件夹内相对路径>.md，附件收在同一个文件夹里
#[tauri::command]
fn export_folder(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    dest: String,
) -> Result<SyncReport, String> {
    let dest = PathBuf::from(dest);
    if dest.as_os_str().is_empty() {
        return Err("没有选择导出目录".into());
    }
    let (docs, files) = with_lib(&app, &state, |l| l.export_folder(&path, &dest))?;
    Ok(SyncReport {
        docs: docs as u64,
        files: files as u64,
    })
}

/* ------------------------------- 草稿缓存 ------------------------------- */

#[tauri::command]
fn draft_save(
    app: AppHandle,
    state: State<AppState>,
    path: String,
    content: String,
) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        l.draft_put(&path, &content);
        Ok(())
    })
}

#[tauri::command]
fn draft_get(
    app: AppHandle,
    state: State<AppState>,
    path: String,
) -> Result<Option<DraftRow>, String> {
    with_lib(&app, &state, |l| Ok(l.draft_get(&path)))
}

#[tauri::command]
fn draft_clear(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    with_lib(&app, &state, |l| {
        l.draft_clear(&path);
        Ok(())
    })
}

/* ------------------------------- 加密（SQLCipher） ------------------------------- */

/// 看一眼数据文件夹里的库文件：没有 / 明文 / 密文 / 读不出头。
/// 判断依据只有库文件本身的 16 字节文件头——SQLite 的明文头是固定魔数，
/// SQLCipher 的密文头是随机 salt，所以不需要任何元文件来记「加没加密」。
fn probe_db(path: &Path) -> (bool, String, Option<String>) {
    let size = match fs::metadata(path) {
        Ok(m) => m.len(),
        Err(_) => return (false, "none".into(), None),
    };
    if size == 0 {
        return (true, "none".into(), None);
    }
    if db::is_plain_db(path) {
        return (true, "plain".into(), None);
    }
    // 密文库最小的页是 1024 字节；比这还小说明文件是坏的，别硬猜密码
    if size < 1024 {
        return (true, "corrupt".into(), None);
    }
    (true, "encrypted".into(), db::db_salt_of(path))
}

#[tauri::command]
fn vault_probe(
    app: AppHandle,
    state: State<AppState>,
    path: Option<String>,
) -> Result<VaultProbe, String> {
    // 前端可以显式传路径（切换目录时要先判断新目录，不能碰旧库）
    let dir = path.filter(|p| !p.trim().is_empty()).unwrap_or_else(|| {
        state
            .vault
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| read_settings(&app).vault_path.clone())
    });
    let db = if dir.is_empty() {
        PathBuf::new()
    } else {
        PathBuf::from(&dir).join(".desktopdocs").join("library.db")
    };
    let (has_db, db_state, salt) = if dir.is_empty() {
        (false, "none".to_string(), None)
    } else {
        probe_db(&db)
    };
    Ok(VaultProbe {
        path: dir,
        has_db,
        db_state,
        salt,
        sqlcipher: cfg!(feature = "sqlcipher"),
    })
}

/// 用数据库密码打开库（明文库会在这一步被就地加密成密文库）
#[tauri::command]
fn unlock_db(app: AppHandle, state: State<AppState>, password: String) -> Result<(), String> {
    if password.is_empty() {
        return Err("数据库密码不能为空".into());
    }
    #[cfg(feature = "sqlcipher")]
    {
        *state.db_pwd.lock().map_err(|e| e.to_string())? = Some(Zeroizing::new(password));
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        if let Err(e) = with_lib(&app, &state, |_| Ok(())) {
            // 口令不对就别留在内存里，否则后面每个命令都会拿错密码反复失败
            *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
            *state.lib.lock().map_err(|e| e.to_string())? = None;
            return Err(e);
        }
        Ok(())
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (app, state);
        Err("当前版本不带数据库加密（SQLCipher），打不开加密的库".into())
    }
}

/// 只校验口令、不进内存：设置页「清除 / 更换数据库密码」前的第一道关
#[tauri::command]
fn verify_db_password(
    app: AppHandle,
    state: State<AppState>,
    password: String,
) -> Result<bool, String> {
    let root = vault_root(&app, &state)?;
    let db = root.join(".desktopdocs").join("library.db");
    Ok(db::verify_file(&db, &password))
}

/// 给明文库加密：跑完这一步，库文件头就变成密文，口令只由你保管
#[tauri::command]
fn encrypt_db(app: AppHandle, state: State<AppState>, password: String) -> Result<(), String> {
    if password.is_empty() {
        return Err("数据库密码不能为空".into());
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (app, state, password);
        return Err("当前版本不带数据库加密（SQLCipher），无法加密文档库".into());
    }
    #[cfg(feature = "sqlcipher")]
    {
        let root = vault_root(&app, &state)?;
        let db = root.join(".desktopdocs").join("library.db");
        if db::is_plain_db(&db) {
            *state.lib.lock().map_err(|e| e.to_string())? = None;
            *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
            db::convert_file(&db, None, Some(&password))?;
        }
        *state.db_pwd.lock().map_err(|e| e.to_string())? = Some(Zeroizing::new(password));
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        with_lib(&app, &state, |_| Ok(()))?;
        Ok(())
    }
}

/// 换数据库密码（加密库 rekey）：先验旧口令，再整库重新加密到新口令
#[tauri::command]
fn change_db_password(
    app: AppHandle,
    state: State<AppState>,
    old: String,
    new: String,
) -> Result<(), String> {
    if new.is_empty() {
        return Err("新密码不能为空".into());
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (app, state, old, new);
        return Err("当前版本不带数据库加密（SQLCipher）".into());
    }
    #[cfg(feature = "sqlcipher")]
    {
        let root = vault_root(&app, &state)?;
        let db = root.join(".desktopdocs").join("library.db");
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
        db::convert_file(&db, Some(&old), Some(&new))?;
        *state.db_pwd.lock().map_err(|e| e.to_string())? = Some(Zeroizing::new(new));
        *state.lib.lock().map_err(|e| e.to_string())? = None;
        with_lib(&app, &state, |_| Ok(()))?;
        Ok(())
    }
}

/// 锁定：关掉连接。有访问密码时口令留在内存（解锁那关要读门锁），
/// 没有访问密码才连口令一起清掉。真正需要重输数据库密码的只有「重启应用」或「换机器」。
#[tauri::command]
fn lock_db(state: State<AppState>, keep_key: Option<bool>) -> Result<(), String> {
    *state.lib.lock().map_err(|e| e.to_string())? = None;
    // 锁屏只是把连接关掉。有访问密码时把数据库口令留在内存里，解锁那一关
    // 读门锁（security_get）才能透明地把库重开；否则读不到 security 行，
    // 好密码也会被判成「密码不正确」。没有访问密码才把口令一起丢掉。
    if !keep_key.unwrap_or(false) {
        *state.db_pwd.lock().map_err(|e| e.to_string())? = None;
    }
    Ok(())
}

/* --------------------------- Windows 凭据（记住数据库密码） --------------------------- */

const CRED_SERVICE: &str = "com.desktopdocs.app";

/// 凭据值前缀：`ddc1:` 后面是 base64(DPAPI 密文)，凭据管理器里看不到明文口令
const CRED_PREFIX: &str = "ddc1:";

/// 凭据只用固定条目名：库换了文件夹、换了盘，这台电脑记住的密码照样能自动开库。
/// 应用一次只服务一个库，没必要按路径分开记（也不把用户目录暴露在凭据管理器里）。
const CRED_ACCOUNT: &str = "db-key";

/// 老版本按「库绝对路径的哈希」记条目，读到就迁移到固定名下（见 cred_get）
fn cred_account_legacy(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let norm = root
        .canonicalize()
        .unwrap_or_else(|_| root.to_path_buf())
        .to_string_lossy()
        .to_lowercase();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    norm.hash(&mut h);
    format!("db-{:016x}", h.finish())
}

/* -------- 凭据里那层加密：DPAPI（当前 Windows 用户 + 本机绑定，附带库的熵） -------- */

#[cfg(windows)]
pub(crate) mod dpapi {
    use std::ptr;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn blob(v: &mut Vec<u8>) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: v.len() as u32,
            pbData: v.as_mut_ptr(),
        }
    }

    /// 加密：只有本机、当前用户、拿着同样的 entropy 才解得开
    pub(crate) fn protect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let (mut data, mut entropy) = (data.to_vec(), entropy.to_vec());
        let (inb, entb) = (blob(&mut data), blob(&mut entropy));
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &inb,
                ptr::null(),
                &entb,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        take(ok, out)
    }

    /// 解密：换机器 / 换用户 / 换库都会失败，返回 Err 让上层当作「这台机器没记」
    pub(crate) fn unprotect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let (mut data, mut entropy) = (data.to_vec(), entropy.to_vec());
        let (inb, entb) = (blob(&mut data), blob(&mut entropy));
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &inb,
                ptr::null_mut(),
                &entb,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        take(ok, out)
    }

    fn take(ok: i32, out: CRYPT_INTEGER_BLOB) -> Result<Vec<u8>, String> {
        if ok == 0 || out.pbData.is_null() {
            return Err("DPAPI 调用失败".into());
        }
        let bytes = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
        unsafe { LocalFree(out.pbData as _) };
        Ok(bytes)
    }
}

#[cfg(not(windows))]
pub(crate) mod dpapi {
    pub(crate) fn protect(_data: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
        Err("凭据加密只在 Windows 上可用".into())
    }
    pub(crate) fn unprotect(_data: &[u8], _entropy: &[u8]) -> Result<Vec<u8>, String> {
        Err("凭据加密只在 Windows 上可用".into())
    }
}

/// 额外的熵：应用常量 + 条目名，别的程序即便拿到凭据也解不开
fn cred_entropy(account: &str) -> Vec<u8> {
    let mut v = b"DesktopDocs/cred/v1\0".to_vec();
    v.extend_from_slice(account.as_bytes());
    v
}

fn b64_encode(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = ((chunk[0] as u32) << 16)
            | ((*chunk.get(1).unwrap_or(&0) as u32) << 8)
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(A[((n >> 18) & 63) as usize] as char);
        out.push(A[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            A[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            A[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    let s: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if s.is_empty() || s.len() % 4 != 0 {
        return Err("凭据内容长度不对".into());
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for chunk in s.chunks(4) {
        let mut v = [0u32; 4];
        let mut pad = 0usize;
        for (i, &c) in chunk.iter().enumerate() {
            v[i] = match c {
                b'A'..=b'Z' => (c - b'A') as u32,
                b'a'..=b'z' => (c - b'a' + 26) as u32,
                b'0'..=b'9' => (c - b'0' + 52) as u32,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    pad += 1;
                    0
                }
                _ => return Err("凭据内容含非法字符".into()),
            };
        }
        let n = (v[0] << 18) | (v[1] << 12) | (v[2] << 6) | v[3];
        out.push(((n >> 16) & 0xff) as u8);
        if pad < 2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if pad < 1 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

/// 口令 → 凭据里存的字符串（加密后）
fn cred_seal_as(account: &str, plain: &str) -> Result<String, String> {
    let ent = cred_entropy(account);
    let blob = dpapi::protect(plain.as_bytes(), &ent)?;
    Ok(format!("{CRED_PREFIX}{}", b64_encode(&blob)))
}

/// 当前条目名下加密口令
fn cred_seal(plain: &str) -> Result<String, String> {
    cred_seal_as(CRED_ACCOUNT, plain)
}

/// 凭据里存的字符串 → 口令（解密后）；旧版明文凭据也会原样返回
fn cred_open_as(account: &str, raw: &str) -> Result<String, String> {
    let enc = raw.strip_prefix(CRED_PREFIX).ok_or("凭据里不是密文")?;
    let blob = b64_decode(enc)?;
    let ent = cred_entropy(account);
    let plain = Zeroizing::new(dpapi::unprotect(&blob, &ent)?);
    String::from_utf8(plain.to_vec()).map_err(|_| "凭据内容不是文本".into())
}

/// 当前条目名下的口令（测试用）
#[cfg_attr(not(test), allow(dead_code))]
fn cred_open(raw: &str) -> Result<String, String> {
    cred_open_as(CRED_ACCOUNT, raw)
}

/// 读某条目名下记住的口令；`upgrade` = 顺手把旧版明文凭据改成密文
fn cred_read(account: &str, upgrade: bool) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(CRED_SERVICE, account).map_err(|e| e.to_string())?;
    let raw = match entry.get_password() {
        Ok(p) => p,
        Err(keyring::Error::NoEntry) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    if !raw.starts_with(CRED_PREFIX) {
        // 旧版凭据里存的是明文：顺手升级成密文，这次照旧返回明文
        if upgrade {
            if let Ok(sealed) = cred_seal_as(account, &raw) {
                let _ = entry.set_password(&sealed);
            }
        }
        return Ok(Some(raw));
    }
    // 解不开（换了机器 / 换了用户 / 被人改过）：当作这台机器没记过，转手输
    Ok(cred_open_as(account, &raw).ok())
}

#[tauri::command]
fn cred_get(app: AppHandle, state: State<AppState>) -> Result<Option<String>, String> {
    let root = vault_root(&app, &state)?;
    if let Some(p) = cred_read(CRED_ACCOUNT, true)? {
        return Ok(Some(p));
    }
    // 老版本用「库路径哈希」当条目名：库一挪位置就自动开不了库，这里搬过来
    let legacy = cred_account_legacy(&root);
    if let Some(p) = cred_read(&legacy, false)? {
        if let Ok(sealed) = cred_seal_as(CRED_ACCOUNT, &p) {
            if let Ok(entry) = keyring::Entry::new(CRED_SERVICE, CRED_ACCOUNT) {
                let _ = entry.set_password(&sealed);
            }
        }
        if let Ok(entry) = keyring::Entry::new(CRED_SERVICE, &legacy) {
            let _ = entry.delete_credential();
        }
        return Ok(Some(p));
    }
    Ok(None)
}

#[tauri::command]
fn cred_set(app: AppHandle, state: State<AppState>, password: String) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let sealed = cred_seal(&password)?;
    let entry = keyring::Entry::new(CRED_SERVICE, CRED_ACCOUNT).map_err(|e| e.to_string())?;
    entry
        .set_password(&sealed)
        .map_err(|e| format!("写入凭据管理器失败：{e}"))?;
    // 老条目留着会变成「看着记住了、其实开的还是旧库」的坑
    if let Ok(old) = keyring::Entry::new(CRED_SERVICE, &cred_account_legacy(&root)) {
        let _ = old.delete_credential();
    }
    Ok(())
}

#[tauri::command]
fn cred_clear(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    for account in [CRED_ACCOUNT.to_string(), cred_account_legacy(&root)] {
        let entry = keyring::Entry::new(CRED_SERVICE, &account).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => return Err(format!("清除凭据失败：{e}")),
        }
    }
    Ok(())
}

/* --------------------------- 门锁（访问密码 / 密保，存在库内） --------------------------- */

#[tauri::command]
fn security_get(app: AppHandle, state: State<AppState>) -> Result<Option<db::Security>, String> {
    with_lib(&app, &state, |l| Ok(l.security_get()))
}

#[tauri::command]
fn security_set(
    app: AppHandle,
    state: State<AppState>,
    security: db::Security,
) -> Result<(), String> {
    with_lib(&app, &state, |l| l.security_set(&security))
}

/* ------------------------------- 其它 ------------------------------- */

#[tauri::command]
fn path_exists(path: String) -> bool {
    PathBuf::from(&path).is_dir()
}

#[tauri::command]
fn resolve_path(app: AppHandle, state: State<AppState>, path: String) -> Result<String, String> {
    let root = vault_root(&app, &state)?;
    let p = path.trim_start_matches(['/', '\\']);
    // 文档：正文文件是 documents/<文件夹>/<id>.dd，点「在资源管理器中显示」要指向它
    if !p.starts_with("attachments/") {
        if let Ok(Some(abs)) = with_lib(&app, &state, |l| Ok(l.doc_abs_path(p))) {
            return Ok(abs.to_string_lossy().to_string());
        }
    }
    let abs = if let Some(rest) = p.strip_prefix("attachments/") {
        safe_join(&root.join("attachments"), rest)?
    } else {
        // 文件夹：documents/<文件夹路径>（未必存在，交给前端 fs_exists 判）
        safe_join(&root.join("documents"), &docfile::safe_folder(p))?
    };
    Ok(abs.to_string_lossy().to_string())
}

#[tauri::command]
fn vault_stats(app: AppHandle, state: State<AppState>) -> Result<VaultStats, String> {
    with_lib(&app, &state, |l| {
        let (docs, size, attachments) = l.stats();
        Ok(VaultStats {
            docs: docs as u64,
            size: size as u64,
            attachments: attachments as u64,
            drafts: l.draft_count() as u64,
        })
    })
}

#[tauri::command]
fn reveal_path(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let abs = path_or_abs(&root, &path)?;
    // 统一打开「所在目录」而不是 /select 定位文件：
    // 文件不存在时 explorer 的 /select 会退化成「我的电脑」，而且中文路径下也不稳。
    let dir = if abs.is_dir() {
        abs.clone()
    } else {
        abs.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| abs.clone())
    };
    let target = path_nearest_existing(&dir);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.raw_arg(format!("\"{}\"", target.to_string_lossy()));
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&target).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&target).spawn();
    }
    Ok(())
}

fn resolve_abs(root: &Path, path: &str) -> Result<PathBuf, String> {
    let p = path.trim_start_matches(['/', '\\']);
    if let Some(rest) = p.strip_prefix("attachments/") {
        safe_join(&root.join("attachments"), rest)
    } else if let Some(rest) = p.strip_prefix(".desktopdocs/") {
        safe_join(&root.join(".desktopdocs"), rest)
    } else {
        safe_join(&root.join("documents"), p)
    }
}

/// 前端有时传库内相对路径（"笔记/补充1.md"），有时传已经解析好的绝对路径。
fn path_or_abs(root: &Path, path: &str) -> Result<PathBuf, String> {
    let p = path.trim();
    let as_path = PathBuf::from(p);
    if as_path.is_absolute() {
        if p.split(['/', '\\']).any(|seg| seg == "..") {
            return Err("非法路径".into());
        }
        return Ok(as_path);
    }
    resolve_abs(root, p)
}

fn path_nearest_existing(p: &Path) -> PathBuf {
    let mut cur = p.to_path_buf();
    loop {
        if cur.exists() {
            return cur;
        }
        match cur.parent() {
            Some(par) => cur = par.to_path_buf(),
            None => return p.to_path_buf(),
        }
    }
}

#[tauri::command]
fn fs_exists(path: String) -> bool {
    PathBuf::from(&path).exists()
}

#[tauri::command]
fn open_path(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    let root = vault_root(&app, &state)?;
    let abs = path_or_abs(&root, &path)?;
    let target = path_nearest_existing(&abs);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("explorer.exe");
        cmd.raw_arg(format!("\"{}\"", target.to_string_lossy()));
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&target).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&target).spawn();
    }
    Ok(())
}

/* ------------------------------- 启动 ------------------------------- */

/// 主窗口显示并抬到最前（托盘单击、单例二次启动、快捷键都走这里）
fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
}

/// 在「显示」和「隐藏」之间切换，给全局快捷键和托盘左键用
fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let visible = w.is_visible().unwrap_or(false);
        let minimized = w.is_minimized().unwrap_or(false);
        if visible && !minimized {
            let _ = w.hide();
        } else {
            show_main(app);
        }
    }
}

/// 重新注册全部全局快捷键：显示 / 隐藏 + 截图。
/// 注意不能各自 unregister_all，否则后注册的会把先前那条清掉。
fn register_hotkeys(app: &AppHandle, toggle: &str, shot: &str) -> Result<(), String> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
    let _ = app.global_shortcut().unregister_all();
    for accel in [toggle, shot] {
        let a = accel.trim();
        if a.is_empty() {
            continue;
        }
        let sc = a
            .parse::<Shortcut>()
            .map_err(|e| format!("快捷键格式不对（{a}）：{e}"))?;
        app.global_shortcut()
            .register(sc)
            .map_err(|e| format!("注册失败（{a} 可能已被别的程序占用）：{e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn set_toggle_hotkey(app: AppHandle, accel: String) -> Result<bool, String> {
    let s = read_settings(&app);
    let a = accel.trim().to_string();
    if !a.is_empty() && a == s.hotkey_shot.trim() {
        return Err("这个组合已经留给截图了，换一个".into());
    }
    if let Err(e) = register_hotkeys(&app, &a, &s.hotkey_shot) {
        // 注册失败就把现场恢复成原来的两条，别让用户白丢一个快捷键
        let _ = register_hotkeys(&app, &s.hotkey_toggle, &s.hotkey_shot);
        return Err(e);
    }
    Ok(!a.is_empty())
}

/// 截图快捷键单独改：同样要连显示 / 隐藏那条一起重注册
#[tauri::command]
fn set_shot_hotkey(app: AppHandle, accel: String) -> Result<bool, String> {
    let s = read_settings(&app);
    let a = accel.trim().to_string();
    if !a.is_empty() && a == s.hotkey_toggle.trim() {
        return Err("这个组合已经给显示 / 隐藏用了，换一个".into());
    }
    if let Err(e) = register_hotkeys(&app, &s.hotkey_toggle, &a) {
        let _ = register_hotkeys(&app, &s.hotkey_toggle, &s.hotkey_shot);
        return Err(e);
    }
    Ok(!a.is_empty())
}

/// 托盘图标显示 / 隐藏：图标仍然存在，只是从通知区域收起来
#[tauri::command]
fn set_tray_icon_visible(app: AppHandle, visible: bool) -> Result<(), String> {
    if let Some(tray) = app.tray_by_id("deskdocs-tray") {
        tray.set_visible(visible).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/* ------------------------------ 开机自启 ------------------------------ */

#[cfg(windows)]
const AUTOSTART_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_NAME: &str = "DesktopDocs";

/// reg.exe 走无窗口模式，避免设置页点一下闪一个黑框
#[cfg(windows)]
fn reg_command() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("reg");
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

#[cfg(windows)]
fn autostart_exe() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("找不到程序路径：{e}"))?;
    Ok(format!("\"{}\"", exe.display()))
}

/// 当前这台电脑是不是已经登记了开机自启（还要求登记的是现在这个 exe）
#[tauri::command]
fn autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        let Ok(out) = reg_command()
            .args(["query", AUTOSTART_KEY, "/v", AUTOSTART_NAME])
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let Ok(exe) = autostart_exe() else {
            return false;
        };
        String::from_utf8_lossy(&out.stdout)
            .to_lowercase()
            .contains(&exe.to_lowercase())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[tauri::command]
fn set_autostart(enabled: bool) -> Result<bool, String> {
    #[cfg(windows)]
    {
        if enabled {
            let exe = autostart_exe()?;
            let out = reg_command()
                .args([
                    "add",
                    AUTOSTART_KEY,
                    "/v",
                    AUTOSTART_NAME,
                    "/t",
                    "REG_SZ",
                    "/d",
                    exe.as_str(),
                    "/f",
                ])
                .output()
                .map_err(|e| format!("写注册表失败：{e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "写注册表失败：{}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
        } else {
            // 值不存在时 reg delete 会返回非 0，这里直接忽略：目标就是「没有这个启动项」
            let _ = reg_command()
                .args(["delete", AUTOSTART_KEY, "/v", AUTOSTART_NAME, "/f"])
                .output();
        }
        Ok(enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("这个平台还没有接开机自启".into())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        // 单例：重复启动时聚焦已有窗口
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show_main(app);
        }))
        // 全局快捷键：按下就分派——截图那条去截图，其余切换主窗口
            .plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(|app, shortcut, event| {
                        use tauri_plugin_global_shortcut::{Shortcut, ShortcutState};
                        if event.state() != ShortcutState::Pressed {
                            return;
                        }
                        let s = read_settings(app);
                        let is_shot = s
                            .hotkey_shot
                            .trim()
                            .parse::<Shortcut>()
                            .map(|sc| &sc == shortcut)
                            .unwrap_or(false);
                        if is_shot {
                            let _ = tauri_plugin_shot::start(app, "region");
                        } else {
                            toggle_main(app);
                        }
                    })
                    .build(),
            )
        // 窗口位置 / 尺寸 / 最大化状态由 setup 里自己读写，
        // 存在数据文件夹 `.desktopdocs/cache/window-state.json`，不再用 AppData。
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // 截图：冻结帧覆盖层 + 整窗吸附都在插件里（crates/tauri-plugin-shot），
        // 宿主只留入口（快捷键 / 托盘 / 设置项）和「插入文档」的落点。
        .plugin(tauri_plugin_shot::init())
        // 字体直连：@font-face 的 src 走 http://appfont.localhost/<file>.woff2
        .register_uri_scheme_protocol("appfont", |ctx, req| {
            let dir = fonts_dir(ctx.app_handle());
            let name = req.uri().path().trim_start_matches('/').to_string();
            let safe = !name.is_empty()
                && !name.contains('/')
                && !name.contains('\\')
                && !name.contains("..");
            let found = if safe {
                fs::read(dir.join(&name)).ok()
            } else {
                None
            };
            match found {
                Some(bytes) => {
                    let mime = if name.ends_with(".woff2") {
                        "font/woff2"
                    } else if name.ends_with(".otf") {
                        "font/otf"
                    } else if name.ends_with(".woff") {
                        "font/woff"
                    } else {
                        "font/ttf"
                    };
                    tauri::http::Response::builder()
                        .header("Content-Type", mime)
                        // @font-face 跨源取值（dev 下页面在 localhost:1420）必须有 CORS 头
                        .header("Access-Control-Allow-Origin", "*")
                        .header("Cache-Control", "max-age=31536000")
                        .body(bytes)
                        .unwrap()
                }
                None => tauri::http::Response::builder()
                    .status(404)
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .header("Access-Control-Allow-Origin", "*")
                    .body(b"font not found".to_vec())
                    .unwrap(),
            }
        })
        // 图片直连：docimg://@<id> 在 WebView 里走 http://docimg.localhost/att/<id>
        // 视频播放器要边下边播 / 拖动进度，必须支持 HTTP Range（206），
        // 否则 WebView 会倾向整段下载，卡住首帧和 seek。
        .register_uri_scheme_protocol("docimg", |ctx, req| {
            // fetch/XHR 带 Range 头会先发 OPTIONS 预检；视频元素本身不预检，
            // 但 mpegts.js 等脚本播放器走 XHR，需要这里放行 Range。
            if req.method() == tauri::http::Method::OPTIONS {
                return tauri::http::Response::builder()
                    .status(204)
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS")
                    .header("Access-Control-Allow-Headers", "Range, Content-Type")
                    .header("Access-Control-Max-Age", "86400")
                    .body(Vec::new())
                    .unwrap();
            }
            let path = req.uri().path().trim_start_matches('/').to_string();
            let id = path
                .rsplit('/')
                .next()
                .unwrap_or(&path)
                .trim_start_matches('@')
                .to_string();
            let state = ctx.app_handle().state::<AppState>();
            let range_header = req
                .headers()
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(ToString::to_string);
            let method = req.method().clone();
            // 先看缓存：同一段视频拖动进度会连续发很多 Range 请求，
            // 每次都重新读密文 + AES 解密整份，31MB 的文件会明显卡首帧。
            let cached = state
                .att_cache
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .filter(|(cid, _, _)| cid == &id)
                .map(|(_, mime, bytes)| (mime, bytes));
            if let Some((mime, bytes)) = cached {
                return media_response(&mime, bytes.as_slice(), &method, range_header.as_deref());
            }

            // 缓存没命中时才现解。视频/文档预览会先调 prepare_attachment 在后台解好，
            // 走到这里通常已经是内存命中；直接给图片等小附件留一条兜底路径。
            match load_attachment_cached(&state, &id) {
                Some((mime, arc)) => {
                    media_response(&mime, arc.as_slice(), &method, range_header.as_deref())
                }
                None => tauri::http::Response::builder()
                    .status(404)
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .header("Access-Control-Allow-Origin", "*")
                    .body(b"attachment not found".to_vec())
                    .unwrap(),
            }
        });

    // 屏蔽 WebView 自带的系统快捷键，让窗口表现得像个真桌面程序：
    //   F5 / Ctrl+R / Ctrl+F5 / Shift+F5 —— 重载页面（会丢当前编辑状态）
    //   Ctrl+P —— 打印、Ctrl+U —— 查看源码、Ctrl+O —— 打开文件、Ctrl+J —— 下载列表
    //   F7 —— 光标浏览、右键菜单
    // 打包后再关掉 DevTools（Ctrl+Shift+I）；开发时留着，不然没法调试。
    {
        use tauri_plugin_prevent_default::{Builder as PdBuilder, Flags};
        #[allow(unused_mut)]
        let mut flags = Flags::RELOAD
            | Flags::PRINT
            | Flags::SOURCE
            | Flags::OPEN
            | Flags::DOWNLOADS
            | Flags::CARET_BROWSING
            | Flags::CONTEXT_MENU
            // Ctrl+F / Ctrl+G / F3：编辑器自己做文内查找，不能让 WebView 弹自带的查找条
            | Flags::FIND;
        #[cfg(not(debug_assertions))]
        {
            flags = flags | Flags::DEV_TOOLS;
        }
        let mut pd = PdBuilder::new().with_flags(flags);
        // WebView2 的 Ctrl+F 查找条是浏览器级加速键，光靠页面的 preventDefault 拦不住，
        // 得在 WebView2 设置里把浏览器加速键整个关掉，按键才会交回页面自己处理。
        #[cfg(target_os = "windows")]
        {
            use tauri_plugin_prevent_default::PlatformOptions;
            pd = pd.platform(PlatformOptions::new().browser_accelerator_keys(false));
        }
        builder = builder.plugin(pd.build());
    }

    builder
        .manage(AppState::default())
        .setup(|app| {
            // 无边框窗口加系统阴影
            window_shadows_v2::set_shadows(app, true);

            // 老版本语音缓存是明文 mp3，升级后直接清掉
            tts::clean_legacy_plaintext();

            // 老默认键位 Alt+Shift+D 迁到 Ctrl+Shift+D；只动还是旧默认的那批设置，
            // 用户自己另选过的组合保持原样。迁移后后端和前端读到的是同一个值。
            let startup_settings = {
                let mut s = read_settings(app.handle());
                if s.hotkey_toggle.trim() == "Alt+Shift+D" {
                    s.hotkey_toggle = "Ctrl+Shift+D".into();
                    let _ = write_settings(app.handle(), &s);
                }
                s
            };

            // 先恢复上次的位置和尺寸，再把窗口显示出来：
            // 窗口在配置里默认隐藏，避免“先看到居中的窗口、再跳去上次位置”。
            if let Some(win) = app.get_webview_window("main") {
                if let Some(st) = read_window_state(app.handle()) {
                    if st.width > 0 && st.height > 0 {
                        let _ = win.set_size(tauri::PhysicalSize::new(st.width, st.height));
                        let _ = win.set_position(tauri::PhysicalPosition::new(st.x, st.y));
                    }
                    if st.maximized {
                        let _ = win.maximize();
                    }
                }
                // 上次的位置不在任何显示器上（比如拔掉了副屏），或者第一次启动，就居中；
                // 位置虽然在屏内、但窗口右/下缘超出工作区时，把它推回可见区域。
                let monitors = win.available_monitors().unwrap_or_default();
                let size = win.outer_size().unwrap_or_default();
                let pos = win.outer_position().unwrap_or_default();
                let cx = pos.x + size.width as i32 / 2;
                let cy = pos.y + size.height as i32 / 2;
                let mon = monitors
                    .iter()
                    .find(|m| {
                        let mp = m.position();
                        let ms = m.size();
                        cx >= mp.x
                            && cy >= mp.y
                            && cx < mp.x + ms.width as i32
                            && cy < mp.y + ms.height as i32
                    })
                    .cloned()
                    .or_else(|| win.current_monitor().ok().flatten())
                    .or_else(|| win.primary_monitor().ok().flatten());
                match mon {
                    Some(m) => {
                        let wa = m.work_area();
                        let max_x = wa.position.x + wa.size.width as i32 - size.width as i32;
                        let max_y = wa.position.y + wa.size.height as i32 - size.height as i32;
                        let x = pos.x.clamp(wa.position.x, max_x.max(wa.position.x));
                        let y = pos.y.clamp(wa.position.y, max_y.max(wa.position.y));
                        if x != pos.x || y != pos.y {
                            let _ = win.set_position(tauri::PhysicalPosition::new(x, y));
                        }
                    }
                    None => {
                        let _ = win.center();
                    }
                }
                let _ = win.show();
                let _ = win.set_focus();
            }

            // ---- 托盘：左键切换显示/隐藏，右键出菜单 ----
            {
                use tauri::menu::{Menu, MenuItem};
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

                let show_i = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
                let hide_i = MenuItem::with_id(app, "hide", "隐藏到托盘", true, None::<&str>)?;
                let shot_i = MenuItem::with_id(app, "shot", "截图", true, None::<&str>)?;
                let shot_full_i =
                    MenuItem::with_id(app, "shot_full", "全屏截图", true, None::<&str>)?;
                let sep = tauri::menu::PredefinedMenuItem::separator(app)?;
                let quit_i = MenuItem::with_id(
                    app,
                    "quit",
                    format!("退出 {}", brand::APP_NAME),
                    true,
                    None::<&str>,
                )?;
                let menu = Menu::with_items(
                    app,
                    &[&show_i, &hide_i, &shot_i, &shot_full_i, &sep, &quit_i],
                )?;

                let mut tray = TrayIconBuilder::with_id("deskdocs-tray")
                    .tooltip(brand::APP_NAME)
                    .menu(&menu)
                    // 左键直接切显示，菜单留给右键
                    .show_menu_on_left_click(false)
                    .on_menu_event(|app, e| match e.id.as_ref() {
                        "show" => show_main(app),
                        "hide" => hide_main(app),
                        "shot" => {
                            let _ = tauri_plugin_shot::start(app, "region");
                        }
                        "shot_full" => {
                            let _ = tauri_plugin_shot::start(app, "full");
                        }
                        "quit" => {
                            save_window_state(app);
                            app.exit(0)
                        },
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            toggle_main(tray.app_handle());
                        }
                    });
                // 用窗口图标当托盘图标（打包后同样是这个 M 字标）
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone());
                }
                tray.build(app)?;
                // 设置里选了隐藏托盘图标：先建好再收起，后面切开关不用重建
                if startup_settings.hide_tray_icon {
                    if let Some(t) = app.tray_by_id("deskdocs-tray") {
                        let _ = t.set_visible(false);
                    }
                }
            }

            // ---- 截图插件：告诉它藏谁、回车默认去哪 ----
            tauri_plugin_shot::set_main_window("main");
            tauri_plugin_shot::set_default_action(&startup_settings.shot_default_action);

            // ---- 全局快捷键：读设置里的组合，启动即注册 ----
            if let Err(e) = register_hotkeys(
                app.handle(),
                &startup_settings.hotkey_toggle,
                &startup_settings.hotkey_shot,
            ) {
                eprintln!("全局快捷键注册失败：{e}");
            }

            // ---- 全文索引开关：按设置决定后台是否建索引 ----
            db::set_search_index_enabled(read_settings(app.handle()).search_index_enabled);
            SEARCH_INDEX_BUILDING.store(db::search_index_enabled(), Ordering::SeqCst);

            // ---- 附件引用后台统计：脏了就重算，算完推给前端 ----
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(900));
                        if !REFS_DIRTY.load(Ordering::SeqCst) {
                            continue;
                        }
                        let st = handle.state::<AppState>();
                        // 库还没开 / 还没解锁时先跳过，等下次再试
                        let Ok(counts) = with_lib(&handle, &st, |l| Ok(l.ref_counts())) else {
                            continue;
                        };
                        if let Ok(mut c) = REFS_CACHE.lock() {
                            *c = Some(counts.clone());
                        }
                        REFS_DIRTY.store(false, Ordering::SeqCst);
                        let _ = handle.emit("attachment-refs", counts);
                    }
                });
            }

            // ---- 全文索引后台对账：只处理指纹变过的文档，未变跳过 ----
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        if !db::search_index_enabled() {
                            SEARCH_INDEX_BUILDING.store(false, Ordering::SeqCst);
                            continue;
                        }
                        let st = handle.state::<AppState>();
                        let Ok(plan) = with_lib(&handle, &st, |l| l.search_index_plan()) else {
                            SEARCH_INDEX_BUILDING.store(false, Ordering::SeqCst);
                            continue;
                        };
                        if plan.is_idle() {
                            SEARCH_INDEX_BUILDING.store(false, Ordering::SeqCst);
                            continue;
                        }
                        SEARCH_INDEX_BUILDING.store(true, Ordering::SeqCst);
                        // 每篇都单独取一次库锁，避免大库建索引期间把界面操作全堵住
                        for id in plan.stale.iter().take(24) {
                            let _ = with_lib(&handle, &st, |l| l.drop_stale_index(id));
                        }
                        for id in plan.pending.iter().take(24) {
                            let _ = with_lib(&handle, &st, |l| l.index_doc_by_id(id));
                        }
                    }
                });
            }

            // ---- 本地接口服务：进程内常驻，127.0.0.1 随机端口；开关只管放不放行 ----
            api::start(app.handle().clone());

            // ---- git：本机自动提交（清掉「未备份」、顺便做变化检测）+ 按间隔把新快照推上去 ----
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let mut last_commit: Option<std::time::Instant> = None;
                    let mut last_push: Option<std::time::Instant> = None;
                    // 检测到离线后先安静一阵，别每 15 秒都去撞一次网络
                    let mut offline_until: Option<std::time::Instant> = None;
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(15));
                        let s = read_settings(&handle);
                        // 引导还没走完时库里可能连 library.db 都还没有：这时候提交只会
                        // 把一份空配置推到远端，等用户真正开始使用后再让自动备份接管。
                        if !s.git_enabled || !s.git_auto_commit || !s.onboarded {
                            continue;
                        }
                        let dir = PathBuf::from(s.vault_path.trim());
                        if !git::looks_syncable(&dir) {
                            continue;
                        }

                        // 1) 本机提交：有改动就提，最多 30 秒一次（不提就永远显示「未备份」）
                        let commit_due = last_commit
                            .map(|t| t.elapsed() >= std::time::Duration::from_secs(30))
                            .unwrap_or(true);
                        if commit_due && git::dirty_now(&dir) > 0 {
                            if GIT_BUSY.swap(true, Ordering::SeqCst) {
                                continue;
                            }
                            let keep = s.git_keep_snapshots;
                            let msg = git::commit_message(&machine_name());
                            checkpoint_lib(&handle);
                            let out = git::snapshot(&dir, false, keep, &msg);
                            GIT_BUSY.store(false, Ordering::SeqCst);
                            last_commit = Some(std::time::Instant::now());
                            match out {
                                Ok(o) if !o.skipped => {
                                    remember_git(o.ok, false, &o.message);
                                    let _ = handle.emit("git-sync", o);
                                }
                                Ok(_) => {}
                                Err(e) => remember_git(false, false, &e),
                            }
                        }

                        // 2) 推送：只有「有新快照还没推」才动网络，没变化直接跳过
                        if !s.git_auto_push || s.git_sync_minutes == 0 {
                            continue;
                        }
                        let gap = std::time::Duration::from_secs(s.git_sync_minutes as u64 * 60);
                        if let Some(t) = last_push {
                            if t.elapsed() < gap {
                                continue;
                            }
                        }

                        let now = std::time::Instant::now();
                        if let Some(t) = offline_until {
                            if now < t {
                                continue;
                            }
                        }
                        // 没有未推送的新快照就不碰网络；有的话先做一次 10 秒轻量探测
                        if !git::has_pending_push(&dir) {
                            last_push = Some(now);
                            continue;
                        }
                        if git::remote_offline(&dir) {
                            // 只在刚掉线时记一条安静的状态，别把每次探测都写成错误
                            if offline_until.is_none() {
                                remember_git(
                                    true,
                                    true,
                                    "当前网络不可用，自动推送已暂缓；本机快照仍然保存",
                                );
                            }
                            offline_until = Some(now + std::time::Duration::from_secs(180));
                            continue;
                        }
                        offline_until = None;

                        if GIT_BUSY.swap(true, Ordering::SeqCst) {
                            continue;
                        }
                        let keep = s.git_keep_snapshots;
                        let r = git::push_latest(&dir, keep);
                        GIT_BUSY.store(false, Ordering::SeqCst);
                        last_push = Some(std::time::Instant::now());
                        match r {
                            Ok(Some(tag)) => {
                                remember_git(true, false, &format!("已把快照 {tag} 推到远端"));
                                let out = git::SnapshotOutcome {
                                    ok: true,
                                    pushed: true,
                                    tag,
                                    ..Default::default()
                                };
                                let _ = handle.emit("git-sync", out);
                            }
                            Ok(None) => {}
                            Err(e) => remember_git(false, false, &e),
                        }
                    }
                });
            }

            Ok(())
        })
        // 关窗 = 收进托盘（设置里可改成真退出）；托盘「退出」走 app.exit，不经过这里
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                save_window_state(window.app_handle());
                if read_settings(window.app_handle()).close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            load_settings,
            save_settings,
            tts_segments,
            tts_synthesize_piece,
            tts_cache_info,
            tts_clear_cache,
            tts_trim_cache,
            tts_preview,
            list_fonts,
            fonts_dir_path,
            default_vault_path,
            data_dirs,
            prepare_data_dir,
            git_probe,
            git_repo_state,
            git_clone,
            git_snapshot_now,
            git_remote_set,
            git_purge_remote,
            git_last_sync,
            path_exists,
            open_vault,
            scan_tree,
            read_doc,
            search_docs,
            search_index_status,
            set_search_index_enabled,
            rebuild_search_index,
            write_doc,
            write_text_file,
            export_doc_html,
            export_doc_pdf,
            write_attachment_file,
            fs_exists,
            create_doc,
            create_dir,
            import_docs,
            rename_path,
            set_doc_tags,
            set_doc_star,
            set_doc_api,
            api_clients,
            api_client_new,
            api_client_rename,
            api_client_delete,
            api_status,
            set_doc_api_copy,
            set_doc_api_download,
            move_path,
            delete_path,
            list_attachments,
            import_attachments,
            import_attachment_bytes,
            prepare_attachment,
            delete_attachment,
            open_attachment,
            save_attachment,
            export_docs,
            export_folder,
            attachment_refs,
            attachment_docs,
            attachment_groups,
            purge_orphan_attachments,
            draft_save,
            draft_get,
            draft_clear,
            vault_probe,
            unlock_db,
            verify_db_password,
            encrypt_db,
            change_db_password,
            lock_db,
            cred_get,
            cred_set,
            cred_clear,
            security_get,
            security_set,
            resolve_path,
            vault_stats,
            reveal_path,
            open_path,
            set_toggle_hotkey,
            set_shot_hotkey,
            set_tray_icon_visible,
            autostart_enabled,
            set_autostart
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/* ------------------------------- 自测 ------------------------------- */

/// 只测凭据那层加密：口令能封能解，且凭据里看不到明文
#[cfg(all(test, windows))]
mod cred_seal_tests {
    use super::*;

    #[test]
    fn seal_roundtrip() {
        let sealed = cred_seal("p@ss-中文-42").expect("封口失败");
        assert!(sealed.starts_with(CRED_PREFIX));
        assert!(!sealed.contains("p@ss"), "凭据里不该出现明文");
        assert_eq!(cred_open(&sealed).expect("解封失败"), "p@ss-中文-42");
        // 条目名不同（entropy 不同）就解不开
        assert!(cred_open_as("other-entry", &sealed).is_err());
    }

    /// 真进一次 Windows 凭据管理器：写进去的必须是密文（用完即删）
    #[test]
    fn keyring_stores_ciphertext() {
        let entry = keyring::Entry::new("com.desktopdocs.app.selftest", "cred-format").unwrap();
        let sealed = cred_seal("db-pass-123").unwrap();
        entry.set_password(&sealed).unwrap();
        let stored = entry.get_password().unwrap();
        assert!(
            stored.starts_with(CRED_PREFIX),
            "凭据里存的应是 ddc1: 前缀的密文"
        );
        assert!(!stored.contains("db-pass-123"), "凭据里不该有明文口令");
        assert_eq!(cred_open(&stored).unwrap(), "db-pass-123");
        entry.delete_credential().unwrap();
    }
}
