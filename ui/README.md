# arka-db-ui

Interfaz de Arka DB en Rust (Leptos CSR → WASM), empaquetada con Trunk y servida dentro de Tauri 2.
Es un workspace de cargo independiente del motor.

```bash
cd ui
trunk serve            # http://127.0.0.1:1420 — dentro de `cargo tauri dev` habla con el motor
trunk build --release
```

## Modo demo (sin Tauri)

En un navegador normal no existe `window.__TAURI_INTERNALS__`, así que todas las llamadas IPC
fallan y las pantallas salen vacías. Para previsualizar o capturar la UI (rediseños, revisiones
visuales, documentación) existe la feature de cargo `demo`, **desactivada por defecto**:

```bash
cd ui
trunk serve --features demo        # abre http://127.0.0.1:1420
trunk build --features demo        # dist/ con el demo incluido
cargo test --features demo         # tests del demo en host
```

Con la feature activa y **sin** Tauri, `src/ipc.rs` deriva cada llamada a `src/ipc/demo.rs`, que
responde dentro del WASM con datos sintéticos tipados con los DTOs reales de `arka-db-contract`:

- 9 conexiones (PostgreSQL, MySQL, MariaDB, SQLite, Redis, SQL Server, MongoDB) en desarrollo,
  test, staging y producción en solo lectura; «ERP heredado» (MariaDB) está caído con error.
- Base `shop` en «Tienda · local» con 41 tablas + 3 vistas y relaciones 1:1, 1:N, N:M y
  autorreferencia; el resto de bases tienen tablas genéricas con FKs.
- Consultas con streaming simulado (fases, sentencias y lotes de 50 filas con timers);
  `SELECT … FROM <tabla inexistente>` produce el caso de error.
- Historial, guardadas, auditoría, salud, consultas del motor, asesor, copias, keyspace Redis,
  ajustes, drivers y asistente.

Dentro de Tauri el demo no interviene aunque se compile con la feature. Un mensaje no simulado
devuelve el error `demo.unsupported`. El estado (favoritos, guardadas, ajustes) vive en memoria
y se pierde al recargar. **Nunca** empaquetes la app con `--features demo`.
