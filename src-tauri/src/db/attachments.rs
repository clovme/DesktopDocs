use super::*;

impl Library {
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
        let rows: Vec<(String, String, u64)> = match st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?))
        }) {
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
}
