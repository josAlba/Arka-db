// SPDX-License-Identifier: GPL-3.0-or-later

//! Línea de tiempo por fases de una consulta (F-07.7).
//!
//! La lógica de actualización, orden canónico y formato es pura: el panel solo pinta el
//! resultado. Las fases llegan en vivo por `query.phase` y el resumen final las consolida.

use crate::features::map::glyphs;
use arka_db_contract::query::{
    QueryPhaseDto, QueryPhaseDtoKind, QueryPhaseStatusDto, QuerySummaryDto,
};
use leptos::prelude::*;

use crate::i18n::{t, tf};

/// Fases en el orden en que ocurren dentro de una consulta.
pub const PHASES: [QueryPhaseDtoKind; 7] = [
    QueryPhaseDtoKind::Connect,
    QueryPhaseDtoKind::Prepare,
    QueryPhaseDtoKind::Send,
    QueryPhaseDtoKind::Execute,
    QueryPhaseDtoKind::FirstRow,
    QueryPhaseDtoKind::Stream,
    QueryPhaseDtoKind::Finish,
];

/// Motivo que se muestra cuando una fase no llegó a ejecutarse.
pub fn skipped_reason() -> &'static str {
    t("timeline.skipped_reason")
}

/// Vista de una fase: el DTO del contrato más lo que necesita el panel para pintarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseView {
    pub phase: QueryPhaseDtoKind,
    pub status: QueryPhaseStatusDto,
    pub duration_ms: Option<u64>,
    pub detail: Option<String>,
}

impl From<QueryPhaseDto> for PhaseView {
    fn from(dto: QueryPhaseDto) -> Self {
        Self {
            phase: dto.phase,
            status: dto.status,
            duration_ms: dto.duration_ms,
            detail: dto.detail,
        }
    }
}

/// Etiquetas en el idioma activo, en el mismo orden que [`PHASES`].
pub fn labels() -> [&'static str; 7] {
    PHASES.map(label)
}

/// Etiqueta de una fase concreta.
pub fn label(phase: QueryPhaseDtoKind) -> &'static str {
    match phase {
        QueryPhaseDtoKind::Connect => t("timeline.phase.connect"),
        QueryPhaseDtoKind::Prepare => t("timeline.phase.prepare"),
        QueryPhaseDtoKind::Send => t("timeline.phase.send"),
        QueryPhaseDtoKind::Execute => t("timeline.phase.execute"),
        QueryPhaseDtoKind::FirstRow => t("timeline.phase.first_row"),
        QueryPhaseDtoKind::Stream => t("timeline.phase.stream"),
        QueryPhaseDtoKind::Finish => t("timeline.phase.finish"),
    }
}

/// Actualiza la fase recibida sin duplicarla y mantiene el orden canónico.
///
/// Un estado final (`Done`, `Failed`, `Skipped`) nunca retrocede a `Running`; si llega una
/// actualización en vivo después del cierre, se conserva el estado ya consolidado.
pub fn apply_phase(current: &[PhaseView], incoming: QueryPhaseDto) -> Vec<PhaseView> {
    let mut next = canonical(current);
    upsert(&mut next, PhaseView::from(incoming));
    next
}

/// Consolida la línea de tiempo con el resumen final.
///
/// `summary.phases` es la fuente autoritativa cuando trae fases; si viene vacío (motores
/// antiguos) se conserva lo que llegó en vivo. Las fases ausentes se completan como `Skipped`
/// con el motivo «no ejecutada», nunca con 0 ms.
pub fn finalize(current: &[PhaseView], summary: &QuerySummaryDto) -> Vec<PhaseView> {
    let mut next = Vec::new();
    if summary.phases.is_empty() {
        for phase in canonical(current) {
            upsert(&mut next, phase);
        }
    } else {
        for phase in &summary.phases {
            upsert(&mut next, PhaseView::from(phase.clone()));
        }
    }

    for phase in PHASES {
        insert_skipped_if_missing(&mut next, phase);
    }
    next
}

