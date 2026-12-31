// SPDX-License-Identifier: GPL-3.0-or-later

//! Almacén local de historial, consultas guardadas y auditoría en SQLite (F-11).
//!
//! Las tres tablas viven en el mismo fichero que los perfiles. La migración es aditiva
//! (`CREATE TABLE IF NOT EXISTS`) y la retención se aplica por conexión al registrar.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use crate::local_store;
use arka_db_core::history::application::{
    AuditReader, AuditWriter, ConnectionHistoryPurger, HistoryReader, HistoryWriter,
    SavedQueryReader, SavedQueryWriter,
};
use arka_db_core::history::domain::{
    AuditEntry, AuditFilter, AuditOutcome, AuditPage, AuditRetention, AuditRisk, HistoryFilter,
    HistoryPage, HistoryRetention, QueryHistoryEntry, QueryHistoryState, QueryKind, SavedQuery,
    SavedQueryId,
};
use arka_db_core::query::application::{QueryRecord, QueryRecordState, QueryRecorder, QueryRisk};
use arka_db_core::query::domain::StatementKind;
use arka_db_core::shared::{AppResult, DomainError, Timestamp};
use rusqlite::{params, Connection};

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS query_history (
        id            TEXT PRIMARY KEY,
        connection    TEXT NOT NULL,
        sql_redacted  TEXT NOT NULL,
        started_at    INTEGER NOT NULL,
        duration_ms   INTEGER NOT NULL,
        rows          INTEGER NOT NULL,
        state         TEXT NOT NULL,
        error         TEXT,
        kind          TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_query_history_connection_started
        ON query_history (connection, started_at DESC);
    CREATE TABLE IF NOT EXISTS saved_queries (
        id          TEXT PRIMARY KEY,
        name        TEXT NOT NULL,
        folder      TEXT,
        connection  TEXT,
        sql         TEXT NOT NULL,
        tags        TEXT NOT NULL,
        created_at  INTEGER NOT NULL,
        updated_at  INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_saved_queries_connection
        ON saved_queries (connection, updated_at DESC);
    CREATE TABLE IF NOT EXISTS audit_entries (
        id            TEXT PRIMARY KEY,
        connection    TEXT,
        action        TEXT NOT NULL,
        sql_redacted  TEXT,
        risk          TEXT NOT NULL,
        started_at    INTEGER NOT NULL,
        duration_ms   INTEGER,
        rows          INTEGER,
        outcome       TEXT NOT NULL,
        origin        TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_audit_entries_connection_started
        ON audit_entries (connection, started_at DESC);
    CREATE INDEX IF NOT EXISTS idx_audit_entries_started
        ON audit_entries (started_at DESC, id DESC);
";

/// Registros entre dos podas por número: contar las entradas recorre el índice entero, así que
/// no se hace en cada consulta. La auditoría puede pasarse del máximo como mucho en un 1 %.
fn audit_prune_interval(retention: AuditRetention) -> u32 {
    (retention.max_entries() / 100).max(1)
}

/// Repositorio SQLite de historial, consultas guardadas y auditoría.
pub struct SqliteHistoryRepository {
    connection: Mutex<Connection>,
    retention: HistoryRetention,
    audit_retention: AuditRetention,
    /// Registros de auditoría desde la última poda por número; `None` hasta la primera.
    audit_since_prune: Mutex<Option<u32>>,
}

impl SqliteHistoryRepository {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        Self::open_with_retention(path, HistoryRetention::default())
    }

    pub fn open_with_retention(
        path: impl AsRef<Path>,
        retention: HistoryRetention,
    ) -> AppResult<Self> {
        let connection = local_store::open(path).map_err(|error| storage("open", error))?;
        Self::initialize(connection, retention)
    }

    pub fn in_memory() -> AppResult<Self> {
        Self::in_memory_with(HistoryRetention::default())
    }

    pub fn in_memory_with(retention: HistoryRetention) -> AppResult<Self> {
        let connection = local_store::open_in_memory().map_err(|error| storage("open", error))?;
        Self::initialize(connection, retention)
    }

    fn initialize(connection: Connection, retention: HistoryRetention) -> AppResult<Self> {
        connection
            .execute_batch(SCHEMA)
            .map_err(|error| storage("migrate", error))?;
        Ok(Self {
            connection: Mutex::new(connection),
            retention,
            audit_retention: AuditRetention::default(),
            audit_since_prune: Mutex::new(None),
        })
    }

    /// Cambia la retención de la auditoría (90 días y 50 000 entradas por defecto).
    pub fn with_audit_retention(mut self, retention: AuditRetention) -> Self {
        self.audit_retention = retention;
        self
    }

    /// Poda la auditoría: por antigüedad siempre, porque el índice lo hace inmediato; por número,
    /// en el primer registro tras abrir y después cada [`audit_prune_interval`].
    fn prune_audit(&self, connection: &Connection, now: Timestamp) -> AppResult<()> {
        prune_audit_by_age(connection, now, self.audit_retention)?;
        let mut since = self
            .audit_since_prune
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let recorded = since.map(|count| count.saturating_add(1));
        if recorded.is_some_and(|count| count < audit_prune_interval(self.audit_retention)) {
            *since = recorded;
            return Ok(());
        }
        prune_audit_by_count(connection, self.audit_retention)?;
        *since = Some(0);
        Ok(())
    }

    fn lock(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.connection.lock().map_err(|_| {
            DomainError::new(
                "history.storage",
                "El almacén local del historial no está disponible",
            )
        })
    }
}

fn storage(stage: &str, error: rusqlite::Error) -> DomainError {
    DomainError::new(
        "history.storage",
        "No se pudo leer o escribir el historial local",
    )
    .with_detail("stage", stage)
    .with_detail("cause", error.to_string())
}

fn count(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

fn signed(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[derive(Debug)]
struct HistoryRow {
    id: String,
    connection: String,
    sql_redacted: String,
    started_at: i64,
    duration_ms: i64,
    rows: i64,
    state: String,
    error: Option<String>,
    kind: String,
}

impl HistoryRow {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            connection: row.get(1)?,
            sql_redacted: row.get(2)?,
            started_at: row.get(3)?,
            duration_ms: row.get(4)?,
            rows: row.get(5)?,
            state: row.get(6)?,
            error: row.get(7)?,
            kind: row.get(8)?,
        })
    }

    fn into_entry(self) -> AppResult<QueryHistoryEntry> {
        QueryHistoryEntry::new(
            self.id,
            self.connection,
            self.sql_redacted,
            Timestamp::from_unix_millis(self.started_at),
            count(self.duration_ms),
            count(self.rows),
            QueryHistoryState::parse(&self.state)?,
            self.error,
            QueryKind::parse(&self.kind)?,
        )
    }
}

fn insert_history(connection: &Connection, entry: &QueryHistoryEntry) -> AppResult<()> {
    connection
        .execute(
            "INSERT INTO query_history
                (id, connection, sql_redacted, started_at, duration_ms, rows, state, error, kind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                entry.id(),
                entry.connection(),
                entry.sql_redacted(),
                entry.started_at().as_unix_millis(),
                signed(entry.duration_ms()),
                signed(entry.rows()),
                entry.state().as_str(),
                entry.error(),
                entry.kind().as_str(),
            ],
        )
        .map_err(|error| storage("record-history", error))?;
    Ok(())
}

fn apply_retention(
    connection: &Connection,
    connection_id: &str,
    retention: HistoryRetention,
) -> AppResult<()> {
    connection
        .execute(
            "DELETE FROM query_history
             WHERE connection = ?1
               AND id NOT IN (
                   SELECT id FROM query_history
                   WHERE connection = ?1
                   ORDER BY started_at DESC, id DESC
                   LIMIT ?2
               )",
            params![connection_id, i64::from(retention.max_per_connection())],
        )
        .map_err(|error| storage("retention", error))?;
    Ok(())
}

impl HistoryReader for SqliteHistoryRepository {
    fn page(&self, filter: &HistoryFilter) -> AppResult<HistoryPage> {
        let connection = self.lock()?;
        let limit = i64::from(filter.limit());
        let offset = i64::from(filter.offset());
        let (total, items) = match filter.connection() {
            Some(connection_id) => {
                let total: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM query_history WHERE connection = ?1",
                        [connection_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| storage("count-history", error))?;
                let mut statement = connection
                    .prepare(
                        "SELECT id, connection, sql_redacted, started_at, duration_ms, rows,
                                state, error, kind
                         FROM query_history
                         WHERE connection = ?1
                         ORDER BY started_at DESC, id DESC
                         LIMIT ?2 OFFSET ?3",
                    )
                    .map_err(|error| storage("page-history", error))?;
                let rows = statement
                    .query_map(params![connection_id, limit, offset], HistoryRow::read)
                    .map_err(|error| storage("page-history", error))?;
                (total, collect_history(rows)?)
            }
            None => {
                let total: i64 = connection
                    .query_row("SELECT COUNT(*) FROM query_history", [], |row| row.get(0))
                    .map_err(|error| storage("count-history", error))?;
                let mut statement = connection
                    .prepare(
                        "SELECT id, connection, sql_redacted, started_at, duration_ms, rows,
                                state, error, kind
                         FROM query_history
                         ORDER BY started_at DESC, id DESC
                         LIMIT ?1 OFFSET ?2",
                    )
                    .map_err(|error| storage("page-history", error))?;
                let rows = statement
                    .query_map(params![limit, offset], HistoryRow::read)
                    .map_err(|error| storage("page-history", error))?;
                (total, collect_history(rows)?)
            }
        };
        Ok(HistoryPage::new(items, count(total)))
    }
}

fn collect_history<F>(rows: rusqlite::MappedRows<'_, F>) -> AppResult<Vec<QueryHistoryEntry>>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<HistoryRow>,
{
    let mut items = Vec::new();
    for row in rows {
        let row = row.map_err(|error| storage("page-history", error))?;
        items.push(row.into_entry()?);
    }
    Ok(items)
}

impl HistoryWriter for SqliteHistoryRepository {
    fn record(&self, entry: &QueryHistoryEntry) -> AppResult<()> {
        let connection = self.lock()?;
        insert_history(&connection, entry)?;
        apply_retention(&connection, entry.connection(), self.retention)
    }

    fn clear(&self, connection: Option<&str>) -> AppResult<()> {
        let connection_guard = self.lock()?;
        match connection {
            Some(connection_id) => connection_guard
                .execute(
                    "DELETE FROM query_history WHERE connection = ?1",
                    [connection_id],
                )
                .map(|_| ())
                .map_err(|error| storage("clear-history", error)),
            None => connection_guard
                .execute("DELETE FROM query_history", [])
                .map(|_| ())
                .map_err(|error| storage("clear-history", error)),
        }
    }
}

#[derive(Debug)]
struct SavedQueryRow {
    id: String,
    name: String,
    folder: Option<String>,
    connection: Option<String>,
    sql: String,
    tags: String,
    created_at: i64,
    updated_at: i64,
}

impl SavedQueryRow {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            folder: row.get(2)?,
            connection: row.get(3)?,
            sql: row.get(4)?,
            tags: row.get(5)?,
            created_at: row.get(6)?,
            updated_at: row.get(7)?,
        })
    }

    fn into_query(self) -> AppResult<SavedQuery> {
        let tags: Vec<String> = serde_json::from_str(&self.tags).unwrap_or_default();
        SavedQuery::new(
            SavedQueryId::new(self.id)?,
            self.name,
            self.folder,
            self.connection,
            self.sql,
            tags,
            Timestamp::from_unix_millis(self.created_at),
            Timestamp::from_unix_millis(self.updated_at),
        )
    }
}

