// SPDX-License-Identifier: GPL-3.0-or-later

//! Servidores, bases y tablas sintéticas del modo demo.
//!
//! Todo es inventado: nombres, hosts, tamaños y recuentos solo buscan parecer plausibles. El
//! grafo ER replica la regla del núcleo (FK = PK → 1:1, tabla puente → N:M) para que la UI
//! pinte lo mismo que en la app.

use arka_db_contract::catalog::{
    CatalogSnapshotDto, CatalogStateDto, ColumnDto, DatabaseDto, ForeignKeyDto, SchemaDto,
    TableDto, TableKindDto,
};
use arka_db_contract::connection::{
    ConnectionDetailDto, ConnectionSummaryDto, ConnectionTargetDto, EngineKindDto, EnvironmentDto,
    TlsModeDto,
};
use arka_db_contract::map::{
    DatabaseNodeDto, DatabaseStatusDto, ServerMapDto, ServerNodeDto, ServerStatusDto,
};
use arka_db_contract::schema::{CardinalityDto, GraphEdgeDto, GraphNodeDto, SchemaGraphDto};

use super::{now_ms, IpcError};

/// Servidor sintético con su perfil, su estado y sus bases.
pub struct Server {
    pub id: &'static str,
    pub name: &'static str,
    pub engine: EngineKindDto,
    pub environment: EnvironmentDto,
    pub read_only: bool,
    pub host: &'static str,
    pub port: u16,
    pub path: Option<&'static str>,
    pub username: Option<&'static str>,
    pub latency_ms: Option<u32>,
    pub status: ServerStatusDto,
    pub last_error: Option<&'static str>,
    pub color: Option<&'static str>,
    pub group: Option<&'static str>,
    pub favorite: bool,
    pub version: &'static str,
    pub databases: Vec<Db>,
}

/// Base sintética: tablas con su recuento de filas estimado.
pub struct Db {
    pub name: String,
    pub schema: String,
    pub tables: Vec<(TableDto, u64)>,
}

impl Db {
    pub fn table(&self, name: &str) -> Option<&(TableDto, u64)> {
        let wanted = name.trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']');
        self.tables
            .iter()
            .find(|(table, _)| table.name.eq_ignore_ascii_case(wanted))
    }

    pub fn rows_of(&self, name: &str) -> u64 {
        self.table(name).map_or(1_000, |(_, rows)| *rows)
    }
}

/// Especificación compacta de una tabla: columnas `"nombre tipo"` (`?` = nullable).
struct Spec {
    name: &'static str,
    cols: &'static [&'static str],
    pk: &'static [&'static str],
    fks: &'static [(&'static str, &'static str, &'static str)],
    rows: u64,
    view: bool,
}

const fn t(
    name: &'static str,
    cols: &'static [&'static str],
    pk: &'static [&'static str],
    fks: &'static [(&'static str, &'static str, &'static str)],
    rows: u64,
) -> Spec {
    Spec {
        name,
        cols,
        pk,
        fks,
        rows,
        view: false,
    }
}

