// SPDX-License-Identifier: GPL-3.0-or-later

//! Exportación del grafo ER (F-04.5): Mermaid, DBML y SVG.
//!
//! Son funciones puras sobre `SchemaGraphDto`, fáciles de probar sin DOM. El SVG usa los
//! tamaños y posiciones que ya calculó el núcleo y los colores del tema activo (`SvgPalette`,
//! leída de `tokens.css` por la vista): aquí no hay ningún color escrito. La UI solo añade la
//! descarga. El PNG lo rasteriza la placa estelar (`plate`) con su propio pintor de canvas.

use arka_db_contract::catalog::{ColumnDto, TableDto};
use arka_db_contract::schema::{CardinalityDto, SchemaGraphDto};

use crate::features::download::build_filename;
use crate::i18n::tf;

pub use crate::features::download::download;

/// Formatos de texto del ERD. El PNG no pasa por aquí: lo pinta el canvas de la placa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErdFormat {
    Mermaid,
    Dbml,
    Svg,
}

impl ErdFormat {
    pub const ALL: [Self; 3] = [Self::Mermaid, Self::Dbml, Self::Svg];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mermaid => "Mermaid",
            Self::Dbml => "DBML",
            Self::Svg => "SVG",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mermaid => "mmd",
            Self::Dbml => "dbml",
            Self::Svg => "svg",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Mermaid | Self::Dbml => "text/plain;charset=utf-8",
            Self::Svg => "image/svg+xml;charset=utf-8",
        }
    }

    pub fn render(self, graph: &SchemaGraphDto, palette: &SvgPalette) -> String {
        match self {
            Self::Mermaid => to_mermaid(graph),
            Self::Dbml => to_dbml(graph),
            Self::Svg => to_svg(graph, palette),
        }
    }
}

/// Nombre del ERD: `conexión-base-erd-YYYYMMDD-HHMM.ext`.
pub fn default_filename(connection: &str, database: &str, format: ErdFormat) -> String {
    erd_filename(connection, database, format.extension())
}

/// Nombre del ERD con cualquier extensión (también `png`).
pub fn erd_filename(connection: &str, database: &str, extension: &str) -> String {
    build_filename(&[connection, database, "erd"], extension)
}

/* Mermaid --------------------------------------------------------------- */

/// Diagrama `erDiagram` de Mermaid con tablas, columnas y relaciones.
pub fn to_mermaid(graph: &SchemaGraphDto) -> String {
    let mut out = String::from("erDiagram\n");

    for node in &graph.nodes {
        let name = mermaid_identifier(&node.table.name);
        out.push_str(&format!("  {name} {{\n"));
        for column in ordered_columns(&node.table) {
            let line_type = mermaid_identifier(&column.data_type);
            let line_name = mermaid_identifier(&column.name);
            let key = column_key(&node.table, column);
            if key.is_empty() {
                out.push_str(&format!("    {line_type} {line_name}\n"));
            } else {
                out.push_str(&format!("    {line_type} {line_name} {key}\n"));
            }
        }
        out.push_str("  }\n");
    }

    for edge in &graph.edges {
        let Some(from) = graph.nodes.get(edge.from) else {
            continue;
        };
        let Some(to) = graph.nodes.get(edge.to) else {
            continue;
        };
        let (left, right) = match edge.cardinality {
            CardinalityDto::OneToOne => ("||", "||"),
            CardinalityDto::OneToMany => ("||", "o{"),
            CardinalityDto::ManyToMany => ("}o", "o{"),
        };
        let label = edge_label(&edge.label, edge.cardinality)
            .replace('"', "'")
            .replace(['\n', '\r'], " ");
        out.push_str(&format!(
            "  {} {left}--{right} {} : \"{label}\"\n",
            mermaid_identifier(&from.table.name),
            mermaid_identifier(&to.table.name),
        ));
    }

    out
}

/* DBML ------------------------------------------------------------------ */

