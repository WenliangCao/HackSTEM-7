use crate::model::{CacheStatus, ForecastSeries};

/// Compute cache freshness and remaining forecast horizon from timestamps (pure, no IO).
pub fn compute_cache_status(
    forecast: &ForecastSeries,
    now_epoch_ms: i64,
    stale_after_hours: f64,
) -> CacheStatus {
    let age_hours = ((now_epoch_ms - forecast.fetched_at_epoch_ms) as f64 / 3_600_000.0).max(0.0);

    CacheStatus {
        fetched_at_epoch_ms: forecast.fetched_at_epoch_ms,
        age_hours,
        is_stale: age_hours > stale_after_hours,
        remaining_horizon_hours: forecast
            .hours
            .iter()
            .filter(|hour| hour.epoch_ms >= now_epoch_ms)
            .count(),
    }
}
