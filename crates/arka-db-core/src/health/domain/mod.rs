// SPDX-License-Identifier: GPL-3.0-or-later

//! Dominio de salud: snapshot, consultas del motor y redacción de SQL.

mod model;
mod redact;

pub use model::{
    CacheStats, ConnectionStats, HealthSnapshot, HealthStatus, IndexUsage, LockInfo, MetricGap,
    MetricGapReason, QueryActivity, QueryStat, QueryStatOrder, QueryStatPage, QueryStatSource,
    QueryStatsFilter, SizeScope, SizeStat, TableUsage,
};
pub use redact::redact_sql;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::Timestamp;

    #[test]
    fn f_15_1_cache_stats_validate_the_ratio_and_derive_it_from_blocks() {
        assert_eq!(
            CacheStats::new(1.2, 1, 0).unwrap_err().code(),
            "health.invalid-cache-ratio"
        );
        assert_eq!(
            CacheStats::new(f64::NAN, 1, 0).unwrap_err().code(),
            "health.invalid-cache-ratio"
        );

        let cache = CacheStats::from_blocks(90, 10).expect("proporción válida");
        assert!((cache.hit_ratio() - 0.9).abs() < f64::EPSILON);
        assert_eq!(cache.blocks_hit(), 90);
        assert_eq!(cache.blocks_read(), 10);
        assert_eq!(
            CacheStats::from_blocks(0, 0)
                .expect("sin lecturas")
                .hit_ratio(),
            0.0
        );
    }

    #[test]
    fn f_15_1_size_and_lock_need_a_name_and_a_mode() {
        assert_eq!(
            SizeStat::new(SizeScope::Table, "  ", 1, None)
                .unwrap_err()
                .code(),
            "health.invalid-size"
        );
        assert_eq!(
            LockInfo::new(1, None, None, " ", true, None, None)
                .unwrap_err()
                .code(),
            "health.invalid-lock"
        );
    }

    #[test]
    fn f_15_2_query_stat_derives_the_mean_and_rejects_negative_times() {
        let stat = QueryStat::new(
            "fp",
            "SELECT '?'",
            4,
            40.0,
            None,
            30.0,
            10,
            Some("arka".to_owned()),
            Some("shop".to_owned()),
            Some(Timestamp::from_unix_millis(1)),
            Some(Timestamp::from_unix_millis(2)),
            QueryStatSource::Statements,
        )
        .expect("consulta válida");

        assert!((stat.mean_ms() - 10.0).abs() < f64::EPSILON);
        assert_eq!(stat.source(), QueryStatSource::Statements);
        assert_eq!(
            QueryStat::new(
                "fp",
                "sql",
                1,
                -1.0,
                None,
                0.0,
                0,
                None,
                None,
                None,
                None,
                QueryStatSource::Activity
            )
            .unwrap_err()
            .code(),
            "health.invalid-query-stat"
        );
    }

    #[test]
    fn f_21_1_table_and_index_usage_validate_names_and_expose_the_leading_column() {
        let index = IndexUsage::new(
            "orders_customer_id_idx",
            vec!["customer_id".to_owned()],
            0,
            false,
        )
        .expect("índice válido");
        assert_eq!(index.leading_column(), Some("customer_id"));
        assert_eq!(index.scans(), 0);
        assert!(!index.unique());

        let usage = TableUsage::new("public", "orders", 1200, 30_000, 200, vec![index])
            .expect("tabla válida");
        assert_eq!(usage.schema(), "public");
        assert_eq!(usage.table(), "orders");
        assert_eq!(usage.seq_scans(), 1200);
        assert_eq!(usage.indexes().len(), 1);

        assert_eq!(
            IndexUsage::new(" ", Vec::new(), 0, false)
                .unwrap_err()
                .code(),
            "health.invalid-index-usage"
        );
        assert_eq!(
            TableUsage::new("public", " ", 0, 0, 0, Vec::new())
                .unwrap_err()
                .code(),
            "health.invalid-table-usage"
        );
    }

    #[test]
    fn f_15_2_filter_clamps_window_and_limit() {
        let filter = QueryStatsFilter::new(99_999, QueryStatOrder::Slowest, 0, 5);
        assert_eq!(filter.window_minutes(), 10_080);
        assert_eq!(filter.limit(), 1);
        assert_eq!(filter.offset(), 5);
        assert_eq!(filter.order(), QueryStatOrder::Slowest);

        assert_eq!(
            QueryStatsFilter::new(5, QueryStatOrder::Recent, 9_999, 0).limit(),
            500
        );
    }
}
