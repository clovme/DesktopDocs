// DesktopDocs · 文档库数据库层
//
// 设计：数据库只存元数据，正文与附件二进制都落在数据文件夹里、按 id 加密成密文文件：
//   docs        目录结构 + 元信息（id / salt / 名称 / 标题 / 大小…），正文在 documents/<文件夹>/<id>.dd
//   folders     目录（任意层级，独立于磁盘存在）
//   attachments 附件元信息 + 相对路径 + 扩展名 + salt；二进制在 <vault>/attachments/年/月/日/<id>.dd（与正文同一套密文）
//   drafts      编辑中的临时内容（缓存区，崩溃后可以恢复）
//   meta        版本号等元信息
//
// 密钥 = SHA256(域 ‖ salt ‖ id)，salt 与 id 都在库里：换数据库密码不必重写任何文件。
// 老库兼容：docs.content / attachments.data 保留列，首次打开时搬进密文文件并清空。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sha2::{Digest, Sha256};
#[cfg(feature = "sqlcipher")]
use zeroize::Zeroizing;

/// 数据文件夹第一次建立文档库时写入的说明。用户看完可以直接删掉。
const WELCOME_DOC: &str = r##"# 使用文档

这是数据文件夹第一次建立文档库时自动生成的说明。看完可以直接删掉，不会影响其他文档。

## 数据放在哪里

当前数据文件夹就是你的文档库，所有内容都在这一个文件夹里：

- `documents/`：正文。每篇文档按内部编号存成加密文件，不直接以 `.md` 明文落盘。
- `attachments/`：附件原件，同样加密保存。
- `.desktopdocs/`：数据库、搜索索引和设置。设置只有 `desktopdocs.cfg` 这一份。
- 这份设置里有外观、字体、朗读音色与语速、目录顺序和备份策略；它在数据文件夹里，所以也会跟着快照一起走。
- `.desktopdocs/` 要等 Git 这一步选好数据文件夹之后才会创建；刚启动、还没选文件夹时保持空的，Git 才能直接克隆进来。
- `README.md`：数据文件夹的说明文件。

换电脑时，把整个数据文件夹复制走即可。不要只复制 `library.db`，正文和附件也要一起带上。

数据库始终加密。第一次打开新数据文件夹时会要求设置数据库密码；密码不会被明文保存在电脑里，忘记后无法找回。访问密码是可选的，只用于锁屏，和数据库密码不是一回事。

## 界面怎么用

- 左侧是目录树。点文件夹展开或收起，点文档在中间打开。
- 中间是编辑区。支持 Markdown 所见即所得，也可以切换源码、阅读视图。
- 右侧可以查看大纲、属性、附件和反向链接。
- 顶部搜索框和 `Ctrl+K` 都能搜标题、标签和正文。
- 顶部工具栏可以插入链接、图片、附件、表格、公式、图表和分隔线。

## 新建与整理

- `Ctrl+N` 新建文档，默认落在当前选中的文件夹里。
- 在目录树右键可以新建文档、新建文件夹、重命名、移动和删除。
- 文档和文件夹可以直接拖动归档；删除会进确认框，不会静默丢内容。
- 目录顺序是手动的：文件夹永远排在文件前面，拖到目标位置就固定下来，整层的顺序号会自动重算。
- 顺序存在数据文件夹的设置里，跟着备份一起走：换电脑克隆回来，看到的还是原来的排法。
- 没拖动过的条目按名称排在后面，不会因为新建、改名就打乱已经排好的部分。
- 想导入电脑里现成的 Markdown，用 `Ctrl+Shift+O`，原文件会被收进库里。

## 写作基础

- 默认停笔约两秒自动保存；`Ctrl+S` 可以立刻保存一次。
- 顶部可以在编辑、源码、阅读三种视图之间切换。阅读视图只用于看，改内容要回编辑或源码。
- 标题、列表、引用、代码块、任务列表、分隔线等标准 Markdown 语法都能用。
- 顶部工具栏负责插入链接、图片、附件、表格、公式和图表；不同按钮的具体用法下面分开写。

## 图片

- 工具栏的图片按钮支持两种来源：从这台电脑选，或从附件库里选已经有的图片。
- 从电脑选的图片会先加密收进附件库，再在正文里插入引用；正文不会塞 base64，也不会留一份明文图片。
- 在正文里直接粘贴剪贴板图片也可以：图片会自动命名成「粘贴图片-时间戳」，存进附件库并插到光标处。
- 支持 PNG、JPEG、GIF、WebP、SVG、BMP、ICO、AVIF。
- 图片和文档一起放在当前数据文件夹里，移动或备份数据文件夹时会跟着走。

## 附件

- 工具栏的纸夹按钮用来插入文件附件，同样可以选本机文件，也可以选附件库里已有的文件。
- 如果选中的是图片，会按图片插入；其他文件会生成一张附件卡片。
- 附件卡片带「预览」和「另存为」：PDF、DOCX、TXT、Markdown 可以在编辑器里直接预览，其他格式可以解密后另存到电脑上。
- `Ctrl+Shift+A` 打开附件库，可以按全部或按文档查看附件，也可以从那里把附件再插回正文。
- 附件原件加密保存在 `attachments/`，不会以原始文件名和明文散落在数据文件夹里。

## 表格

- 工具栏的表格按钮会弹出 10×10 网格，鼠标滑过时选行列数，点一下就插入对应大小的表格。
- 插入后直接在单元格里改内容；表格是正文的一部分，会跟着文档一起保存和备份。
- 需要更大的表格时，可以在源码视图里手动补 Markdown 表格行。

## 公式

- 先在「设置 › 编辑器扩展 › 公式渲染」打开公式支持。
- 行内公式用一对美元符号：`$E=mc^2$`。
- 独立成行的公式用两对美元符号：

```markdown
$$
\int_0^1 x^2\,dx = \frac{1}{3}
$$
```

- 公式用 KaTeX 排版，分式、根号、矩阵、积分、上下标都能显示。
- 单击已经渲染的公式可以就地改 LaTeX 源码，改完点「保存」或按 `Ctrl+Enter`。
- 关闭公式渲染后，正文里的 `$…$` 会保持普通文本，不会被强行解析。

## 统计图

- 先在「设置 › 编辑器扩展 › 统计图」打开统计图支持。
- 正文里插入 `chart` 代码块，块里写 `type`、`title`、`labels`、`data` 四行：

```chart
type: bar
title: 每周新增文档
labels: 第1周, 第2周, 第3周, 第4周
data: 12, 35, 28, 41
```

- `type` 支持 `bar`（柱状图）、`line`（折线图）、`pie`（饼图）、`doughnut`（环形图）。
- `labels` 用逗号分隔，`data` 用逗号或空格分隔，两边数量必须一样。
- 工具栏的「插入图表」下拉里有现成模板，选一种就会插入带示例的代码块。
- 单击图形可以就地改配置，改完点「保存」或按 `Ctrl+Enter`。

## Mermaid 图表

- 先在「设置 › 编辑器扩展 › Mermaid 图表」打开支持。
- 正文里写 `mermaid` 代码块，例如：

```mermaid
flowchart LR
  A[开始] --> B{判断}
  B -->|是| C[继续]
  B -->|否| D[结束]
```

- 支持流程图、时序图、甘特图、思维导图、ER 关系图、状态图和类图。
- 工具栏的「插入图表」下拉里可以直接选图种，插入的就是对应模板。
- 单击图形可以就地改 Mermaid 源码，改完点「保存」或按 `Ctrl+Enter`；关掉扩展时它仍然是普通代码块。

## 链接

- 工具栏的链接按钮可以给选中的文字加链接，也可以直接插入一段带链接的文字。
- 支持 `https://`、`http://` 和 `mailto:` 地址。
- 编辑视图里按住 `Ctrl` 再点链接才会打开；阅读视图直接点。链接会用系统默认浏览器打开，不会在文档窗口里加载网页。
- 点击 `http://` 或 `https://` 链接会先弹出确认框，显示完整地址；确认后才交给浏览器，取消就什么也不做。

## 代码块与结构化内容

- 代码块用三个反引号包围，开头可以写语言名，例如 `rust`、`js`、`python`，方便阅读时区分。
- 引用用 `>` 开头；任务清单用 `- [ ]` 和 `- [x]`；分隔线用 `---`。
- 这些内容都是标准 Markdown，导出成 `.md` 时保持原样。

## 搜索与标签

- `Ctrl+K` 打开命令面板，输入关键词即可跨文档搜索。
- 右侧属性栏可以加标签、打星标。标签会进入搜索索引。
- 左侧可以按标签筛选；经常用的文档可以标星，之后从「星标」快速进入。

## 朗读

- 先在「设置 › 语音 › 朗读」打开总开关，编辑区上方才会出现朗读按钮；再点一次就停。
- 用 Edge 的在线音色（晓晓、晓伊等），语速可调；合成要联网，同一段会自动复用本机缓存。
- 按段落朗读：读到哪一段，那一段就淡淡高亮，视图跟着滚到正在读的位置。
- 默认提前合成后面 3 段，播完一段再补下一段；「设置 › 语音 › 预加载」可以改成 1–8 段。
- 朗读过程中点正文里的任意一段，就从那一段接着读下去。
- 一旦改动正文，朗读会立刻停下——段落位置变了，继续读会错位。

## 备份与恢复

设置里的「备份」可以把整个数据文件夹做成 Git 快照：

- 每次备份是一个独立快照标签，不依赖分支，不会产生合并冲突。
- 可以设置自动提交和自动推送，以及多久同步一次。
- 建议使用私有仓库。虽然正文和附件是加密的，但仓库里仍然有文件名和目录结构。
- 设置文件 `.desktopdocs/desktopdocs.cfg` 也在快照里：外观、字体、朗读、目录顺序、备份策略都跟着走，克隆回来不用重配一遍。
- 恢复别在正开着的库上直接覆盖文件：用引导里的「克隆仓库」，或者先关掉程序再把快照检出到数据文件夹。

## 常用快捷键

| 快捷键 | 作用 |
| --- | --- |
| `Ctrl+N` | 新建文档 |
| `Ctrl+S` | 立即保存当前文档 |
| `Ctrl+K` | 搜索文档、标签和正文 |
| `Ctrl+F` | 在当前文档里查找 |
| `Ctrl+H` | 查找并替换（编辑或源码视图） |
| `Ctrl+Shift+O` | 导入 Markdown 文件 |
| `Ctrl+Shift+A` | 打开附件库 |
| `Ctrl+Shift+C` | 复制当前文档全文 |
| `Ctrl+,` | 打开设置 |
| `Ctrl+L` | 锁定文档库（设置了访问密码时可用） |

## 安全提醒

- 数据库密码只用于加密数据库；访问密码只用于锁屏，可以留空。
- 不要把数据文件夹放在会被其他程序自动清理的临时目录里。
- 升级或切换数据文件夹前，先备份整个文件夹，避免误操作。
- 这份说明可以随时删除；需要时也可以从备份快照里找回。

开始写吧。`Ctrl+N` 新建第一篇，或者直接在左侧目录里整理你的文档。
"##;

/// 递归删空目录：先清子目录，删不掉（里面还有文件）就留着
fn rm_empty_tree(p: &Path) {
    if let Ok(rd) = fs::read_dir(p) {
        let kids: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        for k in kids {
            if k.is_dir() {
                rm_empty_tree(&k);
            }
        }
    }
    let _ = fs::remove_dir(p);
}

use rusqlite::{Connection, OptionalExtension, params};

use crate::docfile;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
  k TEXT PRIMARY KEY,
  v TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS folders (
  path TEXT PRIMARY KEY,
  created INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS docs (
  path TEXT PRIMARY KEY,
  folder TEXT NOT NULL DEFAULT '',
  name TEXT NOT NULL,
  title TEXT NOT NULL,
  content TEXT NOT NULL DEFAULT '',
  id TEXT,
  salt BLOB,
  size INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL DEFAULT 0,
  updated INTEGER NOT NULL DEFAULT 0,
  tags TEXT NOT NULL DEFAULT '',
  starred INTEGER NOT NULL DEFAULT 0,
  opens INTEGER NOT NULL DEFAULT 0,
  api INTEGER NOT NULL DEFAULT 0,
  api_copy INTEGER NOT NULL DEFAULT 1,
  api_download INTEGER NOT NULL DEFAULT 1,
  -- 正文 SHA-256：索引只比指纹，内容没变就不重复解密建索引
  hash TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_docs_folder ON docs(folder);
CREATE TABLE IF NOT EXISTS attachments (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  mime TEXT NOT NULL,
  ext TEXT NOT NULL DEFAULT '',
  size INTEGER NOT NULL,
  sha TEXT NOT NULL DEFAULT '',
  salt BLOB,
  data BLOB,
  created INTEGER NOT NULL DEFAULT 0,
  path TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS drafts (
  path TEXT PRIMARY KEY,
  content TEXT NOT NULL,
  updated INTEGER NOT NULL DEFAULT 0
);
-- 接口连接：一条连接一个令牌；主机名只做默认显示名，可改可吊销
CREATE TABLE IF NOT EXISTS api_clients (
  id TEXT PRIMARY KEY,
  token TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL DEFAULT '',
  host TEXT NOT NULL DEFAULT '',
  created INTEGER NOT NULL DEFAULT 0,
  last_seen INTEGER NOT NULL DEFAULT 0,
  imports INTEGER NOT NULL DEFAULT 0
);
-- 门锁：访问密码与密保问题的派生值只存在库里（库一加密，它们就一起被加密）
CREATE TABLE IF NOT EXISTS security (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  created INTEGER NOT NULL DEFAULT 0,
  access_salt TEXT,
  access_hash TEXT,
  access_iter INTEGER,
  rec_question TEXT,
  rec_salt TEXT,
  rec_hash TEXT,
  rec_iter INTEGER
);
"#;

/// 独立索引库：<vault>/.desktopdocs/index/search.db
/// 只存「每库密钥 HMAC 后的词 + 位置」与文档指纹，不保存正文、标题、路径原文。
const INDEX_SCHEMA: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(
  title,
  folder,
  tags,
  body,
  content='',
  contentless_delete=1,
  tokenize='unicode61 remove_diacritics 2'
);
CREATE TABLE IF NOT EXISTS indexed_docs (
  rowid INTEGER PRIMARY KEY AUTOINCREMENT,
  doc_id TEXT NOT NULL UNIQUE,
  fingerprint TEXT NOT NULL
);
"#;

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/* ------------------------------- 行结构 ------------------------------- */

#[derive(Clone, Debug)]
pub struct DocRow {
    pub path: String,
    pub folder: String,
    pub name: String,
    pub mtime: i64,
    pub size: i64,
    /// JSON 数组形式的标签，例如 ["架构","灵感"]；空串表示没有标签
    pub tags: String,
    pub starred: i64,
    /// 被打开过的次数（排序里的「使用频率」）
    pub opens: i64,
    /// 是否允许外部 API 调用（1 = 在「接口」视图里露出）
    pub api: i64,
    /// 是否允许把整篇正文拷走（1 = 可拷贝；0 = 只能被看到名字和属性）
    pub api_copy: i64,
    /// 是否允许下载原文件与附件（前提是 api_copy 也是 1）
    pub api_download: i64,
}

/// 一条全文检索命中：正文摘要来自解密后的正文，索引本身只保存词与位置
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub path: String,
    pub title: String,
    pub name: String,
    pub folder: String,
    pub tags: Vec<String>,
    pub snippet: String,
    /// 越小越靠前（BM25 与标题命中加权后的排序分）
    pub score: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub hits: Vec<SearchHit>,
    /// 当前索引里可搜的文档数
    pub indexed: i64,
    /// 文档总数（后台还在建索引时可显示 indexed/total）
    pub total: i64,
    /// 后台索引线程是否仍在工作（由命令层填）
    #[serde(default)]
    pub indexing: bool,
    /// 全文索引开关；关闭时搜索直接返回空结果
    pub enabled: bool,
    pub took_ms: i64,
}

/// 全文索引总开关（由设置页命令和启动时的配置写入）
static SEARCH_INDEX_ENABLED: AtomicBool = AtomicBool::new(true);

pub fn search_index_enabled() -> bool {
    SEARCH_INDEX_ENABLED.load(Ordering::SeqCst)
}

pub fn set_search_index_enabled(on: bool) {
    SEARCH_INDEX_ENABLED.store(on, Ordering::SeqCst);
}

/// 索引面板要看的运行状态；路径、大小和是否加密由命令层补全
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchIndexStatus {
    pub enabled: bool,
    pub indexed: i64,
    pub total: i64,
    pub pending: i64,
    pub stale: i64,
    pub building: bool,
    pub path: String,
    pub bytes: u64,
    pub encrypted: bool,
    /// 索引文件最后写入时间（Unix 秒），0 表示还没有文件
    pub updated: i64,
}

/// 后台索引的一次对账结果：只列需要动的 doc id，不携带任何正文
#[derive(Clone, Debug, Default)]
pub struct SearchIndexPlan {
    pub pending: Vec<String>,
    pub stale: Vec<String>,
}

impl SearchIndexPlan {
    pub fn is_idle(&self) -> bool {
        self.pending.is_empty() && self.stale.is_empty()
    }
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiClientRow {
    pub id: String,
    /// 给外部脚本的令牌（含 ddkey_ 前缀）
    pub token: String,
    /// 显示名：初次握手时取对端主机名，之后可以随便改
    pub name: String,
    /// 最近一次握手时对端自报的主机名
    pub host: String,
    pub created: i64,
    /// 0 表示还没连过
    pub last_seen: i64,
    pub imports: i64,
}

#[derive(Clone, Debug)]
pub struct AttachRow {
    pub id: String,
    pub name: String,
    pub mime: String,
    /// 扩展名（带点，例如 ".png"）；导出文档时用它给文件起名
    pub ext: String,
    /// 文件密钥的 salt（空表示还没迁移的老库明文文件）
    pub salt: Vec<u8>,
    pub size: i64,
    pub mtime: i64,
    /// 相对数据文件夹的落盘路径：attachments/2026/11/28/<id>，老库为空
    pub path: String,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftRow {
    pub content: String,
    pub updated: i64,
}

/* ------------------------------- 工具 ------------------------------- */

pub fn split_path(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some((f, n)) => (f.to_string(), n.to_string()),
        None => (String::new(), path.to_string()),
    }
}

pub fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn stem(name: &str) -> String {
    let lower = name.to_lowercase();
    if lower.ends_with(".markdown") {
        name[..name.len() - 9].to_string()
    } else if lower.ends_with(".md") {
        name[..name.len() - 3].to_string()
    } else {
        name.to_string()
    }
}

pub fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "ts" | "m2ts" | "mts" => "video/mp2t",
        "avi" => "video/x-msvideo",
        "wmv" => "video/x-ms-wmv",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        "txt" | "md" | "markdown" => "text/plain; charset=utf-8",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "rtf" => "application/rtf",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

fn join_rel(base: &Path, rel: &str) -> Result<PathBuf, String> {
    if rel.split(['/', '\\']).any(|p| p == "..") || rel.contains(':') {
        return Err("非法路径".into());
    }
    Ok(base.join(rel.trim_start_matches(['/', '\\'])))
}

/// 从 dir 往上删空目录，止于 stop；任何一层非空就停，绝不动文件
fn prune_empty_dirs(mut dir: PathBuf, stop: &Path) {
    while dir != stop {
        if fs::remove_dir(&dir).is_err() {
            return;
        }
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => return,
        }
    }
}

/// 今天的年月日（UTC+8 的本地日历就用秒数换算，够用）
fn ymd_today() -> (i64, i64, i64) {
    let days = now_secs().div_euclid(86400);
    // Howard Hinnant 的 civil_from_days
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 }.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// 从 from_dir 到 to_abs 的相对链接（都用 / 分隔），用于镜像里的图片地址
fn rel_link(from_dir: &Path, to_abs: &Path) -> String {
    let mut base = from_dir.to_path_buf();
    let mut ups = 0usize;
    let rest: Vec<String> = loop {
        if let Ok(rest) = to_abs.strip_prefix(&base) {
            break rest
                .components()
                .map(|c| c.as_os_str().to_string_lossy().to_string())
                .collect();
        }
        match base.parent() {
            Some(p) if !p.as_os_str().is_empty() => {
                base = p.to_path_buf();
                ups += 1;
            }
            _ => {
                break to_abs
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
            }
        }
    };
    let mut out = "../".repeat(ups);
    out.push_str(&rest.join("/"));
    out
}

/* ------------------------------- 库 ------------------------------- */

/// 中日韩表意文字与假名/谚文按单字切分，FTS 里才能做「相邻字」短语匹配
fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2FA1F
            | 0x3040..=0x30FF
            | 0x31F0..=0x31FF
            | 0xAC00..=0xD7AF
    )
}

