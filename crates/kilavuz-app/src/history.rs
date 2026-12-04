//! Question history, kept only on this computer: one SQLite file, text only (no screenshots).
//! Entries older than `MAX_AGE` or beyond `MAX_ENTRIES` are pruned on each insert.

use rusqlite::{params, Connection};
use std::path::Path;

pub const MAX_ENTRIES: i64 = 500;
pub const MAX_AGE_SECS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Entry {
    pub id: i64,
    /// Unix seconds.
    pub at: i64,
    pub game: String,
    pub question: String,
    pub answer: String,
    pub model: String,
}

pub struct History {
    db: Connection,
}

impl History {
    pub fn open(path: &Path) -> rusqlite::Result<History> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        History::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> History {
        History::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(db: Connection) -> rusqlite::Result<History> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                at INTEGER NOT NULL,
                game TEXT NOT NULL,
                question TEXT NOT NULL,
                answer TEXT NOT NULL,
                model TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS entries_at ON entries(at);",
        )?;
        Ok(History { db })
    }

    /// Adds an entry at `at` (unix seconds) and prunes old ones.
    pub fn add(&self, at: i64, game: &str, question: &str, answer: &str, model: &str) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT INTO entries (at, game, question, answer, model) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![at, game, question, answer, model],
        )?;
        self.db.execute("DELETE FROM entries WHERE at < ?1", params![at - MAX_AGE_SECS])?;
        self.db.execute(
            "DELETE FROM entries WHERE id NOT IN (SELECT id FROM entries ORDER BY at DESC, id DESC LIMIT ?1)",
            params![MAX_ENTRIES],
        )?;
        Ok(())
    }

    /// Newest first.
    pub fn list(&self) -> rusqlite::Result<Vec<Entry>> {
        let mut q = self.db.prepare("SELECT id, at, game, question, answer, model FROM entries ORDER BY at DESC, id DESC")?;
        let rows = q.query_map([], |r| {
            Ok(Entry { id: r.get(0)?, at: r.get(1)?, game: r.get(2)?, question: r.get(3)?, answer: r.get(4)?, model: r.get(5)? })
        })?;
        rows.collect()
    }

    pub fn delete(&self, id: i64) -> rusqlite::Result<()> {
        self.db.execute("DELETE FROM entries WHERE id = ?1", params![id]).map(|_| ())
    }

    /// Removes every entry and compacts the file, so cleared text does not linger on disk.
    pub fn clear(&self) -> rusqlite::Result<()> {
        self.db.execute("DELETE FROM entries", [])?;
        self.db.execute_batch("VACUUM")
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_newest_first() {
        let h = History::in_memory();
        h.add(100, "Elden Ring", "q1", "a1", "haiku").unwrap();
        h.add(200, "Elden Ring", "q2", "a2", "haiku").unwrap();
        let l = h.list().unwrap();
        assert_eq!(l.iter().map(|e| e.question.as_str()).collect::<Vec<_>>(), vec!["q2", "q1"]);
        assert_eq!(l[0].game, "Elden Ring");
        assert_eq!(l[0].model, "haiku");
    }

    #[test]
    fn prunes_entries_older_than_max_age() {
        let h = History::in_memory();
        h.add(1_000, "", "old", "a", "m").unwrap();
        h.add(1_000 + MAX_AGE_SECS + 1, "", "new", "a", "m").unwrap();
        let l = h.list().unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].question, "new");
    }

    #[test]
    fn keeps_at_most_max_entries() {
        let h = History::in_memory();
        for i in 0..(MAX_ENTRIES + 5) {
            h.add(10_000 + i, "", &format!("q{i}"), "a", "m").unwrap();
        }
        let l = h.list().unwrap();
        assert_eq!(l.len() as i64, MAX_ENTRIES);
        assert_eq!(l.last().unwrap().question, "q5");
    }

    #[test]
    fn delete_and_clear() {
        let h = History::in_memory();
        h.add(1, "", "q1", "a", "m").unwrap();
        h.add(2, "", "q2", "a", "m").unwrap();
        let id = h.list().unwrap()[0].id;
        h.delete(id).unwrap();
        assert_eq!(h.list().unwrap().len(), 1);
        h.clear().unwrap();
        assert!(h.list().unwrap().is_empty());
    }

    #[test]
    fn survives_reopen_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/history.db");
        History::open(&path).unwrap().add(5, "Hollow Knight", "Türkçe soru?", "cevap", "sonnet").unwrap();
        let l = History::open(&path).unwrap().list().unwrap();
        assert_eq!(l[0].question, "Türkçe soru?");
    }
}
