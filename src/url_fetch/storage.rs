//! Best-effort persistence in a table separate from model decisions.
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::cache::Observation;

fn key(url: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(url.as_bytes()))
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    crate::cache_directory::enable_wal(&connection)?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS url_fetches_v1 (
             key TEXT PRIMARY KEY, value TEXT NOT NULL, updated INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS url_fetches_v1_updated ON url_fetches_v1(updated);",
    )?;
    Ok(connection)
}

pub(super) async fn read(path: &Path, url: &str) -> Option<Observation> {
    let path = path.to_owned();
    let key = key(url);
    tokio::task::spawn_blocking(move || {
        // A first read should not create a database or its directory.
        if !path.is_file() {
            return None;
        }
        let connection = connect(&path).ok()?;
        let value: Option<String> = connection
            .query_row(
                "SELECT value FROM url_fetches_v1 WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .ok()?;
        serde_json::from_str(&value?).ok()
    })
    .await
    .ok()
    .flatten()
}

pub(super) async fn write(
    database: &crate::cache_directory::Database,
    url: &str,
    observation: Observation,
) {
    let database = database.clone();
    let key = key(url);
    // Cache I/O cannot turn a completed retrieval into a transport failure.
    let _ =
        tokio::task::spawn_blocking(move || write_blocking(&database, &key, &observation)).await;
}

fn write_blocking(
    database: &crate::cache_directory::Database,
    key: &str,
    observation: &Observation,
) -> Option<()> {
    database.prepare().ok()?;
    let path = &database.path;
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let value = serde_json::to_string(observation).ok()?;
    let mut connection = connect(path).ok()?;
    let transaction = connection.transaction().ok()?;
    transaction
        .execute(
            "INSERT OR REPLACE INTO url_fetches_v1 (key, value, updated) VALUES (?1, ?2, ?3)",
            params![key, value, now],
        )
        .ok()?;
    transaction
        .execute(
            "DELETE FROM url_fetches_v1 WHERE updated <= ?1",
            [now - 31_536_000],
        )
        .ok()?;
    transaction
        .execute(
            "DELETE FROM url_fetches_v1 WHERE key IN (
            SELECT key FROM url_fetches_v1 ORDER BY updated
            LIMIT MAX((SELECT COUNT(*) FROM url_fetches_v1) - 100000, 0)
        )",
            [],
        )
        .ok()?;
    transaction.commit().ok()
}
