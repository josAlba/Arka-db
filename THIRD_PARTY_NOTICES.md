# Third-Party Notices

Arka DB se distribuye bajo **GPL-3.0** (ver [`LICENSE`](LICENSE)). Este documento registra el código y los datos de
terceros incorporados, su licencia y los cambios realizados.

> **Estado actual (2026-12-06): definición.** Todavía no se ha copiado ni portado código de terceros al repositorio.
> Este archivo se mantiene desde ya para que cualquier reutilización quede registrada antes de entrar en `main`.

## DBeaver Community Edition

- **Proyecto**: DBeaver — Universal Database Manager
- **Repositorio**: <https://github.com/dbeaver/dbeaver>
- **Copyright**: Copyright (C) 2010-2026 DBeaver Corp and others
- **Licencia**: Apache License 2.0 (`LICENSE.md` del proyecto original)
- **Uso previsto en Arka DB**:
  - Portar **datos de dialecto SQL** (palabras clave, funciones, tipos, quoting, escape, comentarios, delimitador,
    palabras no transaccionales, test SQL) desde `PostgreDialect.java`, `MySQLDialect.java`,
    `SQLiteSQLDialect.java` y `BasicSQLDialect`.
  - Portar valores por defecto de motores (puertos, base de datos/usuario por defecto) desde constantes como
    `PostgreConstants`.
  - Usar consultas de introspección/DDL como **referencia**, reescribiéndolas y probándolas contra motores reales.
- **Uso no permitido**: DBeaver PRO, marcas/logos/iconos, código Java/OSGi/JDBC copiado sin adaptación, componentes
  EPL/LGPL incompatibles.
- **Atribución requerida**: conservar la cabecera Apache-2.0 en los archivos derivados, indicar los cambios y enlazar
  a este documento.

## CloudBeaver

- **Proyecto**: CloudBeaver — Cloud Database Manager
- **Repositorio**: <https://github.com/dbeaver/cloudbeaver>
- **Copyright**: Copyright (C) 2020-2026 DBeaver Corp and others
- **Licencia**: Apache License 2.0 (`LICENSE` del proyecto original)
- **Uso previsto en Arka DB**:
  - **Referencia de UX y arquitectura** para SQL editor, data grid, execution plan, DDL viewer, data export/import e IA.
  - **Spike opcional**: vendorizar `@dbeaver/react-data-grid` (y sus dependencias Apache-2.0) si el análisis de
    acoplamiento y licencias lo aprueba. Si se vendoriza, se registrará aquí con archivos y cambios.
- **Uso no permitido**: marcas/logos, código acoplado a su servidor GraphQL/MobX presentado como propio, dependencias
  con licencias incompatibles.
- **Atribución requerida**: conservar cabeceras Apache-2.0, indicar cambios y enlazar a este documento.

## sqlparser (dependencia Rust)

- **Proyecto**: sqlparser-rs
- **Repositorio**: <https://github.com/apache/datafusion-sqlparser-rs>
- **Copyright**: Copyright 2015-2026 The Apache Software Foundation and sqlparser-rs contributors
- **Licencia**: Apache License 2.0
- **Uso en Arka DB**: tokenización de SQL en la UI para resaltado, selector de dialecto y autocompletado.
  No se copia código; se usa como dependencia de `ui/Cargo.toml`.
- **Atribución**: se conserva la licencia Apache-2.0 del crate y se enlaza desde este documento.

## Logos de motores (Simple Icons)

- **Proyecto**: Simple Icons
- **Repositorio**: <https://github.com/simple-icons/simple-icons>
- **Licencia del proyecto**: CC0 1.0 Universal (los SVG se distribuyen sin copyleft).
- **Uso en Arka DB**: iconos de identificación de motores (PostgreSQL, MySQL, MariaDB, SQLite, Redis, InfluxDB y otros)
  en el catálogo y el wizard. Los nombres y logos son **marcas de sus titulares**; se usan solo para identificar el
  producto y no implican afiliación, patrocinio ni endoso.
- **Fallback**: si un motor no tiene icono, se muestran iniciales y color de identidad.
- **Atribución**: se enlaza este documento desde el README; no se copian logos de DBeaver ni de la competencia.

## Compatibilidad de licencias

- **Apache-2.0 → GPL-3.0**: compatible. El código Apache-2.0 incorporado conserva su licencia y avisos; el conjunto
  distribuido por Arka DB sigue siendo GPL-3.0.
- **EPL/LGPL**: no se incorporan sin un análisis específico de compatibilidad con GPL-3.0 y la obligación de
  distribución correspondiente.
- **MIT/BSD/ISC/MPL-2.0**: permitidas por `cargo deny` según la configuración del proyecto.

## Formato de registro de un port

Cuando se incorpore un archivo derivado, añadir una entrada:

```
### <archivo destino>
- Origen: <repo>/<ruta>@<commit o fecha>
- Licencia: Apache-2.0
- Copyright: <titular>
- Cambios: <resumen>
- Autor del port: <nombre>
- Fecha: <YYYY-MM-DD>
```

## Marcas

«DBeaver», «CloudBeaver» y sus logos son marcas de sus titulares. Arka DB no usa ni reclama esas marcas. La marca
«Arka DB» y su logo son propios del proyecto.

## Contacto

Para dudas de licencias o atribución, abre un issue en el repositorio o contacta con el mantenedor.
