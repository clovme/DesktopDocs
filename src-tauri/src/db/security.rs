use super::*;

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