/// 索引里的词一律只存 HMAC-SHA256 前缀：没有主库里的索引密钥，
/// 单独拿到 search.db 也无法用字典反推出正文词。
fn term_hash(key: &[u8], raw: &str) -> String {
    let mut inner = Sha256::new();
    inner.update([0x36u8; 64]);
    inner.update(key);
    inner.update(b"DesktopDocs/search-index/v1\0");
    inner.update(raw.as_bytes());
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update([0x5cu8; 64]);
    outer.update(key);
    outer.update(inner);
    let hex = format!("{:x}", outer.finalize());
    format!("h_{}", &hex[..16])
}

fn content_hash(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"DesktopDocs/doc-content/v1\0");
    h.update(text.as_bytes());
    format!("{:x}", h.finalize())
}

fn search_fingerprint(doc_id: &str, title: &str, folder: &str, tags: &str, hash: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"DesktopDocs/search-fp/v1\0");
    for part in [doc_id, title, folder, tags, hash] {
        h.update(part.as_bytes());
        h.update(b"\x1f");
    }
    format!("{:x}", h.finalize())
}

fn push_term(out: &mut String, key: &[u8], raw: &str) {
    out.push_str(&term_hash(key, raw));
    out.push(' ');
}

fn flush_index_word(word: &mut String, out: &mut String, key: &[u8]) {
    if word.is_empty() {
        return;
    }
    let lower = word.to_lowercase();
    word.clear();
    let chars: Vec<char> = lower.chars().collect();
    if chars.len() <= 2 {
        push_term(out, key, &lower);
        return;
    }
    // 英文/数字同时写入各级前缀的哈希：查询 milk 仍能命中 Milkdown
    // 前缀最多 8 字符，避免超长 token（URL、Base64）把索引撑爆
    let prefix_max = chars.len().min(8);
    for len in 2..=prefix_max {
        let prefix: String = chars[..len].iter().collect();
        push_term(out, key, &prefix);
    }
    if chars.len() > prefix_max {
        push_term(out, key, &lower);
    }
}

/// 建索引用：英文/数字写整词及前缀哈希，中文逐字哈希后加空格（生成相邻位置）
fn index_text(text: &str, key: &[u8]) -> String {
    let mut out = String::with_capacity(text.len().saturating_mul(16));
    let mut word = String::new();
    for ch in text.chars() {
        if is_cjk(ch) {
            flush_index_word(&mut word, &mut out, key);
            push_term(&mut out, key, &ch.to_string());
        } else if ch.is_alphanumeric() || ch == '_' {
            word.push(ch);
        } else {
            flush_index_word(&mut word, &mut out, key);
        }
    }
    flush_index_word(&mut word, &mut out, key);
    out
}

fn flush_query_word(
    word: &mut String,
    parts: &mut Vec<String>,
    needles: &mut Vec<String>,
    key: &[u8],
) {
    let w: String = word
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect::<String>()
        .to_lowercase();
    word.clear();
    if w.is_empty() {
        return;
    }
    if !needles.iter().any(|n| n == &w) {
        needles.push(w.clone());
    }
    parts.push(term_hash(key, &w));
}

fn flush_query_cjk(
    cjk: &mut String,
    parts: &mut Vec<String>,
    needles: &mut Vec<String>,
    key: &[u8],
) {
    if cjk.is_empty() {
        return;
    }
    let chars: Vec<char> = cjk.chars().collect();
    let phrase = chars
        .iter()
        .map(|c| term_hash(key, &c.to_string()))
        .collect::<Vec<_>>()
        .join(" ");
    parts.push(format!("\"{phrase}\""));
    let needle: String = chars.into_iter().collect();
    if !needles.iter().any(|n| n == &needle) {
        needles.push(needle);
    }
    cjk.clear();
}

/// 把用户输入转成 FTS5 查询：中文连续串用「逐字哈希短语」，英文按词哈希（索引侧写了前缀哈希）
fn fts_query(query: &str, key: &[u8]) -> Option<(String, Vec<String>)> {
    let mut parts: Vec<String> = Vec::new();
    let mut needles: Vec<String> = Vec::new();
    for seg in query.split_whitespace() {
        let mut cjk = String::new();
        let mut word = String::new();
        for ch in seg.chars() {
            if is_cjk(ch) {
                flush_query_word(&mut word, &mut parts, &mut needles, key);
                cjk.push(ch);
            } else if ch.is_alphanumeric() || ch == '_' {
                flush_query_cjk(&mut cjk, &mut parts, &mut needles, key);
                word.push(ch);
            } else {
                flush_query_word(&mut word, &mut parts, &mut needles, key);
                flush_query_cjk(&mut cjk, &mut parts, &mut needles, key);
            }
        }
        flush_query_word(&mut word, &mut parts, &mut needles, key);
        flush_query_cjk(&mut cjk, &mut parts, &mut needles, key);
    }
    if parts.is_empty() {
        None
    } else {
        Some((parts.join(" AND "), needles))
    }
}

fn parse_tags(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(v) = serde_json::from_str::<Vec<String>>(trimmed) {
        return v;
    }
    trimmed
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// 从解密后的正文里截一段命中上下文；索引本身没有正文，所以摘要只能现算
fn make_snippet(content: &str, needles: &[String]) -> String {
    if content.is_empty() {
        return String::new();
    }
    let lower = content.to_lowercase();
    let mut at: Option<usize> = None;
    for n in needles {
        let needle = n.to_lowercase();
        if needle.is_empty() {
            continue;
        }
        if let Some(pos) = lower.find(&needle) {
            at = Some(match at {
                Some(old) => old.min(pos),
                None => pos,
            });
        }
    }
    let chars: Vec<char> = content.chars().collect();
    let total = chars.len();
    let (start, end) = match at {
        Some(byte_pos) => {
            // 小写化可能改变字节长度；这里用前缀字符数近似定位，中英文场景足够稳
            let ch_pos = lower[..byte_pos].chars().count().min(total);
            let span = needles
                .iter()
                .map(|n| n.chars().count())
                .max()
                .unwrap_or(1)
                .max(1);
            (ch_pos.saturating_sub(36), (ch_pos + span + 72).min(total))
        }
        None => (0, total.min(140)),
    };
    if start >= end {
        return String::new();
    }
    let mut text: String = chars[start..end].iter().collect();
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text = collapsed
        .replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .trim_start_matches(|c: char| matches!(c, '#' | '>' | '-' | '*' | ' '))
        .to_string();
    if start > 0 {
        text = format!("…{text}");
    }
    if end < total {
        text.push('…');
    }
    text
}

pub struct Library {
    pub conn: Connection,
    /// 独立全文索引库：<vault>/.desktopdocs/index/search.db
    index: Connection,
    /// 索引词的 HMAC 密钥：存在主库 meta 里，密码开启后随主库一起加密
    search_key: Vec<u8>,
    /// 数据文件夹根：正文与附件的密文文件都相对它定位
    pub vault: PathBuf,
}

/// 索引词用每库独立的随机密钥做 HMAC；没有主库就拿不到词表
fn ensure_search_key(conn: &Connection) -> Result<Vec<u8>, String> {
    let saved: Option<String> = conn
        .query_row("SELECT v FROM meta WHERE k = 'search_index_key'", [], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|e| format!("读取索引密钥失败：{e}"))?;
    if let Some(hex) = saved {
        let key: Vec<u8> = (0..hex.len())
            .step_by(2)
            .filter_map(|i| {
                hex.get(i..i + 2)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
            })
            .collect();
        if key.len() >= 16 {
            return Ok(key);
        }
    }
    let key = docfile::new_salt();
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    conn.execute(
        "INSERT INTO meta(k, v) VALUES('search_index_key', ?1)
         ON CONFLICT(k) DO UPDATE SET v = excluded.v",
        params![hex],
    )
    .map_err(|e| format!("保存索引密钥失败：{e}"))?;
    Ok(key)
}

/// 索引文件是可重建缓存，换密钥或明文/密文格式不兼容时直接丢掉重来
fn remove_index_files(path: &Path) {
    let _ = fs::remove_file(path);
    for suffix in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(format!("{}{suffix}", path.to_string_lossy()));
    }
}

/// 索引库自己的 32 字节随机密钥，存在主库 meta 里：
/// 主库加密后它跟着受 SQLCipher 保护，索引文件单独拷走打不开。
#[cfg(feature = "sqlcipher")]
fn ensure_index_db_key(conn: &Connection) -> Result<Zeroizing<String>, String> {
    let saved: Option<String> = conn
        .query_row(
            "SELECT v FROM meta WHERE k = 'search_index_db_key'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("读取索引库密钥失败：{e}"))?;
    if let Some(hex) = saved {
        if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(Zeroizing::new(hex.to_ascii_lowercase()));
        }
    }
    let key = [docfile::new_salt(), docfile::new_salt()].concat();
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    conn.execute(
        "INSERT INTO meta(k, v) VALUES('search_index_db_key', ?1)
         ON CONFLICT(k) DO UPDATE SET v = excluded.v",
        params![hex],
    )
    .map_err(|e| format!("保存索引库密钥失败：{e}"))?;
    Ok(Zeroizing::new(hex))
}

/// 设置索引库连接参数并建表；密钥不对时这里会失败
fn prepare_search_index(conn: Connection) -> Result<Connection, String> {
    let _: String = conn
        .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
        .unwrap_or_default();
    let _ = conn.execute_batch("PRAGMA synchronous=NORMAL;");
    conn.execute_batch(INDEX_SCHEMA)
        .map_err(|e| format!("初始化索引库失败：{e}"))?;
    // 索引格式版本：换哈希方案/分词方式时整体作废，后台会按指纹重填
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap_or(0);
    if version != 3 {
        let _ = conn.execute_batch(
            "DELETE FROM docs_fts; DELETE FROM indexed_docs; PRAGMA user_version = 3;",
        );
    }
    Ok(conn)
}

/// 独立索引库放在主库旁边的 index 目录里；只存哈希词与文档指纹
fn open_search_index(index_dir: &Path, meta: &Connection) -> Result<Connection, String> {
    fs::create_dir_all(index_dir).map_err(|e| format!("创建索引目录失败：{e}"))?;
    let path = index_dir.join("search.db");

    #[cfg(feature = "sqlcipher")]
    {
        let key = ensure_index_db_key(meta)?;
        // 旧版留下的明文索引：直接丢掉，让后台按指纹重建为密文索引
        if path.exists() && is_plain_db(&path) {
            remove_index_files(&path);
        }
        let pragma_key = Zeroizing::new(format!("PRAGMA key = \"x'{}'\";", key.as_str()));
        let mut last_err = String::new();
        // 索引是可重建缓存：密钥对不上（比如手工换过 key）就删掉，用当前密钥重建
        for _ in 0..2 {
            let conn = Connection::open(&path).map_err(|e| format!("打开索引库失败：{e}"))?;
            if let Err(e) = conn.execute_batch(&pragma_key) {
                last_err = format!("设置索引库密钥失败：{e}");
                drop(conn);
                remove_index_files(&path);
                continue;
            }
            match prepare_search_index(conn) {
                Ok(conn) => return Ok(conn),
                Err(e) => last_err = e,
            }
            remove_index_files(&path);
        }
        return Err(last_err);
    }

    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = meta;
        // 加密构建留下的密文索引在普通构建里打不开；索引可重建，直接换回明文
        if std::fs::metadata(&path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
            && !is_plain_db(&path)
        {
            remove_index_files(&path);
        }
        let conn = Connection::open(&path).map_err(|e| format!("打开索引库失败：{e}"))?;
        prepare_search_index(conn)
    }
}

