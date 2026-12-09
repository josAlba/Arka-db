// SPDX-License-Identifier: GPL-3.0-or-later

//! Logos oficiales de motor (Simple Icons, CC0), embebidos en el binario.
//!
//! Los SVG son estáticos y de confianza: se pintan inline con `inner_html` dentro de un
//! contenedor `aria-hidden`, y el nombre del motor siempre queda como texto visible al lado.
//! Los motores sin logo o las conexiones con icono propio conservan el monograma.

use arka_db_contract::connection::EngineKindDto;
use leptos::prelude::*;

/// SVG del motor del contrato, si existe.
pub fn engine_logo(engine: EngineKindDto) -> Option<&'static str> {
    match engine {
        EngineKindDto::Postgres => Some(include_str!("../../assets/logos/postgresql.svg")),
        EngineKindDto::Mysql => Some(include_str!("../../assets/logos/mysql.svg")),
        EngineKindDto::Mariadb => Some(include_str!("../../assets/logos/mariadb.svg")),
        EngineKindDto::Sqlite => Some(include_str!("../../assets/logos/sqlite.svg")),
        EngineKindDto::Redis => Some(include_str!("../../assets/logos/redis.svg")),
        EngineKindDto::Sqlserver => Some(include_str!("../../assets/logos/microsoftsqlserver.svg")),
        EngineKindDto::Mongodb => Some(include_str!("../../assets/logos/mongodb.svg")),
        EngineKindDto::Influxdb => Some(include_str!("../../assets/logos/influxdb.svg")),
    }
}

/// SVG del catálogo de drivers. Acepta los ids del registro y sus alias habituales.
///
/// Los ids sin logo (o desconocidos) devuelven `None` para que la UI use sus iniciales.
pub fn driver_logo(id: &str) -> Option<&'static str> {
    let svg = match id.trim().to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => include_str!("../../assets/logos/postgresql.svg"),
        "mysql" => include_str!("../../assets/logos/mysql.svg"),
        "mariadb" => include_str!("../../assets/logos/mariadb.svg"),
        "sqlite" => include_str!("../../assets/logos/sqlite.svg"),
        "redis" => include_str!("../../assets/logos/redis.svg"),
        "influxdb" => include_str!("../../assets/logos/influxdb.svg"),
        "sqlserver" | "mssql" => include_str!("../../assets/logos/microsoftsqlserver.svg"),
        "mongodb" => include_str!("../../assets/logos/mongodb.svg"),
        "cockroachdb" | "cockroach" => include_str!("../../assets/logos/cockroachlabs.svg"),
        "timescaledb" | "timescale" => include_str!("../../assets/logos/timescale.svg"),
        "redshift" | "amazonredshift" => include_str!("../../assets/logos/amazonredshift.svg"),
        "tidb" => include_str!("../../assets/logos/tidb.svg"),
        "oceanbase" => include_str!("../../assets/logos/oceanbase.svg"),
        "singlestore" => include_str!("../../assets/logos/singlestore.svg"),
        "planetscale" => include_str!("../../assets/logos/planetscale.svg"),
        "duckdb" => include_str!("../../assets/logos/duckdb.svg"),
        "clickhouse" => include_str!("../../assets/logos/clickhouse.svg"),
        "cassandra" | "apachecassandra" => include_str!("../../assets/logos/apachecassandra.svg"),
        "scylla" | "scylladb" => include_str!("../../assets/logos/scylladb.svg"),
        "couchbase" => include_str!("../../assets/logos/couchbase.svg"),
        "elasticsearch" => include_str!("../../assets/logos/elasticsearch.svg"),
        "neo4j" => include_str!("../../assets/logos/neo4j.svg"),
        _ => return None,
    };
    Some(svg)
}

/// Logo inline. El SVG es estático y de confianza; el contenedor es `aria-hidden` y el
/// nombre accesible lo aporta el texto que lo acompaña.
#[component]
pub fn Logo(
    svg: Option<&'static str>,
    #[prop(default = 20)] size: u32,
    #[prop(default = "engine-logo")] class: &'static str,
    #[prop(default = String::new())] color: String,
) -> impl IntoView {
    let style = if color.is_empty() {
        format!("--logo-size:{size}px")
    } else {
        format!("--logo-size:{size}px;color:{color}")
    };
    view! {
        <span class=class aria-hidden="true" style=style inner_html=svg.unwrap_or_default()></span>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_19_4_every_contract_engine_has_a_logo() {
        for engine in [
            EngineKindDto::Postgres,
            EngineKindDto::Mysql,
            EngineKindDto::Mariadb,
            EngineKindDto::Sqlite,
            EngineKindDto::Redis,
            EngineKindDto::Sqlserver,
            EngineKindDto::Mongodb,
            EngineKindDto::Influxdb,
        ] {
            let svg = engine_logo(engine).unwrap_or_else(|| panic!("falta el logo de {engine:?}"));
            assert!(
                svg.trim_start().starts_with("<svg"),
                "{engine:?} no es un SVG"
            );
            assert!(
                svg.contains("viewBox=\"0 0 24 24\""),
                "{engine:?} sin viewBox"
            );
            assert!(svg.len() > 200, "{engine:?} tiene un SVG vacío");
        }
    }

    #[test]
    fn f_19_4_catalog_driver_ids_map_to_their_official_logos() {
        let pairs = [
            ("postgres", "PostgreSQL"),
            ("postgresql", "PostgreSQL"),
            ("mysql", "MySQL"),
            ("mariadb", "MariaDB"),
            ("sqlite", "SQLite"),
            ("redis", "Redis"),
            ("sqlserver", "Microsoft SQL Server"),
            ("mongodb", "MongoDB"),
            ("cockroachdb", "Cockroach Labs"),
            ("timescaledb", "Timescale"),
            ("redshift", "Amazon Redshift"),
            ("tidb", "TiDB"),
            ("oceanbase", "OceanBase"),
            ("singlestore", "SingleStore"),
            ("planetscale", "PlanetScale"),
            ("duckdb", "DuckDB"),
            ("clickhouse", "ClickHouse"),
            ("cassandra", "Apache Cassandra"),
            ("scylla", "ScyllaDB"),
            ("couchbase", "Couchbase"),
            ("elasticsearch", "Elasticsearch"),
            ("neo4j", "Neo4j"),
        ];
        for (id, title) in pairs {
            let svg = driver_logo(id).unwrap_or_else(|| panic!("falta el logo de {id}"));
            assert!(svg.contains(title), "{id} no apunta al logo de {title}");
        }
    }

    #[test]
    fn f_19_4_unknown_drivers_fall_back_to_initials() {
        assert_eq!(driver_logo("nope"), None);
        assert_eq!(driver_logo(""), None);
        assert_eq!(driver_logo("   "), None);
        // Simple Icons no publica estos motores: la UI usa sus iniciales.
        assert_eq!(driver_logo("greenplum"), None);
        assert_eq!(driver_logo("questdb"), None);
        assert_eq!(driver_logo("yugabytedb"), None);
        assert!(driver_logo("  REDIS  ").is_some());
    }
}