/// Definición DBML con `Table`, columnas y `Ref` cuando la etiqueta trae las columnas.
pub fn to_dbml(graph: &SchemaGraphDto) -> String {
    let mut out = String::new();

    for node in &graph.nodes {
        out.push_str(&format!("Table {} {{\n", dbml_string(&node.table.name)));
        for column in ordered_columns(&node.table) {
            let mut attributes = Vec::new();
            if column.is_primary_key {
                attributes.push("pk");
            }
            if !column.nullable {
                attributes.push("not null");
            }
            let suffix = if attributes.is_empty() {
                String::new()
            } else {
                format!(" [{}]", attributes.join(", "))
            };
            out.push_str(&format!(
                "  {} {}{suffix}\n",
                dbml_string(&column.name),
                dbml_type(&column.data_type),
            ));
        }
        out.push_str("}\n\n");
    }

    for edge in &graph.edges {
        let Some(from) = graph.nodes.get(edge.from) else {
            continue;
        };
        let Some(to) = graph.nodes.get(edge.to) else {
            continue;
        };
        let relation = match edge.cardinality {
            CardinalityDto::OneToOne => "-",
            CardinalityDto::OneToMany => ">",
            CardinalityDto::ManyToMany => "<>",
        };
        if let Some((from_table, from_column, to_table, to_column)) = reference_columns(&edge.label)
        {
            out.push_str(&format!(
                "Ref: {}.{} {relation} {}.{}\n",
                dbml_string(&from_table),
                dbml_string(&from_column),
                dbml_string(&to_table),
                dbml_string(&to_column),
            ));
        } else {
            let comment = tf(
                "erd.dbml.relation_comment",
                &[
                    ("cardinality", edge.cardinality.label()),
                    ("from", &from.table.name),
                    ("to", &to.table.name),
                    ("label", &edge.label.replace(['\n', '\r'], " ")),
                ],
            );
            out.push_str(&format!("// {comment}\n"));
        }
    }

    out
}

/// Extrae `(tabla_hija, columna)` y `(tabla_padre, columna)` de la etiqueta del núcleo
/// (`orders.customer_id → customers.id`). Las relaciones N:M no traen columnas y se omiten.
fn reference_columns(label: &str) -> Option<(String, String, String, String)> {
    let (left, right) = label.split_once('→')?;
    let left = left.trim().rsplit_once('.')?;
    let right = right.trim().rsplit_once('.')?;
    Some((
        left.0.trim().to_owned(),
        left.1.trim().to_owned(),
        right.0.trim().to_owned(),
        right.1.trim().to_owned(),
    ))
}

/* SVG ------------------------------------------------------------------- */

/// Colores y fuentes del SVG, resueltos desde los tokens del tema activo.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgPalette {
    pub background: String,
    pub node: String,
    pub line: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub font_ui: String,
    pub font_mono: String,
}

const NODE_HEADER: f64 = 26.0;
const NODE_LINE: f64 = 16.0;

/// SVG autónomo con nodos, columnas, aristas y la cardinalidad en el punto medio.
pub fn to_svg(graph: &SchemaGraphDto, palette: &SvgPalette) -> String {
    let SvgPalette {
        background,
        node: node_fill,
        line,
        text,
        muted,
        accent,
        font_ui,
        font_mono,
    } = palette;
    let font_ui = xml_escape(font_ui);
    let font_mono = xml_escape(font_mono);
    let width = graph.width.max(320.0);
    let height = graph.height.max(200.0);
    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\" role=\"img\" \
         aria-label=\"{}\">\n",
        xml_escape(&tf("erd.svg.aria", &[("database", &graph.database)])),
    ));
    out.push_str(&format!(
        "  <title>{}</title>\n",
        xml_escape(&tf(
            "erd.svg.title",
            &[
                ("database", &graph.database),
                ("tables", &graph.nodes.len().to_string()),
                ("relations", &graph.edges.len().to_string()),
            ],
        ))
    ));
    out.push_str(&format!(
        "  <rect width=\"{width}\" height=\"{height}\" fill=\"{background}\"/>\n"
    ));

    // Aristas primero para que los nodos queden por encima.
    for edge in &graph.edges {
        let (Some(from), Some(to)) = (graph.nodes.get(edge.from), graph.nodes.get(edge.to)) else {
            continue;
        };
        let x1 = from.x + from.width / 2.0;
        let y1 = from.y + from.height / 2.0;
        let x2 = to.x + to.width / 2.0;
        let y2 = to.y + to.height / 2.0;
        let mid_x = (x1 + x2) / 2.0;
        let mid_y = (y1 + y2) / 2.0;
        out.push_str("  <g>\n");
        if !edge.label.is_empty() {
            out.push_str(&format!("    <title>{}</title>\n", xml_escape(&edge.label)));
        }
        out.push_str(&format!(
            "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" \
             stroke=\"{line}\" stroke-width=\"1.5\"/>\n"
        ));
        out.push_str(&format!(
            "    <text x=\"{mid_x}\" y=\"{}\" fill=\"{accent}\" font-size=\"11\" \
             font-family=\"{font_mono}\" text-anchor=\"middle\">{}</text>\n",
            mid_y - 4.0,
            xml_escape(edge.cardinality.label()),
        ));
        out.push_str("  </g>\n");
    }

    for node in &graph.nodes {
        out.push_str(&format!(
            "  <g>\n    <title>{}</title>\n",
            xml_escape(&tf("erd.svg.table", &[("name", &node.table.name)]))
        ));
        out.push_str(&format!(
            "    <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"8\" \
             fill=\"{node_fill}\" stroke=\"{line}\"/>\n",
            node.x, node.y, node.width, node.height,
        ));
        out.push_str(&format!(
            "    <text x=\"{}\" y=\"{}\" fill=\"{text}\" font-size=\"15\" \
             font-weight=\"600\" font-family=\"{font_ui}\">{}</text>\n",
            node.x + 10.0,
            node.y + 18.0,
            xml_escape(&truncate(&node.table.name, node.width, 7.6)),
        ));

        let visible = ((node.height - NODE_HEADER) / NODE_LINE).floor().max(0.0) as usize;
        for (index, column) in ordered_columns(&node.table)
            .into_iter()
            .take(visible)
            .enumerate()
        {
            let y = node.y + NODE_HEADER + index as f64 * NODE_LINE + 11.0;
            let badge = column_key(&node.table, column);
            out.push_str(&format!(
                "    <text x=\"{}\" y=\"{y}\" fill=\"{muted}\" font-size=\"11\" \
                 font-family=\"{font_mono}\">{}</text>\n",
                node.x + 10.0,
                xml_escape(&format!(
                    "{}{}",
                    truncate(&column.name, node.width * 0.6, 6.6),
                    if badge.is_empty() {
                        String::new()
                    } else {
                        format!(" ({badge})")
                    },
                )),
            ));
        }
        out.push_str("  </g>\n");
    }

    out.push_str("</svg>\n");
    out
}

