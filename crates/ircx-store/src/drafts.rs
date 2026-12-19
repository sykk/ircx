//! What the composer held in each conversation when it was left.

use super::*;

impl Store {
    pub fn get_draft(&self, network: &str, target: &str) -> Result<Option<String>, StoreError> {
        let draft = self
            .reading()
            .query_row(
                "SELECT text FROM drafts WHERE network = ?1 AND target = ?2",
                params![network, target],
                |row| row.get(0),
            )
            .optional()?;
        Ok(draft)
    }

    pub fn list_drafts(&self) -> Result<Vec<(String, String)>, StoreError> {
        let conn = self.reading();
        let mut statement = conn.prepare("SELECT network, target FROM drafts")?;
        let drafts = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(drafts)
    }

    /// Empty text clears the draft rather than storing a blank one.
    /// Takes a half-written message with the person it was being written to.
    ///
    /// A rename moves everything else about a conversation (#235) and left this
    /// behind, so the pane that followed somebody to their new name opened with
    /// an empty composer and the words sat under a name nobody holds. Nothing
    /// happens when there is no draft, and anything already under the new name
    /// wins — it is the more recent of the two.
    pub fn move_draft(&self, network: &str, from: &str, to: &str) -> Result<(), StoreError> {
        self.writing().execute(
            "UPDATE OR IGNORE drafts SET target = ?3
             WHERE network = ?1 AND target = ?2",
            params![network, from, to],
        )?;
        // An ignored update leaves the old row behind, which is a draft for a
        // name that is now somebody else's.
        self.writing().execute(
            "DELETE FROM drafts WHERE network = ?1 AND target = ?2",
            params![network, from],
        )?;
        Ok(())
    }

    pub fn set_draft(&self, network: &str, target: &str, text: &str) -> Result<(), StoreError> {
        let conn = self.writing();
        if text.is_empty() {
            conn.execute(
                "DELETE FROM drafts WHERE network = ?1 AND target = ?2",
                params![network, target],
            )?;
        } else {
            conn.execute(
                "INSERT INTO drafts (network, target, text) VALUES (?1, ?2, ?3)
                 ON CONFLICT (network, target) DO UPDATE SET text = excluded.text",
                params![network, target, text],
            )?;
        }
        Ok(())
    }
}
