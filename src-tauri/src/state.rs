use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use zeroize::Zeroizing;

use crate::db::Library;

pub struct AppState {
    pub(crate) vault: Mutex<Option<PathBuf>>,
    pub(crate) lib: Mutex<Option<Library>>,
    /// 当前库的数据库口令（只在本次进程里留着；锁屏不清，退出应用才没）
    /// Zeroizing：被覆盖或进程退出时把内存擦掉，别留一整天明文
    pub(crate) db_pwd: Mutex<Option<Zeroizing<String>>>,
    /// 最近一次解密过的附件明文。视频拖动进度会连续发多个 Range 请求，
    /// 每次都从密文重新解 30MB 太浪费；只缓存一份，换附件就替换。
    pub(crate) att_cache: Mutex<Option<(String, String, Arc<Vec<u8>>)>>,
    /// 同一时刻只允许一个线程解附件；解 30MB 视频时别并发解好几份，
    /// 同时尽量不长时间占着 library 锁，避免保存正文被拖住。
    pub(crate) att_lock: Mutex<()>,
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

pub(crate) static REFS_DIRTY: AtomicBool = AtomicBool::new(true);
pub(crate) static REFS_CACHE: Mutex<Option<Vec<(String, i64)>>> = Mutex::new(None);

/// 后台索引线程是否还在对账/建索引（前端只读这个状态，不参与调度）
pub(crate) static SEARCH_INDEX_BUILDING: AtomicBool = AtomicBool::new(true);

pub(crate) fn mark_refs_dirty() {
    REFS_DIRTY.store(true, Ordering::SeqCst);
}

/// 换库 / 加解锁时整份缓存作废
pub(crate) fn reset_refs() {
    if let Ok(mut c) = REFS_CACHE.lock() {
        *c = None;
    }
    mark_refs_dirty();
}

/// 缓存里有就直接用；第一次（或刚作废）才现算一次并填上
pub(crate) fn ref_counts_cached(l: &Library) -> Vec<(String, i64)> {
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
