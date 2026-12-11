//! 大库性能基准与预算。
//!
//! 普通测试不跑（`#[ignore]`），要手动跑：
//!   cargo test --features sqlcipher -- --ignored --nocapture perf_
//! 文档数量可用 DD_PERF_DOCS 覆盖（默认 2000）。
//!
//! 预算按「本地个人文档库」的体验定：打开要能立刻看见列表，搜索要跟手，
//! 单篇保存不能卡编辑。数字给得比实测宽，避免慢机器上误报，但真出现数量级
//! 退化（比如索引全表扫描、附件整份解密）一定会踩线。

#![cfg(all(test, feature = "sqlcipher"))]

use std::fs;
use std::time::Instant;

use crate::db::Library;

const PASSWORD: &str = "perf-budget-password";

/// 性能预算：超过这些值就说明这条路径退化到需要人管了
const BUDGET_OPEN_MS: u128 = 1_500;
const BUDGET_LIST_MS: u128 = 500;
const BUDGET_SEARCH_MS: u128 = 800;
const BUDGET_SAVE_MS: u128 = 60;

fn env_usize(key: &str, default: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

/// 一篇接近真实笔记的正文：中英混排、带序号和几个共同词，方便测「宽命中」
fn doc_body(i: usize) -> String {
    format!(
        "# 文档 {i:05}\n\n\
         这是大库基准里的第 {i} 篇笔记，用来模拟长期积累的个人文档库。\n\
         桌面笔记 桌面笔记 本地优先 加密存储 全文检索。\n\n\
         | 项目 | 值 |\n| --- | --- |\n| 序号 | {i} |\n| 关键词 | keyword-{i} |\n\n\
         ```rust\nfn main() {{ println!(\"doc {i}\"); }}\n```\n\n\
         一些重复但正常的段落：记录想法、摘录资料、整理待办。\n\
         一些重复但正常的段落：记录想法、摘录资料、整理待办。\n\
         一些重复但正常的段落：记录想法、摘录资料、整理待办。\n"
    )
}

#[test]
#[ignore = "大库基准：需要手动加 --ignored 运行"]
fn perf_large_vault_budget() {
    let n = env_usize("DD_PERF_DOCS", 2000);
    let folders = 40usize;
    let root = std::env::temp_dir().join(format!("dd_perf_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let db_path = root.join(".desktopdocs").join("library.db");

    // 1) 建库 + 灌入 n 篇：顺带测「首次保存平均耗时」
    let t_ingest = Instant::now();
    {
        let lib = Library::open_with_pass(&db_path, PASSWORD).unwrap();
        for i in 0..n {
            let path = format!("大库测试/分组{:02}/文档{i:05}.md", i % folders);
            lib.put_doc(&path, &doc_body(i)).unwrap();
        }
        lib.checkpoint().unwrap();
    }
    let ingest = t_ingest.elapsed();
    let per_doc = ingest.as_millis() / n.max(1) as u128;

    // 2) 冷启动：重新开库并读列表（用户点开应用看到的就是这个）
    let t_open = Instant::now();
    let lib = Library::open_with_pass(&db_path, PASSWORD).unwrap();
    let open = t_open.elapsed();

    let t_list = Instant::now();
    let docs = lib.docs();
    let list = t_list.elapsed();
    assert!(docs.len() >= n, "列表少了文档：{} < {}", docs.len(), n);

    // 3) 搜索：宽命中（很多文档都有的词）和最坏情况的解密摘要
    let t_search = Instant::now();
    let wide = lib.search_docs("桌面笔记", 20).unwrap();
    let search = t_search.elapsed();
    assert!(!wide.hits.is_empty(), "全文检索没有命中");

    let t_rare = Instant::now();
    let rare = lib.search_docs("keyword-1234", 20).unwrap();
    let rare_ms = t_rare.elapsed();

    // 4) 单篇保存（编辑时最常走的路）
    let t_save = Instant::now();
    lib.put_doc("大库测试/分组00/性能写入.md", "# 改一次\n\n保存耗时")
        .unwrap();
    let save = t_save.elapsed();
    drop(lib);

    println!("—— 大库基准（{n} 篇 / {folders} 个分组）——");
    println!("首次灌入：{:?}（平均 {per_doc} ms/篇）", ingest);
    println!("冷启动开库：{:?}", open);
    println!("读取列表：{:?}（{} 篇）", list, docs.len());
    println!("宽命中搜索：{:?}（{} 条命中）", search, wide.hits.len());
    println!("精确搜索：{:?}（{} 条命中）", rare_ms, rare.hits.len());
    println!("单篇保存：{:?}", save);

    assert!(
        per_doc <= BUDGET_SAVE_MS,
        "单篇保存平均 {per_doc} ms，超过预算 {BUDGET_SAVE_MS} ms"
    );
    assert!(
        open.as_millis() <= BUDGET_OPEN_MS,
        "冷启动 {open:?}，超过预算 {BUDGET_OPEN_MS} ms"
    );
    assert!(
        list.as_millis() <= BUDGET_LIST_MS,
        "列表 {list:?}，超过预算 {BUDGET_LIST_MS} ms"
    );
    assert!(
        search.as_millis() <= BUDGET_SEARCH_MS,
        "搜索 {search:?}，超过预算 {BUDGET_SEARCH_MS} ms"
    );
    let _ = fs::remove_dir_all(&root);
}