impl SavedQueryReader for SqliteHistoryRepository {
    fn list(&self, connection: Option<&str>) -> AppResult<Vec<SavedQuery>> {
        let guard = self.lock()?;
        let mut items = Vec::new();
        match connection {
            Some(connection_id) => {
                let mut statement = guard
                    .prepare(
                        "SELECT id, name, folder, connection, sql, tags, created_at, updated_at
                         FROM saved_queries
                         WHERE connection = ?1
                         ORDER BY updated_at DESC, name ASC",
                    )
                    .map_err(|error| storage("list-saved", error))?;
                let rows = statement
                    .query_map([connection_id], SavedQueryRow::read)
                    .map_err(|error| storage("list-saved", error))?;
                for row in rows {
                    items.push(
                        row.map_err(|error| storage("list-saved", error))?
                            .into_query()?,
                    );
                }
            }
            None => {
                let mut statement = guard
                    .prepare(
                        "SELECT id, name, folder, connection, sql, tags, created_at, updated_at
                         FROM saved_queries
                         ORDER BY updated_at DESC, name ASC",
                    )
                    .map_err(|error| storage("list-saved", error))?;
                let rows = statement
                    .query_map([], SavedQueryRow::read)
                    .map_err(|error| storage("list-saved", error))?;
                for row in rows {
                    items.push(
                        row.map_err(|error| storage("list-saved", error))?
                            .into_query()?,
                    );
                }
            }
        }
        Ok(items)
    }
}

