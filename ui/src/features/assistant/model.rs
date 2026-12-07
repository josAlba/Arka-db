// SPDX-License-Identifier: GPL-3.0-or-later

//! Lógica del panel de IA: círculo de contexto y bloques de código.

/// Ventana supuesta mientras no se conozca la del modelo.
const DEFAULT_WINDOW: u32 = 128_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub used: u32,
    pub limit: u32,
    pub percent: u32,
}

impl Usage {
    /// Clase del anillo: avisa a partir del 70 % y alarma a partir del 90 %.
    pub fn level(self) -> &'static str {
        match self.percent {
            90.. => "danger",
            70.. => "warning",
            _ => "",
        }
    }
}

/// Aproximación de ~4 caracteres por token.
pub fn estimate_tokens(text: &str) -> u32 {
    u32::try_from(text.chars().count().div_ceil(4)).unwrap_or(u32::MAX)
}

/// Esquema + conversación + borrador frente a la ventana del modelo.
pub fn context_usage<'a>(
    schema_tokens: u32,
    texts: impl IntoIterator<Item = &'a str>,
    context_length: Option<u32>,
) -> Usage {
    let used = texts
        .into_iter()
        .map(estimate_tokens)
        .fold(schema_tokens, u32::saturating_add);
    let limit = context_length.unwrap_or(DEFAULT_WINDOW).max(1);
    let percent = (u64::from(used) * 100 / u64::from(limit)).min(100) as u32;
    Usage {
        used,
        limit,
        percent,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    Code { language: String, code: String },
}

/// Separa los bloques ``` para mostrarlos aparte con su botón de copiar.
pub fn segments(answer: &str) -> Vec<Segment> {
    let mut parts = Vec::new();
    let mut buffer: Vec<&str> = Vec::new();
    let mut language: Option<String> = None;
    let flush = |parts: &mut Vec<Segment>, buffer: &mut Vec<&str>, language: Option<String>| {
        let body = buffer.join("\n");
        buffer.clear();
        match language {
            Some(language) => parts.push(Segment::Code {
                language,
                code: body.trim_end().to_owned(),
            }),
            None if !body.trim().is_empty() => {
                parts.push(Segment::Text(body.trim().to_owned()));
            }
            None => {}
        }
    };

    for line in answer.lines() {
        match line.trim_start().strip_prefix("```") {
            Some(rest) => {
                let opening = language.is_none().then(|| rest.trim().to_owned());
                flush(&mut parts, &mut buffer, language.take());
                language = opening;
            }
            None => buffer.push(line),
        }
    }
    flush(&mut parts, &mut buffer, language);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f_11_context_ring_adds_schema_history_and_draft() {
        let usage = context_usage(1_000, ["abcd", "abcdefgh"], Some(2_000));

        assert_eq!((usage.used, usage.limit, usage.percent), (1_003, 2_000, 50));
        assert_eq!(usage.level(), "");
        assert_eq!(context_usage(1_400, [], Some(2_000)).level(), "warning");
        let full = context_usage(5_000, [], Some(2_000));
        assert_eq!((full.percent, full.level()), (100, "danger"));
        assert_eq!(context_usage(0, [], None).limit, 128_000);
    }

    #[test]
    fn f_11_answers_split_into_text_and_code() {
        let parts = segments("Prueba:\n```sql\nSELECT 1;\n```\nListo");

        assert_eq!(
            parts,
            [
                Segment::Text("Prueba:".to_owned()),
                Segment::Code {
                    language: "sql".to_owned(),
                    code: "SELECT 1;".to_owned()
                },
                Segment::Text("Listo".to_owned()),
            ]
        );
        assert_eq!(
            segments("```\nsin cerrar"),
            [Segment::Code {
                language: String::new(),
                code: "sin cerrar".to_owned()
            }]
        );
    }
}
