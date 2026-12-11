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

mod attachments;
mod crypto;
mod docs;
mod drafts;
mod search;
mod security;
mod types;
mod utils;

#[cfg(feature = "sqlcipher")]
pub use crypto::convert_file;
pub use crypto::{db_salt_of, is_plain_db, verify_file};
pub use types::*;
pub use utils::{join_path, mime_of, split_path};

use search::*;
use utils::*;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
#[cfg(feature = "sqlcipher")]
use zeroize::Zeroizing;

use crate::docfile;

/// 数据文件夹第一次建立文档库时写入的说明。用户看完可以直接删掉。
const WELCOME_DOC: &str = r##"# 使用文档

这是数据文件夹第一次建立文档库时自动生成的说明。看完可以直接删掉，不会影响其他文档。

遇到不熟的操作，按 `F1` 或 `Ctrl+Shift+H` 就能打开帮助；这份说明丢了，也能在帮助里点「打开使用文档」补回来。

## 数据放在哪里

当前数据文件夹就是你的文档库，所有内容都在这一个文件夹里：

- `documents/`：正文。每篇文档按内部编号存成加密文件，不直接以 `.md` 明文落盘。
- `attachments/`：附件原件，同样加密保存。
- `.desktopdocs/`：数据库、搜索索引和设置。设置只有 `desktopdocs.cfg` 这一份。
- 窗口状态、字体缓存和附件预览临时件不在数据文件夹里，放在 `%LOCALAPPDATA%\DesktopDocs`，不属于数据，也不会进备份。
- 这份设置里有外观、字体、朗读音色与语速、目录顺序和备份策略；它在数据文件夹里，所以也会跟着快照一起走。
- `.desktopdocs/` 要等 Git 这一步选好数据文件夹之后才会创建；刚启动、还没选文件夹时保持空的，Git 才能直接克隆进来。
- `README.md`：数据文件夹的说明文件。

换电脑时，把整个数据文件夹复制走即可。不要只复制 `library.db`，正文和附件也要一起带上。

数据库始终加密。第一次打开新数据文件夹时会要求设置数据库密码；建议同时开启恢复密钥，忘记数据库密码时可以用它重置。访问密码是可选的，只用于锁屏，和数据库密码不是一回事。

## 界面怎么用

- 左侧是目录树。点文件夹展开或收起，点文档在中间打开。
- 中间是编辑区。支持 Markdown 所见即所得，也可以切换源码、阅读视图。
- 右侧可以查看大纲、属性、附件和反向链接。
- 顶部搜索框和 `Ctrl+K` 都能搜标题、标签和正文。
- 顶部工具栏可以插入链接、图片、附件、表格、公式、图表和分隔线。
- 不熟的操作按 `F1` 或 `Ctrl+Shift+H` 打开帮助；不想看标题栏的问号按钮，可以在「设置 › 通用 › 帮助」里隐藏。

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
- 附件卡片带「预览」和「另存为」：图片、音视频、PDF、Word、PPT、Excel、PSD 都能在应用内预览，其他格式可以解密后另存到电脑上。
- 预览默认在内存里解密；超过「设置 › 附件预览 › 预览内存上限」的大文件才解密到本机临时目录按需读取，不常驻内存。
- 用系统程序打开时会写一份临时副本，文件名只用附件 id，不暴露原始文件名；锁定、退出、启动都会自动清掉，也能在「设置 › 通用」手动清。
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

## 截图

- 默认快捷键 `Alt+A`，可以在「设置 › 通用 › 后台与快捷键 › 截图」里改。
- 框选后有 8 个控制点（四角 + 四边）；支持画笔、箭头、矩形、高亮、马赛克和文字标注。
- 完成后可以保存到文件、复制到剪贴板，或直接插入当前文档；插入会加密收进附件库。
- 默认去向和「截图时是否隐藏主窗口」都在「设置 › 通用」里配置。

## 备份与恢复

设置里的「备份」可以把整个数据文件夹做成 Git 快照：

- 每次备份是一个独立快照标签，不依赖分支，不会产生合并冲突。
- 可以设置自动提交和自动推送，以及多久同步一次。
- 建议使用私有仓库。虽然正文和附件是加密的，但仓库里仍然有文件名和目录结构。
- 设置文件 `.desktopdocs/desktopdocs.cfg` 也在快照里：外观、字体、朗读、目录顺序、备份策略都跟着走，克隆回来不用重配一遍。
- 恢复别在正开着的库上直接覆盖文件：用「设置 › 备份 › 从快照恢复」，选一个空文件夹恢复，再一键切换过去；也可以走引导里的「克隆仓库」。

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
| `F1` / `Ctrl+Shift+H` | 打开帮助 |
| `Ctrl+,` | 打开设置 |
| `Ctrl+L` | 锁定文档库（设置了访问密码时可用） |
| `Alt+A` | 截图（默认，可改） |

## 安全提醒

- 数据库密码只用于加密数据库；访问密码只用于锁屏，可以留空。
- 恢复密钥只显示一次，忘记数据库密码时靠它重置；用过一次会换新的，别把它存进文档库或备份目录。
- 不要把数据文件夹放在会被其他程序自动清理的临时目录里。
- 升级或切换数据文件夹前，先备份整个文件夹，避免误操作。
- 这份说明可以随时删除；需要时也可以从备份快照里找回。

开始写吧。`Ctrl+N` 新建第一篇，或者直接在左侧目录里整理你的文档。
"##;

/// 内置使用文档正文：新建库时种一份，帮助弹窗里丢了也能补回来
pub(crate) fn welcome_doc() -> &'static str {
    WELCOME_DOC
}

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
        // 修掉旧版补「使用文档」时误建的空壳目录
        lib.cleanup_bogus_welcome_folder();
        // 索引不在这里同步全量建：由后台线程对账，文档没变就跳过
        Ok(lib)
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
        for section in [
            "## 图片",
            "## 附件",
            "## 表格",
            "## 公式",
            "## 统计图",
            "## Mermaid 图表",
        ] {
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
    fn bogus_welcome_folder_gets_cleaned() {
        let (dir, lib) = temp_lib("bogus-welcome");
        lib.put_doc("使用文档/使用文档.md", "# 正常的使用文档")
            .unwrap();
        // 旧版把文件名当目录建出来的空壳
        lib.add_folder("使用文档/使用文档.md");
        assert!(lib.folder_exists("使用文档/使用文档.md"));

        lib.cleanup_bogus_welcome_folder();
        assert!(!lib.folder_exists("使用文档/使用文档.md"));
        // 真正的文档不能被误删
        assert!(lib.doc_content("使用文档/使用文档.md").is_some());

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