impl SavedQueryWriter for SqliteHistoryRepository {
    fn save(&self, query: &SavedQuery) -> AppResult<()> {
        let tags = serde_json::to_string(query.tags()).map_err(|error| {
            DomainError::new(
                "history.storage",
                "No se pudieron serializar las etiquetas de la consulta",
            )
            .with_detail("cause", error.to_string())
        })?;
        let connection = self.lock()?;
        connection
            .execute(
                "INSERT INTO saved_queries
                    (id, name, folder, connection, sql, tags, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    query.id(),
                    query.name(),
                    query.folder(),
                    query.connection(),
                    query.sql(),
                    tags,
                    query.created_at().as_unix_millis(),
                    query.updated_at().as_unix_millis(),
                ],
            )
            .map(|_| ())
            .map_err(|error| storage("save-query", error))
    }

    fn delete(&self, id: &str) -> AppResult<()> {
        let connection = self.lock()?;
        connection
            .execute("DELETE FROM saved_queries WHERE id = ?1", [id])
            .map(|_| ())
            .map_err(|error| storage("delete-query", error))
    }
}

#[derive(Debug)]
struct AuditRow {
    id: String,
    connection: Option<String>,
    action: String,
    sql_redacted: Option<String>,
    risk: String,
    started_at: i64,
    duration_ms: Option<i64>,
    rows: Option<i64>,
    outcome: String,
    origin: String,
}