/// Cierra el error en la fase que estaba en curso y omite las posteriores.
///
/// Si el motor ya emitió la fase como `Failed`, se usa esa para colocar el mensaje. Las fases
/// que nunca llegaron a emitirse también aparecen como omitidas para que la lista sea completa.
pub fn fail_running(current: &[PhaseView], detail: Option<String>) -> Vec<PhaseView> {
    let mut next = canonical(current);
    let Some(index) = next
        .iter()
        .position(|phase| phase.status == QueryPhaseStatusDto::Running)
        .or_else(|| {
            next.iter()
                .position(|phase| phase.status == QueryPhaseStatusDto::Failed)
        })
    else {
        return next;
    };

    next[index].status = QueryPhaseStatusDto::Failed;
    if let Some(detail) = detail {
        next[index].detail = Some(detail);
    }

    for phase in next.iter_mut().skip(index + 1) {
        if matches!(
            phase.status,
            QueryPhaseStatusDto::Pending | QueryPhaseStatusDto::Running
        ) {
            phase.status = QueryPhaseStatusDto::Skipped;
            phase.duration_ms = None;
            phase
                .detail
                .get_or_insert_with(|| skipped_reason().to_owned());
        }
    }

    // La lista siempre muestra las siete fases; las que nunca se emitieron quedan omitidas.
    for phase in PHASES {
        insert_skipped_if_missing(&mut next, phase);
    }
    next
}

/// Formato humano de una duración: `0` → `<1 ms`, `1200` → `1,2 s`.
pub fn format_duration(ms: u64) -> String {
    if ms < 1 {
        return "<1 ms".to_owned();
    }
    if ms < 1_000 {
        return format!("{ms} ms");
    }

    let whole = ms / 1_000;
    let tenths = (ms % 1_000) / 100;
    if tenths == 0 {
        format!("{whole} s")
    } else {
        crate::i18n::decimal_separator(&format!("{whole}.{tenths} s"))
    }
}

/// Icono textual del estado; nunca depende solo del color.
pub fn status_symbol(status: QueryPhaseStatusDto) -> &'static str {
    match status {
        QueryPhaseStatusDto::Pending => "○",
        QueryPhaseStatusDto::Running => "◐",
        QueryPhaseStatusDto::Done => "✓",
        QueryPhaseStatusDto::Failed => "✕",
        QueryPhaseStatusDto::Skipped => "—",
    }
}

/// Nombre del estado para lectores de pantalla y texto visible.
pub fn status_label(status: QueryPhaseStatusDto) -> &'static str {
    match status {
        QueryPhaseStatusDto::Pending => t("timeline.status.pending"),
        QueryPhaseStatusDto::Running => t("timeline.status.running"),
        QueryPhaseStatusDto::Done => t("timeline.status.done"),
        QueryPhaseStatusDto::Failed => t("timeline.status.failed"),
        QueryPhaseStatusDto::Skipped => t("timeline.status.skipped"),
    }
}

/// Clase CSS de la fila según su estado.
pub fn status_class(status: QueryPhaseStatusDto) -> &'static str {
    match status {
        QueryPhaseStatusDto::Pending => "query-timeline__row--pending",
        QueryPhaseStatusDto::Running => "query-timeline__row--running",
        QueryPhaseStatusDto::Done => "query-timeline__row--done",
        QueryPhaseStatusDto::Failed => "query-timeline__row--failed",
        QueryPhaseStatusDto::Skipped => "query-timeline__row--skipped",
    }
}

fn is_terminal(status: QueryPhaseStatusDto) -> bool {
    matches!(
        status,
        QueryPhaseStatusDto::Done | QueryPhaseStatusDto::Failed | QueryPhaseStatusDto::Skipped
    )
}

fn canonical(current: &[PhaseView]) -> Vec<PhaseView> {
    let mut next = Vec::with_capacity(current.len());
    for phase in current {
        upsert(&mut next, phase.clone());
    }
    next
}

