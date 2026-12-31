// SPDX-License-Identifier: GPL-3.0-or-later

//! Filas sintéticas deterministas: la misma tabla y el mismo id dan siempre los mismos valores.

use arka_db_contract::catalog::{ColumnDto, TableDto};
use arka_db_contract::data::{DataPageDto, DataPageQuery};
use arka_db_contract::query::{CellValueDto, ColumnMetaDto};

use super::catalog::{self, Db};
use super::{noise, now_ms, IpcError};

const FIRST: &[&str] = &[
    "Lucía", "Mateo", "Sofía", "Hugo", "Martina", "Daniel", "Valeria", "Pablo", "Carmen", "Javier",
    "Elena", "Diego", "Paula", "Álvaro", "Irene", "Sergio", "Noa", "Marcos", "Julia", "Adrián",
    "Inés", "Bruno", "Olivia", "Raúl",
];
const LAST: &[&str] = &[
    "García",
    "Martínez",
    "López",
    "Sánchez",
    "Pérez",
    "Gómez",
    "Fernández",
    "Ruiz",
    "Díaz",
    "Moreno",
    "Navarro",
    "Torres",
    "Romero",
    "Ortega",
    "Castro",
    "Ramos",
    "Vidal",
    "Serrano",
    "Molina",
    "Iglesias",
    "Herrero",
    "Cano",
];
const CITIES: &[&str] = &[
    "Madrid",
    "Barcelona",
    "Valencia",
    "Sevilla",
    "Zaragoza",
    "Málaga",
    "Bilbao",
    "Valladolid",
    "Lisboa",
    "Oporto",
    "Ciudad de México",
    "Bogotá",
    "Buenos Aires",
    "Santiago",
    "Lyon",
    "Múnich",
];
const COUNTRIES: &[&str] = &[
    "ES", "ES", "ES", "ES", "PT", "MX", "CO", "AR", "CL", "FR", "DE", "IT",
];
const PRODUCTS: &[&str] = &[
    "Zapatilla Trail Ridge",
    "Chaqueta impermeable Norte",
    "Mochila urbana 22 L",
    "Camiseta técnica Aire",
    "Botella térmica 750 ml",
    "Gorra ligera Sol",
    "Pantalón cargo Tierra",
    "Sudadera Bruma",
    "Calcetines Merino (pack 3)",
    "Linterna frontal 400 lm",
    "Saco de dormir Ártico",
    "Esterilla autohinchable",
    "Gafas de sol Polar",
    "Cortavientos Brisa",
    "Bastones de carbono",
    "Funda impermeable móvil",
];
const DOMAINS: &[&str] = &[
    "correo.example",
    "mail.example",
    "empresa.example",
    "posta.example",
];

fn pick<'a>(list: &[&'a str], seed: u64) -> &'a str {
    list[(seed % list.len() as u64) as usize]
}

/// Quita tildes para construir correos y slugs ASCII.
fn ascii(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'Á' => 'a',
            'é' | 'É' => 'e',
            'í' | 'Í' => 'i',
            'ó' | 'Ó' => 'o',
            'ú' | 'Ú' | 'ü' => 'u',
            'ñ' => 'n',
            ' ' => '-',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Fecha civil a partir de días desde 1970 (algoritmo de Howard Hinnant).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

pub fn timestamp(ms: i64) -> String {
    let seconds = ms.div_euclid(1_000);
    let (year, month, day) = civil(seconds.div_euclid(86_400));
    let rest = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}+00",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

fn date(ms: i64) -> String {
    timestamp(ms)[..10].to_owned()
}

fn money(seed: u64, low: u64, high: u64) -> String {
    let cents = low * 100 + seed % ((high - low).max(1) * 100);
    format!("{}.{:02}", cents / 100, cents % 100)
}

fn status_for(table: &str, seed: u64) -> &'static str {
    let options: &[&str] = match table {
        "orders" => &[
            "delivered",
            "delivered",
            "delivered",
            "shipped",
            "paid",
            "pending",
            "cancelled",
            "refunded",
        ],
        "payments" => &[
            "captured",
            "captured",
            "captured",
            "authorized",
            "failed",
            "refunded",
        ],
        "shipments" => &[
            "delivered",
            "delivered",
            "in_transit",
            "label_created",
            "returned",
        ],
        "carts" => &["abandoned", "converted", "active", "abandoned", "expired"],
        "returns" => &["requested", "approved", "received", "refunded", "rejected"],
        _ => &["active", "active", "active", "paused", "archived"],
    };
    pick(options, seed)
}