impl AuditRow {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            connection: row.get(1)?,
            action: row.get(2)?,
            sql_redacted: row.get(3)?,
            risk: row.get(4)?,
            started_at: row.get(5)?,
            duration_ms: row.get(6)?,
            rows: row.get(7)?,
            outcome: row.get(8)?,
            origin: row.get(9)?,
        })
    }

    fn into_entry(self) -> AppResult<AuditEntry> {
        AuditEntry::new(
            self.id,
            self.connection,
            self.action,
            self.sql_redacted,
            AuditRisk::parse(&self.risk)?,
            Timestamp::from_unix_millis(self.started_at),
            self.duration_ms.and_then(|value| u64::try_from(value).ok()),
            self.rows.and_then(|value| u64::try_from(value).ok()),
            AuditOutcome::parse(&self.outcome)?,
            self.origin,
        )
    }
}

fn insert_audit(connection: &Connection, entry: &AuditEntry) -> AppResult<()> {
    connection
        .execute(
            "INSERT INTO audit_entries
                (id, connection, action, sql_redacted, risk, started_at, duration_ms, rows,
                 outcome, origin)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                entry.id(),
                entry.connection(),
                entry.action(),
                entry.sql_redacted(),
                entry.risk().as_str(),
                entry.started_at().as_unix_millis(),
                entry.duration_ms().map(signed),
                entry.rows().map(signed),
                entry.outcome().as_str(),
                entry.origin(),
            ],
        )
        .map(|_| ())
        .map_err(|error| storage("record-audit", error))
}

impl AuditReader for SqliteHistoryRepository {
    fn page(&self, filter: &AuditFilter) -> AppResult<AuditPage> {
        let connection = self.lock()?;
        let limit = i64::from(filter.limit());
        let offset = i64::from(filter.offset());
        let (total, items) = match filter.connection() {
            Some(connection_id) => {
                let total: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM audit_entries WHERE connection = ?1",
                        [connection_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| storage("count-audit", error))?;
                let mut statement = connection
                    .prepare(
                        "SELECT id, connection, action, sql_redacted, risk, started_at,
                                duration_ms, rows, outcome, origin
                         FROM audit_entries
                         WHERE connection = ?1
                         ORDER BY started_at DESC, id DESC
                         LIMIT ?2 OFFSET ?3",
                    )
                    .map_err(|error| storage("page-audit", error))?;
                let rows = statement
                    .query_map(params![connection_id, limit, offset], AuditRow::read)
                    .map_err(|error| storage("page-audit", error))?;
                (total, collect_audit(rows)?)
            }
            None => {
                let total: i64 = connection
                    .query_row("SELECT COUNT(*) FROM audit_entries", [], |row| row.get(0))
                    .map_err(|error| storage("count-audit", error))?;
                let mut statement = connection
                    .prepare(
                        "SELECT id, connection, action, sql_redacted, risk, started_at,
                                duration_ms, rows, outcome, origin
                         FROM audit_entries
                         ORDER BY started_at DESC, id DESC
                         LIMIT ?1 OFFSET ?2",
                    )
                    .map_err(|error| storage("page-audit", error))?;
                let rows = statement
                    .query_map(params![limit, offset], AuditRow::read)
                    .map_err(|error| storage("page-audit", error))?;
                (total, collect_audit(rows)?)
            }
        };
        Ok(AuditPage::new(items, count(total)))
    }
}