fn upsert(phases: &mut Vec<PhaseView>, incoming: PhaseView) {
    if let Some(existing) = phases
        .iter_mut()
        .find(|phase| phase.phase == incoming.phase)
    {
        merge(existing, incoming);
        return;
    }

    let position = canonical_index(incoming.phase);
    let index = phases
        .iter()
        .position(|phase| canonical_index(phase.phase) > position)
        .unwrap_or(phases.len());
    phases.insert(index, incoming);
}

fn merge(existing: &mut PhaseView, incoming: PhaseView) {
    // Un cierre consolidado no vuelve a «en curso» aunque llegue un evento retrasado.
    if is_terminal(existing.status) && !is_terminal(incoming.status) {
        return;
    }

    existing.status = incoming.status;
    let duration_ms = incoming.duration_ms.or(existing.duration_ms);
    let detail = incoming.detail.or_else(|| existing.detail.take());
    existing.duration_ms = duration_ms;
    existing.detail = detail;
}

fn insert_skipped_if_missing(phases: &mut Vec<PhaseView>, phase: QueryPhaseDtoKind) {
    if phases.iter().any(|view| view.phase == phase) {
        return;
    }

    let skipped = PhaseView {
        phase,
        status: QueryPhaseStatusDto::Skipped,
        duration_ms: None,
        detail: Some(skipped_reason().to_owned()),
    };
    let position = canonical_index(phase);
    let index = phases
        .iter()
        .position(|view| canonical_index(view.phase) > position)
        .unwrap_or(phases.len());
    phases.insert(index, skipped);
}

fn canonical_index(phase: QueryPhaseDtoKind) -> usize {
    match phase {
        QueryPhaseDtoKind::Connect => 0,
        QueryPhaseDtoKind::Prepare => 1,
        QueryPhaseDtoKind::Send => 2,
        QueryPhaseDtoKind::Execute => 3,
        QueryPhaseDtoKind::FirstRow => 4,
        QueryPhaseDtoKind::Stream => 5,
        QueryPhaseDtoKind::Finish => 6,
    }
}

/// Tramo de una fase sobre la regla de coordenadas, en porcentaje del eje.
#[derive(Debug, Clone, PartialEq)]
pub struct RulerSegment {
    pub phase: QueryPhaseDtoKind,
    pub status: QueryPhaseStatusDto,
    pub left: f64,
    pub width: f64,
}

/// Fracción del eje que se reserva a la fase en curso, que aún no tiene duración.
const RUNNING_SHARE: f64 = 0.15;

/// Escala del eje en milisegundos: la suma de las fases medidas o el total, lo que sea mayor.
pub fn ruler_scale(phases: &[PhaseView], total_ms: Option<u64>) -> u64 {
    let measured: u64 = phases.iter().filter_map(|phase| phase.duration_ms).sum();
    measured.max(total_ms.unwrap_or(0))
}

/// Coloca las fases medidas sobre el eje en orden canónico (F-07.7).
///
/// Las fases omitidas no ocupan eje. La fase en curso, sin duración todavía, ocupa el tramo
/// final; si no hay nada medido, ocupa el eje entero (progreso indeterminado).
pub fn ruler_segments(phases: &[PhaseView], total_ms: Option<u64>) -> Vec<RulerSegment> {
    let scale = ruler_scale(phases, total_ms) as f64;
    let running = phases
        .iter()
        .find(|phase| phase.status == QueryPhaseStatusDto::Running && phase.duration_ms.is_none());
    let measured_share = match (running.is_some(), scale > 0.0) {
        (true, true) => 1.0 - RUNNING_SHARE,
        (true, false) => 0.0,
        (false, _) => 1.0,
    };

    let mut segments = Vec::new();
    let mut cursor = 0.0;
    if scale > 0.0 {
        for phase in phases {
            let Some(duration) = phase.duration_ms else {
                continue;
            };
            let width = duration as f64 / scale * measured_share * 100.0;
            segments.push(RulerSegment {
                phase: phase.phase,
                status: phase.status,
                left: cursor,
                width,
            });
            cursor += width;
        }
    }
    if let Some(running) = running {
        segments.push(RulerSegment {
            phase: running.phase,
            status: running.status,
            left: cursor,
            width: (100.0 - cursor).max(0.0),
        });
    }
    segments
}