impl Library {
    /// 把 WAL 里已提交的事务并回主库、并把 WAL 清空。
    /// 整目录进 Git 前必须先跑这一下：这样 library.db 自己就是完整的，
    /// 少量正在写的 -wal/-shm 才可以安全地不进版本库。
    pub fn checkpoint(&self) -> Result<(), String> {
        self.conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| format!("合并数据库日志失败：{e}"))?;
        // 索引也要一起落盘：备份会带上 search.db，不能只留半截在 -wal 里
        self.index
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| format!("合并索引日志失败：{e}"))
    }

    /// 明文库打开（加密版里只有测试与迁移用到）
    #[cfg_attr(feature = "sqlcipher", allow(dead_code))]
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| format!("创建元数据目录失败：{e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("打开数据库失败：{e}"))?;
        Self::prepare(conn, path)
    }

    /// 用口令打开（加密版）：已是密文库就校验口令，明文库就地转成密文，新库直接建成密文库
    #[cfg(feature = "sqlcipher")]
    pub fn open_with_pass(path: &Path, pass: &str) -> Result<Self, String> {
        if pass.is_empty() {
            return Err("数据库密码不能为空".into());
        }
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| format!("创建元数据目录失败：{e}"))?;
        }
        // PRAGMA 语句里带着口令原文：用完（含提前返回）就擦掉
        let quoted = Zeroizing::new(pass.replace('\'', "''"));
        let pragma_key = Zeroizing::new(format!("PRAGMA key = '{}';", quoted.as_str()));
        let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let fresh = size == 0;

        // 1) 已经有文件、而且不是明文：按密文库校验口令
        if size > 0 && !is_plain_db(path) {
            let conn = Connection::open(path).map_err(|e| format!("打开数据库失败：{e}"))?;
            let _ = conn.execute_batch(&pragma_key);
            if conn
                .query_row("SELECT count(*) FROM sqlite_master", [], |r| {
                    r.get::<_, i64>(0)
                })
                .is_ok()
            {
                return Self::prepare(conn, path);
            }
            return Err("数据库密码不对，打不开这个文档库".into());
        }

        // 2) 明文库：用 sqlcipher_export 导出到临时密文库，再整文件替换
        //    （PRAGMA rekey 对「还没有密钥的明文库」并不可靠，会静默无效）
        if size > 0 && is_plain_db(path) {
            let readable = {
                let conn = Connection::open(path).map_err(|e| format!("打开数据库失败：{e}"))?;
                conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
                    r.get::<_, i64>(0)
                })
                .is_ok()
            };
            if readable {
                convert_file(path, None, Some(pass))?;
            }
        }

        // 3) 新库
        let conn = Connection::open(path).map_err(|e| format!("打开数据库失败：{e}"))?;
        conn.execute_batch(&pragma_key)
            .map_err(|e| format!("设置密钥失败：{e}"))?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|_| "数据库密码不对，打不开这个文档库".to_string())?;
        let lib = Self::prepare(conn, path)?;
        if fresh {
            if let Err(e) = lib.seed_welcome() {
                eprintln!("写入初始使用文档失败：{e}");
            }
        }
        Ok(lib)
    }

    fn prepare(conn: Connection, db_path: &Path) -> Result<Self, String> {
        let _: String = conn
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .unwrap_or_default();
        let _ = conn.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;");
        conn.execute_batch(SCHEMA)
            .map_err(|e| format!("初始化数据库失败：{e}"))?;
        // 库在 <vault>/.desktopdocs/library.db：往上两级就是数据文件夹
        let vault = db_path
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| db_path.parent().unwrap_or(Path::new(".")).to_path_buf());
        // 老库没有 path 列：补上，默认空串（表示还躺在 data BLOB 里）
        let has_path: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('attachments') WHERE name = 'path'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_path == 0 {
            let _ = conn.execute(
                "ALTER TABLE attachments ADD COLUMN path TEXT NOT NULL DEFAULT ''",
                [],
            );
        }
        // 老库没有 tags / starred：补列，标签存 JSON 数组，星标存 0/1
        let has_tags: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name = 'tags'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_tags == 0 {
            let _ = conn.execute(
                "ALTER TABLE docs ADD COLUMN tags TEXT NOT NULL DEFAULT ''",
                [],
            );
        }
        let has_star: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name = 'starred'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_star == 0 {
            let _ = conn.execute(
                "ALTER TABLE docs ADD COLUMN starred INTEGER NOT NULL DEFAULT 0",
                [],
            );
        }
        // 打开次数：给「按使用频率排序」用，打开文档时自增
        let has_opens: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name = 'opens'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_opens == 0 {
            let _ = conn.execute(
                "ALTER TABLE docs ADD COLUMN opens INTEGER NOT NULL DEFAULT 0",
                [],
            );
        }
        // 接口可见：标记成「可被 API 调用」的文档，侧栏「接口」视图里集中展示
        let has_api: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name = 'api'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_api == 0 {
            let _ = conn.execute(
                "ALTER TABLE docs ADD COLUMN api INTEGER NOT NULL DEFAULT 0",
                [],
            );
        }
        // 是否允许拷贝：能查看是前提，拷走整份正文要这一条单独放行
        let has_api_copy: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name = 'api_copy'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_api_copy == 0 {
            // 老库默认给 1：标记接口本就是为了把内容交出去，想收紧的人在属性里点掉即可
            let _ = conn.execute(
                "ALTER TABLE docs ADD COLUMN api_copy INTEGER NOT NULL DEFAULT 1",
                [],
            );
        }

        // 是否允许下载原文件与附件：比「拷贝正文」更进一步，默认也给上，能单独收紧
        let has_api_download: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name = 'api_download'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_api_download == 0 {
            let _ = conn.execute(
                "ALTER TABLE docs ADD COLUMN api_download INTEGER NOT NULL DEFAULT 1",
                [],
            );
        }
        // 正文内容指纹：老库默认空，后台第一次建索引时逐篇补齐
        let has_hash: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name = 'hash'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_hash == 0 {
            let _ = conn.execute(
                "ALTER TABLE docs ADD COLUMN hash TEXT NOT NULL DEFAULT ''",
                [],
            );
        }
        // 索引已搬去独立文件：主库里的旧 FTS 表直接丢掉，避免两份索引一起膨胀
        let _ = conn.execute("DROP TABLE IF EXISTS docs_fts", []);
        // 老库 data 是 NOT NULL：图片搬走后就写不回 NULL 了，重建一张 data 可空的表
        let data_notnull: i64 = conn
            .query_row(
                "SELECT \"notnull\" FROM pragma_table_info('attachments') WHERE name = 'data'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if data_notnull != 0 {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE attachments_new(
                   id TEXT PRIMARY KEY,
                   name TEXT NOT NULL,
                   mime TEXT NOT NULL,
                   ext TEXT NOT NULL DEFAULT '',
                   size INTEGER NOT NULL,
                   sha TEXT NOT NULL DEFAULT '',
                   salt BLOB,
                   data BLOB,
                   created INTEGER NOT NULL DEFAULT 0,
                   path TEXT NOT NULL DEFAULT ''
                 );
                 INSERT INTO attachments_new(id,ext,name,mime,size,sha,salt,data,created,path)
                   SELECT id,'',name,mime,size,sha,NULL,data,created,path FROM attachments;
                 DROP TABLE attachments;
                 ALTER TABLE attachments_new RENAME TO attachments;
                 COMMIT;",
            )
            .map_err(|e| format!("升级附件表失败：{e}"))?;
        }
        // 正文搬出库：每篇带一个 id（NanoID）与 salt；附件同样带 salt + 扩展名
        let need_doc_cols: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('docs') WHERE name IN ('id','salt')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if need_doc_cols < 2 {
            let _ = conn.execute("ALTER TABLE docs ADD COLUMN id TEXT", []);
            let _ = conn.execute("ALTER TABLE docs ADD COLUMN salt BLOB", []);
        }
        let need_att_cols: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('attachments') WHERE name IN ('salt','ext')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if need_att_cols < 2 {
            let _ = conn.execute("ALTER TABLE attachments ADD COLUMN salt BLOB", []);
            let _ = conn.execute(
                "ALTER TABLE attachments ADD COLUMN ext TEXT NOT NULL DEFAULT ''",
                [],
            );
        }
        let search_key = ensure_search_key(&conn)?;
        let index_dir = db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("index");
        let index = open_search_index(&index_dir, &conn)?;
        let lib = Self {
            conn,
            index,
            search_key,
            vault,
        };
        lib.migrate_media()?;
        // 顺手清掉历史遗留的空文件夹（改名 / 删除 / 移动之后旧目录会留下来）
        lib.prune_all_empty_dirs();
        // 索引不在这里同步全量建：由后台线程对账，文档没变就跳过
        Ok(lib)
    }

    /* --------------------------- 正文/附件的密文文件 --------------------------- */

    /// documents/<文件夹>/<id>.dd 的绝对路径
    pub fn doc_file(&self, folder: &str, id: &str) -> PathBuf {
        let dir = docfile::safe_folder(folder);
        let mut p = self.vault.join("documents");
        if !dir.is_empty() {
            for part in dir.split('/') {
                p.push(part);
            }
        }
        p.join(docfile::doc_file_name(id))
    }

    /// 读整条记录（正文 file 需要 id / salt / folder）
    fn doc_meta(&self, path: &str) -> Option<(String, String, Vec<u8>, String, String)> {
        self.conn
            .query_row(
                "SELECT coalesce(folder, ''), coalesce(id, ''), coalesce(salt, x''), \
                 coalesce(content, ''), path FROM docs WHERE path = ?1",
                params![path],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// 某篇文档正文文件的绝对路径（不存在返回 None）
    pub fn doc_abs_path(&self, path: &str) -> Option<PathBuf> {
        let (folder, id, _, _, _) = self.doc_meta(path)?;
        if id.is_empty() {
            return None;
        }
        let p = self.doc_file(&folder, &id);
        if p.is_file() { Some(p) } else { None }
    }

    /// 给一篇文档补上 id / salt（老库或新插入的行），返回两者
    fn ensure_doc_keys(&self, path: &str, folder: &str) -> Result<(String, Vec<u8>), String> {
        match self.doc_meta(path) {
            Some((_, id, salt, _, _)) if !id.is_empty() && salt.len() >= 8 => Ok((id, salt)),
            other => {
                let id = match other.as_ref().map(|o| o.1.clone()) {
                    Some(v) if !v.is_empty() => v,
                    _ => docfile::new_id(),
                };
                let salt = match other.as_ref().map(|o| o.2.clone()) {
                    Some(v) if v.len() >= 8 => v,
                    _ => docfile::new_salt(),
                };
                self.conn
                    .execute(
                        "UPDATE docs SET id = ?2, salt = ?3, folder = ?4 WHERE path = ?1",
                        params![path, id, salt, folder],
                    )
                    .map_err(|e| format!("写入文档标识失败：{e}"))?;
                Ok((id, salt))
            }
        }
    }

    /// 写正文：加密落到 documents/<folder>/<id>.dd，库里只留大小与时间
    fn store_content(&self, path: &str, content: &str, updated: i64) -> Result<(), String> {
        let folder = self
            .doc_meta(path)
            .map(|m| m.0)
            .unwrap_or_else(|| split_path(path).0);
        let (id, salt) = self.ensure_doc_keys(path, &folder)?;
        let abs = self.doc_file(&folder, &id);
        let blob = docfile::seal(docfile::DOC_DOMAIN, &salt, &id, content.as_bytes())?;
        docfile::write_atomic(&abs, &blob)?;
        let hash = content_hash(content);
        self.conn
            .execute(
                "UPDATE docs SET content = '', size = ?2, updated = ?3, hash = ?4 WHERE path = ?1",
                params![path, content.chars().count() as i64, updated, hash],
            )
            .map_err(|e| format!("写入文档失败：{e}"))?;
        // 保存这一篇时顺手更新索引；整库对账由后台线程做，没变的文档不会重复解密
        let _ = self.index_doc_inner(path, Some(content));
        Ok(())
    }

    /// 老库迁移：正文写进 documents/ 并把 content 清空；附件明文文件就地重新加密
    fn migrate_media(&self) -> Result<(), String> {
        let docs: Vec<(String, String, String, Vec<u8>, String)> = {
            let mut st = match self.conn.prepare(
                "SELECT path, coalesce(content, ''), coalesce(id, ''), coalesce(salt, x''), \
                 coalesce(folder, '') FROM docs",
            ) {
                Ok(s) => s,
                Err(_) => return Ok(()),
            };
            st.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map(|it| it.flatten().collect())
            .unwrap_or_default()
        };
        let mut flattened = false;
        for (path, content, id, salt, folder) in docs {
            let (nid, nsalt) = if id.is_empty() || salt.len() < 8 {
                let nid = if id.is_empty() { docfile::new_id() } else { id };
                let nsalt = if salt.len() < 8 {
                    docfile::new_salt()
                } else {
                    salt
                };
                let _ = self.conn.execute(
                    "UPDATE docs SET id = ?2, salt = ?3 WHERE path = ?1",
                    params![path, nid, nsalt],
                );
                (nid, nsalt)
            } else {
                (id, salt)
            };
            if content.is_empty() {
                continue;
            }
            let abs = self.doc_file(&folder, &nid);
            let blob = docfile::seal(docfile::DOC_DOMAIN, &nsalt, &nid, content.as_bytes())?;
            docfile::write_atomic(&abs, &blob)?;
            let _ = self.conn.execute(
                "UPDATE docs SET content = '', size = ?2 WHERE path = ?1",
                params![path, content.chars().count() as i64],
            );
            flattened = true;
        }
        if flattened {
            // 正文搬走后库里留下大量空页，压实一次把库文件体积降下来
            let _ = self.conn.execute_batch("VACUUM;");
        }

        // 附件：补 ext / salt，并把还没加密的明文文件就地转成密文
        let atts: Vec<(String, String, String, Vec<u8>)> = {
            let mut st = match self.conn.prepare(
                "SELECT id, coalesce(name, ''), coalesce(path, ''), coalesce(salt, x'') FROM attachments",
            ) {
                Ok(s) => s,
                Err(_) => return Ok(()),
            };
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .map(|it| it.flatten().collect())
                .unwrap_or_default()
        };
        for (id, name, rel, salt) in atts {
            let has_salt = salt.len() >= 8;
            let salt = if has_salt { salt } else { docfile::new_salt() };
            let ext = docfile::ext_of(&name);
            if !has_salt {
                let _ = self.conn.execute(
                    "UPDATE attachments SET salt = ?2, ext = ?3 WHERE id = ?1",
                    params![id, salt, ext],
                );
            } else if ext.is_empty() {
                let _ = self.conn.execute(
                    "UPDATE attachments SET ext = ?2 WHERE id = ?1",
                    params![id, ext],
                );
            }
            if has_salt || rel.is_empty() {
                continue;
            }
            let abs = match join_rel(&self.vault, &rel) {
                Ok(p) => p,
                Err(_) => continue,
            };
            let Ok(raw) = fs::read(&abs) else { continue };
            let blob = docfile::seal(docfile::ATT_DOMAIN, &salt, &id, &raw)?;
            let _ = docfile::write_atomic(&abs, &blob);
        }
        Ok(())
    }

    /* ---- 全文检索索引（独立索引库） ---- */

    /// 索引里只写哈希词与文档指纹：索引文件单独被拷走也还原不出正文
    fn fts_write(
        &self,
        doc_id: &str,
        fingerprint: &str,
        title: &str,
        folder: &str,
        tags: &str,
        body: &str,
    ) -> Result<(), String> {
        // 指纹一致：这一篇没有任何变化，连词哈希都不用算，直接跳过
        let old_fingerprint: Option<String> = self
            .index
            .query_row(
                "SELECT fingerprint FROM indexed_docs WHERE doc_id = ?1",
                params![doc_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("读取索引指纹失败：{e}"))?;
        if old_fingerprint.as_deref() == Some(fingerprint) {
            return Ok(());
        }
        let title = index_text(title, &self.search_key);
        let folder = index_text(folder, &self.search_key);
        let tags = index_text(tags, &self.search_key);
        let body = index_text(body, &self.search_key);
        self.index
            .execute_batch("SAVEPOINT dd_search_index")
            .map_err(|e| format!("打开索引事务失败：{e}"))?;
        let result = (|| -> Result<(), String> {
            let old_rowid: Option<i64> = self
                .index
                .query_row(
                    "SELECT rowid FROM indexed_docs WHERE doc_id = ?1",
                    params![doc_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| format!("读取索引行失败：{e}"))?;
            let rowid = match old_rowid {
                Some(rowid) => {
                    self.index
                        .execute(
                            "UPDATE indexed_docs SET fingerprint = ?2 WHERE rowid = ?1",
                            params![rowid, fingerprint],
                        )
                        .map_err(|e| format!("更新索引指纹失败：{e}"))?;
                    self.index
                        .execute("DELETE FROM docs_fts WHERE rowid = ?1", params![rowid])
                        .map_err(|e| format!("清理旧索引失败：{e}"))?;
                    rowid
                }
                None => {
                    self.index
                        .execute(
                            "INSERT INTO indexed_docs(doc_id, fingerprint) VALUES(?1, ?2)",
                            params![doc_id, fingerprint],
                        )
                        .map_err(|e| format!("登记索引文档失败：{e}"))?;
                    self.index.last_insert_rowid()
                }
            };
            self.index
                .execute(
                    "INSERT INTO docs_fts(rowid, title, folder, tags, body) VALUES(?1, ?2, ?3, ?4, ?5)",
                    params![rowid, title, folder, tags, body],
                )
                .map_err(|e| format!("写入索引失败：{e}"))?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                let _ = self.index.execute_batch("RELEASE dd_search_index");
                Ok(())
            }
            Err(e) => {
                let _ = self
                    .index
                    .execute_batch("ROLLBACK TO dd_search_index; RELEASE dd_search_index");
                Err(e)
            }
        }
    }

    /// 为单篇文档重建索引（正文从 .dd 解密，不进入数据库）
    pub fn reindex_doc(&self, path: &str) -> Result<(), String> {
        self.index_doc_inner(path, None)
    }

    fn index_doc_inner(&self, path: &str, body: Option<&str>) -> Result<(), String> {
        // 关掉全文索引时不再解密正文、不再写索引；指纹由 store_content 照常更新，
        // 重新打开后后台对账会把这些文档当成 pending 补上。
        if !search_index_enabled() {
            return Ok(());
        }
        let row: Option<(String, String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT coalesce(id, ''), title, coalesce(folder, ''), coalesce(tags, ''), coalesce(hash, '')
                 FROM docs WHERE path = ?1",
                params![path],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|e| format!("读取文档索引信息失败：{e}"))?;
        let Some((mut id, title, folder, tags, stored_hash)) = row else {
            return Ok(());
        };
        if id.is_empty() {
            id = self.ensure_doc_keys(path, &folder)?.0;
        }
        let body_owned;
        let body: &str = match body {
            Some(v) => v,
            None => {
                // 解密失败也先把标题/标签建进索引，至少还能按名字搜到
                body_owned = self.doc_content(path).unwrap_or_default();
                &body_owned
            }
        };
        let hash = content_hash(body);
        if hash != stored_hash {
            let _ = self.conn.execute(
                "UPDATE docs SET hash = ?2 WHERE path = ?1",
                params![path, hash],
            );
        }
        let fingerprint = search_fingerprint(&id, &title, &folder, &tags, &hash);
        self.fts_write(&id, &fingerprint, &title, &folder, &tags, body)
    }

    fn remove_index_doc(&self, doc_id: &str) -> Result<(), String> {
        let rowid: Option<i64> = self
            .index
            .query_row(
                "SELECT rowid FROM indexed_docs WHERE doc_id = ?1",
                params![doc_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("读取索引行失败：{e}"))?;
        let Some(rowid) = rowid else {
            return Ok(());
        };
        self.index
            .execute_batch("SAVEPOINT dd_search_delete")
            .map_err(|e| format!("打开索引事务失败：{e}"))?;
        let result = (|| -> Result<(), String> {
            self.index
                .execute("DELETE FROM docs_fts WHERE rowid = ?1", params![rowid])
                .map_err(|e| format!("清理索引失败：{e}"))?;
            self.index
                .execute("DELETE FROM indexed_docs WHERE rowid = ?1", params![rowid])
                .map_err(|e| format!("删除索引登记失败：{e}"))?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                let _ = self.index.execute_batch("RELEASE dd_search_delete");
                Ok(())
            }
            Err(e) => {
                let _ = self
                    .index
                    .execute_batch("ROLLBACK TO dd_search_delete; RELEASE dd_search_delete");
                Err(e)
            }
        }
    }

    /// 清空索引（后台线程下一次对账会全量重建）；返回文档总数供前端提示
    pub fn clear_search_index(&self) -> Result<i64, String> {
        self.index
            .execute_batch("DELETE FROM docs_fts; DELETE FROM indexed_docs;")
            .map_err(|e| format!("清空索引失败：{e}"))?;
        Ok(self.doc_count())
    }

    /// 对账：只列出内容/标题/目录/标签变过的文档，已删文档的残留索引单独列出
    pub fn search_index_plan(&self) -> Result<SearchIndexPlan, String> {
        let docs: Vec<(String, String, String, String, String, String)> = {
            let mut st = self
                .conn
                .prepare(
                    "SELECT coalesce(id, ''), title, coalesce(folder, ''), coalesce(tags, ''),
                            coalesce(hash, ''), path
                     FROM docs ORDER BY path",
                )
                .map_err(|e| format!("读取文档清单失败：{e}"))?;
            st.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(|e| format!("读取文档清单失败：{e}"))?
            .flatten()
            .collect()
        };
        let indexed: Vec<(String, String)> = {
            let mut st = self
                .index
                .prepare("SELECT doc_id, fingerprint FROM indexed_docs")
                .map_err(|e| format!("读取索引登记失败：{e}"))?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| format!("读取索引登记失败：{e}"))?
                .flatten()
                .collect()
        };
        let mut known: std::collections::HashMap<String, String> = indexed.into_iter().collect();
        let mut plan = SearchIndexPlan::default();
        for (id, title, folder, tags, hash, path) in docs {
            let key = if id.is_empty() {
                // 极老数据可能没有 id：索引任务用路径标记，建索引时再补 id
                format!("@{path}")
            } else {
                id
            };
            if hash.is_empty() {
                plan.pending.push(key);
                continue;
            }
            let fingerprint = search_fingerprint(&key, &title, &folder, &tags, &hash);
            match known.remove(&key) {
                Some(old) if old == fingerprint => {}
                _ => plan.pending.push(key),
            }
        }
        plan.stale = known.into_keys().collect();
        Ok(plan)
    }

    /// 后台线程逐篇调用：按 doc id 找到当前路径，再重建这一篇
    pub fn index_doc_by_id(&self, doc_id: &str) -> Result<(), String> {
        if let Some(path) = doc_id.strip_prefix('@') {
            return self.reindex_doc(path);
        }
        let path: Option<String> = self
            .conn
            .query_row(
                "SELECT path FROM docs WHERE id = ?1 LIMIT 1",
                params![doc_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("读取索引文档失败：{e}"))?;
        match path {
            Some(path) => self.reindex_doc(&path),
            None => self.remove_index_doc(doc_id),
        }
    }

    /// 清理已删除文档残留的索引行
    pub fn drop_stale_index(&self, doc_id: &str) -> Result<(), String> {
        self.remove_index_doc(doc_id)
    }

    pub fn search_indexed_count(&self) -> i64 {
        self.index
            .query_row("SELECT count(*) FROM indexed_docs", [], |r| r.get(0))
            .unwrap_or(0)
    }

    fn doc_card_by_id(&self, doc_id: &str) -> Option<(String, String, String, String, String)> {
        self.conn
            .query_row(
                "SELECT path, title, name, coalesce(folder, ''), coalesce(tags, '')
                 FROM docs WHERE id = ?1 LIMIT 1",
                params![doc_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// 全文检索：独立索引先出 doc id 与排名，再回主库取当前元信息、解密候选正文做摘要
    pub fn search_docs(&self, query: &str, limit: usize) -> Result<SearchResponse, String> {
        let start = Instant::now();
        let indexed = self.search_indexed_count();
        let total = self.doc_count();
        let trimmed = query.trim();
        if !search_index_enabled() {
            return Ok(SearchResponse {
                hits: Vec::new(),
                indexed,
                total,
                indexing: false,
                enabled: false,
                took_ms: start.elapsed().as_millis() as i64,
            });
        }
        if trimmed.is_empty() || limit == 0 {
            return Ok(SearchResponse {
                hits: Vec::new(),
                indexed,
                total,
                indexing: false,
                enabled: true,
                took_ms: start.elapsed().as_millis() as i64,
            });
        }
        let Some((fts, needles)) = fts_query(trimmed, &self.search_key) else {
            return Ok(SearchResponse {
                hits: Vec::new(),
                indexed,
                total,
                indexing: false,
                enabled: true,
                took_ms: start.elapsed().as_millis() as i64,
            });
        };
        let want = limit.clamp(1, 100);
        // 多取一些候选，加权后可能重排；最多 120 篇，避免解密太多正文
        let fetch = (want * 4).clamp(want, 120);
        let rows: Vec<(String, f64)> = {
            let mut st = self
                .index
                .prepare(
                    "SELECT m.doc_id, bm25(docs_fts, 8.0, 4.0, 6.0, 1.0)
                     FROM docs_fts JOIN indexed_docs m ON m.rowid = docs_fts.rowid
                     WHERE docs_fts MATCH ?1
                     ORDER BY bm25(docs_fts, 8.0, 4.0, 6.0, 1.0)
                     LIMIT ?2",
                )
                .map_err(|e| format!("查询索引失败：{e}"))?;
            st.query_map(params![fts, fetch as i64], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| format!("读取索引结果失败：{e}"))?
                .flatten()
                .collect()
        };

        let q_lower = trimmed.to_lowercase();
        let mut hits: Vec<SearchHit> = rows
            .into_iter()
            .filter_map(|(doc_id, mut score)| {
                let (path, title, name, folder, tags) = self.doc_card_by_id(&doc_id)?;
                let title_l = title.to_lowercase();
                if title_l == q_lower {
                    score -= 5.0;
                } else if title_l.contains(&q_lower) {
                    score -= 3.0;
                }
                if tags.to_lowercase().contains(&q_lower) {
                    score -= 1.5;
                }
                let content = self.doc_content(&path).unwrap_or_default();
                let snippet = make_snippet(&content, &needles);
                Some(SearchHit {
                    path,
                    title,
                    name,
                    folder,
                    tags: parse_tags(&tags),
                    snippet,
                    score,
                })
            })
            .collect();
        hits.sort_by(|a, b| {
            a.score
                .partial_cmp(&b.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits.truncate(want);
        Ok(SearchResponse {
            hits,
            indexed,
            total,
            indexing: false,
            enabled: true,
            took_ms: start.elapsed().as_millis() as i64,
        })
    }

    /* ---- 文档 ---- */

    #[allow(dead_code)] // 仅测试与统计使用
    pub fn doc_count(&self) -> i64 {
        self.conn
            .query_row("SELECT count(*) FROM docs", [], |r| r.get(0))
            .unwrap_or(0)
    }

    pub fn docs(&self) -> Vec<DocRow> {
        let mut st = match self
            .conn
            .prepare("SELECT path, folder, name, updated, size, coalesce(tags, ''), coalesce(starred, 0), coalesce(opens, 0), coalesce(api, 0), coalesce(api_copy, 1), coalesce(api_download, 1) FROM docs")
        {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = st.query_map([], |r| {
            Ok(DocRow {
                path: r.get(0)?,
                folder: r.get(1)?,
                name: r.get(2)?,
                mtime: r.get(3)?,
                size: r.get(4)?,
                tags: r.get(5)?,
                starred: r.get(6)?,
                opens: r.get(7)?,
                api: r.get(8)?,
                api_copy: r.get(9)?,
                api_download: r.get(10)?,
            })
        });
        match rows {
            Ok(it) => it.flatten().collect(),
            Err(_) => vec![],
        }
    }

    pub fn doc_content(&self, path: &str) -> Option<String> {
        let (folder, id, salt, content, _) = self.doc_meta(path)?;
        if !id.is_empty() && salt.len() >= 8 {
            let abs = self.doc_file(&folder, &id);
            if let Ok(blob) = fs::read(&abs) {
                if let Ok(bytes) = docfile::open(docfile::DOC_DOMAIN, &salt, &id, &blob) {
                    return Some(String::from_utf8_lossy(&bytes).to_string());
                }
            }
        }
        // 老库还没搬走的正文，回落读列
        if content.is_empty() {
            None
        } else {
            Some(content)
        }
    }

    pub fn doc_exists(&self, path: &str) -> bool {
        self.conn
            .query_row("SELECT 1 FROM docs WHERE path = ?1", params![path], |_| {
                Ok(())
            })
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// 记一次「打开」：使用频率排序靠这个计数
    pub fn bump_open(&self, path: &str) {
        let _ = self.conn.execute(
            "UPDATE docs SET opens = coalesce(opens, 0) + 1 WHERE path = ?1",
            params![path],
        );
    }

    /// 保存标签（JSON 数组字符串）
    pub fn set_tags(&self, path: &str, tags: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE docs SET tags = ?2 WHERE path = ?1",
                params![path, tags],
            )
            .map_err(|e| format!("保存标签失败：{e}"))?;
        let _ = self.reindex_doc(path);
        Ok(())
    }

    /// 标记 / 取消星标
    pub fn set_star(&self, path: &str, on: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE docs SET starred = ?2 WHERE path = ?1",
                params![path, if on { 1 } else { 0 }],
            )
            .map(|_| ())
            .map_err(|e| format!("保存星标失败：{e}"))
    }

    /// 标记 / 取消「可被 API 调用」
    pub fn set_api(&self, path: &str, on: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE docs SET api = ?2 WHERE path = ?1",
                params![path, if on { 1 } else { 0 }],
            )
            .map(|_| ())
            .map_err(|e| format!("保存接口标记失败：{e}"))
    }

    /// 能不能拷走正文；关掉拷贝时下载一并关掉（下载出来的也是正文，不该留后门）
    pub fn set_api_copy(&self, path: &str, on: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE docs SET api_copy = ?2, api_download = CASE WHEN ?2 = 1 THEN api_download ELSE 0 END WHERE path = ?1",
                params![path, if on { 1 } else { 0 }],
            )
            .map(|_| ())
            .map_err(|e| format!("保存拷贝设置失败：{e}"))
    }

    /// 能不能下载原文件与附件；打开下载就等于允许拿正文，所以顺手把拷贝也打开
    pub fn set_api_download(&self, path: &str, on: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE docs SET api_download = ?2, api_copy = CASE WHEN ?2 = 1 THEN 1 ELSE api_copy END WHERE path = ?1",
                params![path, if on { 1 } else { 0 }],
            )
            .map(|_| ())
            .map_err(|e| format!("保存下载设置失败：{e}"))
    }

    /// 所有接口连接（按创建时间倒序，新的在前）
    pub fn api_clients(&self) -> Vec<ApiClientRow> {
        let mut st = match self.conn.prepare(
            "SELECT id, token, name, host, created, last_seen, coalesce(imports, 0)
             FROM api_clients ORDER BY created DESC",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = st.query_map([], |r| {
            Ok(ApiClientRow {
                id: r.get(0)?,
                token: r.get(1)?,
                name: r.get(2)?,
                host: r.get(3)?,
                created: r.get(4)?,
                last_seen: r.get(5)?,
                imports: r.get(6)?,
            })
        });
        match rows {
            Ok(it) => it.flatten().collect(),
            Err(_) => vec![],
        }
    }

    /// 新建一条连接并发一个令牌；名字留空就先用「未命名连接」，等对端握手时再换成主机名
    pub fn api_client_new(&self, name: &str) -> Result<ApiClientRow, String> {
        let id = docfile::new_id();
        // 令牌比 id 长一倍，尽量避免靠猜
        let token = format!("ddkey_{}{}", docfile::new_id(), docfile::new_id());
        let name = match name.trim() {
            "" => "未命名连接".to_string(),
            v => v.to_string(),
        };
        let now = now_secs();
        self.conn
            .execute(
                "INSERT INTO api_clients(id, token, name, host, created, last_seen, imports)
                 VALUES(?1, ?2, ?3, '', ?4, 0, 0)",
                params![id, token, name, now],
            )
            .map_err(|e| format!("新建接口连接失败：{e}"))?;
        Ok(ApiClientRow {
            id,
            token,
            name,
            host: String::new(),
            created: now,
            last_seen: 0,
            imports: 0,
        })
    }

    /// 改名（只改显示名，令牌不动）
    pub fn api_client_rename(&self, id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("名字不能为空".into());
        }
        self.conn
            .execute(
                "UPDATE api_clients SET name = ?2 WHERE id = ?1",
                params![id, name],
            )
            .map(|_| ())
            .map_err(|e| format!("改名失败：{e}"))
    }

    /// 删掉一条连接（等于吊销它的令牌）
    pub fn api_client_delete(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM api_clients WHERE id = ?1", params![id])
            .map(|_| ())
            .map_err(|e| format!("删除连接失败：{e}"))
    }

    /// 对端握手：令牌对上就记下主机名（display 名字只在还没改过时跟随主机名）
    #[allow(dead_code)] // HTTP 层接上后由握手调用
    pub fn api_client_touch(&self, token: &str, host: &str) -> Option<ApiClientRow> {
        let now = now_secs();
        let host = host.trim();
        let mut st = self
            .conn
            .prepare(
                "SELECT id, token, name, host, created, last_seen, coalesce(imports, 0)
             FROM api_clients WHERE token = ?1",
            )
            .ok()?;
        let row: ApiClientRow = st
            .query_row(params![token], |r| {
                Ok(ApiClientRow {
                    id: r.get(0)?,
                    token: r.get(1)?,
                    name: r.get(2)?,
                    host: r.get(3)?,
                    created: r.get(4)?,
                    last_seen: r.get(5)?,
                    imports: r.get(6)?,
                })
            })
            .ok()?;
        drop(st);
        // 名字还停在默认值时，跟着主机名走；用户改过就不再覆盖
        let rename = if row.host.is_empty() && !host.is_empty() && row.name == "未命名连接" {
            Some(host.to_string())
        } else {
            None
        };
        let _ = self.conn.execute(
            "UPDATE api_clients SET host = ?2, last_seen = ?3, name = coalesce(?4, name) WHERE id = ?1",
            params![row.id, host, now, rename],
        );
        self.api_clients().into_iter().find(|c| c.id == row.id)
    }

    /// 保存正文（保留 created）：元信息进库，正文加密落盘
    pub fn put_doc(&self, path: &str, content: &str) -> Result<(), String> {
        let (folder, name) = split_path(path);
        let title = stem(&name);
        let now = now_secs();
        let id = docfile::new_id();
        let salt = docfile::new_salt();
        self.conn
            .execute(
                "INSERT INTO docs(path, folder, name, title, content, id, salt, size, created, updated)
                 VALUES(?1, ?2, ?3, ?4, '', ?5, ?6, 0, ?7, ?7)
                 ON CONFLICT(path) DO UPDATE SET
                   size = excluded.size,
                   updated = excluded.updated",
                params![path, folder, name, title, id, salt, now],
            )
            .map_err(|e| format!("写入文档失败：{e}"))?;
        self.store_content(path, content, now)
    }

    /// 第一次建立文档库时放入说明文档。只在 open_with_pass 判定新库时调用。
    fn seed_welcome(&self) -> Result<(), String> {
        let folder = "使用文档";
        self.ensure_chain(folder);
        self.put_doc("使用文档/使用文档.md", WELCOME_DOC)
    }

    /* ---- 目录 ---- */

    pub fn folders(&self) -> Vec<String> {
        let mut st = match self.conn.prepare("SELECT path FROM folders") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        match st.query_map([], |r| r.get::<_, String>(0)) {
            Ok(it) => it.flatten().collect(),
            Err(_) => vec![],
        }
    }

    pub fn folder_exists(&self, path: &str) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM folders WHERE path = ?1",
                params![path],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    pub fn add_folder(&self, path: &str) {
        if path.is_empty() {
            return;
        }
        let _ = self.conn.execute(
            "INSERT OR IGNORE INTO folders(path, created) VALUES(?1, ?2)",
            params![path, now_secs()],
        );
    }

    /// 补齐 a/b/c 的每一层
    pub fn ensure_chain(&self, path: &str) {
        if path.is_empty() {
            return;
        }
        let mut acc = String::new();
        for part in path.split('/') {
            if part.is_empty() {
                continue;
            }
            if acc.is_empty() {
                acc = part.to_string();
            } else {
                acc = format!("{acc}/{part}");
            }
            self.add_folder(&acc);
        }
    }

    /// 目录整体改前缀（文件夹与文档一起搬；正文文件跟着文件夹走）
    fn rewrite_prefix(&self, old: &str, new: &str) -> Result<(), String> {
        if old.is_empty() || old == new {
            return Ok(());
        }
        let is_inside = |p: &str| p == old || p.starts_with(&format!("{old}/"));

        for f in self.folders().into_iter().filter(|f| is_inside(f)) {
            let np = format!("{new}{}", &f[old.len()..]);
            let _ = self.conn.execute(
                "UPDATE folders SET path = ?1 WHERE path = ?2",
                params![np, f],
            );
        }

        let targets: Vec<DocRow> = self
            .docs()
            .into_iter()
            .filter(|d| is_inside(&d.folder))
            .collect();
        for d in targets {
            let np = format!("{new}{}", &d.path[old.len()..]);
            let nf = format!("{new}{}", &d.folder[old.len()..]);
            let id = self
                .conn
                .query_row(
                    "SELECT coalesce(id, '') FROM docs WHERE path = ?1",
                    params![d.path],
                    |r| r.get::<_, String>(0),
                )
                .unwrap_or_default();
            let _ = self.conn.execute(
                "UPDATE docs SET path = ?1, folder = ?2 WHERE path = ?3",
                params![np, nf, d.path],
            );
            if !id.is_empty() {
                self.move_doc_file(&d.folder, &nf, &id);
            }
            let _ = self.reindex_doc(&np);
        }

        // 草稿也跟着改路径，否则改名后未落盘的编辑就对不上了
        let _ = self.conn.execute(
            "UPDATE drafts SET path = ?1 || substr(path, length(?2) + 1) WHERE path = ?2 OR path LIKE ?2 || '/%'",
            params![new, old],
        );
        Ok(())
    }

    /// 正文文件跟着文件夹搬（文件名是 id，不随标题变）
    /// 文件夹对应的磁盘目录：<vault>/documents/<safe 路径>
    fn folder_dir(&self, folder: &str) -> PathBuf {
        let mut p = self.vault.join("documents");
        let dir = docfile::safe_folder(folder);
        if !dir.is_empty() {
            for part in dir.split('/') {
                p.push(part);
            }
        }
        p
    }

    /// 从最深一层往上删空目录，到 documents 根就停（删不动说明非空，直接收手）
    fn prune_empty_dirs(&self, folder: &str) {
        let root = self.vault.join("documents");
        let mut p = self.folder_dir(folder);
        while p != root && p.starts_with(&root) {
            if fs::remove_dir(&p).is_err() {
                break;
            }
            if !p.pop() {
                break;
            }
        }
    }

    /// 删整棵子树里的空目录（删文件夹时用）
    fn prune_empty_tree(&self, folder: &str) {
        let root = self.vault.join("documents");
        let base = self.folder_dir(folder);
        if base != root && base.starts_with(&root) && base.is_dir() {
            rm_empty_tree(&base);
        }
        self.prune_empty_dirs(folder);
    }

    /// 启动时扫一遍：documents 下只留真正装着密文文件的目录
    pub fn prune_all_empty_dirs(&self) {
        let root = self.vault.join("documents");
        if let Ok(rd) = fs::read_dir(&root) {
            let kids: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            for k in kids {
                if k.is_dir() {
                    rm_empty_tree(&k);
                }
            }
        }
    }

    fn move_doc_file(&self, from_folder: &str, to_folder: &str, id: &str) {
        let from = self.doc_file(from_folder, id);
        let to = self.doc_file(to_folder, id);
        if from == to || to.is_file() || !from.is_file() {
            return;
        }
        if let Some(p) = to.parent() {
            let _ = fs::create_dir_all(p);
        }
        if fs::rename(&from, &to).is_ok() {
            // 旧目录空了就一起收掉，不然改名后磁盘上会剩一个空文件夹
            self.prune_empty_dirs(from_folder);
        }
    }

    pub fn rename_folder(&self, path: &str, new_name: &str) -> Result<String, String> {
        let (parent, _) = split_path(path);
        let np = join_path(&parent, new_name);
        if self.folder_exists(&np) || self.doc_exists(&np) {
            return Err("同名文件夹已存在".into());
        }
        self.rewrite_prefix(path, &np)?;
        Ok(np)
    }

    pub fn rename_doc(&self, path: &str, new_name: &str) -> Result<String, String> {
        let (folder, _) = split_path(path);
        let np = join_path(&folder, new_name);
        if np != path && (self.doc_exists(&np) || self.folder_exists(&np)) {
            return Err("同名文件已存在".into());
        }
        let title = stem(new_name);
        self.conn
            .execute(
                "UPDATE docs SET path = ?1, name = ?2, title = ?3, updated = ?4 WHERE path = ?5",
                params![np, new_name, title, now_secs(), path],
            )
            .map_err(|e| format!("重命名失败：{e}"))?;
        // rowid 不变，标题词变了，按新路径重写这一行索引
        let _ = self.reindex_doc(&np);
        Ok(np)
    }

    pub fn unique_doc_path(&self, dir: &str, name: &str) -> String {
        let candidate = join_path(dir, name);
        if !self.doc_exists(&candidate) && !self.folder_exists(&candidate) {
            return candidate;
        }
        let (st, ext) = match name.rsplit_once('.') {
            Some((a, b)) => (a.to_string(), format!(".{b}")),
            None => (name.to_string(), String::new()),
        };
        for i in 1..1000 {
            let c = join_path(dir, &format!("{st} ({i}){ext}"));
            if !self.doc_exists(&c) && !self.folder_exists(&c) {
                return c;
            }
        }
        candidate
    }

    pub fn unique_dir_path(&self, dir: &str, name: &str) -> String {
        let candidate = join_path(dir, name);
        if !self.folder_exists(&candidate) && !self.doc_exists(&candidate) {
            return candidate;
        }
        for i in 1..1000 {
            let c = join_path(dir, &format!("{name} ({i})"));
            if !self.folder_exists(&c) && !self.doc_exists(&c) {
                return c;
            }
        }
        candidate
    }

    pub fn move_doc(&self, path: &str, target_dir: &str) -> Result<String, String> {
        let (_, name) = split_path(path);
        let (cur_dir, _) = split_path(path);
        if cur_dir == target_dir {
            return Ok(path.to_string());
        }
        let np = self.unique_doc_path(target_dir, &name);
        let id = self
            .conn
            .query_row(
                "SELECT coalesce(id, '') FROM docs WHERE path = ?1",
                params![path],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default();
        self.conn
            .execute(
                "UPDATE docs SET path = ?1, folder = ?2, updated = ?3 WHERE path = ?4",
                params![np, target_dir, now_secs(), path],
            )
            .map_err(|e| format!("移动失败：{e}"))?;
        if !id.is_empty() {
            self.move_doc_file(&cur_dir, target_dir, &id);
        }
        self.ensure_chain(target_dir);
        let _ = self.reindex_doc(&np);
        Ok(np)
    }

    pub fn move_folder(&self, path: &str, target_dir: &str) -> Result<String, String> {
        if target_dir == path || target_dir.starts_with(&format!("{path}/")) {
            return Err("不能把文件夹移动到它自己内部".into());
        }
        let (parent, name) = split_path(path);
        if parent == target_dir {
            return Ok(path.to_string());
        }
        let np = join_path(target_dir, &name);
        if self.folder_exists(&np) {
            return Err("目标位置已有同名文件夹".into());
        }
        self.rewrite_prefix(path, &np)?;
        self.ensure_chain(target_dir);
        Ok(np)
    }

    pub fn delete_doc(&self, path: &str) {
        // 正文文件跟着一起删，否则会留下解不开的孤儿密文
        let mut folder = String::new();
        let mut doc_id = String::new();
        if let Some((f, id, _, _, _)) = self.doc_meta(path) {
            folder = f;
            doc_id = id.clone();
            if !id.is_empty() {
                let _ = fs::remove_file(self.doc_file(&folder, &id));
            }
        }
        let _ = self
            .conn
            .execute("DELETE FROM docs WHERE path = ?1", params![path]);
        if !doc_id.is_empty() {
            let _ = self.remove_index_doc(&doc_id);
        }
        let _ = self
            .conn
            .execute("DELETE FROM drafts WHERE path = ?1", params![path]);
        // 这个文件夹空了就顺手删掉，别在磁盘上留空目录
        if !folder.is_empty() {
            self.prune_empty_dirs(&folder);
        }
    }

    pub fn delete_folder(&self, path: &str) {
        let prefix = format!("{path}/");
        let ids: Vec<String> = self
            .docs()
            .into_iter()
            .filter(|d| d.path == path || d.path.starts_with(&prefix))
            .map(|d| d.path)
            .collect();
        for id in ids {
            self.delete_doc(&id);
        }
        for f in self
            .folders()
            .into_iter()
            .filter(|f| *f == path || f.starts_with(&prefix))
        {
            let _ = self
                .conn
                .execute("DELETE FROM folders WHERE path = ?1", params![f]);
        }
        self.prune_empty_tree(path);
    }

    /* ---- 附件 ---- */

    pub fn attachments(&self) -> Vec<AttachRow> {
        let mut st = match self.conn.prepare(
            "SELECT id, name, mime, size, created, coalesce(path, ''), coalesce(ext, ''), coalesce(salt, x'') FROM attachments ORDER BY created DESC",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = st.query_map([], |r| {
            Ok(AttachRow {
                id: r.get(0)?,
                name: r.get(1)?,
                mime: r.get(2)?,
                size: r.get(3)?,
                mtime: r.get(4)?,
                path: r.get(5)?,
                ext: r.get(6)?,
                salt: r.get(7)?,
            })
        });
        match rows {
            Ok(it) => it.flatten().collect(),
            Err(_) => vec![],
        }
    }

    pub fn attachment_by_name(&self, name: &str) -> Option<AttachRow> {
        self.conn
            .query_row(
                "SELECT id, name, mime, size, created, coalesce(path, ''), coalesce(ext, ''), coalesce(salt, x'') FROM attachments WHERE name = ?1 LIMIT 1",
                params![name],
                |r| {
                    Ok(AttachRow {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        mime: r.get(2)?,
                        size: r.get(3)?,
                        mtime: r.get(4)?,
                        path: r.get(5)?,
                        ext: r.get(6)?,
                        salt: r.get(7)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn attachment_by_id(&self, id: &str) -> Option<AttachRow> {
        self.conn
            .query_row(
                "SELECT id, name, mime, size, created, coalesce(path, ''), coalesce(ext, ''), coalesce(salt, x'') FROM attachments WHERE id = ?1",
                params![id],
                |r| {
                    Ok(AttachRow {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        mime: r.get(2)?,
                        size: r.get(3)?,
                        mtime: r.get(4)?,
                        path: r.get(5)?,
                        ext: r.get(6)?,
                        salt: r.get(7)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// 附件在磁盘上的绝对路径（新库看 path，老库还没搬的返回 None）
    pub fn attachment_file(&self, vault: &Path, id: &str) -> Option<PathBuf> {
        let row = self.attachment_by_id(id)?;
        if row.path.is_empty() {
            return None;
        }
        join_rel(vault, &row.path).ok().filter(|p| p.is_file())
    }

    /// 读附件字节：读盘并解密；老库（path 为空）回落到 BLOB
    pub fn attachment_bytes(&self, vault: &Path, id: &str) -> Option<Vec<u8>> {
        let row = self.attachment_by_id(id)?;
        if let Some(p) = self.attachment_file(vault, id) {
            if let Ok(blob) = fs::read(&p) {
                if row.salt.is_empty() {
                    // 还没迁移的老库明文文件
                    return Some(blob);
                }
                if let Ok(plain) = docfile::open(docfile::ATT_DOMAIN, &row.salt, id, &blob) {
                    return Some(plain);
                }
            }
        }
        self.conn
            .query_row(
                "SELECT data FROM attachments WHERE id = ?1",
                params![id],
                |r| r.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    fn unique_attach_id(&self) -> String {
        let mut n = 0;
        loop {
            let id = format!("a{:x}{:02x}", now_millis(), n);
            if self.attachment_by_id(&id).is_none() {
                return id;
            }
            n += 1;
        }
    }

    fn unique_attach_name(&self, name: &str) -> String {
        if self.attachment_by_name(name).is_none() {
            return name.to_string();
        }
        let (st, ext) = match name.rsplit_once('.') {
            Some((a, b)) => (a.to_string(), format!(".{b}")),
            None => (name.to_string(), String::new()),
        };
        for i in 1..1000 {
            let c = format!("{st} ({i}){ext}");
            if self.attachment_by_name(&c).is_none() {
                return c;
            }
        }
        name.to_string()
    }

    /// 附件落盘的相对路径：attachments/年/月/日/<id>.dd
    /// 和正文同一套密文文件、同一个扩展名；附件不再是图片专用目录
    fn attach_rel_path(id: &str) -> String {
        let (y, m, d) = ymd_today();
        format!("attachments/{y:04}/{m:02}/{d:02}/{id}.dd")
    }

    /// 新附件：加密写盘 + 只记元信息，库体积不跟着图片涨
    /// 只给测试用一条龙；正式路径走 reserve_attachment + 库外加密写盘 + commit_attachment
    #[cfg(test)]
    pub fn add_attachment(&self, vault: &Path, name: &str, mime: &str, data: &[u8]) -> AttachRow {
        let id = self.unique_attach_id();
        let name = self.unique_attach_name(name);
        let ext = docfile::ext_of(&name);
        let rel = Self::attach_rel_path(&id);
        let abs = match join_rel(vault, &rel) {
            Ok(p) => p,
            Err(_) => vault.join("attachments").join(&name),
        };
        if let Some(p) = abs.parent() {
            let _ = fs::create_dir_all(p);
        }
        let salt = docfile::new_salt();
        if let Ok(blob) = docfile::seal(docfile::ATT_DOMAIN, &salt, &id, data) {
            let _ = docfile::write_atomic(&abs, &blob);
        }
        let now = now_secs();
        let _ = self.conn.execute(
            "INSERT INTO attachments(id, name, mime, ext, size, sha, salt, data, created, path)
             VALUES(?1, ?2, ?3, ?4, ?5, '', ?6, NULL, ?7, ?8)",
            params![id, name, mime, ext, data.len() as i64, salt, now, rel],
        );
        AttachRow {
            id,
            name,
            mime: mime.to_string(),
            ext,
            salt,
            size: data.len() as i64,
            mtime: now,
            path: rel,
        }
    }

    /// 分两步落盘前的第一步：只拿 id / 唯一名 / 相对路径，不读不加密，
    /// 这样大文件的 AES 和写盘可以在库锁外面做，别把 list_attachments 堵十几秒。
    pub fn reserve_attachment(&self, name: &str) -> (String, String, String) {
        let id = self.unique_attach_id();
        let name = self.unique_attach_name(name);
        let rel = Self::attach_rel_path(&id);
        (id, name, rel)
    }

    /// 密文已经写好后，再回来登记元信息
    pub fn commit_attachment(
        &self,
        id: &str,
        name: &str,
        mime: &str,
        size: i64,
        salt: &[u8],
        rel: &str,
    ) -> AttachRow {
        let ext = docfile::ext_of(name);
        let now = now_secs();
        let _ = self.conn.execute(
            "INSERT INTO attachments(id, name, mime, ext, size, sha, salt, data, created, path)
             VALUES(?1, ?2, ?3, ?4, ?5, '', ?6, NULL, ?7, ?8)",
            params![id, name, mime, ext, size, salt, now, rel],
        );
        AttachRow {
            id: id.to_string(),
            name: name.to_string(),
            mime: mime.to_string(),
            ext,
            salt: salt.to_vec(),
            size,
            mtime: now,
            path: rel.to_string(),
        }
    }

    /// 老布局：attachments/images/年/月/日 → attachments/年/月/日。
    /// 图片目录名是早期只存图片时留下的；现在附件有 PDF / Word 等，统一去掉 images。
    /// 只搬旧文件仍在、新文件还不存在的行，失败就保留原路径，读取照样按 path 走。
    pub fn migrate_attachment_layout(&self, vault: &Path) -> usize {
        let rows: Vec<(String, String)> = {
            let mut st = match self.conn.prepare(
                "SELECT id, path FROM attachments
                 WHERE path LIKE 'attachments/images/%'",
            ) {
                Ok(s) => s,
                Err(_) => return 0,
            };
            st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map(|it| it.flatten().collect())
                .unwrap_or_default()
        };
        let images_root = vault.join("attachments").join("images");
        let mut moved = 0;
        for (id, rel) in rows {
            let Some(rest) = rel.strip_prefix("attachments/images/") else {
                continue;
            };
            if rest.is_empty() {
                continue;
            }
            let new_rel = format!("attachments/{rest}");
            let Ok(old) = join_rel(vault, &rel) else {
                continue;
            };
            let Ok(new) = join_rel(vault, &new_rel) else {
                continue;
            };
            if new.exists() || !old.is_file() {
                continue;
            }
            if let Some(p) = new.parent() {
                let _ = fs::create_dir_all(p);
            }
            if fs::rename(&old, &new).is_ok() {
                let _ = self.conn.execute(
                    "UPDATE attachments SET path = ?2 WHERE id = ?1",
                    params![id, new_rel],
                );
                moved += 1;
                if let Some(parent) = old.parent() {
                    prune_empty_dirs(parent.to_path_buf(), &images_root);
                }
            }
        }
        if moved > 0 {
            let _ = fs::remove_dir(&images_root);
        }
        moved
    }

    /// 老库迁移：把 data BLOB 搬到 attachments/…，写回 path，并清空 BLOB
    /// 老附件补 `.dd`：早期附件是按 `<id>` 裸名落盘的，统一改名成 `<id>.dd` 并把 path 写回。
    /// 只动「旧文件确实在、新文件还不存在」的行；改不动的保留原 path，读取照样按 path 走。
    pub fn normalize_attachment_paths(&self, vault: &Path) -> usize {
        let rows: Vec<(String, String)> = {
            let mut st = match self.conn.prepare(
                "SELECT id, path FROM attachments
                 WHERE coalesce(path, '') <> '' AND path NOT LIKE '%.dd'",
            ) {
                Ok(s) => s,
                Err(_) => return 0,
            };
            st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map(|it| it.flatten().collect())
                .unwrap_or_default()
        };
        let mut moved = 0;
        for (id, rel) in rows {
            let Ok(old) = join_rel(vault, &rel) else {
                continue;
            };
            let new_rel = format!("{rel}.dd");
            let Ok(new) = join_rel(vault, &new_rel) else {
                continue;
            };
            if new.exists() || !old.is_file() {
                continue;
            }
            if let Some(p) = new.parent() {
                let _ = fs::create_dir_all(p);
            }
            if fs::rename(&old, &new).is_ok() {
                let _ = self.conn.execute(
                    "UPDATE attachments SET path = ?2 WHERE id = ?1",
                    params![id, new_rel],
                );
                moved += 1;
            }
        }
        moved
    }

    /// 老库迁移：把 data BLOB 加密搬到 attachments/…，写回 path，并清空 BLOB
    pub fn migrate_attachments(&self, vault: &Path) -> usize {
        let rows: Vec<(String, Vec<u8>)> = {
            let mut st = match self.conn.prepare(
                "SELECT id, data FROM attachments
                 WHERE data IS NOT NULL AND length(data) > 0 AND coalesce(path, '') = ''",
            ) {
                Ok(s) => s,
                Err(_) => return 0,
            };
            st.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map(|it| it.flatten().collect())
            .unwrap_or_default()
        };
        let mut moved = 0;
        for (id, data) in rows {
            let rel = Self::attach_rel_path(&id);
            let abs = match join_rel(vault, &rel) {
                Ok(p) => p,
                Err(_) => continue,
            };
            if let Some(p) = abs.parent() {
                let _ = fs::create_dir_all(p);
            }
            let salt = self
                .attachment_by_id(&id)
                .map(|a| {
                    if a.salt.is_empty() {
                        docfile::new_salt()
                    } else {
                        a.salt
                    }
                })
                .unwrap_or_else(docfile::new_salt);
            let Ok(blob) = docfile::seal(docfile::ATT_DOMAIN, &salt, &id, &data) else {
                continue;
            };
            if abs.is_file() || docfile::write_atomic(&abs, &blob).is_ok() {
                let _ = self.conn.execute(
                    "UPDATE attachments SET path = ?2, data = NULL, salt = ?3 WHERE id = ?1",
                    params![id, rel, salt],
                );
                moved += 1;
            }
        }
        if moved > 0 {
            // BLOB 挪走后把库里腾出来的页真正还给磁盘
            let _ = self.conn.execute_batch("VACUUM;");
        }
        moved
    }

    pub fn delete_attachment(&self, vault: &Path, id: &str) {
        if let Some(p) = self.attachment_file(vault, id) {
            let _ = fs::remove_file(p);
        }
        let _ = self
            .conn
            .execute("DELETE FROM attachments WHERE id = ?1", params![id]);
    }

    /* ---- 引用统计 ---- */

    /// 全库正文（算引用只用内容，不必取别的列）
    pub fn doc_contents(&self) -> Vec<String> {
        let mut st = match self.conn.prepare("SELECT path FROM docs") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let paths: Vec<String> = match st.query_map([], |r| r.get::<_, String>(0)) {
            Ok(it) => it.flatten().collect(),
            Err(_) => return vec![],
        };
        paths.iter().filter_map(|p| self.doc_content(p)).collect()
    }

    /// 正文是否引用了这个附件：新写法 docimg://@id、WebView 地址、老写法 attachments/<文件名> 都算
    pub fn refers_to(content: &str, a: &AttachRow) -> bool {
        Self::refers_to_id(content, &a.id, &a.name)
    }

    /// 同上，但只用 id + 文件名判断（写引用清单时不必造一整行附件记录）
    pub fn refers_to_id(content: &str, id: &str, name: &str) -> bool {
        if !id.is_empty()
            && (content.contains(&format!("docimg://@{}", id))
                || content.contains(&format!("docimg://{}", id))
                || content.contains(&format!("docimg.localhost/att/{}", id)))
        {
            return true;
        }
        !name.is_empty() && content.contains(&format!("attachments/{}", name))
    }

    /// 哪些文档引用了这个附件：返回 (path, title)，按路径排序
    pub fn ref_docs(&self, id: &str, name: &str) -> Vec<(String, String)> {
        let mut st = match self
            .conn
            .prepare("SELECT path, title FROM docs ORDER BY path")
        {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows: Vec<(String, String)> =
            match st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                Ok(it) => it.flatten().collect(),
                Err(_) => return vec![],
            };
        rows.into_iter()
            .filter(|(p, _)| {
                self.doc_content(p)
                    .map(|c| Self::refers_to_id(&c, id, name))
                    .unwrap_or(false)
            })
            .collect()
    }

    /// 反向引用表：每篇引用过附件的文档 → 它用到的附件 id。
    /// 一次读取全库正文，供附件库的「按文章」视图使用。
    pub fn attachment_groups(&self) -> Vec<(String, String, u64, Vec<String>)> {
        let atts = self.attachments();
        let mut st = match self
            .conn
            .prepare("SELECT path, title, coalesce(updated, 0) FROM docs ORDER BY path")
        {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows: Vec<(String, String, u64)> = match st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?)))
        {
            Ok(it) => it.flatten().collect(),
            Err(_) => return vec![],
        };

        rows.into_iter()
            .filter_map(|(path, title, updated)| {
                let content = self.doc_content(&path)?;
                let ids: Vec<String> = atts
                    .iter()
                    .filter(|a| Self::refers_to(&content, a))
                    .map(|a| a.id.clone())
                    .collect();
                if ids.is_empty() {
                    None
                } else {
                    Some((path, title, updated, ids))
                }
            })
            .collect()
    }

    /// 每个附件被多少篇文档引用（按文档篇数计，同一篇里用两次只算一篇）
    pub fn ref_counts(&self) -> Vec<(String, i64)> {
        let docs = self.doc_contents();
        self.attachments()
            .into_iter()
            .map(|a| {
                let n = docs.iter().filter(|c| Self::refers_to(c, &a)).count() as i64;
                (a.id, n)
            })
            .collect()
    }

    /// 某目录下的所有文档路径（含子目录）；`dir` 为空表示全库
    pub fn doc_paths_under(&self, dir: &str) -> Vec<String> {
        let dir = dir.trim_matches('/');
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let mut st = match self.conn.prepare("SELECT path FROM docs") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        match st.query_map([], |r| r.get::<_, String>(0)) {
            Ok(it) => it
                .flatten()
                .filter(|p| dir.is_empty() || *p == dir || p.starts_with(&prefix))
                .collect(),
            Err(_) => vec![],
        }
    }

    /// 删文档之后收拾现场：这些附件如果全库再没人引用，连文件一起删掉
    pub fn purge_unused(&self, vault: &Path, ids: &[String]) -> Vec<String> {
        let docs = self.doc_contents();
        let mut gone = vec![];
        for id in ids {
            let a = match self.attachment_by_id(id) {
                Some(a) => a,
                None => continue,
            };
            if docs.iter().any(|c| Self::refers_to(c, &a)) {
                continue;
            }
            self.delete_attachment(vault, id);
            gone.push(a.name);
        }
        gone
    }

    /// 附件库里「清理未引用」：全库扫一遍，把零引用的全删掉
    pub fn purge_orphans(&self, vault: &Path) -> Vec<String> {
        let ids: Vec<String> = self
            .ref_counts()
            .into_iter()
            .filter(|(_, n)| *n == 0)
            .map(|(id, _)| id)
            .collect();
        self.purge_unused(vault, &ids)
    }

    /* ---- 草稿（缓存） ---- */

    pub fn draft_put(&self, path: &str, content: &str) {
        let _ = self.conn.execute(
            "INSERT INTO drafts(path, content, updated) VALUES(?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET content = excluded.content, updated = excluded.updated",
            params![path, content, now_secs()],
        );
    }

    pub fn draft_get(&self, path: &str) -> Option<DraftRow> {
        self.conn
            .query_row(
                "SELECT content, updated FROM drafts WHERE path = ?1",
                params![path],
                |r| {
                    Ok(DraftRow {
                        content: r.get(0)?,
                        updated: r.get(1)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn draft_clear(&self, path: &str) {
        let _ = self
            .conn
            .execute("DELETE FROM drafts WHERE path = ?1", params![path]);
    }

    pub fn draft_count(&self) -> i64 {
        self.conn
            .query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /* ---- 统计 ---- */

    pub fn stats(&self) -> (i64, i64, i64) {
        let docs: i64 = self
            .conn
            .query_row("SELECT count(*) FROM docs", [], |r| r.get(0))
            .unwrap_or(0);
        let size: i64 = self
            .conn
            .query_row("SELECT coalesce(sum(size), 0) FROM docs", [], |r| r.get(0))
            .unwrap_or(0)
            + self
                .conn
                .query_row("SELECT coalesce(sum(size), 0) FROM attachments", [], |r| {
                    r.get(0)
                })
                .unwrap_or(0);
        let attach: i64 = self
            .conn
            .query_row("SELECT count(*) FROM attachments", [], |r| r.get(0))
            .unwrap_or(0);
        (docs, size, attach)
    }

    /* ---- 与磁盘互转 ---- */
    /* ---- 导出为可读 Markdown ---- */

    /// 把指定文件夹导出成一套独立 Markdown：<dest>/<文件夹名>/<原相对路径>.md
    /// 附件只导出这个文件夹正文真正引用的部分，放在 <dest>/<文件夹名>/attachments/
    pub fn export_folder(&self, folder: &str, dest: &Path) -> Result<(u32, u32), String> {
        let prefix = folder.trim().trim_matches('/');
        if prefix.is_empty() {
            return Err("请选择要导出的文件夹".into());
        }
        if prefix.split(['/', '\\']).any(|p| p == "..") || prefix.contains(':') {
            return Err("非法文件夹路径".into());
        }
        let name = prefix.rsplit('/').next().unwrap_or("导出");
        let all_folders = self.folders();
        let known = all_folders.iter().any(|f| f == prefix);
        let docs: Vec<(DocRow, String)> = self
            .docs()
            .into_iter()
            .filter(|d| d.path.starts_with(&format!("{prefix}/")))
            .map(|d| {
                let content = self.doc_content(&d.path).unwrap_or_default();
                (d, content)
            })
            .collect();
        if docs.is_empty() && !known {
            return Err(format!("文件夹「{name}」不存在"));
        }

        let root = dest.join(name);
        fs::create_dir_all(&root).map_err(|e| format!("创建导出目录失败：{e}"))?;
        // 目录结构照搬，空文件夹也保留
        for f in &all_folders {
            if f == prefix {
                continue;
            }
            if let Some(rel) = f.strip_prefix(&format!("{prefix}/")) {
                fs::create_dir_all(join_rel(&root, rel)?)
                    .map_err(|e| format!("创建子目录失败：{e}"))?;
            }
        }

        let att_root = root.join("attachments");
        let atts = self.attachments();
        let mut files = 0u32;
        let mut used: Vec<(&AttachRow, PathBuf)> = vec![];
        for a in &atts {
            let canon = format!("docimg://@{}", a.id);
            let bare = format!("docimg://{}", a.id);
            if !docs
                .iter()
                .any(|(_, c)| c.contains(&canon) || c.contains(&bare))
            {
                continue;
            }
            let Some(bytes) = self.attachment_bytes(&self.vault, &a.id) else {
                continue;
            };
            let file_name = format!(
                "{}{}",
                a.id,
                if a.ext.is_empty() {
                    String::new()
                } else {
                    a.ext.clone()
                }
            );
            let to = att_root.join(&file_name);
            if let Some(p) = to.parent() {
                let _ = fs::create_dir_all(p);
            }
            if fs::write(&to, bytes).is_ok() {
                files += 1;
                used.push((a, to));
            }
        }

        let mut count = 0u32;
        for (d, mut out) in docs {
            let rel = d
                .path
                .strip_prefix(prefix)
                .unwrap_or(&d.path)
                .trim_start_matches('/');
            let abs = join_rel(&root, rel)?;
            let md_dir = abs.parent().unwrap_or(&root).to_path_buf();
            for (a, to) in &used {
                let canon = format!("docimg://@{}", a.id);
                let bare = format!("docimg://{}", a.id);
                if !out.contains(&canon) && !out.contains(&bare) {
                    continue;
                }
                let link = rel_link(&md_dir, to);
                out = out.replace(&canon, &link);
                out = out.replace(&bare, &link);
            }
            if let Some(p) = abs.parent() {
                let _ = fs::create_dir_all(p);
            }
            fs::write(&abs, out).map_err(|e| format!("写入 {} 失败：{e}", d.path))?;
            count += 1;
        }
        Ok((count, files))
    }

    /// 把整库导出成普通 Markdown：<dest>/<原路径>.md，附件解密成 <dest>/attachments/<id><扩展名>
    /// documents/ 现在是密文正文存储，想拿出去看/给别的编辑器用就走这里
    pub fn export_bundle(&self, dest: &Path) -> Result<(u32, u32), String> {
        fs::create_dir_all(dest).map_err(|e| format!("创建导出目录失败：{e}"))?;
        let atts = self.attachments();
        let att_root = dest.join("attachments");
        let mut files = 0u32;
        for a in &atts {
            let Some(bytes) = self.attachment_bytes(&self.vault, &a.id) else {
                continue;
            };
            let name = format!(
                "{}{}",
                a.id,
                if a.ext.is_empty() {
                    String::new()
                } else {
                    a.ext.clone()
                }
            );
            let to = att_root.join(&name);
            if let Some(p) = to.parent() {
                let _ = fs::create_dir_all(p);
            }
            if fs::write(&to, bytes).is_ok() {
                files += 1;
            }
        }

        let mut docs = 0u32;
        for d in self.docs() {
            let content = self.doc_content(&d.path).unwrap_or_default();
            let abs = join_rel(dest, &d.path)?;
            let md_dir = abs.parent().unwrap_or(dest).to_path_buf();
            let mut out = content;
            for a in &atts {
                let canon = format!("docimg://@{}", a.id);
                let bare = format!("docimg://{}", a.id);
                if !out.contains(&canon) && !out.contains(&bare) {
                    continue;
                }
                let name = format!(
                    "{}{}",
                    a.id,
                    if a.ext.is_empty() {
                        String::new()
                    } else {
                        a.ext.clone()
                    }
                );
                let link = if a.path.is_empty() {
                    format!("attachments/{name}")
                } else {
                    rel_link(&md_dir, &att_root.join(&name))
                };
                out = out.replace(&canon, &link);
                out = out.replace(&bare, &link);
            }
            if let Some(p) = abs.parent() {
                let _ = fs::create_dir_all(p);
            }
            fs::write(&abs, out).map_err(|e| format!("写入 {} 失败：{e}", d.path))?;
            docs += 1;
        }
        Ok((docs, files))
    }
}

/// 只在加密版编译/运行时验证：明文库就地加密、错密钥打不开、对密钥可重开
#[cfg(all(test, feature = "sqlcipher"))]
mod crypto_tests {
    use super::*;

    const KEY: &str = "8f1c2a9b4ed3075a6c1f0b9d2e846a35c7d91b04f6a2e85c3d7019b4a6e2c80f";
    const WRONG: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn plaintext_db_is_rekeyed_and_needs_the_key() {
        let dir = std::env::temp_dir().join(format!("dd-crypto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("vault").join(".desktopdocs").join("library.db");

        // 1) 先造一个明文库
        {
            let lib = Library::open(&p).unwrap();
            lib.put_doc("a.md", "# 明文").unwrap();
            assert_eq!(lib.doc_count(), 1);
        }

        // 2) 带密钥打开：应当就地 rekey 成密文，且内容还在
        {
            let lib = Library::open_with_pass(&p, KEY).unwrap();
            assert_eq!(lib.doc_count(), 1);
            assert_eq!(lib.doc_content("a.md").as_deref(), Some("# 明文"));
        }

        // 3) 文件头已经不是明文 SQLite
        let head = std::fs::read(&p).unwrap();
        assert_ne!(&head[..16], b"SQLite format 3\0", "库没有被加密");

        // 4) 错误密钥必须打不开
        assert!(
            Library::open_with_pass(&p, WRONG).is_err(),
            "错密钥竟然打开了密文库"
        );

        // 5) 正确密钥可以再次打开
        let lib = Library::open_with_pass(&p, KEY).unwrap();
        assert_eq!(lib.doc_count(), 1);
        assert_eq!(
            lib.search_docs("明文", 10).unwrap().hits.len(),
            1,
            "主库转成密文后，独立索引仍应能用库内密钥打开"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn index_survives_main_db_rekey_and_decrypt() {
        let dir = std::env::temp_dir().join(format!("dd-idx-rekey-{}", now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("vault").join(".desktopdocs").join("library.db");
        let index_path = dir
            .join("vault")
            .join(".desktopdocs")
            .join("index")
            .join("search.db");

        {
            let lib = Library::open(&p).unwrap();
            lib.put_doc("a.md", "# 混沌\n\n索引要跟着主库换密码")
                .unwrap();
            assert_eq!(lib.search_docs("混沌", 10).unwrap().hits.len(), 1);
            assert!(!is_plain_db(&index_path), "加密构建下索引库本身也要是密文");
        }

        // 主库加密
        {
            let lib = Library::open_with_pass(&p, KEY).unwrap();
            assert_eq!(lib.search_docs("混沌", 10).unwrap().hits.len(), 1);
        }
        convert_file(&p, Some(KEY), Some(WRONG)).unwrap();
        {
            let lib = Library::open_with_pass(&p, WRONG).unwrap();
            assert_eq!(
                lib.search_docs("混沌", 10).unwrap().hits.len(),
                1,
                "主库换密码后索引不该失效"
            );
        }

        // 主库转回明文：索引仍保持密文，靠主库 meta 里的独立密钥打开
        convert_file(&p, Some(WRONG), None).unwrap();
        {
            let lib = Library::open(&p).unwrap();
            assert_eq!(lib.search_docs("混沌", 10).unwrap().hits.len(), 1);
            assert!(
                !is_plain_db(&index_path),
                "清了主库密码也不该把索引转回明文"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 附件引用统计与「删文档顺手回收没人用的图」
/* ------------------------------- 门锁（库内） ------------------------------- */

/// 访问密码与密保：只存派生值，不存明文；整行存在库内，库一加密就跟着加密
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Security {
    #[serde(default)]
    pub created: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_salt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_iter: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rec_question: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rec_salt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rec_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rec_iter: Option<i64>,
}

impl Library {
    pub fn security_get(&self) -> Option<Security> {
        self.conn
            .query_row(
                "SELECT created, access_salt, access_hash, access_iter, \
                 rec_question, rec_salt, rec_hash, rec_iter FROM security WHERE id = 1",
                [],
                |r| {
                    Ok(Security {
                        created: r.get(0)?,
                        access_salt: r.get(1)?,
                        access_hash: r.get(2)?,
                        access_iter: r.get(3)?,
                        rec_question: r.get(4)?,
                        rec_salt: r.get(5)?,
                        rec_hash: r.get(6)?,
                        rec_iter: r.get(7)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn security_set(&self, s: &Security) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO security (id, created, access_salt, access_hash, access_iter, \
                 rec_question, rec_salt, rec_hash, rec_iter) VALUES (1,?,?,?,?,?,?,?,?) \
                 ON CONFLICT(id) DO UPDATE SET created=excluded.created, \
                 access_salt=excluded.access_salt, access_hash=excluded.access_hash, \
                 access_iter=excluded.access_iter, rec_question=excluded.rec_question, \
                 rec_salt=excluded.rec_salt, rec_hash=excluded.rec_hash, rec_iter=excluded.rec_iter",
                params![
                    s.created,
                    s.access_salt,
                    s.access_hash,
                    s.access_iter,
                    s.rec_question,
                    s.rec_salt,
                    s.rec_hash,
                    s.rec_iter,
                ],
            )
            .map_err(|e| format!("保存门锁失败：{e}"))?;
        Ok(())
    }
}

/* --------------------------- 加密 / 解密 / 换密码 --------------------------- */

/// 库文件头是不是明文 SQLite（16 字节魔数）
pub fn is_plain_db(path: &Path) -> bool {
    use std::io::Read;
    let mut f = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut head = [0u8; 16];
    if f.read_exact(&mut head).is_err() {
        return false;
    }
    &head == b"SQLite format 3\0"
}

/// 加密库文件头里的 16 字节 salt（base64）；明文库 / 空文件返回 None
pub fn db_salt_of(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut head = [0u8; 16];
    f.read_exact(&mut head).ok()?;
    if &head == b"SQLite format 3\0" {
        return None;
    }
    const B: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(24);
    for c in head.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B[(n >> 18) as usize & 63] as char);
        out.push(B[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            B[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            B[n as usize & 63] as char
        } else {
            '='
        });
    }
    Some(out)
}

fn sql_quote(s: &str) -> String {
    s.replace('\'', "''")
}

/// 用一个口令试着打开库并读一下结构：能读通才是真口令
pub fn verify_file(path: &Path, pass: &str) -> bool {
    if !path.is_file() {
        return false;
    }
    let conn = match Connection::open(path) {
        Ok(c) => c,
        Err(_) => return false,
    };
    let _ = conn.execute_batch(&format!("PRAGMA key = '{}';", sql_quote(pass)));
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .is_ok()
}

/// 把一个库文件从「明文 / 某口令」转成「明文 / 另一口令」：
/// `from = None` 表示现在没有密码，`to = None` 表示转成明文。
/// 走 sqlcipher_export 到临时文件再整文件替换，避免 PRAGMA rekey 在 WAL 下的坑。
#[cfg(feature = "sqlcipher")]
pub fn convert_file(path: &Path, from: Option<&str>, to: Option<&str>) -> Result<(), String> {
    let conn = Connection::open(path).map_err(|e| format!("打开数据库失败：{e}"))?;
    if let Some(p) = from {
        if p.is_empty() {
            return Err("旧密码不能为空".into());
        }
        conn.execute_batch(&Zeroizing::new(format!(
            "PRAGMA key = '{}';",
            Zeroizing::new(sql_quote(p)).as_str()
        )))
        .map_err(|e| format!("设置旧密钥失败：{e}"))?;
    }
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|_| "原密码不对，打不开这个文档库".to_string())?;
    // WAL 里还有没落盘的内容，先 checkpoint 成单文件
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    let _: String = conn
        .query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))
        .unwrap_or_default();

    let tmp = path.with_extension("rekey-tmp");
    let _ = fs::remove_file(&tmp);
    let tmp_s = tmp.to_string_lossy().replace('\'', "''");
    let key_clause = Zeroizing::new(match to {
        Some(p) if !p.is_empty() => format!("KEY '{}'", Zeroizing::new(sql_quote(p)).as_str()),
        _ => "KEY ''".to_string(),
    });
    let sql = Zeroizing::new(format!(
        "ATTACH DATABASE '{tmp_s}' AS target {key_clause};\n\
         SELECT sqlcipher_export('target');\n\
         DETACH DATABASE target;",
        key_clause = key_clause.as_str()
    ));
    conn.execute_batch(&sql)
        .map_err(|e| format!("转换数据库失败：{e}"))?;
    drop(conn);
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{suffix}", path.to_string_lossy()));
    }
    fs::rename(&tmp, path).map_err(|e| format!("替换库文件失败：{e}"))?;

    // 转完立刻验一遍，别把打不开的文件留在原地
    let ok = match to {
        Some(p) => verify_file(path, p),
        None => is_plain_db(path),
    };
    if !ok {
        return Err("转换后校验失败，库文件没有被正确写入".into());
    }
    Ok(())
}

#[cfg(test)]
mod search_tests {
    use super::*;

    fn temp_lib(tag: &str) -> (PathBuf, Library) {
        let dir = std::env::temp_dir().join(format!("dd-search-{tag}-{}", now_millis()));
        let vault = dir.join("vault");
        std::fs::create_dir_all(vault.join(".desktopdocs")).unwrap();
        let lib = Library::open(&vault.join(".desktopdocs").join("library.db")).unwrap();
        (dir, lib)
    }

    #[cfg(feature = "sqlcipher")]
    #[test]
    fn fresh_encrypted_vault_gets_welcome_doc_once() {
        let dir = std::env::temp_dir().join(format!("dd-welcome-{}", now_millis()));
        let vault = dir.join("vault");
        fs::create_dir_all(vault.join(".desktopdocs")).unwrap();
        let db = vault.join(".desktopdocs").join("library.db");
        let lib = Library::open_with_pass(&db, "pw").unwrap();
        let docs = lib.docs();
        assert_eq!(docs.len(), 1, "新库只应有一篇初始说明");
        assert_eq!(docs[0].path, "使用文档/使用文档.md");
        let content = lib.doc_content("使用文档/使用文档.md").unwrap();
        assert!(content.contains("数据放在哪里"));
        assert!(content.contains("Ctrl+Shift+O"));
        for section in ["## 图片", "## 附件", "## 表格", "## 公式", "## 统计图", "## Mermaid 图表"] {
            assert!(content.contains(section), "帮助文档缺少章节：{section}");
        }
        drop(lib);

        // 再次打开不是首次，不能重复生成
        let lib = Library::open_with_pass(&db, "pw").unwrap();
        assert_eq!(lib.docs().len(), 1, "重复打开不应重复写入说明");
        drop(lib);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chinese_phrase_search_and_incremental_index() {
        let (dir, lib) = temp_lib("zh");
        lib.put_doc(
            "笔记/全文检索.md",
            "# 全文检索\n\n倒排索引把正文切成词与位置，搜索时不必每次都扫全文。",
        )
        .unwrap();
        lib.put_doc("笔记/Rust 所有权.md", "# Rust\n\n所有权与借用检查器。")
            .unwrap();
        lib.set_tags("笔记/全文检索.md", "[\"重要资料\",\"灵感标签\"]")
            .unwrap();
        assert_eq!(lib.search_indexed_count(), 2);

        // 中文连续串必须按原样子串命中，不能被拆成互不相邻的单字
        let hits = lib.search_docs("倒排索引", 10).unwrap().hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, "笔记/全文检索.md");
        assert!(hits[0].snippet.contains("倒排索引"));

        // 标题与标签也进入索引
        let hits = lib.search_docs("搜索", 10).unwrap().hits;
        assert!(hits.iter().any(|h| h.path == "笔记/全文检索.md"));
        let hits = lib.search_docs("Rust", 10).unwrap().hits;
        assert!(hits.iter().any(|h| h.path == "笔记/Rust 所有权.md"));
        let hits = lib.search_docs("灵感标签", 10).unwrap().hits;
        assert_eq!(hits.len(), 1, "标签也要进索引");
        assert_eq!(hits[0].path, "笔记/全文检索.md");

        // 再保存一次：旧词应从索引里消失，新词能立刻搜到
        lib.put_doc(
            "笔记/全文检索.md",
            "# 全文检索\n\n现在改讲中文分词与 n-gram。",
        )
        .unwrap();
        assert!(lib.search_docs("倒排索引", 10).unwrap().hits.is_empty());
        assert_eq!(lib.search_docs("中文分词", 10).unwrap().hits.len(), 1);

        // 改名：索引跟着新标题走
        let np = lib.rename_doc("笔记/全文检索.md", "检索设计.md").unwrap();
        assert_eq!(np, "笔记/检索设计.md");
        assert_eq!(lib.search_docs("检索设计", 10).unwrap().hits[0].path, np);

        // 删除：索引行也一起清掉
        lib.delete_doc(&np);
        assert_eq!(lib.search_indexed_count(), 1);
        assert!(lib.search_docs("检索设计", 10).unwrap().hits.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn index_file_is_separate_and_unchanged_docs_skip() {
        let (dir, lib) = temp_lib("plan");
        lib.put_doc("A.md", "# A\n\n混沌的第一篇。").unwrap();
        lib.put_doc("B.md", "# B\n\n无关内容。").unwrap();
        let index_file = dir
            .join("vault")
            .join(".desktopdocs")
            .join("index")
            .join("search.db");
        assert!(index_file.is_file(), "索引要落在数据文件夹的专用索引文件里");
        let mut raw = std::fs::read(&index_file).unwrap();
        if let Ok(wal) = std::fs::read(index_file.with_extension("db-wal")) {
            raw.extend_from_slice(&wal);
        }
        assert!(
            !raw.windows("混沌".len()).any(|w| w == "混沌".as_bytes()),
            "索引文件里不应出现正文原词"
        );
        #[cfg(feature = "sqlcipher")]
        {
            assert!(!is_plain_db(&index_file), "索引库文件头应已加密");
            let plain = Connection::open(&index_file).unwrap();
            assert!(
                plain
                    .query_row("SELECT count(*) FROM indexed_docs", [], |r| r
                        .get::<_, i64>(0))
                    .is_err(),
                "不带密钥不应能打开索引库"
            );
        }
        let main_fts: i64 = lib
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'docs_fts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(main_fts, 0, "主库里不应再有 docs_fts 表");
        // 备份前会把两个库的 WAL 都并回主文件；索引不能只备份到半截
        lib.checkpoint().unwrap();
        let wal = index_file.with_extension("db-wal");
        assert!(
            std::fs::metadata(&wal)
                .map(|m| m.len() == 0)
                .unwrap_or(true),
            "checkpoint 后索引 WAL 应为空"
        );
        assert!(lib.search_index_plan().unwrap().is_idle());

        // 关掉再打开同一个库：指纹没变，后台对账应一篇都不排
        drop(lib);
        let lib =
            Library::open(&dir.join("vault").join(".desktopdocs").join("library.db")).unwrap();
        let plan = lib.search_index_plan().unwrap();
        assert!(plan.is_idle(), "未变文档不应重新解密建索引");
        assert_eq!(lib.search_indexed_count(), 2);
        assert_eq!(
            lib.search_docs("混沌", 10).unwrap().hits.len(),
            1,
            "重开后索引密钥与词哈希要能对上"
        );

        // 只改标题：对账能发现这一篇，后台按 id 重建后恢复空闲
        lib.conn
            .execute(
                "UPDATE docs SET title = '混沌新标题' WHERE path = 'A.md'",
                [],
            )
            .unwrap();
        let plan = lib.search_index_plan().unwrap();
        assert_eq!(plan.pending.len(), 1);
        lib.index_doc_by_id(&plan.pending[0]).unwrap();
        assert!(lib.search_index_plan().unwrap().is_idle());
        assert!(
            lib.search_docs("混沌新标题", 10)
                .unwrap()
                .hits
                .iter()
                .any(|h| h.path == "A.md")
        );

        // 手动重建只清空，后台对账应把两篇都排进来，再逐篇补回
        assert_eq!(lib.clear_search_index().unwrap(), 2);
        let plan = lib.search_index_plan().unwrap();
        assert_eq!(plan.pending.len(), 2);
        for id in &plan.pending {
            lib.index_doc_by_id(id).unwrap();
        }
        assert!(lib.search_index_plan().unwrap().is_idle());
        assert_eq!(lib.search_indexed_count(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn english_prefix_and_empty_query() {
        let (dir, lib) = temp_lib("en");
        lib.put_doc("Milkdown.md", "# Milkdown\n\nProseMirror based editor.")
            .unwrap();
        let hits = lib.search_docs("milk", 10).unwrap().hits;
        assert_eq!(hits.len(), 1, "英文应支持前缀命中");
        assert!(lib.search_docs("  ", 10).unwrap().hits.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod attach_tests {
    use super::*;

    #[test]
    fn drop_only_attachments_nobody_else_uses() {
        let dir = std::env::temp_dir().join(format!("dd-orphan-{}", now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = dir.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        let lib = Library::open(&dir.join("library.db")).unwrap();

        let a = lib.add_attachment(&vault, "a.png", "image/png", b"12345678");
        let b = lib.add_attachment(&vault, "b.png", "image/png", b"abcdefgh");
        let file_a = lib.attachment_file(&vault, &a.id).unwrap();
        let file_b = lib.attachment_file(&vault, &b.id).unwrap();

        lib.put_doc("笔记/one.md", &format!("![a](docimg://@{})", a.id))
            .unwrap();
        lib.put_doc(
            "笔记/two.md",
            &format!("![a](docimg://@{})![b](docimg://@{})", a.id, b.id),
        )
        .unwrap();

        // a 被两篇引用、b 只被 two 引用
        let counts: Vec<(String, i64)> = lib.ref_counts();
        assert_eq!(counts.iter().find(|(id, _)| id == &a.id).unwrap().1, 2);
        assert_eq!(counts.iter().find(|(id, _)| id == &b.id).unwrap().1, 1);

        // 按文章聚合：两篇都出现，a 出现在两组，b 只在 two
        let groups = lib.attachment_groups();
        assert_eq!(groups.len(), 2, "只返回真正引用附件的文章");
        let one = groups.iter().find(|(p, ..)| p == "笔记/one.md").unwrap();
        assert_eq!(one.3, vec![a.id.clone()]);
        let two = groups.iter().find(|(p, ..)| p == "笔记/two.md").unwrap();
        assert_eq!(two.3.len(), 2);
        assert!(two.3.contains(&a.id) && two.3.contains(&b.id));

        // 删掉 two：b 没人要了，a 还有 one 在用
        lib.delete_doc("笔记/two.md");
        let gone = lib.purge_unused(&vault, &[a.id.clone(), b.id.clone()]);
        assert_eq!(gone.len(), 1, "只该回收 b");
        assert!(file_a.is_file(), "还被引用的 a 不能删文件");
        assert!(!file_b.is_file(), "没人引用的 b 文件应被删除");
        assert!(lib.attachment_by_id(&b.id).is_none(), "b 记录也应删除");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 附件密文文件与正文统一用 .dd，老的无扩展名文件在打开库时补名
#[cfg(test)]
mod attach_dd_tests {
    use super::*;

    #[test]
    fn attachment_files_use_dd_and_legacy_names_are_fixed() {
        let dir = std::env::temp_dir().join(format!("dd-att-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let vault = dir.join("vault");
        let db = vault.join(".desktopdocs").join("library.db");
        let lib = Library::open(&db).unwrap();

        // 1) 新附件落盘就带 .dd，能读回原字节；路径不再有 images 这一层
        let a = lib.add_attachment(&vault, "pic.png", "image/png", b"hello");
        assert!(a.path.ends_with(".dd"), "新附件没带 .dd：{}", a.path);
        assert!(
            a.path.starts_with("attachments/") && !a.path.starts_with("attachments/images/"),
            "新附件路径不该再有 images：{}",
            a.path
        );
        let abs = join_rel(&vault, &a.path).unwrap();
        assert!(abs.is_file());
        assert_eq!(
            lib.attachment_bytes(&vault, &a.id).as_deref(),
            Some(&b"hello"[..])
        );

        // 2) 造一个老命名（裸 id）的附件：文件去掉 .dd，库里 path 也回写
        let legacy_rel = a.path.trim_end_matches(".dd").to_string();
        let legacy_abs = join_rel(&vault, &legacy_rel).unwrap();
        std::fs::rename(&abs, &legacy_abs).unwrap();
        lib.conn
            .execute(
                "UPDATE attachments SET path = ?2 WHERE id = ?1",
                params![a.id, legacy_rel],
            )
            .unwrap();
        assert!(
            lib.attachment_file(&vault, &a.id).is_some(),
            "老命名文件应当仍能读"
        );

        // 3) 补名：裸 id -> id.dd，库里的 path 跟着改，字节还读得出来
        assert_eq!(lib.normalize_attachment_paths(&vault), 1);
        assert!(!legacy_abs.exists());
        let now = lib.attachment_by_id(&a.id).unwrap().path;
        assert!(now.ends_with(".dd"), "补名后 path 应带 .dd：{now}");
        assert_eq!(
            lib.attachment_bytes(&vault, &a.id).as_deref(),
            Some(&b"hello"[..])
        );

        // 4) 老布局：attachments/images/… 去掉 images，库里的 path 跟着改，旧目录不留空壳
        let now_abs = join_rel(&vault, &now).unwrap();
        let old_rel = format!("attachments/images/2026/11/30/{}.dd", a.id);
        let old_abs = join_rel(&vault, &old_rel).unwrap();
        std::fs::create_dir_all(old_abs.parent().unwrap()).unwrap();
        std::fs::rename(&now_abs, &old_abs).unwrap();
        lib.conn
            .execute(
                "UPDATE attachments SET path = ?2 WHERE id = ?1",
                params![a.id, old_rel],
            )
            .unwrap();
        assert_eq!(lib.migrate_attachment_layout(&vault), 1);
        assert!(!old_abs.exists(), "老 images 路径下不该再有文件");
        let now2 = lib.attachment_by_id(&a.id).unwrap().path;
        assert_eq!(now2, format!("attachments/2026/11/30/{}.dd", a.id));
        assert!(
            !vault.join("attachments").join("images").exists(),
            "images 空目录应当被清掉"
        );
        assert_eq!(
            lib.attachment_bytes(&vault, &a.id).as_deref(),
            Some(&b"hello"[..])
        );

        // 5) 导出时附件同样放在 attachments/，不再造 images 子目录
        lib.put_doc("笔记/附件.md", &format!("![pic](docimg://@{})", a.id))
            .unwrap();
        let out = dir.join("export");
        let (docs, files) = lib.export_bundle(&out).unwrap();
        assert_eq!((docs, files), (1, 1));
        let exported = out.join("attachments").join(format!("{}.png", a.id));
        assert!(exported.is_file(), "导出附件应在 {}", exported.display());
        assert!(!out.join("attachments").join("images").exists());
        let md = std::fs::read_to_string(out.join("笔记").join("附件.md")).unwrap();
        assert!(md.contains(&format!("../attachments/{}.png", a.id)), "{md}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 加密（rekey）之后正文、目录、门锁记录都还在？
#[cfg(all(test, feature = "sqlcipher"))]
mod rekey_keeps_tests {
    use super::*;

    const KEY: &str = "8f1c2a9b4ed3075a6c1f0b9d2e846a35c7d91b04f6a2e85c3d7019b4a6e2c80f";

    #[test]
    fn rows_and_security_survive_encryption() {
        let dir = std::env::temp_dir().join(format!("dd-rekey-{}", now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("library.db");

        // 1) 明文库里先放一篇文档 + 一条访问密码记录
        {
            let lib = Library::open(&p).unwrap();
            lib.put_doc("笔记/离九歌.md", "# 正文").unwrap();
            lib.security_set(&Security {
                created: 1,
                access_salt: Some("salt-x".into()),
                access_hash: Some("hash-y".into()),
                access_iter: Some(600000),
                rec_question: None,
                rec_salt: None,
                rec_hash: None,
                rec_iter: None,
            })
            .unwrap();
        }

        // 2) 整库加密
        convert_file(&p, None, Some(KEY)).unwrap();

        // 3) 用新口令打开：文档、正文、门锁记录 / 密保都必须原样还在
        let lib = Library::open_with_pass(&p, KEY).unwrap();
        assert_eq!(lib.doc_count(), 1, "加密后文档没了");
        assert_eq!(lib.doc_content("笔记/离九歌.md").as_deref(), Some("# 正文"));
        let s = lib.security_get().expect("加密后门锁记录没了");
        assert_eq!(s.access_hash.as_deref(), Some("hash-y"));
        assert_eq!(s.access_salt.as_deref(), Some("salt-x"));
        assert_eq!(s.access_iter, Some(600000));

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod folder_disk_tests {
    use super::*;

    #[test]
    fn rename_and_delete_folder_leave_no_empty_dirs() {
        let dir = std::env::temp_dir().join(format!("dd-fold-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let vault = dir.join("vault");
        let lib = Library::open(&vault.join(".desktopdocs").join("library.db")).unwrap();

        // 建一个文件夹 + 两篇文档，磁盘上应当出现 documents/新建文件夹/<id>.dd
        lib.add_folder("新建文件夹");
        lib.put_doc("新建文件夹/a.md", "# a").unwrap();
        lib.put_doc("新建文件夹/b.md", "# b").unwrap();
        let old = vault.join("documents").join("新建文件夹");
        assert!(old.is_dir(), "建文档后文件夹目录应当在：{}", old.display());
        assert_eq!(fs::read_dir(&old).unwrap().count(), 2);

        // 改名：正文文件跟着走，旧目录必须消失
        let np = lib.rename_folder("新建文件夹", "笔记").unwrap();
        assert_eq!(np, "笔记");
        assert!(!old.exists(), "改名后旧目录不该留在磁盘上");
        let new = vault.join("documents").join("笔记");
        assert!(new.is_dir());
        assert_eq!(fs::read_dir(&new).unwrap().count(), 2, "两篇正文都要搬过来");
        assert!(lib.doc_exists("笔记/a.md"));

        // 删文件夹：整棵目录都该清掉
        lib.delete_folder("笔记");
        assert!(!new.exists(), "删文件夹后目录不该留下");
        assert!(!lib.doc_exists("笔记/a.md"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_cleans_empty_leftovers() {
        let dir = std::env::temp_dir().join(format!("dd-fold2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let vault = dir.join("vault");
        let db = vault.join(".desktopdocs").join("library.db");
        let _ = Library::open(&db).unwrap();

        // 模拟历史遗留：两个空目录套在一起
        fs::create_dir_all(vault.join("documents").join("旧文件夹").join("子目录")).unwrap();
        let _ = Library::open(&db).unwrap();

        assert!(
            !vault.join("documents").join("旧文件夹").exists(),
            "启动时应当清掉空目录"
        );
        assert!(vault.join("documents").is_dir(), "documents 根不能删");

        let _ = fs::remove_dir_all(&dir);
    }
}
