//! Fixed synthetic runs, independent of the device clock and network.

pub const HOURS: usize = 72;
pub const HEIGHTS: [u16; 4] = [10, 80, 120, 180];
pub const BOUNDARY: &str = "技术演示 · 不用于现场安全决策";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Sample,
    Snapshot,
}

impl Source {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sample => "内置演示样本",
            Self::Snapshot => "离线演示快照",
        }
    }

    pub const fn version(self) -> &'static str {
        match self {
            Self::Sample => "样本 v1 · 2026-11-19",
            Self::Snapshot => "快照 v1 · 2026-11-16",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Mps,
    Kph,
}

impl Unit {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mps => "m/s",
            Self::Kph => "km/h",
        }
    }

    pub fn value(self, mps: f64) -> f64 {
        match self {
            Self::Mps => mps,
            Self::Kph => mps * 3.6,
        }
    }

    pub fn reading(self, mps: Option<f64>) -> String {
        mps.map_or_else(|| "—".to_owned(), |v| format!("{:.1} {}", self.value(v), self.label()))
    }
}

#[derive(Clone, Copy)]
pub struct Site {
    pub id: &'static str,
    pub name: &'static str,
    pub region: &'static str,
    pub zone: &'static str,
    pub offset: i32,
    hub_mps: f64,
    gap: Gap,
}

#[derive(Clone, Copy)]
enum Gap {
    None,
    Hours { height: u16, start: usize, end: usize },
}

pub const SITES: [Site; 5] = [
    Site { id: "north-sea", name: "北海海上风场", region: "英国 · 北海", zone: "Europe/London", offset: 0, hub_mps: 9.4, gap: Gap::None },
    Site { id: "brandenburg", name: "勃兰登堡陆上风场", region: "德国 · 勃兰登堡", zone: "Europe/Berlin", offset: 1, hub_mps: 6.2, gap: Gap::None },
    Site { id: "jiangsu", name: "江苏沿海风场", region: "中国 · 江苏", zone: "Asia/Shanghai", offset: 8, hub_mps: 12.8, gap: Gap::None },
    Site { id: "jutland", name: "日德兰西岸风场", region: "丹麦 · 日德兰", zone: "Europe/Copenhagen", offset: 1, hub_mps: 15.1, gap: Gap::Hours { height: 120, start: 24, end: 32 } },
    Site { id: "fujian", name: "福建近海风场", region: "中国 · 福建", zone: "Asia/Shanghai", offset: 8, hub_mps: 8.6, gap: Gap::Hours { height: 120, start: 0, end: HOURS } },
];

impl Site {
    pub fn timezone(self) -> String {
        format!("{} · UTC{:+03}:00", self.zone, self.offset)
    }

    /// All runs start at 08:00 UTC; the fixed November fixtures have no DST transitions.
    pub fn time(self, source: Source, hour: usize) -> String {
        let day = match source { Source::Sample => 19, Source::Snapshot => 16 };
        let hour = 8 + self.offset as usize + hour;
        format!("11 月 {} 日 {:02}:00", day + hour / 24, hour % 24)
    }

    pub fn wind(self, source: Source, height: u16, hour: usize) -> Option<f64> {
        if hour >= HOURS
            || matches!(self.gap, Gap::Hours { height: h, start, end } if h == height && (start..end).contains(&hour))
            || (source == Source::Snapshot && (48..54).contains(&hour))
        {
            return None;
        }
        let height_adjustment = match height { 10 => -3.5, 80 => -1.2, 120 => 0.0, 180 => 1.3, _ => return None };
        let run_adjustment = if source == Source::Sample { 0.0 } else { -2.0 };
        let phase = hour as f64;
        let speed = self.hub_mps + height_adjustment + run_adjustment
            + 2.1 * (phase * 0.21).sin() + 1.2 * (phase * 0.53).sin();
        Some((speed.max(0.0) * 10.0).round() / 10.0)
    }

    pub fn reading(self, source: Source, height: u16) -> Option<(usize, f64)> {
        (0..HOURS).find_map(|i| self.wind(source, height, i).map(|v| (i, v)))
    }
}

pub fn model_status(speed: Option<f64>) -> &'static str {
    match speed {
        None => "该高度暂无数据",
        Some(v) if v < 3.0 => "低于模型切入风速",
        Some(v) if v < 12.0 => "模型：发电区间",
        Some(v) if v < 25.0 => "模型：额定区间",
        Some(_) => "达到示例切出阈值",
    }
}

pub fn power_mw(speed: f64) -> f64 {
    if !(3.0..25.0).contains(&speed) { 0.0 }
    else if speed >= 12.0 { 3.0 }
    else { 3.0 * (speed.powi(3) - 3.0_f64.powi(3)) / (12.0_f64.powi(3) - 3.0_f64.powi(3)) }
}

#[derive(Default)]
pub struct Range {
    pub points: usize,
    pub limits: Option<(f64, f64)>,
}

pub fn range(data: impl Iterator<Item = Option<f64>>) -> Range {
    data.flatten().fold(Range::default(), |mut r, v| {
        r.points += 1;
        r.limits = Some(r.limits.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
        r
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_thresholds_and_units() {
        assert_eq!(power_mw(2.9), 0.0);
        assert_eq!(power_mw(3.0), 0.0);
        assert!((power_mw(9.4) - 1.417).abs() < 0.002);
        assert_eq!(power_mw(12.0), 3.0);
        assert_eq!(power_mw(24.9), 3.0);
        assert_eq!(power_mw(25.0), 0.0);
        assert_eq!(Unit::Kph.reading(Some(9.4)), "33.8 km/h");
    }

    #[test]
    fn runs_have_distinct_times_and_preserve_missing_points() {
        assert_eq!(SITES[0].time(Source::Sample, 71), "11 月 22 日 07:00");
        assert_eq!(SITES[2].time(Source::Snapshot, 0), "11 月 16 日 16:00");
        assert_eq!(SITES[4].reading(Source::Sample, 120), None);
        assert!(SITES[4].reading(Source::Sample, 80).is_some());
        assert_eq!(range((0..HOURS).map(|i| SITES[3].wind(Source::Sample, 120, i))).points, 64);
    }
}
