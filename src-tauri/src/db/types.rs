use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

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
    /// 正文的 SHA-256（保存时算好），接口列文档时不用再解密正文
    pub hash: String,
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
