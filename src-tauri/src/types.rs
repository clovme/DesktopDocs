use serde::{Deserialize, Serialize};

use crate::tts;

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
    /// 截图前是否先隐藏主窗口：默认隐藏；关掉后可以把本应用窗口一起拍进去
    #[serde(default = "default_shot_hide_window")]
    pub shot_hide_window: bool,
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
    /// 附件预览内存上限（MB）：超过的附件解密后落到预览缓存、按需从磁盘读；0 = 不限制
    #[serde(default = "default_preview_memory_mb")]
    pub preview_memory_mb: u32,
    /// 标题栏是否显示帮助按钮（关掉后可用 F1 / Ctrl+Shift+H 打开）
    #[serde(default = "default_help_button")]
    pub help_button: bool,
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

fn ext_list(items: &[&str]) -> Vec<String> {
    items.iter().map(|x| (*x).to_string()).collect()
}

fn default_preview_audio_ext() -> Vec<String> {
    ext_list(&[
        "mp3", "wav", "m4a", "flac", "ogg", "aac", "opus", "aiff", "aif", "wma",
    ])
}

fn default_tts_cache_mb() -> u32 {
    tts::DEFAULT_CACHE_MB
}

fn default_preview_video_ext() -> Vec<String> {
    ext_list(&[
        "mp4", "mov", "webm", "mkv", "avi", "wmv", "flv", "m4v", "mpg", "mpeg", "3gp", "ogv",
    ])
}

fn default_preview_text_ext() -> Vec<String> {
    ext_list(&[
        "txt", "md", "markdown", "log", "csv", "tsv", "srt", "vtt", "nfo", "text",
    ])
}

/// 预览内存上限默认 96MB：超过后改为落盘预览，避免大视频把内存吃满
fn default_preview_memory_mb() -> u32 {
    96
}

fn default_help_button() -> bool {
    true
}

fn default_preview_code_ext() -> Vec<String> {
    ext_list(&[
        "css",
        "scss",
        "sass",
        "less",
        "styl",
        "stylus",
        "js",
        "jsx",
        "mjs",
        "cjs",
        "tsx",
        "cts",
        "vue",
        "svelte",
        "astro",
        "json",
        "json5",
        "jsonc",
        "jsonl",
        "yaml",
        "yml",
        "toml",
        "ini",
        "conf",
        "cfg",
        "env",
        "properties",
        "xml",
        "xsl",
        "xslt",
        "plist",
        "sql",
        "graphql",
        "gql",
        "prisma",
        "proto",
        "sh",
        "bash",
        "zsh",
        "fish",
        "ksh",
        "nsh",
        "ps1",
        "psm1",
        "bat",
        "cmd",
        "py",
        "pyw",
        "rb",
        "go",
        "rs",
        "java",
        "kt",
        "kts",
        "c",
        "h",
        "cc",
        "cpp",
        "cxx",
        "hpp",
        "hh",
        "cs",
        "php",
        "swift",
        "dart",
        "lua",
        "r",
        "rmd",
        "scala",
        "groovy",
        "gradle",
        "pl",
        "pm",
        "ex",
        "exs",
        "erl",
        "hrl",
        "hs",
        "lhs",
        "clj",
        "cljs",
        "cljc",
        "edn",
        "fs",
        "fsi",
        "fsx",
        "vb",
        "zig",
        "nim",
        "cr",
        "v",
        "sol",
        "move",
        "asm",
        "s",
        "mk",
        "cmake",
        "tf",
        "hcl",
        "nginx",
    ])
}

fn default_hotkey_shot() -> String {
    "Alt+A".into()
}

fn default_shot_action() -> String {
    "copy".into()
}

fn default_shot_hide_window() -> bool {
    true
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
            shot_hide_window: default_shot_hide_window(),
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
            preview_memory_mb: default_preview_memory_mb(),
            help_button: default_help_button(),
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
pub struct AttachmentTransfer {
    pub(crate) kind: String,
    pub(crate) stage: String,
    pub(crate) done: usize,
    pub(crate) total: usize,
    pub(crate) name: String,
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

/// 数据文件夹固定一个位置：用户文档下的 DesktopDocs。程序目录不再放数据。
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DataDirs {
    pub documents: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct GitSyncInfo {
    pub at: i64,
    pub ok: bool,
    pub blocked: bool,
    pub message: String,
}