const fn v(name: &'static str, cols: &'static [&'static str], rows: u64) -> Spec {
    Spec {
        name,
        cols,
        pk: &[],
        fks: &[],
        rows,
        view: true,
    }
}

const ID: &[&str] = &["id"];

/// Base `shop` de PostgreSQL: 41 tablas y 3 vistas con 1:1, 1:N, N:M y autorreferencia.
const SHOP: &[Spec] = &[
    t(
        "customers",
        &[
            "id bigint",
            "email varchar(255)",
            "full_name text",
            "phone text?",
            "country_code char(2)",
            "created_at timestamptz",
            "is_active boolean",
        ],
        ID,
        &[("country_code", "countries", "code")],
        184_320,
    ),
    t(
        "customer_profiles",
        &[
            "customer_id bigint",
            "birth_date date?",
            "loyalty_tier text",
            "marketing_opt_in boolean",
            "preferred_language char(2)",
            "updated_at timestamptz",
        ],
        &["customer_id"],
        &[("customer_id", "customers", "id")],
        171_904,
    ),
    t(
        "newsletter_subscriptions",
        &[
            "customer_id bigint",
            "source text",
            "subscribed_at timestamptz",
            "unsubscribed_at timestamptz?",
        ],
        &["customer_id"],
        &[("customer_id", "customers", "id")],
        96_442,
    ),
    t(
        "addresses",
        &[
            "id bigint",
            "customer_id bigint",
            "line1 text",
            "line2 text?",
            "city text",
            "postal_code varchar(10)",
            "region text",
            "country_code char(2)",
            "is_default boolean",
        ],
        ID,
        &[
            ("customer_id", "customers", "id"),
            ("country_code", "countries", "code"),
        ],
        263_511,
    ),
    t(
        "countries",
        &[
            "code char(2)",
            "name text",
            "currency_code char(3)",
            "vat_rate numeric(5,2)",
        ],
        &["code"],
        &[("currency_code", "currencies", "code")],
        249,
    ),
    t(
        "currencies",
        &[
            "code char(3)",
            "name text",
            "symbol text",
            "decimals smallint",
        ],
        &["code"],
        &[],
        32,
    ),
    t(
        "brands",
        &[
            "id bigint",
            "name text",
            "slug text",
            "country_code char(2)?",
        ],
        ID,
        &[("country_code", "countries", "code")],
        312,
    ),
    t(
        "categories",
        &[
            "id bigint",
            "parent_id bigint?",
            "name text",
            "slug text",
            "position integer",
        ],
        ID,
        &[("parent_id", "categories", "id")],
        186,
    ),
    t(
        "products",
        &[
            "id bigint",
            "sku varchar(32)",
            "name text",
            "brand_id bigint",
            "category_id bigint",
            "price numeric(12,2)",
            "currency_code char(3)",
            "is_active boolean",
            "created_at timestamptz",
            "description text?",
        ],
        ID,
        &[
            ("brand_id", "brands", "id"),
            ("category_id", "categories", "id"),
            ("currency_code", "currencies", "code"),
        ],
        12_480,
    ),
    t(
        "product_images",
        &[
            "id bigint",
            "product_id bigint",
            "url text",
            "alt_text text?",
            "position integer",
        ],
        ID,
        &[("product_id", "products", "id")],
        38_904,
    ),
    t(
        "product_variants",
        &[
            "id bigint",
            "product_id bigint",
            "sku varchar(32)",
            "size text?",
            "color text?",
            "price_delta numeric(12,2)",
            "weight_grams integer",
        ],
        ID,
        &[("product_id", "products", "id")],
        58_330,
    ),
    t(
        "tags",
        &["id bigint", "name text", "slug text"],
        ID,
        &[],
        640,
    ),
    t(
        "product_tags",
        &[
            "product_id bigint",
            "tag_id bigint",
            "created_at timestamptz",
        ],
        &["product_id", "tag_id"],
        &[("product_id", "products", "id"), ("tag_id", "tags", "id")],
        41_220,
    ),
    t(
        "warehouses",
        &[
            "id bigint",
            "code varchar(8)",
            "name text",
            "city text",
            "country_code char(2)",
        ],
        ID,
        &[("country_code", "countries", "code")],
        6,
    ),
    t(
        "stock_levels",
        &[
            "variant_id bigint",
            "warehouse_id bigint",
            "quantity integer",
            "reserved integer",
            "updated_at timestamptz",
        ],
        &["variant_id", "warehouse_id"],
        &[
            ("variant_id", "product_variants", "id"),
            ("warehouse_id", "warehouses", "id"),
        ],
        174_990,
    ),
    t(
        "suppliers",
        &[
            "id bigint",
            "name text",
            "tax_id varchar(20)",
            "email varchar(255)",
            "country_code char(2)",
        ],
        ID,
        &[("country_code", "countries", "code")],
        148,
    ),
    t(
        "product_suppliers",
        &[
            "product_id bigint",
            "supplier_id bigint",
            "cost numeric(12,2)",
            "lead_time_days integer",
        ],
        &["product_id", "supplier_id"],
        &[
            ("product_id", "products", "id"),
            ("supplier_id", "suppliers", "id"),
        ],
        15_870,
    ),
    t(
        "carts",
        &[
            "id uuid",
            "customer_id bigint?",
            "status text",
            "created_at timestamptz",
            "updated_at timestamptz",
        ],
        ID,
        &[("customer_id", "customers", "id")],
        921_044,
    ),
    t(
        "cart_items",
        &[
            "id bigint",
            "cart_id uuid",
            "variant_id bigint",
            "quantity integer",
            "added_at timestamptz",
        ],
        ID,
        &[
            ("cart_id", "carts", "id"),
            ("variant_id", "product_variants", "id"),
        ],
        2_874_120,
    ),
    t(
        "orders",
        &[
            "id bigint",
            "customer_id bigint",
            "shipping_address_id bigint",
            "status text",
            "currency_code char(3)",
            "subtotal numeric(12,2)",
            "tax_total numeric(12,2)",
            "shipping_total numeric(12,2)",
            "grand_total numeric(12,2)",
            "placed_at timestamptz",
        ],
        ID,
        &[
            ("customer_id", "customers", "id"),
            ("shipping_address_id", "addresses", "id"),
            ("currency_code", "currencies", "code"),
        ],
        1_248_903,
    ),
    t(
        "order_items",
        &[
            "id bigint",
            "order_id bigint",
            "variant_id bigint",
            "quantity integer",
            "unit_price numeric(12,2)",
            "discount numeric(12,2)",
        ],
        ID,
        &[
            ("order_id", "orders", "id"),
            ("variant_id", "product_variants", "id"),
        ],
        3_961_442,
    ),
    t(
        "order_status_history",
        &[
            "id bigint",
            "order_id bigint",
            "from_status text?",
            "to_status text",
            "changed_by bigint?",
            "changed_at timestamptz",
        ],
        ID,
        &[
            ("order_id", "orders", "id"),
            ("changed_by", "staff_users", "id"),
        ],
        5_102_337,
    ),
    t(
        "invoices",
        &[
            "order_id bigint",
            "number varchar(20)",
            "issued_at timestamptz",
            "pdf_url text?",
        ],
        &["order_id"],
        &[("order_id", "orders", "id")],
        1_190_455,
    ),
    t(
        "payments",
        &[
            "id bigint",
            "order_id bigint",
            "provider text",
            "method text",
            "amount numeric(12,2)",
            "currency_code char(3)",
            "status text",
            "authorized_at timestamptz",
            "captured_at timestamptz?",
        ],
        ID,
        &[("order_id", "orders", "id")],
        1_301_822,
    ),
    t(
        "refunds",
        &[
            "id bigint",
            "payment_id bigint",
            "amount numeric(12,2)",
            "reason text",
            "created_at timestamptz",
        ],
        ID,
        &[("payment_id", "payments", "id")],
        18_204,
    ),
    t(
        "carriers",
        &[
            "id bigint",
            "name text",
            "code varchar(12)",
            "tracking_url_template text",
        ],
        ID,
        &[],
        9,
    ),
    t(
        "shipments",
        &[
            "id bigint",
            "order_id bigint",
            "carrier_id bigint",
            "tracking_number varchar(40)",
            "status text",
            "shipped_at timestamptz",
            "delivered_at timestamptz?",
        ],
        ID,
        &[
            ("order_id", "orders", "id"),
            ("carrier_id", "carriers", "id"),
        ],
        1_176_030,
    ),
    t(
        "shipment_items",
        &[
            "shipment_id bigint",
            "order_item_id bigint",
            "quantity integer",
        ],
        &["shipment_id", "order_item_id"],
        &[
            ("shipment_id", "shipments", "id"),
            ("order_item_id", "order_items", "id"),
        ],
        3_802_118,
    ),
    t(
        "coupons",
        &[
            "id bigint",
            "code varchar(24)",
            "kind text",
            "value numeric(12,2)",
            "starts_at timestamptz",
            "ends_at timestamptz?",
            "max_redemptions integer?",
        ],
        ID,
        &[],
        2_310,
    ),
    t(
        "order_coupons",
        &[
            "order_id bigint",
            "coupon_id bigint",
            "discount numeric(12,2)",
        ],
        &["order_id", "coupon_id"],
        &[("order_id", "orders", "id"), ("coupon_id", "coupons", "id")],
        204_877,
    ),
    t(
        "promotions",
        &[
            "id bigint",
            "name text",
            "discount_pct numeric(5,2)",
            "starts_at timestamptz",
            "ends_at timestamptz",
        ],
        ID,
        &[],
        87,
    ),
    t(
        "promotion_products",
        &["promotion_id bigint", "product_id bigint"],
        &["promotion_id", "product_id"],
        &[
            ("promotion_id", "promotions", "id"),
            ("product_id", "products", "id"),
        ],
        3_410,
    ),
    t(
        "reviews",
        &[
            "id bigint",
            "product_id bigint",
            "customer_id bigint",
            "rating smallint",
            "title text",
            "body text?",
            "created_at timestamptz",
        ],
        ID,
        &[
            ("product_id", "products", "id"),
            ("customer_id", "customers", "id"),
        ],
        402_116,
    ),
    t(
        "review_votes",
        &[
            "review_id bigint",
            "customer_id bigint",
            "helpful boolean",
            "voted_at timestamptz",
        ],
        &["review_id", "customer_id"],
        &[
            ("review_id", "reviews", "id"),
            ("customer_id", "customers", "id"),
        ],
        1_288_940,
    ),
    t(
        "wishlists",
        &[
            "id bigint",
            "customer_id bigint",
            "name text",
            "created_at timestamptz",
        ],
        ID,
        &[("customer_id", "customers", "id")],
        61_203,
    ),
    t(
        "wishlist_items",
        &[
            "wishlist_id bigint",
            "product_id bigint",
            "added_at timestamptz",
        ],
        &["wishlist_id", "product_id"],
        &[
            ("wishlist_id", "wishlists", "id"),
            ("product_id", "products", "id"),
        ],
        230_558,
    ),
    t(
        "roles",
        &["id bigint", "name text", "description text?"],
        ID,
        &[],
        6,
    ),
    t(
        "staff_users",
        &[
            "id bigint",
            "email varchar(255)",
            "full_name text",
            "role_id bigint",
            "created_at timestamptz",
            "last_login_at timestamptz?",
        ],
        ID,
        &[("role_id", "roles", "id")],
        42,
    ),
    t(
        "returns",
        &[
            "id bigint",
            "order_id bigint",
            "status text",
            "reason text",
            "requested_at timestamptz",
            "resolved_at timestamptz?",
        ],
        ID,
        &[("order_id", "orders", "id")],
        27_903,
    ),
    t(
        "return_items",
        &[
            "id bigint",
            "return_id bigint",
            "order_item_id bigint",
            "quantity integer",
            "condition text",
        ],
        ID,
        &[
            ("return_id", "returns", "id"),
            ("order_item_id", "order_items", "id"),
        ],
        33_102,
    ),
    t(
        "audit_log",
        &[
            "id bigint",
            "actor text",
            "action text",
            "entity text",
            "entity_id text",
            "payload jsonb?",
            "created_at timestamptz",
        ],
        ID,
        &[],
        14_820_391,
    ),
    v(
        "v_daily_sales",
        &[
            "day date",
            "orders bigint",
            "revenue numeric(14,2)",
            "avg_ticket numeric(12,2)",
        ],
        1_095,
    ),
    v(
        "v_top_products",
        &[
            "product_id bigint",
            "name text",
            "units bigint",
            "revenue numeric(14,2)",
        ],
        100,
    ),
    v(
        "v_customer_ltv",
        &[
            "customer_id bigint",
            "orders bigint",
            "lifetime_value numeric(14,2)",
            "last_order_at timestamptz",
        ],
        184_320,
    ),
];

/// Bases genéricas: `(tabla, padre, filas)`. `v_`/`vw_` son vistas.
type Generic = &'static [(&'static str, Option<&'static str>, u64)];

const ANALYTICS: Generic = &[
    ("sessions", None, 8_420_113),
    ("events", Some("sessions"), 61_204_877),
    ("page_views", Some("sessions"), 23_110_502),
    ("utm_sources", None, 412),
    ("funnels", None, 14),
    ("funnel_steps", Some("funnels"), 63),
    ("experiments", None, 38),
    ("experiment_variants", Some("experiments"), 91),
    ("assignments", Some("experiment_variants"), 2_904_331),
    ("metrics_daily", None, 13_870),
    ("cohorts", None, 52),
    ("cohort_members", Some("cohorts"), 640_220),
];

const BILLING: Generic = &[
    ("accounts", None, 48_210),
    ("plans", None, 12),
    ("plan_prices", Some("plans"), 36),
    ("subscriptions", Some("accounts"), 51_004),
    ("subscription_items", Some("subscriptions"), 77_918),
    ("invoices", Some("accounts"), 912_337),
    ("invoice_lines", Some("invoices"), 2_480_612),
    ("payment_methods", Some("accounts"), 60_115),
    ("payments", Some("invoices"), 899_120),
    ("credit_notes", Some("invoices"), 6_204),
    ("tax_jurisdictions", None, 214),
    ("tax_rates", Some("tax_jurisdictions"), 388),
    ("meters", None, 9),
    ("usage_records", Some("meters"), 33_604_118),
    ("coupons", None, 145),
    ("discounts", Some("coupons"), 12_870),
    ("dunning_attempts", Some("invoices"), 21_450),
    ("webhooks", None, 18),
    ("webhook_deliveries", Some("webhooks"), 4_018_772),
    ("ledger_exports", None, 1_461),
    ("billing_contacts", Some("accounts"), 52_330),
    ("events", None, 9_870_004),
    ("v_mrr", None, 36),
    ("v_churn_monthly", None, 36),
    ("v_ar_aging", None, 5),
    ("v_revenue_by_plan", None, 12),
];

const LEDGER: Generic = &[
    ("chart_of_accounts", None, 418),
    ("periods", None, 84),
    ("journals", None, 11),
    ("journal_entries", Some("journals"), 1_204_996),
    ("entry_lines", Some("journal_entries"), 3_877_120),
    ("fx_rates", None, 92_410),
    ("bank_statements", None, 2_190),
    ("statement_lines", Some("bank_statements"), 611_093),
    ("reconciliations", Some("statement_lines"), 598_771),
];

const CRM: Generic = &[
    ("companies", None, 38_204),
    ("contacts", Some("companies"), 211_870),
    ("owners", None, 64),
    ("pipelines", None, 4),
    ("deal_stages", Some("pipelines"), 23),
    ("deals", Some("companies"), 19_330),
    ("activities", Some("contacts"), 1_820_442),
    ("notes", Some("contacts"), 402_118),
    ("tasks", Some("owners"), 88_204),
    ("emails", Some("contacts"), 3_011_207),
    ("calls", Some("contacts"), 140_993),
    ("meetings", Some("owners"), 22_871),
    ("meeting_attendees", Some("meetings"), 61_220),
    ("teams", None, 9),
    ("team_members", Some("teams"), 64),
    ("tags", None, 180),
    ("contact_tags", Some("contacts"), 290_114),
    ("company_tags", Some("companies"), 44_309),
    ("lists", None, 312),
    ("list_members", Some("lists"), 702_118),
    ("forms", None, 41),
    ("form_submissions", Some("forms"), 92_880),
    ("campaigns", None, 220),
    ("campaign_members", Some("campaigns"), 1_204_337),
    ("products", None, 96),
    ("quotes", Some("deals"), 7_118),
    ("quote_lines", Some("quotes"), 21_904),
    ("tickets", Some("contacts"), 58_207),
    ("ticket_comments", Some("tickets"), 233_091),
    ("sla_policies", None, 6),
    ("custom_fields", None, 74),
];

const MARKETING: Generic = &[
    ("campaigns", None, 220),
    ("segments", None, 118),
    ("segment_rules", Some("segments"), 402),
    ("emails", Some("campaigns"), 1_408),
    ("email_sends", Some("emails"), 18_204_116),
    ("email_opens", Some("email_sends"), 6_870_331),
    ("email_clicks", Some("email_sends"), 1_102_874),
    ("unsubscribes", None, 41_207),
    ("landing_pages", None, 87),
    ("ab_tests", Some("landing_pages"), 33),
    ("utm_links", Some("campaigns"), 2_118),
    ("ad_spend", Some("campaigns"), 14_660),
    ("attribution_touches", None, 4_880_219),
    ("conversions", None, 302_771),
];

const WORDPRESS: Generic = &[
    ("wp_users", None, 1_204),
    ("wp_usermeta", Some("wp_users"), 30_118),
    ("wp_posts", Some("wp_users"), 8_402),
    ("wp_postmeta", Some("wp_posts"), 96_330),
    ("wp_comments", Some("wp_posts"), 22_874),
    ("wp_commentmeta", Some("wp_comments"), 4_102),
    ("wp_terms", None, 612),
    ("wp_termmeta", Some("wp_terms"), 88),
    ("wp_term_taxonomy", Some("wp_terms"), 612),
    ("wp_term_relationships", Some("wp_posts"), 19_204),
    ("wp_options", None, 1_877),
    ("wp_links", None, 0),
];

const INVENTARIO: Generic = &[
    ("categorias", None, 24),
    ("proveedores", None, 37),
    ("ubicaciones", None, 112),
    ("articulos", Some("categorias"), 4_812),
    ("movimientos", Some("articulos"), 96_204),
    ("usuarios", None, 6),
    ("recuentos", Some("usuarios"), 58),
    ("recuento_lineas", Some("recuentos"), 21_330),
];

const REPORTING: Generic = &[
    ("DimDate", None, 7_305),
    ("DimCustomer", None, 184_320),
    ("DimProduct", None, 12_480),
    ("DimStore", None, 41),
    ("DimEmployee", None, 312),
    ("DimCurrency", None, 32),
    ("DimGeography", None, 9_118),
    ("DimPromotion", None, 87),
    ("DimChannel", None, 6),
    ("DimSupplier", None, 148),
    ("FactSales", Some("DimCustomer"), 48_220_917),
    ("FactReturns", Some("DimCustomer"), 1_102_334),
    ("FactInventory", Some("DimProduct"), 22_418_009),
    ("FactShipments", Some("DimStore"), 9_870_412),
    ("FactPayments", Some("DimCurrency"), 12_004_771),
    ("FactWebSessions", Some("DimChannel"), 88_120_304),
    ("FactCampaignSpend", Some("DimPromotion"), 4_201),
    ("FactSupplierOrders", Some("DimSupplier"), 61_207),
    ("EtlRuns", None, 3_904),
    ("EtlErrors", Some("EtlRuns"), 218),
    ("Watermarks", None, 24),
    ("AuditTrail", None, 902_117),
    ("ReportSubscriptions", None, 77),
    ("ReportCache", None, 1_204),
    ("vw_SalesByMonth", None, 120),
    ("vw_TopCustomers", None, 100),
    ("vw_StockCoverage", None, 12_480),
    ("vw_ReturnRate", None, 120),
    ("vw_ChannelMix", None, 72),
    ("vw_KpiDaily", None, 2_190),
];

const STAGING_DW: Generic = &[
    ("stg_orders", None, 412_330),
    ("stg_order_lines", Some("stg_orders"), 1_204_119),
    ("stg_customers", None, 22_074),
    ("stg_products", None, 12_480),
    ("stg_payments", Some("stg_orders"), 401_998),
    ("stg_returns", Some("stg_orders"), 9_204),
    ("stg_inventory", Some("stg_products"), 74_880),
    ("stg_web_sessions", None, 2_870_331),
    ("stg_campaigns", None, 220),
    ("stg_spend", Some("stg_campaigns"), 4_201),
    ("load_batches", None, 3_904),
    ("rejected_rows", Some("load_batches"), 1_870),
];

const MONGO_EVENTS: Generic = &[
    ("sessions", None, 3_208_114),
    ("page_events", Some("sessions"), 41_870_220),
    ("click_events", Some("sessions"), 12_004_318),
    ("errors", None, 88_207),
    ("devices", None, 612_330),
    ("experiments", None, 38),
    ("webhooks_raw", None, 1_204_771),
];

const MONGO_AUDIT: Generic = &[
    ("actions", None, 2_870_114),
    ("logins", None, 604_220),
    ("exports", None, 12_118),
];

fn column(name: &str, ordinal: u32, data_type: &str, nullable: bool, pk: bool) -> ColumnDto {
    let default_value = match name {
        "created_at" | "updated_at" | "added_at" | "subscribed_at" | "voted_at" => {
            Some("now()".to_owned())
        }
        "is_active" => Some("true".to_owned()),
        _ => None,
    };
    ColumnDto {
        name: name.to_owned(),
        ordinal,
        data_type: data_type.to_owned(),
        nullable,
        is_primary_key: pk,
        default_value,
    }
}

fn from_spec(spec: &Spec) -> (TableDto, u64) {
    let columns = spec
        .cols
        .iter()
        .zip(1..)
        .map(|(raw, ordinal)| {
            let (name, ty) = raw.split_once(' ').unwrap_or((raw, "text"));
            let nullable = ty.ends_with('?');
            let ty = ty.trim_end_matches('?');
            let pk = spec.pk.contains(&name);
            let mut column = column(name, ordinal, ty, nullable, pk);
            if pk && spec.pk.len() == 1 && name == "id" && ty == "bigint" {
                column.default_value = Some(format!("nextval('{}_id_seq'::regclass)", spec.name));
            }
            if ty == "uuid" && pk {
                column.default_value = Some("gen_random_uuid()".to_owned());
            }
            column
        })
        .collect();
    let table = TableDto {
        name: spec.name.to_owned(),
        kind: if spec.view {
            TableKindDto::View
        } else {
            TableKindDto::Table
        },
        columns,
        primary_key: spec.pk.iter().map(|c| (*c).to_owned()).collect(),
        foreign_keys: spec
            .fks
            .iter()
            .map(|(column, table, referenced)| ForeignKeyDto {
                name: Some(format!("{}_{}_fkey", spec.name, column)),
                columns: vec![(*column).to_owned()],
                referenced_table: (*table).to_owned(),
                referenced_columns: vec![(*referenced).to_owned()],
                on_delete: Some(
                    if *table == "customers" {
                        "CASCADE"
                    } else {
                        "NO ACTION"
                    }
                    .to_owned(),
                ),
                on_update: Some("NO ACTION".to_owned()),
            })
            .collect(),
        size_bytes: Some(estimate_bytes(spec.rows, spec.cols.len(), spec.view)),
    };
    (table, spec.rows)
}

fn estimate_bytes(rows: u64, columns: usize, view: bool) -> u64 {
    if view {
        return 0;
    }
    // Cabecera de tupla + ~14 B por columna + índices; mínimo de una página de 8 KiB.
    (rows * (28 + 14 * columns as u64) * 13 / 10).max(8_192)
}

/// Tipos del motor para las columnas genéricas.
fn types(engine: EngineKindDto) -> [&'static str; 6] {
    // id, texto, entero, dinero, fecha-hora, booleano
    match engine {
        EngineKindDto::Mysql | EngineKindDto::Mariadb => [
            "bigint unsigned",
            "varchar(191)",
            "int",
            "decimal(12,2)",
            "datetime",
            "tinyint(1)",
        ],
        EngineKindDto::Sqlite => ["INTEGER", "TEXT", "INTEGER", "REAL", "TEXT", "INTEGER"],
        EngineKindDto::Sqlserver => [
            "bigint",
            "nvarchar(200)",
            "int",
            "decimal(18,2)",
            "datetime2",
            "bit",
        ],
        EngineKindDto::Mongodb => ["objectId", "string", "int", "decimal128", "date", "bool"],
        _ => [
            "bigint",
            "text",
            "integer",
            "numeric(12,2)",
            "timestamptz",
            "boolean",
        ],
    }
}

fn singular(name: &str) -> String {
    let base = name.trim_start_matches("Dim").trim_start_matches("wp_");
    let lower = base.to_ascii_lowercase();
    if let Some(stem) = lower.strip_suffix("ies") {
        format!("{stem}y")
    } else if let Some(stem) = lower
        .strip_suffix("es")
        .filter(|_| lower.ends_with("ses") || lower.ends_with("xes"))
    {
        stem.to_owned()
    } else if let Some(stem) = lower.strip_suffix('s') {
        stem.to_owned()
    } else {
        lower
    }
}

fn from_generic(engine: EngineKindDto, list: Generic) -> Vec<(TableDto, u64)> {
    let [id, text, int, money, ts, boolean] = types(engine);
    let id_name = if engine == EngineKindDto::Mongodb {
        "_id"
    } else {
        "id"
    };
    let pool: [(&str, &str, bool); 8] = [
        ("name", text, false),
        ("status", text, false),
        ("amount", money, true),
        ("quantity", int, false),
        ("is_active", boolean, false),
        ("notes", text, true),
        ("external_ref", text, true),
        ("score", int, true),
    ];
    list.iter()
        .map(|(name, parent, rows)| {
            let view = name.starts_with("v_") || name.starts_with("vw_");
            let mut columns = Vec::new();
            let mut ordinal = 1;
            let mut push =
                |columns: &mut Vec<ColumnDto>, n: &str, ty: &str, nullable: bool, pk: bool| {
                    columns.push(column(n, ordinal, ty, nullable, pk));
                    ordinal += 1;
                };
            if !view {
                push(&mut columns, id_name, id, false, true);
            }
            let fk_column = parent.map(|parent| format!("{}_id", singular(parent)));
            if let Some(fk) = &fk_column {
                push(&mut columns, fk, id, false, false);
            }
            let seed = name.bytes().fold(7_u64, |acc, b| {
                acc.wrapping_mul(31).wrapping_add(u64::from(b))
            });
            for offset in 0..3 {
                let (n, ty, nullable) = pool[((seed + offset * 3) % pool.len() as u64) as usize];
                if !columns.iter().any(|c| c.name == n) {
                    push(&mut columns, n, ty, nullable, false);
                }
            }
            push(&mut columns, "created_at", ts, false, false);
            if seed % 2 == 0 {
                push(&mut columns, "updated_at", ts, true, false);
            }
            let foreign_keys = match (parent, fk_column) {
                (Some(parent), Some(fk)) if !view => vec![ForeignKeyDto {
                    name: Some(format!("fk_{name}_{fk}")),
                    columns: vec![fk],
                    referenced_table: (*parent).to_owned(),
                    referenced_columns: vec![id_name.to_owned()],
                    on_delete: Some("NO ACTION".to_owned()),
                    on_update: Some("NO ACTION".to_owned()),
                }],
                _ => Vec::new(),
            };
            let count = columns.len();
            let table = TableDto {
                name: (*name).to_owned(),
                kind: if view {
                    TableKindDto::View
                } else {
                    TableKindDto::Table
                },
                columns,
                primary_key: if view {
                    Vec::new()
                } else {
                    vec![id_name.to_owned()]
                },
                foreign_keys,
                size_bytes: Some(estimate_bytes(*rows, count, view)),
            };
            (table, *rows)
        })
        .collect()
}

fn db(name: &str, schema: &str, tables: Vec<(TableDto, u64)>) -> Db {
    Db {
        name: name.to_owned(),
        schema: schema.to_owned(),
        tables,
    }
}

fn shop(name: &str) -> Db {
    db(name, "public", SHOP.iter().map(from_spec).collect())
}

fn redis_db(index: u32, keys: u64) -> Db {
    let table = TableDto {
        name: "keys".to_owned(),
        kind: TableKindDto::Table,
        columns: vec![
            column("key", 1, "REDIS_KEY", false, true),
            column("value", 2, "REDIS_VALUE", true, false),
            column("ttl", 3, "MILLISECONDS", true, false),
        ],
        primary_key: vec!["key".to_owned()],
        foreign_keys: Vec::new(),
        size_bytes: Some(keys * 212),
    };
    db(
        &format!("db{index} ({keys} keys)"),
        &format!("db{index}"),
        vec![(table, keys)],
    )
}

/// Los ocho servidores del mapa, en el orden en que los devuelve el motor.
pub fn servers() -> Vec<Server> {
    use EngineKindDto as E;
    use EnvironmentDto as Env;
    vec![
        Server {
            id: "pg-shop-local",
            name: "Tienda · local",
            engine: E::Postgres,
            environment: Env::Dev,
            read_only: false,
            host: "localhost",
            port: 5432,
            path: None,
            username: Some("arka"),
            latency_ms: Some(2),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#FF7A18"),
            group: None,
            favorite: true,
            version: "PostgreSQL 16.4 (Debian 16.4-1.pgdg120+1)",
            databases: vec![
                shop("shop"),
                db("analytics_dev", "public", from_generic(E::Postgres, ANALYTICS)),
                db("postgres", "public", Vec::new()),
            ],
        },
        Server {
            id: "pg-shop-staging",
            name: "Tienda · staging",
            engine: E::Postgres,
            environment: Env::Staging,
            read_only: false,
            host: "pg-staging.interno.example",
            port: 5432,
            path: None,
            username: Some("deploy"),
            latency_ms: Some(18),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#F5A524"),
            group: None,
            favorite: false,
            version: "PostgreSQL 16.3",
            databases: vec![shop("shop"), shop("shop_qa")],
        },
        Server {
            id: "pg-billing-prod",
            name: "Facturación · producción",
            engine: E::Postgres,
            environment: Env::Prod,
            read_only: true,
            host: "billing-db.prod.example",
            port: 5432,
            path: None,
            username: Some("readonly"),
            latency_ms: Some(41),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#E5484D"),
            group: None,
            favorite: true,
            version: "PostgreSQL 15.8",
            databases: vec![
                db("billing", "public", from_generic(E::Postgres, BILLING)),
                db("ledger", "public", from_generic(E::Postgres, LEDGER)),
            ],
        },
        Server {
            id: "mysql-crm-prod",
            name: "CRM · producción",
            engine: E::Mysql,
            environment: Env::Prod,
            read_only: true,
            host: "crm-mysql.prod.example",
            port: 3306,
            path: None,
            username: Some("analista"),
            latency_ms: Some(36),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#4C8DFF"),
            group: None,
            favorite: false,
            version: "8.0.39 MySQL Community Server - GPL",
            databases: vec![
                db("crm", "crm", from_generic(E::Mysql, CRM)),
                db("marketing", "marketing", from_generic(E::Mysql, MARKETING)),
                db("wordpress", "wordpress", from_generic(E::Mysql, WORDPRESS)),
            ],
        },
        Server {
            id: "mariadb-erp-legacy",
            name: "ERP heredado",
            engine: E::Mariadb,
            environment: Env::Staging,
            read_only: false,
            host: "10.0.4.17",
            port: 3306,
            path: None,
            username: Some("erp"),
            latency_ms: None,
            status: ServerStatusDto::Offline,
            last_error: Some("No se pudo conectar a 10.0.4.17:3306: conexión rechazada (ECONNREFUSED) tras 3 intentos"),
            color: Some("#A66BFF"),
            group: None,
            favorite: false,
            version: "10.6.18-MariaDB",
            databases: Vec::new(),
        },
        Server {
            id: "sqlite-inventario",
            name: "Inventario de almacén",
            engine: E::Sqlite,
            environment: Env::Dev,
            read_only: false,
            host: "",
            port: 0,
            path: Some("~/datos/inventario.db"),
            username: None,
            latency_ms: Some(1),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#2FBF71"),
            group: None,
            favorite: false,
            version: "SQLite 3.46.1",
            databases: vec![db("main", "main", from_generic(E::Sqlite, INVENTARIO))],
        },
        Server {
            id: "redis-sesiones-prod",
            name: "Caché de sesiones",
            engine: E::Redis,
            environment: Env::Prod,
            read_only: true,
            host: "redis-cache.prod.example",
            port: 6379,
            path: None,
            username: None,
            latency_ms: Some(4),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#E5484D"),
            group: None,
            favorite: false,
            version: "7.2.5",
            databases: vec![redis_db(0, super::redis::KEYSPACE_SIZE)],
        },
        Server {
            id: "mssql-reporting",
            name: "Reporting BI",
            engine: E::Sqlserver,
            environment: Env::Staging,
            read_only: false,
            host: "sql-bi.staging.example",
            port: 1433,
            path: None,
            username: Some("bi_reader"),
            latency_ms: Some(27),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#2FBFD1"),
            group: None,
            favorite: false,
            version: "Microsoft SQL Server 2022 (RTM-CU14) 16.0.4135.4",
            databases: vec![
                db("ReportingDW", "dbo", from_generic(E::Sqlserver, REPORTING)),
                db("Staging", "dbo", from_generic(E::Sqlserver, STAGING_DW)),
            ],
        },
        Server {
            id: "mongo-eventos",
            name: "Eventos de producto",
            engine: E::Mongodb,
            environment: Env::Test,
            read_only: false,
            host: "mongo-events.test.example",
            port: 27017,
            path: None,
            username: Some("events_app"),
            latency_ms: Some(9),
            status: ServerStatusDto::Online,
            last_error: None,
            color: Some("#2FBF71"),
            group: None,
            favorite: false,
            version: "MongoDB 7.0.12",
            databases: vec![
                db("events", "events", from_generic(E::Mongodb, MONGO_EVENTS)),
                db("audit", "audit", from_generic(E::Mongodb, MONGO_AUDIT)),
            ],
        },
    ]
}

pub fn server(id: &str) -> Result<Server, IpcError> {
    servers()
        .into_iter()
        .find(|server| server.id == id)
        .ok_or_else(|| {
            IpcError::new(
                "connection.not-found",
                format!("No existe la conexión «{id}»"),
            )
        })
}

/// Servidor y base, aceptando también el nombre corto de Redis (`db0`).
pub fn database(connection: &str, database: &str) -> Result<(Server, usize), IpcError> {
    let server = online(connection)?;
    let index = server
        .databases
        .iter()
        .position(|db| db.name == database || db.schema == database)
        .or_else(|| (database.is_empty() && !server.databases.is_empty()).then_some(0))
        .ok_or_else(|| {
            IpcError::new(
                "catalog.database-not-found",
                format!("La base «{database}» no existe en «{}»", server.name),
            )
        })?;
    Ok((server, index))
}

/// Falla como el motor cuando el servidor está caído.
pub fn online(connection: &str) -> Result<Server, IpcError> {
    let server = server(connection)?;
    if server.status != ServerStatusDto::Online {
        return Err(IpcError::new(
            "connection.unreachable",
            server.last_error.unwrap_or("El servidor no responde"),
        ));
    }
    Ok(server)
}

pub fn summaries() -> Vec<ConnectionSummaryDto> {
    servers()
        .into_iter()
        .map(|server| ConnectionSummaryDto {
            id: server.id.to_owned(),
            name: server.name.to_owned(),
            engine: server.engine,
            environment: server.environment,
            environment_label: None,
            read_only: server.read_only,
            target: match server.path {
                Some(path) => ConnectionTargetDto::Sqlite {
                    path: path.to_owned(),
                },
                None => ConnectionTargetDto::Server {
                    host: server.host.to_owned(),
                    port: server.port,
                    database: server.databases.first().map(|db| db.name.clone()),
                },
            },
            color: server.color.map(str::to_owned),
            icon: None,
            group: server.group.map(str::to_owned),
            favorite: super::is_favorite(server.id, server.favorite),
        })
        .collect()
}

pub fn detail(connection: &str) -> Result<ConnectionDetailDto, IpcError> {
    let server = server(connection)?;
    Ok(ConnectionDetailDto {
        id: server.id.to_owned(),
        name: server.name.to_owned(),
        engine: server.engine,
        environment: server.environment,
        environment_label: None,
        read_only: server.read_only,
        path: server.path.map(str::to_owned),
        host: server.path.is_none().then(|| server.host.to_owned()),
        port: server.path.is_none().then_some(server.port),
        database: server.databases.first().map(|db| db.name.clone()),
        username: server.username.map(str::to_owned),
        has_password: server.username.is_some(),
        tls: if server.environment == EnvironmentDto::Prod {
            TlsModeDto::VerifyFull
        } else {
            TlsModeDto::Prefer
        },
        ssh: None,
        color: server.color.map(str::to_owned),
        icon: None,
        group: server.group.map(str::to_owned),
        favorite: super::is_favorite(server.id, server.favorite),
    })
}

pub fn server_map() -> ServerMapDto {
    ServerMapDto {
        servers: servers()
            .into_iter()
            .map(|server| ServerNodeDto {
                id: server.id.to_owned(),
                name: server.name.to_owned(),
                engine: server.engine,
                environment: server.environment,
                status: server.status,
                read_only: server.read_only,
                latency_ms: server.latency_ms,
                databases: server
                    .databases
                    .iter()
                    .map(|db| DatabaseNodeDto {
                        name: db.name.clone(),
                        tables: db
                            .tables
                            .iter()
                            .filter(|(t, _)| t.kind == TableKindDto::Table)
                            .count() as u64,
                        views: db
                            .tables
                            .iter()
                            .filter(|(t, _)| t.kind == TableKindDto::View)
                            .count() as u64,
                        status: DatabaseStatusDto::Online,
                    })
                    .collect(),
                last_error: server.last_error.map(str::to_owned),
            })
            .collect(),
        generated_at_unix_ms: now_ms(),
    }
}

pub fn catalog(connection: &str) -> Result<CatalogSnapshotDto, IpcError> {
    let server = online(connection)?;
    Ok(CatalogSnapshotDto {
        connection: server.id.to_owned(),
        engine: server.engine,
        server_version: server.version.to_owned(),
        databases: server
            .databases
            .into_iter()
            .map(|db| DatabaseDto {
                name: db.name,
                schemas: vec![SchemaDto {
                    name: db.schema,
                    tables: db.tables.into_iter().map(|(table, _)| table).collect(),
                }],
            })
            .collect(),
        refreshed_at_unix_ms: now_ms() - 95_000,
        state: CatalogStateDto::Fresh,
    })
}

// ---- Grafo ER: misma regla que `arka-db-core::schema::domain` ----

const NODE_WIDTH: f64 = 220.0;
const HEADER_HEIGHT: f64 = 34.0;
const ROW_HEIGHT: f64 = 20.0;
const VISIBLE_COLUMNS: usize = 7;
const GAP_X: f64 = 110.0;
const GAP_Y: f64 = 34.0;
const MAX_ROWS: usize = 6;
const MAX_LAYER_PASSES: usize = 32;

pub fn schema_graph(connection: &str, database_name: &str) -> Result<SchemaGraphDto, IpcError> {
    let (server, index) = database(connection, database_name)?;
    let db = &server.databases[index];
    let tables: Vec<&TableDto> = db.tables.iter().map(|(table, _)| table).collect();
    let position = |name: &str| tables.iter().position(|table| table.name == name);

    let mut edges = Vec::new();
    for (child, table) in tables.iter().enumerate() {
        let primary: Vec<&str> = table.primary_key.iter().map(String::as_str).collect();
        let mut parents: Vec<(usize, Vec<&str>)> = Vec::new();
        for fk in &table.foreign_keys {
            let Some(parent) = position(&fk.referenced_table) else {
                continue;
            };
            let mut columns: Vec<&str> = fk.columns.iter().map(String::as_str).collect();
            columns.sort_unstable();
            let mut sorted_pk = primary.clone();
            sorted_pk.sort_unstable();
            let cardinality = if !primary.is_empty() && columns == sorted_pk {
                CardinalityDto::OneToOne
            } else {
                CardinalityDto::OneToMany
            };
            edges.push(GraphEdgeDto {
                from: parent,
                to: child,
                cardinality,
                label: format!(
                    "{}.{} → {}.{}",
                    table.name,
                    fk.columns.join(", "),
                    fk.referenced_table,
                    fk.referenced_columns.join(", ")
                ),
            });
            parents.push((parent, columns));
        }
        if let [(first, a), (second, b)] = parents.as_slice() {
            let mut covered: Vec<&str> = a.iter().chain(b.iter()).copied().collect();
            covered.sort_unstable();
            covered.dedup();
            let mut sorted_pk = primary.clone();
            sorted_pk.sort_unstable();
            if first != second && primary.len() >= 2 && covered == sorted_pk {
                edges.push(GraphEdgeDto {
                    from: *first,
                    to: *second,
                    cardinality: CardinalityDto::ManyToMany,
                    label: format!("N:M a través de {}", table.name),
                });
            }
        }
    }

    let heights: Vec<f64> = tables
        .iter()
        .map(|table| {
            let columns = table.columns.len();
            let rows = columns.min(VISIBLE_COLUMNS) + usize::from(columns > VISIBLE_COLUMNS);
            HEADER_HEIGHT + rows as f64 * ROW_HEIGHT + 10.0
        })
        .collect();
    let links: Vec<(usize, usize)> = edges
        .iter()
        .filter(|edge| edge.cardinality != CardinalityDto::ManyToMany && edge.from != edge.to)
        .map(|edge| (edge.from, edge.to))
        .collect();
    let (positions, width, height) = layout(&heights, &links);

    Ok(SchemaGraphDto {
        connection: server.id.to_owned(),
        database: db.name.clone(),
        nodes: tables
            .iter()
            .zip(positions)
            .zip(&heights)
            .map(|((table, (x, y)), height)| GraphNodeDto {
                schema: db.schema.clone(),
                table: (*table).clone(),
                x,
                y,
                width: NODE_WIDTH,
                height: *height,
            })
            .collect(),
        edges,
        width,
        height,
    })
}

fn layout(heights: &[f64], edges: &[(usize, usize)]) -> (Vec<(f64, f64)>, f64, f64) {
    let count = heights.len();
    let mut group: Vec<usize> = (0..count).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for &(from, to) in edges {
            let low = group[from].min(group[to]);
            if group[from] != low || group[to] != low {
                group[from] = low;
                group[to] = low;
                changed = true;
            }
        }
    }
    let mut layer = vec![0_usize; count];
    let passes = count.min(MAX_LAYER_PASSES);
    for _ in 0..passes {
        let mut moved = false;
        for &(parent, child) in edges {
            if layer[child] <= layer[parent] && layer[parent] + 1 < passes {
                layer[child] = layer[parent] + 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }

    let mut positions = vec![(0.0, 0.0); count];
    let linked: Vec<bool> = (0..count)
        .map(|index| edges.iter().any(|&(from, to)| from == index || to == index))
        .collect();
    let (mut top, mut width) = (0.0_f64, 0.0_f64);
    let mut roots: Vec<usize> = (0..count).filter(|&i| linked[i] && group[i] == i).collect();
    roots.sort_by_key(|&root| std::cmp::Reverse(group.iter().filter(|&&g| g == root).count()));
    for root in roots {
        let members: Vec<usize> = (0..count).filter(|&i| group[i] == root).collect();
        let deepest = members.iter().map(|&i| layer[i]).max().unwrap_or(0);
        let (mut x, mut bottom) = (0.0_f64, top);
        for depth in 0..=deepest {
            let column: Vec<usize> = members
                .iter()
                .copied()
                .filter(|&i| layer[i] == depth)
                .collect();
            for chunk in column.chunks(MAX_ROWS) {
                let mut y = top;
                for &index in chunk {
                    positions[index] = (x, y);
                    y += heights[index] + GAP_Y;
                }
                bottom = bottom.max(y);
                x += NODE_WIDTH + GAP_X;
            }
        }
        width = width.max(x - GAP_X);
        top = bottom + GAP_Y;
    }
    let isolated: Vec<usize> = (0..count).filter(|&i| !linked[i]).collect();
    let step = NODE_WIDTH + GAP_Y;
    let per_row = ((isolated.len() as f64 * 1.6).sqrt().ceil() as usize)
        .max((width / step) as usize)
        .max(1);
    for row in isolated.chunks(per_row) {
        let mut tallest = 0.0_f64;
        for (position, &index) in row.iter().enumerate() {
            positions[index] = (position as f64 * step, top);
            tallest = tallest.max(heights[index]);
            width = width.max(position as f64 * step + NODE_WIDTH);
        }
        top += tallest + GAP_Y;
    }
    (positions, width, (top - GAP_Y).max(0.0))
}
