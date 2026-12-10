// SPDX-License-Identifier: GPL-3.0-or-later

//! Apertura común del almacén local SQLite (#43).
//!
//! Perfiles, historial y ajustes abren conexiones independientes al mismo fichero y los comandos Tauri corren en
//! paralelo. Cada conexión de fichero se abre con:
//! - `journal_mode = WAL`: los lectores no bloquean al escritor y viceversa;
//! - `busy_timeout = 5000 ms`: un escritor espera al otro en vez de fallar al instante con `SQLITE_BUSY`;
//! - `synchronous = NORMAL`: durabilidad suficiente con WAL y menos `fsync`;
//! - `foreign_keys = ON`.

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;

/// Tiempo máximo que una escritura espera a que otra conexión libere el fichero.
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_millis(5_000);

/// Abre el fichero del almacén local con los PRAGMA de concurrencia aplicados.
pub(crate) fn open(path: impl AsRef<Path>) -> rusqlite::Result<Connection> {
    let connection = Connection::open(path)?;
    configure(&connection)?;
    Ok(connection)
}

/// Abre un almacén en memoria (tests); WAL no aplica, pero sí el resto de PRAGMA.
pub(crate) fn open_in_memory() -> rusqlite::Result<Connection> {
    let connection = Connection::open_in_memory()?;
    configure(&connection)?;
    Ok(connection)
}

fn configure(connection: &Connection) -> rusqlite::Result<()> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;",
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    pub(crate) fn temp_store(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("arka-almacen-{}-{name}.sqlite", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        path
    }

    /// Modo de diario persistido en el fichero, leído con una conexión cruda.
    pub(crate) fn journal_mode(path: &Path) -> String {
        Connection::open(path)
            .expect("abrir")
            .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .expect("journal_mode")
            .to_lowercase()
    }

    /// Mantiene una transacción de escritura abierta en otra conexión durante `hold` y la libera después.
    /// Devuelve cuando el bloqueo ya está tomado.
    pub(crate) fn hold_write_lock(path: &Path, hold: Duration) -> thread::JoinHandle<()> {
        let path = path.to_path_buf();
        let (ready, locked) = mpsc::channel();
        let handle = thread::spawn(move || {
            let connection = open(&path).expect("abrir bloqueador");
            connection
                .execute_batch("BEGIN IMMEDIATE; CREATE TABLE IF NOT EXISTS lock_probe (x);")
                .expect("bloquear");
            ready.send(()).expect("avisar");
            thread::sleep(hold);
            connection.execute_batch("COMMIT;").expect("liberar");
        });
        locked.recv().expect("bloqueo tomado");
        handle
    }

    #[test]
    fn local_store_uses_wal_and_a_busy_timeout() {
        let path = temp_store("pragmas");
        let connection = open(&path).expect("abrir");

        let mode: String = connection
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .expect("journal_mode");
        let timeout: i64 = connection
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("busy_timeout");
        let foreign_keys: i64 = connection
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("foreign_keys");

        assert_eq!(mode.to_lowercase(), "wal");
        assert_eq!(timeout, 5_000);
        assert_eq!(foreign_keys, 1);
    }

    #[test]
    fn local_store_waits_for_a_concurrent_writer_instead_of_failing_as_locked() {
        let path = temp_store("concurrent");
        let writer = open(&path).expect("abrir");
        writer
            .execute_batch("CREATE TABLE notes (body TEXT NOT NULL);")
            .expect("tabla");

        let blocker = hold_write_lock(&path, Duration::from_millis(200));
        let inserted = writer.execute("INSERT INTO notes (body) VALUES ('hola')", []);
        blocker.join().expect("bloqueador");

        assert_eq!(inserted.expect("sin database is locked"), 1);
    }
}
