use hackstem_core::{Action, MetricStatus, RiskLevel};
use nsh_base::{Theme, theme};
use nsh_core::prelude::AdaptiveColor;

pub const EMBEDDED_THEME_JSON: &str = include_str!("../../theme.json");

pub fn embedded_theme_tokens() -> nsh_core::element::Tokens {
    Theme::from_json(EMBEDDED_THEME_JSON)
        .expect("embedded theme.json is valid")
        .into_tokens()
}

#[derive(Clone, Copy)]
pub struct SemanticTone {
    pub solid: AdaptiveColor,
    pub bar: AdaptiveColor,
    pub surface: AdaptiveColor,
    pub on_surface: AdaptiveColor,
}

fn custom(name: &str, fallback: AdaptiveColor) -> AdaptiveColor {
    theme().color(name).unwrap_or(fallback)
}

pub fn text_subtle() -> AdaptiveColor {
    custom("text-subtle", theme().muted_foreground)
}

pub fn switch_track_off() -> AdaptiveColor {
    custom("switch-track-off", theme().muted)
}

pub fn switch_thumb() -> AdaptiveColor {
    custom("switch-thumb", hero_foreground())
}

pub fn scrim_color() -> AdaptiveColor {
    custom("scrim", theme().foreground.opacity(0.24))
}

pub fn grabber_color() -> AdaptiveColor {
    custom("grabber", theme().border)
}

pub fn hero_foreground() -> AdaptiveColor {
    custom("hero-foreground", theme().primary_foreground)
}

pub fn hero_chip_bg() -> AdaptiveColor {
    custom("hero-chip-bg", hero_foreground().opacity(0.15))
}

pub fn primary_button_bg() -> AdaptiveColor {
    custom("button-primary", theme().primary)
}

pub fn primary_button_fg() -> AdaptiveColor {
    custom("button-primary-foreground", theme().primary_foreground)
}

pub fn go_tone() -> SemanticTone {
    let t = theme();
    SemanticTone {
        solid: custom("safety-go", t.primary),
        bar: custom("safety-go-bar", custom("safety-go", t.primary)),
        surface: custom("safety-go-bg", t.secondary),
        on_surface: custom("safety-go-fg", t.foreground),
    }
}

pub fn caution_tone() -> SemanticTone {
    let t = theme();
    SemanticTone {
        solid: custom("safety-caution", t.primary),
        bar: custom("safety-caution-bar", custom("safety-caution", t.primary)),
        surface: custom("safety-caution-bg", t.secondary),
        on_surface: custom("safety-caution-fg", t.foreground),
    }
}

pub fn nogo_tone() -> SemanticTone {
    let t = theme();
    SemanticTone {
        solid: custom("safety-nogo", t.destructive),
        bar: custom("safety-nogo-bar", custom("safety-nogo", t.destructive)),
        surface: custom("safety-nogo-bg", t.secondary),
        on_surface: custom("safety-nogo-fg", t.foreground),
    }
}

pub fn neutral_tone() -> SemanticTone {
    let t = theme();
    SemanticTone {
        solid: t.muted_foreground,
        bar: text_subtle(),
        surface: t.muted,
        on_surface: t.muted_foreground,
    }
}

pub fn brand_tone() -> SemanticTone {
    let t = theme();
    SemanticTone {
        solid: t.primary,
        bar: t.primary,
        surface: t.accent,
        on_surface: t.accent_foreground,
    }
}

pub fn action_tone(action: Action) -> SemanticTone {
    match action {
        Action::Go => go_tone(),
        Action::Delay => caution_tone(),
        Action::NoGo => nogo_tone(),
    }
}

pub fn risk_tone(risk: RiskLevel) -> SemanticTone {
    match risk {
        RiskLevel::Low => go_tone(),
        RiskLevel::Caution => caution_tone(),
        RiskLevel::High => nogo_tone(),
    }
}

pub fn metric_tone(status: MetricStatus) -> SemanticTone {
    match status {
        MetricStatus::Ok => go_tone(),
        MetricStatus::Warn => caution_tone(),
        MetricStatus::Exceeded => nogo_tone(),
    }
}

#[cfg(test)]
mod tests {
    use super::EMBEDDED_THEME_JSON;

    fn parse_rgb(hex: &str) -> (f64, f64, f64) {
        let hex = hex.trim_start_matches('#');
        assert!(hex.len() >= 6, "invalid hex color: {hex}");
        let channel = |range: std::ops::Range<usize>| {
            u8::from_str_radix(&hex[range], 16).expect("valid hex byte") as f64 / 255.0
        };
        (channel(0..2), channel(2..4), channel(4..6))
    }

    fn linearize(channel: f64) -> f64 {
        if channel <= 0.03928 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(hex: &str) -> f64 {
        let (r, g, b) = parse_rgb(hex);
        0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
    }

    fn contrast_ratio(bg: &str, fg: &str) -> f64 {
        let l1 = relative_luminance(bg);
        let l2 = relative_luminance(fg);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn verdict_heroes_and_primary_buttons_meet_wcag_aa_contrast_in_both_modes() {
        let parsed: serde_json::Value =
            serde_json::from_str(EMBEDDED_THEME_JSON).expect("valid theme.json");
        let vars = &parsed["cssVars"];
        for mode in ["light", "dark"] {
            let palette = vars[mode].as_object().expect("mode palette");
            let token = |key: &str| {
                palette
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_else(|| panic!("missing {mode}.{key}"))
            };

            for (label, bg_key, fg_key) in [
                ("GO hero", "safety-go", "hero-foreground"),
                ("WAIT hero", "safety-caution", "hero-foreground"),
                ("NO-GO hero", "safety-nogo", "hero-foreground"),
                ("GO card status", "safety-go-bg", "safety-go-fg"),
                ("WAIT card status", "safety-caution-bg", "safety-caution-fg"),
                ("NO-GO card status", "safety-nogo-bg", "safety-nogo-fg"),
                (
                    "Primary button",
                    "button-primary",
                    "button-primary-foreground",
                ),
                ("Primary token pair", "primary", "primary-foreground"),
                ("Primary text on background", "background", "primary"),
                ("Primary text on card", "card", "primary"),
                ("Primary text on accent", "accent", "primary"),
                (
                    "Destructive button",
                    "destructive",
                    "destructive-foreground",
                ),
            ] {
                let bg = token(bg_key);
                let fg = token(fg_key);
                let ratio = contrast_ratio(bg, fg);
                assert!(
                    ratio >= 4.5,
                    "{mode} {label} ({bg} vs {fg}) contrast {ratio:.2}:1 is below WCAG AA 4.5:1"
                );
            }
        }
    }
}