/// Marcas del eje: origen, mitad y fondo de escala, con su cifra en milisegundos.
pub fn ruler_ticks(scale_ms: u64) -> Vec<(f64, String)> {
    if scale_ms == 0 {
        return Vec::new();
    }
    vec![
        (0.0, "0".to_owned()),
        (50.0, format_duration(scale_ms / 2)),
        (100.0, format_duration(scale_ms)),
    ]
}

/// Texto de la línea viva que anuncia la fase actual o el cierre.
fn live_text(phases: &[PhaseView], total_ms: Option<u64>) -> String {
    if let Some(running) = phases
        .iter()
        .find(|phase| phase.status == QueryPhaseStatusDto::Running)
    {
        return tf("timeline.live.running", &[("phase", label(running.phase))]);
    }
    if let Some(failed) = phases
        .iter()
        .find(|phase| phase.status == QueryPhaseStatusDto::Failed)
    {
        let detail = failed
            .detail
            .as_deref()
            .unwrap_or_else(|| t("timeline.live.failed_detail"));
        return tf(
            "timeline.live.failed",
            &[("phase", label(failed.phase)), ("detail", detail)],
        );
    }
    if let Some(total) = total_ms {
        return tf(
            "timeline.live.done_in",
            &[("duration", &format_duration(total))],
        );
    }
    if phases
        .iter()
        .any(|phase| phase.status == QueryPhaseStatusDto::Done)
    {
        return t("timeline.live.done").to_owned();
    }
    t("timeline.live.pending").to_owned()
}