fn collect_audit<F>(rows: rusqlite::MappedRows<'_, F>) -> AppResult<Vec<AuditEntry>>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<AuditRow>,
{
    let mut items = Vec::new();
    for row in rows {
        let row = row.map_err(|error| storage("page-audit", error))?;
        items.push(row.into_entry()?);
    }
    Ok(items)
}

impl AuditWriter for SqliteHistoryRepository {
    fn record(&self, entry: &AuditEntry) -> AppResult<()> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| storage("record-audit", error))?;
        insert_audit(&transaction, entry)?;
        self.prune_audit(&transaction, entry.started_at())?;
        transaction
            .commit()
            .map_err(|error| storage("record-audit", error))
    }
}

impl ConnectionHistoryPurger for SqliteHistoryRepository {
    fn purge_connection(&self, connection_id: &str) -> AppResult<()> {
        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| storage("purge", error))?;
        for sql in [
            "DELETE FROM query_history WHERE connection = ?1",
            "DELETE FROM audit_entries WHERE connection = ?1",
        ] {
            transaction
                .execute(sql, [connection_id])
                .map_err(|error| storage("purge", error))?;
        }
        transaction
            .commit()
            .map_err(|error| storage("purge", error))
    }
}

/// Poda por antigüedad, relativa a la entrada recién registrada (#68).
fn prune_audit_by_age(
    connection: &Connection,
    now: Timestamp,
    retention: AuditRetention,
) -> AppResult<()> {
    connection
        .execute(
            "DELETE FROM audit_entries WHERE started_at < ?1",
            [retention.cutoff(now).as_unix_millis()],
        )
        .map_err(|error| storage("audit-retention", error))?;
    Ok(())
}

/// Poda por número total: borra desde la primera entrada que ya no cabe (#68).
fn prune_audit_by_count(connection: &Connection, retention: AuditRetention) -> AppResult<()> {
    connection
        .execute(
            "DELETE FROM audit_entries
             WHERE (started_at, id) <= (
                 SELECT started_at, id FROM audit_entries
                 ORDER BY started_at DESC, id DESC
                 LIMIT 1 OFFSET ?1
             )",
            [i64::from(retention.max_entries())],
        )
        .map_err(|error| storage("audit-retention", error))?;
    Ok(())
}

impl QueryRecorder for SqliteHistoryRepository {
    fn record(&self, record: &QueryRecord) -> AppResult<()> {
        let history = QueryHistoryEntry::new(
            uuid::Uuid::new_v4().to_string(),
            record.connection.clone(),
            record.sql_redacted.clone(),
            record.started_at,
            record.duration_ms,
            record.rows,
            history_state(record.state),
            record.error.clone(),
            query_kind(record.kind),
        )?;
        let audit = AuditEntry::new(
            uuid::Uuid::new_v4().to_string(),
            Some(record.connection.clone()),
            "query.execute",
            Some(record.sql_redacted.clone()),
            audit_risk(record.risk),
            record.started_at,
            Some(record.duration_ms),
            Some(record.rows),
            audit_outcome(record.state),
            "query",
        )?;

        let mut connection = self.lock()?;
        let transaction = connection
            .transaction()
            .map_err(|error| storage("record", error))?;
        insert_history(&transaction, &history)?;
        apply_retention(&transaction, history.connection(), self.retention)?;
        insert_audit(&transaction, &audit)?;
        self.prune_audit(&transaction, audit.started_at())?;
        transaction
            .commit()
            .map_err(|error| storage("record", error))
    }
}

fn query_kind(kind: StatementKind) -> QueryKind {
    match kind {
        StatementKind::Select => QueryKind::Select,
        StatementKind::Insert => QueryKind::Insert,
        StatementKind::Update => QueryKind::Update,
        StatementKind::Delete => QueryKind::Delete,
        StatementKind::Ddl => QueryKind::Ddl,
        StatementKind::Other => QueryKind::Other,
    }
}

fn history_state(state: QueryRecordState) -> QueryHistoryState {
    match state {
        QueryRecordState::Ok => QueryHistoryState::Ok,
        QueryRecordState::Error => QueryHistoryState::Error,
        QueryRecordState::Cancelled => QueryHistoryState::Cancelled,
    }
}