/// Valor de una celda para la fila `id` (1-based) de una tabla.
pub fn cell(db: &Db, table: &TableDto, column: &ColumnDto, id: u64, total: u64) -> CellValueDto {
    let name = column.name.as_str();
    let ty = column.data_type.to_ascii_lowercase();
    let seed = noise(id.wrapping_mul(1_000_003) ^ u64::from(column.ordinal) ^ hash(&table.name));
    let person = noise(id ^ hash(&table.name));

    if column.nullable && !column.is_primary_key && seed.is_multiple_of(9) {
        return CellValueDto::Null;
    }

    // Fechas repartidas en ~3 años: ids altos, más recientes.
    let span = 3 * 365 * 86_400_000_i64;
    let age = (total.saturating_sub(id) as f64 / total.max(1) as f64 * span as f64) as i64;
    let when = now_ms() - age - (seed % 3_600_000) as i64;

    if column.is_primary_key && (name == "id" || name == "_id") {
        return if ty.contains("uuid") || ty == "objectid" {
            CellValueDto::Text(uuid(id ^ hash(&table.name)))
        } else {
            CellValueDto::Int(id as i64)
        };
    }
    if ty.contains("uuid") {
        return CellValueDto::Text(uuid(seed));
    }
    if let Some(parent) = table
        .foreign_keys
        .iter()
        .find(|fk| fk.columns.iter().any(|c| c == name))
    {
        let parent_rows = db.rows_of(&parent.referenced_table).max(1);
        if parent
            .referenced_columns
            .first()
            .is_some_and(|c| c == "code")
        {
            return CellValueDto::Text(match parent.referenced_table.as_str() {
                "currencies" => if seed.is_multiple_of(6) { "USD" } else { "EUR" }.to_owned(),
                _ => pick(COUNTRIES, seed).to_owned(),
            });
        }
        if column.is_primary_key && table.primary_key.len() == 1 {
            return CellValueDto::Int(id as i64);
        }
        return CellValueDto::Int((seed % parent_rows + 1) as i64);
    }

    match name {
        "email" => {
            let first = ascii(pick(FIRST, person));
            let last = ascii(pick(LAST, person / 7));
            CellValueDto::Text(format!(
                "{first}.{last}{}@{}",
                person % 97,
                pick(DOMAINS, person / 11)
            ))
        }
        "full_name" => CellValueDto::Text(format!(
            "{} {}",
            pick(FIRST, person),
            pick(LAST, person / 7)
        )),
        "phone" => CellValueDto::Text(format!(
            "+34 6{:02} {:03} {:03}",
            seed % 100,
            seed / 100 % 1_000,
            seed / 7 % 1_000
        )),
        "city" => CellValueDto::Text(pick(CITIES, seed).to_owned()),
        "country_code" => CellValueDto::Text(pick(COUNTRIES, seed).to_owned()),
        "currency_code" => CellValueDto::Text("EUR".to_owned()),
        "status" => CellValueDto::Text(status_for(&table.name, seed).to_owned()),
        "sku" => CellValueDto::Text(format!(
            "SKU-{:05}-{}",
            id,
            pick(&["S", "M", "L", "XL", "U"], seed)
        )),
        "tracking_number" => CellValueDto::Text(format!("1Z{:010}ES", seed % 10_000_000_000)),
        "number" => CellValueDto::Text(format!("F-2026-{id:07}")),
        "line1" => CellValueDto::Text(format!(
            "Calle {} {}, {}º",
            pick(LAST, seed),
            seed % 120 + 1,
            seed % 8 + 1
        )),
        "postal_code" => CellValueDto::Text(format!("{:05}", 1_000 + seed % 51_000)),
        "provider" => {
            CellValueDto::Text(pick(&["stripe", "adyen", "paypal", "redsys"], seed).to_owned())
        }
        "method" => CellValueDto::Text(
            pick(&["card", "card", "bizum", "paypal", "transfer"], seed).to_owned(),
        ),
        "loyalty_tier" => CellValueDto::Text(
            pick(&["bronce", "bronce", "plata", "oro", "platino"], seed).to_owned(),
        ),
        "rating" => CellValueDto::Int((seed % 5 + 1) as i64),
        "quantity" => CellValueDto::Int((seed % 4 + 1) as i64),
        "url" | "pdf_url" => CellValueDto::Text(format!(
            "https://cdn.tienda.example/{}/{:x}.webp",
            table.name,
            seed % 0xffffff
        )),
        "slug" => CellValueDto::Text(format!("{}-{id}", ascii(pick(PRODUCTS, seed)))),
        "payload" => CellValueDto::Json(format!(
            "{{\"ip\":\"10.{}.{}.{}\",\"cambios\":{}}}",
            seed % 255,
            seed / 3 % 255,
            seed / 7 % 255,
            seed % 6 + 1
        )),
        "name" | "title" => CellValueDto::Text(match table.name.as_str() {
            "products" | "v_top_products" => pick(PRODUCTS, id).to_owned(),
            "brands" => format!("{} Outdoor", pick(LAST, id)),
            "warehouses" => format!("Almacén {}", pick(CITIES, id)),
            "carriers" => pick(
                &[
                    "SEUR",
                    "Correos Express",
                    "MRW",
                    "DHL",
                    "GLS",
                    "UPS",
                    "Nacex",
                    "CTT",
                    "Zeleris",
                ],
                id,
            )
            .to_owned(),
            "roles" => pick(
                &[
                    "Administración",
                    "Atención al cliente",
                    "Logística",
                    "Catálogo",
                    "Finanzas",
                    "Solo lectura",
                ],
                id,
            )
            .to_owned(),
            "reviews" => pick(
                &[
                    "Muy cómoda",
                    "Buena relación calidad-precio",
                    "Talla algo pequeña",
                    "Llegó rápido",
                    "Repetiría",
                ],
                seed,
            )
            .to_owned(),
            other => format!("{} {}", other.trim_end_matches('s'), id),
        }),
        n if n.ends_with("_at") && !ty.contains("date") || n == "day" && ty == "date" => {
            if ty == "date" {
                CellValueDto::Date(date(now_ms() - (id as i64) * 86_400_000))
            } else {
                CellValueDto::Timestamp(timestamp(when))
            }
        }
        _ => typed(&ty, seed, id, when),
    }
}

