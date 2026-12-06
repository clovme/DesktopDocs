use super::*;

impl Library {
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
}
