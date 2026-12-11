use super::*;

impl Library {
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
    pub(super) fn ensure_doc_keys(
        &self,
        path: &str,
        folder: &str,
    ) -> Result<(String, Vec<u8>), String> {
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
    pub(super) fn store_content(
        &self,
        path: &str,
        content: &str,
        updated: i64,
    ) -> Result<(), String> {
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
    pub(super) fn migrate_media(&self) -> Result<(), String> {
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
}

impl Library {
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
            .prepare("SELECT path, folder, name, updated, size, coalesce(tags, ''), coalesce(starred, 0), coalesce(opens, 0), coalesce(api, 0), coalesce(api_copy, 1), coalesce(api_download, 1), coalesce(hash, '') FROM docs")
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
                hash: r.get(11)?,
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
        let mut row: ApiClientRow = st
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
        let host_new = if host.is_empty() {
            row.host.clone()
        } else {
            host.to_string()
        };
        // 名字还停在默认值时，跟着主机名走；用户改过就不再覆盖
        let name = if row.host.is_empty() && !host_new.is_empty() && row.name == "未命名连接" {
            host_new.clone()
        } else {
            row.name.clone()
        };
        // 每次请求都写库没必要：同一连接 60 秒最多更新一次 last_seen；
        // 主机名 / 名字变了才立刻落一次。
        let stale = row.last_seen == 0 || now - row.last_seen >= 60;
        if stale || row.host != host_new || row.name != name {
            let _ = self.conn.execute(
                "UPDATE api_clients SET host = ?2, last_seen = ?3, name = ?4 WHERE id = ?1",
                params![row.id, host_new, now, name],
            );
            row.last_seen = now;
        }
        row.host = host_new;
        row.name = name;
        Some(row)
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
    /// dev 构建不带 sqlcipher，那个调用点不参与编译，所以这里放行 dead_code。
    #[cfg_attr(not(feature = "sqlcipher"), allow(dead_code))]
    pub(super) fn seed_welcome(&self) -> Result<(), String> {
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

    /// 旧版「打开使用文档」误把文件名当成目录，留下一个空的
    /// `使用文档/使用文档.md` 文件夹；只在它确实为空时清掉，避免误伤。
    pub(super) fn cleanup_bogus_welcome_folder(&self) {
        let bogus = "使用文档/使用文档.md";
        let prefix = format!("{bogus}/");
        // 同名的文档本身不算「里面还有东西」，只看它下面是否真有子文档 / 子目录
        let has_child_docs = self
            .doc_paths_under(bogus)
            .iter()
            .any(|p| p.starts_with(&prefix));
        let has_child_folders = self.folders().iter().any(|f| f.starts_with(&prefix));
        let exists = self.folders().iter().any(|f| f == bogus);
        if exists && !has_child_docs && !has_child_folders {
            let _ = self
                .conn
                .execute("DELETE FROM folders WHERE path = ?1", params![bogus]);
            self.prune_empty_dirs(bogus);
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
}

impl Library {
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