fn typed(ty: &str, seed: u64, id: u64, when: i64) -> CellValueDto {
    if ty.contains("bool") || ty == "bit" || ty == "tinyint(1)" {
        CellValueDto::Bool(!seed.is_multiple_of(5))
    } else if ty.contains("numeric") || ty.contains("decimal") || ty == "real" {
        CellValueDto::Decimal(money(seed, 4, 240))
    } else if ty.contains("timestamp") || ty.contains("datetime") {
        CellValueDto::Timestamp(timestamp(when))
    } else if ty == "date" {
        CellValueDto::Date(date(when))
    } else if ty.contains("json") {
        CellValueDto::Json(format!(
            "{{\"origen\":\"web\",\"version\":{}}}",
            seed % 9 + 1
        ))
    } else if ty.contains("int") || ty == "integer" {
        CellValueDto::Int((seed % 1_000) as i64)
    } else if ty == "char(2)" {
        CellValueDto::Text(pick(COUNTRIES, seed).to_owned())
    } else {
        CellValueDto::Text(format!(
            "{} #{id}",
            pick(
                &[
                    "Pedido web",
                    "Revisado",
                    "Pendiente de revisión",
                    "Importado",
                    "Sin notas"
                ],
                seed
            )
        ))
    }
}

fn uuid(seed: u64) -> String {
    let a = noise(seed);
    let b = noise(a);
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        a >> 16 & 0xffff,
        a & 0xfff,
        0x8000 | (b >> 48 & 0x3fff),
        b & 0xffff_ffff_ffff
    )
}

pub fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |acc, b| {
        (acc ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub fn meta(table: &TableDto) -> Vec<ColumnMetaDto> {
    table
        .columns
        .iter()
        .map(|column| ColumnMetaDto {
            name: column.name.clone(),
            data_type: column.data_type.clone(),
            nullable: column.nullable,
        })
        .collect()
}

/// Filas `ids` de una tabla, solo con las columnas pedidas.
pub fn rows(
    db: &Db,
    table: &TableDto,
    columns: &[usize],
    ids: impl Iterator<Item = u64>,
    total: u64,
) -> Vec<Vec<CellValueDto>> {
    ids.map(|id| {
        columns
            .iter()
            .map(|&index| cell(db, table, &table.columns[index], id, total))
            .collect()
    })
    .collect()
}

pub fn data_page(query: &DataPageQuery) -> Result<DataPageDto, IpcError> {
    let (server, index) = catalog::database(&query.connection, &query.database)?;
    let db = &server.databases[index];
    let (table, total) = db.table(&query.table).ok_or_else(|| {
        IpcError::new(
            "data.table-not-found",
            format!("La tabla «{}» no existe en «{}»", query.table, db.name),
        )
    })?;
    let total = (*total).max(1);
    let limit = u64::from(query.limit.clamp(1, 1_000));
    let offset = u64::from(query.offset);
    let end = (offset + limit).min(total);
    let descending = query.descending;
    let ids = (offset..end).map(|n| if descending { total - n } else { n + 1 });
    let all: Vec<usize> = (0..table.columns.len()).collect();
    Ok(DataPageDto {
        columns: meta(table),
        rows: rows(db, table, &all, ids, total),
        // Como el motor: el recuento solo viaja con la primera página.
        total: (query.offset == 0).then_some(total),
        next_offset: (end < total).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
    })
}
