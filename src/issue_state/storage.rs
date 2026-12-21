//! Best-effort persistence of issue observations beside the other host caches.
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use super::Entry;

const MAX_AGE_SECONDS: i64 = 31_536_000;
const MAX_ENTRIES: i64 = 100_000;

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    crate::cache_directory::enable_wal(&connection)?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS issue_states_v1 (
             key TEXT PRIMARY KEY, value TEXT NOT NULL, updated INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS issue_states_v1_updated ON issue_states_v1(updated);",
    )?;
    Ok(connection)
}

/// Read an entry, rejecting one observed after `now`.
pub(super) async fn read(path: &Path, key: &str, now: SystemTime) -> Option<Entry> {
    let path = path.to_owned();
    let key = key.to_owned();
    tokio::task::spawn_blocking(move || {
        // A first read should not create a database or its directory.
        if !path.is_file() {
            return None;
        }
        let connection = connect(&path).ok()?;
        let value: String = connection
            .query_row(
                "SELECT value FROM issue_states_v1 WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .ok()??;
        serde_json::from_str::<Entry>(&value)
            .ok()
            .filter(|entry| entry.observed <= now)
    })
    .await
    .ok()
    .flatten()
}

pub(super) async fn write(database: &crate::cache_directory::Database, key: &str, entry: Entry) {
    let database = database.clone();
    let key = key.to_owned();
    // A failed write leaves the lookup result usable.
    let _ = tokio::task::spawn_blocking(move || write_blocking(&database, &key, &entry)).await;
}

fn write_blocking(
    database: &crate::cache_directory::Database,
    key: &str,
    entry: &Entry,
) -> Option<()> {
    database.prepare().ok()?;
    let path = &database.path;
    let updated = i64::try_from(entry.observed.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let value = serde_json::to_string(entry).ok()?;
    let mut connection = connect(path).ok()?;
    let transaction = connection.transaction().ok()?;
    transaction
        .execute(
            "INSERT OR REPLACE INTO issue_states_v1 (key, value, updated) VALUES (?1, ?2, ?3)",
            params![key, value, updated],
        )
        .ok()?;
    transaction
        .execute(
            "DELETE FROM issue_states_v1 WHERE updated <= ?1",
            [updated - MAX_AGE_SECONDS],
        )
        .ok()?;
    transaction
        .execute(
            "DELETE FROM issue_states_v1 WHERE key IN (
                SELECT key FROM issue_states_v1 ORDER BY updated
                LIMIT MAX((SELECT COUNT(*) FROM issue_states_v1) - ?1, 0)
            )",
            [MAX_ENTRIES],
        )
        .ok()?;
    transaction.commit().ok()
}
