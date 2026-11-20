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
