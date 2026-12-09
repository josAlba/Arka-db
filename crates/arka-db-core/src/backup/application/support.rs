// SPDX-License-Identifier: GPL-3.0-or-later

use crate::shared::DomainError;

pub(crate) fn elapsed_ms(now: i64, started: i64) -> u64 {
    u64::try_from(now.saturating_sub(started)).unwrap_or(0)
}

pub(crate) fn with_job(error: DomainError, job_id: &str) -> DomainError {
    error.with_detail("job", job_id)
}