fn audit_risk(risk: QueryRisk) -> AuditRisk {
    match risk {
        QueryRisk::Read => AuditRisk::Read,
        QueryRisk::Write => AuditRisk::Write,
        QueryRisk::Destructive => AuditRisk::Destructive,
    }
}

fn audit_outcome(state: QueryRecordState) -> AuditOutcome {
    match state {
        QueryRecordState::Ok => AuditOutcome::Success,
        QueryRecordState::Error => AuditOutcome::Error,
        QueryRecordState::Cancelled => AuditOutcome::Cancelled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use arka_db_core::history::application::{AuditReader, HistoryReader, SavedQueryReader};
    use arka_db_core::query::application::{
        QueryRecord, QueryRecordState, QueryRecorder, QueryRisk,
    };

    fn history_entry(id: &str, connection: &str, started_at: i64) -> QueryHistoryEntry {
        QueryHistoryEntry::new(
            id,
            connection,
            "SELECT * FROM customers WHERE id = ?",
            Timestamp::from_unix_millis(started_at),
            12,
            3,
            QueryHistoryState::Ok,
            None,
            QueryKind::Select,
        )
        .expect("entrada")
    }

    fn saved_query(id: &str, name: &str, connection: Option<&str>) -> SavedQuery {
        SavedQuery::new(
            SavedQueryId::new(id).expect("id"),
            name,
            Some("Ventas".to_owned()),
            connection.map(str::to_owned),
            "SELECT * FROM customers",
            vec!["crm".to_owned(), "clientes".to_owned()],
            Timestamp::from_unix_millis(10),
            Timestamp::from_unix_millis(20),
        )
        .expect("consulta")
    }

    fn audit_entry(id: &str, connection: Option<&str>, started_at: i64) -> AuditEntry {
        AuditEntry::new(
            id,
            connection.map(str::to_owned),
            "query.execute",
            Some("DELETE FROM customers WHERE id = ?".to_owned()),
            AuditRisk::Destructive,
            Timestamp::from_unix_millis(started_at),
            Some(40),
            Some(1),
            AuditOutcome::Success,
            "query",
        )
        .expect("entrada")
    }

    fn filter(connection: Option<&str>) -> HistoryFilter {
        HistoryFilter::new(connection.map(str::to_owned), 50, 0)
    }

    #[test]
    fn f_11_1_history_record_waits_for_a_concurrent_writer_of_the_local_store() {
        use crate::local_store::tests::{hold_write_lock, journal_mode, temp_store};

        let path = temp_store("history-concurrent");
        let repository = SqliteHistoryRepository::open(&path).expect("almacén");

        assert_eq!(journal_mode(&path), "wal");
        let blocker = hold_write_lock(&path, std::time::Duration::from_millis(200));
        let recorded = HistoryWriter::record(&repository, &history_entry("h-1", "conn-1", 1_000));
        blocker.join().expect("bloqueador");

        recorded.expect("sin database is locked");
    }

    #[test]
    fn f_11_1_history_round_trips_and_pages_by_connection() {
        let repository = SqliteHistoryRepository::in_memory().expect("almacén");
        HistoryWriter::record(&repository, &history_entry("h-1", "conn-1", 1_000))
            .expect("registro");
        HistoryWriter::record(&repository, &history_entry("h-2", "conn-1", 2_000))
            .expect("registro");
        HistoryWriter::record(&repository, &history_entry("h-3", "conn-2", 3_000))
            .expect("registro");

        let page = HistoryReader::page(&repository, &filter(Some("conn-1"))).expect("página");
        assert_eq!(page.total(), 2);
        assert_eq!(page.items().len(), 2);
        assert_eq!(page.items()[0].id(), "h-2");
        assert_eq!(page.items()[0].started_at().as_unix_millis(), 2_000);
        assert_eq!(page.items()[0].state(), QueryHistoryState::Ok);
        assert_eq!(page.items()[0].kind(), QueryKind::Select);
        assert_eq!(
            page.items()[0].sql_redacted(),
            "SELECT * FROM customers WHERE id = ?"
        );

        let all = HistoryReader::page(&repository, &filter(None)).expect("página global");
        assert_eq!(all.total(), 3);
        assert_eq!(all.items()[0].id(), "h-3");
    }

    #[test]
    fn f_11_1_history_retention_keeps_the_newest_entries_per_connection() {
        let repository =
            SqliteHistoryRepository::in_memory_with(HistoryRetention::new(2).expect("retención"))
                .expect("almacén");
        for (id, started_at) in [("h-1", 1_000), ("h-2", 2_000), ("h-3", 3_000)] {
            HistoryWriter::record(&repository, &history_entry(id, "conn-1", started_at))
                .expect("registro");
        }

        let page = HistoryReader::page(&repository, &filter(Some("conn-1"))).expect("página");
        assert_eq!(page.total(), 2);
        assert_eq!(
            page.items()
                .iter()
                .map(QueryHistoryEntry::id)
                .collect::<Vec<_>>(),
            ["h-3", "h-2"]
        );
    }

    #[test]
    fn f_11_1_clear_history_removes_one_connection_or_everything() {
        let repository = SqliteHistoryRepository::in_memory().expect("almacén");
        HistoryWriter::record(&repository, &history_entry("h-1", "conn-1", 1_000))
            .expect("registro");
        HistoryWriter::record(&repository, &history_entry("h-2", "conn-2", 2_000))
            .expect("registro");

        HistoryWriter::clear(&repository, Some("conn-1")).expect("borrado parcial");
        let page = HistoryReader::page(&repository, &filter(None)).expect("página");
        assert_eq!(page.total(), 1);
        assert_eq!(page.items()[0].id(), "h-2");

        HistoryWriter::clear(&repository, None).expect("borrado total");
        assert_eq!(
            HistoryReader::page(&repository, &filter(None))
                .expect("página")
                .total(),
            0
        );
    }

    #[test]
    fn f_11_2_saved_queries_round_trip_and_delete() {
        let repository = SqliteHistoryRepository::in_memory().expect("almacén");
        let query = saved_query("q-1", "Clientes", Some("conn-1"));
        SavedQueryWriter::save(&repository, &query).expect("guardar");

        let listed = SavedQueryReader::list(&repository, Some("conn-1")).expect("listar");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0], query);
        assert_eq!(listed[0].tags(), ["crm", "clientes"]);
        assert!(SavedQueryReader::list(&repository, Some("conn-2"))
            .expect("listar")
            .is_empty());

        SavedQueryWriter::delete(&repository, "q-1").expect("borrar");
        assert!(SavedQueryReader::list(&repository, None)
            .expect("listar")
            .is_empty());
    }

    #[test]
    fn f_11_3_audit_round_trips_and_pages() {
        let repository = SqliteHistoryRepository::in_memory().expect("almacén");
        AuditWriter::record(&repository, &audit_entry("a-1", Some("conn-1"), 1_000))
            .expect("registro");
        AuditWriter::record(&repository, &audit_entry("a-2", Some("conn-1"), 2_000))
            .expect("registro");
        AuditWriter::record(&repository, &audit_entry("a-3", Some("conn-2"), 3_000))
            .expect("registro");

        let page = AuditReader::page(
            &repository,
            &AuditFilter::new(Some("conn-1".to_owned()), 10, 0),
        )
        .expect("página");
        assert_eq!(page.total(), 2);
        assert_eq!(page.items()[0].id(), "a-2");
        assert_eq!(page.items()[0].risk(), AuditRisk::Destructive);
        assert_eq!(page.items()[0].outcome(), AuditOutcome::Success);
        assert_eq!(page.items()[0].origin(), "query");
        assert_eq!(
            page.items()[0].sql_redacted(),
            Some("DELETE FROM customers WHERE id = ?")
        );
    }

    fn audit_ids(repository: &SqliteHistoryRepository) -> Vec<String> {
        AuditReader::page(repository, &AuditFilter::new(None, 100, 0))
            .expect("página")
            .items()
            .iter()
            .map(|entry| entry.id().to_owned())
            .collect()
    }

    const DAY: i64 = 86_400_000;

    #[test]
    fn f_11_3_issue_68_audit_is_pruned_by_age_and_by_count() {
        let repository = SqliteHistoryRepository::in_memory()
            .expect("almacén")
            .with_audit_retention(AuditRetention::new(90, 3).expect("retención"));
        AuditWriter::record(&repository, &audit_entry("old", Some("conn-1"), DAY))
            .expect("registro");
        AuditWriter::record(&repository, &audit_entry("a-1", Some("conn-1"), 95 * DAY))
            .expect("registro");
        assert_eq!(audit_ids(&repository), ["a-1"], "más de 90 días se poda");

        for (id, day) in [("a-2", 96), ("a-3", 97), ("a-4", 98)] {
            AuditWriter::record(&repository, &audit_entry(id, Some("conn-2"), day * DAY))
                .expect("registro");
        }
        assert_eq!(
            audit_ids(&repository),
            ["a-4", "a-3", "a-2"],
            "solo se conservan las más recientes"
        );
    }

    #[test]
    fn f_11_3_audit_is_pruned_by_count_periodically_and_when_opening() {
        let path = crate::local_store::tests::temp_store("audit-prune");
        let open = || {
            SqliteHistoryRepository::open(&path)
                .expect("almacén")
                .with_audit_retention(AuditRetention::new(90, 200).expect("retención"))
        };
        let total = |repository: &SqliteHistoryRepository| {
            AuditReader::page(repository, &AuditFilter::new(None, 1, 0))
                .expect("página")
                .total()
        };
        let record = |repository: &SqliteHistoryRepository, index: i64| {
            let entry = audit_entry(&format!("a-{index}"), None, DAY + index);
            AuditWriter::record(repository, &entry).expect("registro");
        };

        let repository = open();
        for index in 0..202 {
            record(&repository, index);
            assert!(total(&repository) <= 201, "nunca se pasa más de un 1 %");
        }
        assert_eq!(total(&repository), 201, "no se cuenta en cada registro");
        drop(repository);

        let repository = open();
        record(&repository, 202);
        assert_eq!(total(&repository), 200, "abrir y registrar pone al día");
    }

    #[test]
    fn f_11_3_audit_retention_uses_the_date_index() {
        let repository = SqliteHistoryRepository::in_memory().expect("almacén");
        let connection = repository.lock().expect("conexión");
        let plan: String = connection
            .query_row(
                "EXPLAIN QUERY PLAN DELETE FROM audit_entries WHERE started_at < 1",
                [],
                |row| row.get(3),
            )
            .expect("plan");
        assert!(plan.contains("idx_audit_entries_started"), "{plan}");
    }

    #[test]
    fn f_11_3_issue_68_purging_a_connection_removes_its_history_and_audit() {
        let repository = SqliteHistoryRepository::in_memory().expect("almacén");
        HistoryWriter::record(&repository, &history_entry("h-1", "conn-1", 1_000))
            .expect("registro");
        HistoryWriter::record(&repository, &history_entry("h-2", "conn-2", 2_000))
            .expect("registro");
        AuditWriter::record(&repository, &audit_entry("a-1", Some("conn-1"), 1_000))
            .expect("registro");
        AuditWriter::record(&repository, &audit_entry("a-2", Some("conn-2"), 2_000))
            .expect("registro");

        ConnectionHistoryPurger::purge_connection(&repository, "conn-1").expect("purga");

        let history = HistoryReader::page(&repository, &filter(None)).expect("historial");
        assert_eq!(
            history
                .items()
                .iter()
                .map(QueryHistoryEntry::id)
                .collect::<Vec<_>>(),
            ["h-2"]
        );
        assert_eq!(audit_ids(&repository), ["a-2"]);
    }

    #[test]
    fn f_11_1_query_recorder_writes_redacted_history_and_audit() {
        let repository = SqliteHistoryRepository::in_memory().expect("almacén");
        QueryRecorder::record(
            &repository,
            &QueryRecord {
                connection: "conn-1".to_owned(),
                sql_redacted: "SELECT * FROM users WHERE name = '?'".to_owned(),
                started_at: Timestamp::from_unix_millis(1_700),
                duration_ms: 35,
                rows: 4,
                state: QueryRecordState::Ok,
                error: None,
                kind: StatementKind::Select,
                risk: QueryRisk::Read,
            },
        )
        .expect("registro");

        let history = HistoryReader::page(&repository, &filter(Some("conn-1"))).expect("historial");
        assert_eq!(history.total(), 1);
        assert_eq!(history.items()[0].rows(), 4);
        assert_eq!(
            history.items()[0].sql_redacted(),
            "SELECT * FROM users WHERE name = '?'"
        );

        let audit = AuditReader::page(
            &repository,
            &AuditFilter::new(Some("conn-1".to_owned()), 10, 0),
        )
        .expect("auditoría");
        assert_eq!(audit.total(), 1);
        assert_eq!(audit.items()[0].action(), "query.execute");
        assert_eq!(audit.items()[0].origin(), "query");
        assert_eq!(audit.items()[0].risk(), AuditRisk::Read);
        assert_eq!(audit.items()[0].outcome(), AuditOutcome::Success);
    }
}