/* Utilidades ------------------------------------------------------------ */

fn ordered_columns(table: &TableDto) -> Vec<&ColumnDto> {
    let mut columns: Vec<&ColumnDto> = table.columns.iter().collect();
    columns.sort_by_key(|column| {
        (
            !column.is_primary_key,
            !is_foreign_key(table, &column.name),
            column.ordinal,
        )
    });
    columns
}

fn is_foreign_key(table: &TableDto, name: &str) -> bool {
    table
        .foreign_keys
        .iter()
        .any(|key| key.columns.iter().any(|column| column == name))
}

fn column_key(table: &TableDto, column: &ColumnDto) -> String {
    if column.is_primary_key {
        "PK".to_owned()
    } else if is_foreign_key(table, &column.name) {
        "FK".to_owned()
    } else {
        String::new()
    }
}

fn edge_label(label: &str, cardinality: CardinalityDto) -> &str {
    if label.trim().is_empty() {
        cardinality.label()
    } else {
        label
    }
}

/// Identificador seguro para Mermaid: letras, dígitos y `_`, sin empezar por dígito.
fn mermaid_identifier(name: &str) -> String {
    let mut out = String::new();
    let mut pending_underscore = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            if pending_underscore && !out.is_empty() {
                out.push('_');
            }
            pending_underscore = false;
            out.push(character);
        } else {
            pending_underscore = true;
        }
    }
    if out.is_empty() {
        return "tabla".to_owned();
    }
    if out.starts_with(|character: char| character.is_ascii_digit()) {
        out.insert_str(0, "t_");
    }
    out
}