/// Línea de tiempo visible debajo del editor. Sin fases no ocupa espacio.
#[component]
pub fn QueryTimeline(
    phases: Signal<Vec<PhaseView>>,
    total_ms: Signal<Option<u64>>,
    open: RwSignal<bool>,
) -> impl IntoView {
    view! {
        <Show when=move || !phases.get().is_empty()>
            <section class="query-timeline" aria-label=move || t("timeline.aria")>
                <header class="query-timeline__header">
                    <h3 class="query-timeline__title">{move || t("timeline.title")}</h3>
                    <span class="query-timeline__total">
                        {move || total_ms
                            .get()
                            .map(|ms| tf("timeline.total", &[("duration", &format_duration(ms))]))
                            .unwrap_or_default()}
                    </span>
                    <button
                        type="button"
                        class="query-timeline__toggle"
                        aria-expanded=move || open.get()
                        aria-controls="query-timeline-phases"
                        on:click=move |_| open.update(|open| *open = !*open)
                    >
                        {move || if open.get() { t("timeline.collapse") } else { t("timeline.expand") }}
                    </button>
                </header>

                // Plegada, la línea de tiempo es una sola fila: el texto vivo sigue para los
                // lectores de pantalla y la regla se oculta para dejar sitio al grid.
                <p
                    class="query-timeline__live"
                    class:arka-sr-only=move || !open.get()
                    aria-live="polite"
                >
                    {move || live_text(&phases.get(), total_ms.get())}
                </p>

                // Regla de coordenadas: cada fase ocupa su tramo del eje; la lista accesible
                // de abajo da las mismas cifras en texto, así que la regla es decorativa.
                <div class="query-ruler" aria-hidden="true" class:arka-sr-only=move || !open.get()>
                    <div class="query-ruler__axis">
                        {move || {
                            ruler_segments(&phases.get(), total_ms.get())
                                .into_iter()
                                .map(|segment| {
                                    let class = format!(
                                        "query-ruler__segment {}",
                                        status_class(segment.status)
                                            .replace("query-timeline__row--", "query-ruler__segment--"),
                                    );
                                    let style = format!(
                                        "left:{:.3}%;width:{:.3}%",
                                        segment.left, segment.width,
                                    );
                                    view! { <span class=class style=style title=label(segment.phase)></span> }
                                })
                                .collect_view()
                        }}
                    </div>
                    {move || {
                        ruler_ticks(ruler_scale(&phases.get(), total_ms.get()))
                            .into_iter()
                            .map(|(position, text)| {
                                view! {
                                    <span class="query-ruler__tick" style=format!("left:{position}%")>
                                        {text}
                                    </span>
                                }
                            })
                            .collect_view()
                    }}
                </div>

                <Show when=move || open.get()>
                    <ol
                        id="query-timeline-phases"
                        class="query-timeline__phases"
                        role="list"
                    >
                        {move || {
                            phases
                                .get()
                                .into_iter()
                                .map(|phase| {
                                    let label = label(phase.phase);
                                    let status = status_label(phase.status);
                                    let symbol = status_symbol(phase.status);
                                    let row_class = format!(
                                        "query-timeline__row {}",
                                        status_class(phase.status),
                                    );
                                    let duration = phase
                                        .duration_ms
                                        .map(format_duration)
                                        .unwrap_or_default();
                                    let state_text = (phase.status != QueryPhaseStatusDto::Done)
                                        .then_some(status);
                                    let aria = format!(
                                        "{label}: {status}{}{}",
                                        phase
                                            .duration_ms
                                            .map(|ms| format!(", {}", format_duration(ms)))
                                            .unwrap_or_default(),
                                        phase
                                            .detail
                                            .as_deref()
                                            .map(|detail| format!(", {detail}"))
                                            .unwrap_or_default(),
                                    );
                                    let detail = phase.detail;
                                    let code = format!("{:02}", canonical_index(phase.phase) + 1);
                                    view! {
                                        <li role="listitem" class=row_class aria-label=aria>
                                            <span class="query-timeline__index" aria-hidden="true">
                                                {code}
                                            </span>
                                            <span
                                                class="query-timeline__icon"
                                                aria-hidden="true"
                                            >
                                                {glyphs::symbol(symbol, 12)}
                                            </span>
                                            <span class="query-timeline__label">{label}</span>
                                            <span class="query-timeline__duration">
                                                {duration}
                                            </span>
                                            <span class="query-timeline__detail">
                                                {state_text.map(|state| view! {
                                                    <span class="query-timeline__state">
                                                        {state}
                                                    </span>
                                                })}
                                                {detail.map(|detail| view! {
                                                    <span class="query-timeline__note">
                                                        {detail}
                                                    </span>
                                                })}
                                            </span>
                                        </li>
                                    }
                                })
                                .collect_view()
                        }}
                    </ol>
                </Show>
            </section>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arka_db_contract::query::StatementKindDto;

    fn phase(
        phase: QueryPhaseDtoKind,
        status: QueryPhaseStatusDto,
        duration_ms: Option<u64>,
        detail: Option<&str>,
    ) -> QueryPhaseDto {
        QueryPhaseDto {
            phase,
            status,
            duration_ms,
            detail: detail.map(str::to_owned),
        }
    }

    fn summary(phases: Vec<QueryPhaseDto>) -> QuerySummaryDto {
        QuerySummaryDto {
            truncated: false,
            columns: Vec::new(),
            rows: 0,
            affected_rows: None,
            duration_ms: 298,
            cancelled: false,
            kind: StatementKindDto::Select,
            phases,
            statements: Vec::new(),
        }
    }

    fn kinds(phases: &[PhaseView]) -> Vec<QueryPhaseDtoKind> {
        phases.iter().map(|phase| phase.phase).collect()
    }

    #[test]
    fn f_07_7_apply_phase_updates_by_phase_without_duplicates() {
        let mut phases = apply_phase(
            &[],
            phase(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Running,
                None,
                None,
            ),
        );
        phases = apply_phase(
            &phases,
            phase(
                QueryPhaseDtoKind::Execute,
                QueryPhaseStatusDto::Running,
                None,
                None,
            ),
        );
        phases = apply_phase(
            &phases,
            phase(
                QueryPhaseDtoKind::Prepare,
                QueryPhaseStatusDto::Running,
                None,
                None,
            ),
        );

        assert_eq!(
            kinds(&phases),
            vec![
                QueryPhaseDtoKind::Connect,
                QueryPhaseDtoKind::Prepare,
                QueryPhaseDtoKind::Execute,
            ],
            "se inserta en orden canónico aunque lleguen desordenadas"
        );

        phases = apply_phase(
            &phases,
            phase(
                QueryPhaseDtoKind::Prepare,
                QueryPhaseStatusDto::Skipped,
                None,
                Some("protocolo simple"),
            ),
        );
        assert_eq!(phases[1].status, QueryPhaseStatusDto::Skipped);
        assert_eq!(phases[1].detail.as_deref(), Some("protocolo simple"));

        phases = apply_phase(
            &phases,
            phase(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Done,
                Some(12),
                Some("PostgreSQL 16.3"),
            ),
        );
        assert_eq!(phases.len(), 3, "la fase no se duplica");
        assert_eq!(phases[0].status, QueryPhaseStatusDto::Done);
        assert_eq!(phases[0].duration_ms, Some(12));
        assert_eq!(phases[0].detail.as_deref(), Some("PostgreSQL 16.3"));

        // Un evento retrasado no vuelve a abrir una fase ya cerrada.
        phases = apply_phase(
            &phases,
            phase(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Running,
                None,
                None,
            ),
        );
        assert_eq!(phases[0].status, QueryPhaseStatusDto::Done);
        assert_eq!(phases[0].duration_ms, Some(12));
    }

    #[test]
    fn f_07_7_labels_follow_the_canonical_order() {
        assert_eq!(
            labels(),
            [
                "Conectar",
                "Preparar",
                "Enviar sentencia",
                "Ejecutar",
                "Primera fila",
                "Recibir filas",
                "Cerrar",
            ]
        );
        assert_eq!(label(QueryPhaseDtoKind::FirstRow), "Primera fila");
        assert_eq!(label(QueryPhaseDtoKind::Stream), "Recibir filas");
        assert_eq!(label(QueryPhaseDtoKind::Finish), "Cerrar");
    }

    #[test]
    fn f_07_7_finalize_uses_summary_phases_and_fills_missing_as_skipped() {
        let current = vec![
            PhaseView::from(phase(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Done,
                Some(7),
                Some("en vivo"),
            )),
            PhaseView::from(phase(
                QueryPhaseDtoKind::Prepare,
                QueryPhaseStatusDto::Running,
                None,
                None,
            )),
        ];
        let summary = summary(vec![
            phase(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Done,
                Some(12),
                Some("SQLite 3.45"),
            ),
            phase(
                QueryPhaseDtoKind::Execute,
                QueryPhaseStatusDto::Done,
                Some(240),
                None,
            ),
        ]);

        let phases = finalize(&current, &summary);

        assert_eq!(kinds(&phases), PHASES.to_vec());
        assert_eq!(phases[0].status, QueryPhaseStatusDto::Done);
        assert_eq!(
            phases[0].detail.as_deref(),
            Some("SQLite 3.45"),
            "el resumen es la fuente final, no lo que llegó en vivo"
        );
        assert_eq!(phases[3].status, QueryPhaseStatusDto::Done);
        assert_eq!(phases[3].duration_ms, Some(240));

        assert_eq!(phases[1].status, QueryPhaseStatusDto::Skipped);
        assert_eq!(phases[1].duration_ms, None);
        assert_eq!(phases[1].detail.as_deref(), Some(skipped_reason()));
        assert_eq!(phases[6].status, QueryPhaseStatusDto::Skipped);
    }

    #[test]
    fn f_07_7_finalize_without_summary_phases_keeps_the_live_timeline() {
        let current = vec![
            PhaseView::from(phase(
                QueryPhaseDtoKind::Send,
                QueryPhaseStatusDto::Done,
                Some(1),
                Some("select"),
            )),
            PhaseView::from(phase(
                QueryPhaseDtoKind::Finish,
                QueryPhaseStatusDto::Done,
                Some(2),
                None,
            )),
        ];

        let phases = finalize(&current, &summary(Vec::new()));

        assert_eq!(kinds(&phases), PHASES.to_vec());
        assert_eq!(phases[2].detail.as_deref(), Some("select"));
        assert_eq!(phases[0].status, QueryPhaseStatusDto::Skipped);
        assert_eq!(phases[0].detail.as_deref(), Some(skipped_reason()));
    }

    #[test]
    fn f_07_7_fail_running_marks_the_exact_phase_and_skips_later_ones() {
        let current = vec![
            PhaseView::from(phase(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Done,
                Some(12),
                None,
            )),
            PhaseView::from(phase(
                QueryPhaseDtoKind::Execute,
                QueryPhaseStatusDto::Running,
                None,
                None,
            )),
        ];

        let phases = fail_running(&current, Some("syntax error at or near FROM".to_owned()));

        assert_eq!(kinds(&phases), PHASES.to_vec());
        assert_eq!(phases[0].status, QueryPhaseStatusDto::Done);
        assert_eq!(phases[3].status, QueryPhaseStatusDto::Failed);
        assert_eq!(
            phases[3].detail.as_deref(),
            Some("syntax error at or near FROM")
        );
        assert_eq!(phases[4].status, QueryPhaseStatusDto::Skipped);
        assert_eq!(phases[6].status, QueryPhaseStatusDto::Skipped);
        assert_eq!(phases[6].duration_ms, None);
        assert_eq!(phases[6].detail.as_deref(), Some(skipped_reason()));
    }

    #[test]
    fn f_07_7_fail_running_also_closes_a_phase_already_reported_as_failed() {
        let current = vec![
            PhaseView::from(phase(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Done,
                Some(4),
                None,
            )),
            PhaseView::from(phase(
                QueryPhaseDtoKind::Prepare,
                QueryPhaseStatusDto::Failed,
                Some(1),
                Some("SQL inválido"),
            )),
        ];

        let phases = fail_running(&current, Some("SQL inválido".to_owned()));

        assert_eq!(phases[1].status, QueryPhaseStatusDto::Failed);
        assert_eq!(phases[1].detail.as_deref(), Some("SQL inválido"));
        assert_eq!(phases[2].status, QueryPhaseStatusDto::Skipped);
        assert_eq!(phases[6].status, QueryPhaseStatusDto::Skipped);
    }

    #[test]
    fn f_07_7_fail_running_without_a_running_phase_is_a_no_op() {
        let current = vec![PhaseView::from(phase(
            QueryPhaseDtoKind::Connect,
            QueryPhaseStatusDto::Done,
            Some(4),
            None,
        ))];

        assert_eq!(fail_running(&current, Some("boom".to_owned())), current);
    }

    fn phase_view(
        phase: QueryPhaseDtoKind,
        status: QueryPhaseStatusDto,
        duration_ms: Option<u64>,
    ) -> PhaseView {
        PhaseView {
            phase,
            status,
            duration_ms,
            detail: None,
        }
    }

    #[test]
    fn f_07_7_ruler_places_measured_phases_in_order_over_the_whole_axis() {
        let phases = vec![
            phase_view(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Done,
                Some(10),
            ),
            phase_view(
                QueryPhaseDtoKind::Prepare,
                QueryPhaseStatusDto::Skipped,
                None,
            ),
            phase_view(
                QueryPhaseDtoKind::Execute,
                QueryPhaseStatusDto::Done,
                Some(30),
            ),
        ];
        let segments = ruler_segments(&phases, Some(40));

        assert_eq!(segments.len(), 2, "lo omitido no ocupa eje");
        assert_eq!(segments[0].phase, QueryPhaseDtoKind::Connect);
        assert_eq!(segments[0].left, 0.0);
        assert_eq!(segments[0].width, 25.0);
        assert_eq!(segments[1].left, 25.0);
        assert_eq!(segments[1].width, 75.0);
    }

    #[test]
    fn f_07_7_ruler_uses_the_larger_of_measured_and_total() {
        let phases = vec![phase_view(
            QueryPhaseDtoKind::Execute,
            QueryPhaseStatusDto::Done,
            Some(50),
        )];
        assert_eq!(ruler_scale(&phases, Some(200)), 200);
        assert_eq!(ruler_scale(&phases, None), 50);
        assert_eq!(ruler_segments(&phases, Some(200))[0].width, 25.0);
    }

    #[test]
    fn f_07_7_ruler_reserves_the_tail_for_the_running_phase() {
        let phases = vec![
            phase_view(
                QueryPhaseDtoKind::Connect,
                QueryPhaseStatusDto::Done,
                Some(20),
            ),
            phase_view(
                QueryPhaseDtoKind::Execute,
                QueryPhaseStatusDto::Running,
                None,
            ),
        ];
        let segments = ruler_segments(&phases, None);
        assert_eq!(segments.len(), 2);
        assert!((segments[0].width - 85.0).abs() < 1e-9);
        assert_eq!(segments[1].status, QueryPhaseStatusDto::Running);
        assert!((segments[1].left - 85.0).abs() < 1e-9);
        assert!((segments[1].width - 15.0).abs() < 1e-9);

        // Sin nada medido, la fase en curso ocupa todo el eje.
        let only_running = vec![phase_view(
            QueryPhaseDtoKind::Connect,
            QueryPhaseStatusDto::Running,
            None,
        )];
        let segments = ruler_segments(&only_running, None);
        assert_eq!(segments.len(), 1);
        assert_eq!((segments[0].left, segments[0].width), (0.0, 100.0));
    }

    #[test]
    fn f_07_7_ruler_ticks_label_origin_middle_and_full_scale_in_ms() {
        assert!(ruler_ticks(0).is_empty());
        assert_eq!(
            ruler_ticks(1_200),
            vec![
                (0.0, "0".to_owned()),
                (50.0, "600 ms".to_owned()),
                (100.0, "1,2 s".to_owned()),
            ]
        );
    }

    #[test]
    fn f_07_7_format_duration_uses_spanish_units() {
        assert_eq!(format_duration(0), "<1 ms");
        assert_eq!(format_duration(1), "1 ms");
        assert_eq!(format_duration(298), "298 ms");
        assert_eq!(format_duration(999), "999 ms");
        assert_eq!(format_duration(1_200), "1,2 s");
        assert_eq!(format_duration(2_000), "2 s");
        assert_eq!(format_duration(59_900), "59,9 s");
    }

    #[test]
    fn f_07_7_status_has_a_symbol_and_a_label_for_every_state() {
        let states = [
            (QueryPhaseStatusDto::Pending, "○", "pendiente"),
            (QueryPhaseStatusDto::Running, "◐", "en curso"),
            (QueryPhaseStatusDto::Done, "✓", "hecha"),
            (QueryPhaseStatusDto::Failed, "✕", "error"),
            (QueryPhaseStatusDto::Skipped, "—", "omitida"),
        ];

        for (status, symbol, label) in states {
            assert_eq!(status_symbol(status), symbol);
            assert_eq!(status_label(status), label);
            assert!(!status_class(status).is_empty());
        }
    }
}
