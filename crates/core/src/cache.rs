use crate::model::{CacheStatus, ForecastSeries};

/// Compute cache freshness and remaining forecast horizon from timestamps (pure, no IO).
pub fn compute_cache_status(
    _forecast: &ForecastSeries,
    _now_epoch_ms: i64,
    _stale_after_hours: f64,
) -> CacheStatus {
    todo!("implemented by Agent C")
}
