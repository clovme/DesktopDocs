use std::time::Instant;

use sha2::{Digest, Sha256};

use super::*;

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

pub(super) fn content_hash(text: &str) -> String {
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

impl Library {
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

    pub(super) fn index_doc_inner(&self, path: &str, body: Option<&str>) -> Result<(), String> {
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
        // 脑图文档的正文是节点树 JSON：只索引标题和标签，
        // 别把 id、括号、引号喂给分词器，搜索摘要也会难看
        let fts_body = if path.to_lowercase().ends_with(".mindmap") {
            ""
        } else {
            body
        };
        let hash = content_hash(body);
        if hash != stored_hash {
            let _ = self.conn.execute(
                "UPDATE docs SET hash = ?2 WHERE path = ?1",
                params![path, hash],
            );
        }
        let fingerprint = search_fingerprint(&id, &title, &folder, &tags, &hash);
        self.fts_write(&id, &fingerprint, &title, &folder, &tags, fts_body)
    }

    pub(super) fn remove_index_doc(&self, doc_id: &str) -> Result<(), String> {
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
}