fn dbml_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Tipo DBML: se deja legible pero sin espacios que rompan el parser.
fn dbml_type(data_type: &str) -> String {
    let mut out = String::new();
    let mut pending_underscore = false;
    for character in data_type.chars() {
        if character.is_ascii_alphanumeric() || character == '(' || character == ')' {
            if pending_underscore && !out.is_empty() {
                out.push('_');
            }
            pending_underscore = false;
            out.push(character);
        } else {
            pending_underscore = true;
        }
    }
    if out.is_empty() {
        "text".to_owned()
    } else {
        out
    }
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Recorta por caracteres para no partir un carácter multibyte; añade `…` si sobra texto.
fn truncate(value: &str, width: f64, char_width: f64) -> String {
    let limit = (width / char_width).floor().max(1.0) as usize;
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    let mut out: String = value.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use arka_db_contract::schema::{GraphEdgeDto, GraphNodeDto};

    use super::*;
    use crate::features::fixtures::table;

    fn graph() -> SchemaGraphDto {
        SchemaGraphDto {
            connection: "pg".to_owned(),
            database: "shop".to_owned(),
            nodes: vec![
                GraphNodeDto {
                    schema: "main".to_owned(),
                    table: table("customers", &["id", "name"], &["id"], &[]),
                    x: 0.0,
                    y: 0.0,
                    width: 220.0,
                    height: 96.0,
                },
                GraphNodeDto {
                    schema: "main".to_owned(),
                    table: table(
                        "orders",
                        &["id", "customer_id"],
                        &["id"],
                        &[("customer_id", "customers")],
                    ),
                    x: 280.0,
                    y: 0.0,
                    width: 220.0,
                    height: 96.0,
                },
            ],
            edges: vec![GraphEdgeDto {
                from: 0,
                to: 1,
                cardinality: CardinalityDto::OneToMany,
                label: "orders.customer_id → customers.id".to_owned(),
            }],
            width: 520.0,
            height: 140.0,
        }
    }

    fn palette() -> SvgPalette {
        SvgPalette {
            background: "var-bg".to_owned(),
            node: "var-node".to_owned(),
            line: "var-line".to_owned(),
            text: "var-text".to_owned(),
            muted: "var-muted".to_owned(),
            accent: "var-accent".to_owned(),
            font_ui: "Hanken Grotesk, sans-serif".to_owned(),
            font_mono: "JetBrains Mono, monospace".to_owned(),
        }
    }

    #[test]
    fn f_04_5_mermaid_lists_tables_columns_and_relationships() {
        let mermaid = to_mermaid(&graph());
        assert!(mermaid.starts_with("erDiagram\n"));
        assert!(mermaid.contains("  customers {\n"));
        assert!(mermaid.contains("    int id PK\n"));
        assert!(mermaid.contains("    int customer_id FK\n"));
        assert!(
            mermaid.contains("  customers ||--o{ orders : \"orders.customer_id → customers.id\"\n")
        );
    }

    #[test]
    fn f_04_5_dbml_emits_tables_and_refs() {
        let dbml = to_dbml(&graph());
        assert!(dbml.contains("Table \"customers\" {\n"));
        assert!(dbml.contains("  \"id\" int [pk, not null]\n"));
        assert!(dbml.contains("Table \"orders\" {"));
        assert!(dbml.contains("Ref: \"orders\".\"customer_id\" > \"customers\".\"id\"\n"));
    }

    #[test]
    fn f_04_5_svg_uses_dto_geometry_and_cardinality() {
        let svg = to_svg(&graph(), &palette());
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(svg.contains("viewBox=\"0 0 520 200\""));
        assert!(svg.contains(">customers</text>"));
        assert!(svg.contains(">orders</text>"));
        assert!(svg.contains(">1:N</text>"));
        // Los colores vienen del tema (tokens), nunca de constantes en Rust.
        assert!(svg.contains("stroke=\"var-line\""));
        assert!(svg.contains("fill=\"var-node\""));
        assert!(svg.contains("font-family=\"Hanken Grotesk, sans-serif\""));
        assert!(!svg.contains('#'), "sin hex sueltos: {svg}");
        assert!(svg.ends_with("</svg>\n"));
    }

    #[test]
    fn f_04_5_names_are_escaped_per_format() {
        let mut graph = graph();
        graph.nodes[0].table.name = "weird & <name>".to_owned();
        graph.nodes[0].table.columns[0].name = "id \"x\"".to_owned();

        let svg = to_svg(&graph, &palette());
        assert!(svg.contains("weird &amp; &lt;name&gt;"));
        assert!(!svg.contains("weird & <name>"));

        let mermaid = to_mermaid(&graph);
        assert!(mermaid.contains("  weird_name {"), "{mermaid}");
        assert!(mermaid.contains("    int id_x PK"), "{mermaid}");

        let dbml = to_dbml(&graph);
        assert!(dbml.contains("Table \"weird & <name>\" {"));
        assert!(dbml.contains("  \"id \\\"x\\\"\" int [pk, not null]"));
    }

    #[test]
    fn f_04_5_erd_filename_names_connection_database_and_date() {
        let name = default_filename("Tienda", "shop", ErdFormat::Svg);
        assert!(name.starts_with("tienda-shop-erd-"), "{name}");
        assert!(name.ends_with(".svg"), "{name}");
        assert!(erd_filename("Tienda", "shop", "png").ends_with(".png"));
    }
}
