use std::collections::BTreeSet;

use hackstem_core::Action;
use nsh_base::{
    ButtonElement, Input, RadioElement, RadioGroupElement, SwitchElement, TextViewPart,
    TextViewParts, button, collapsible, input, radio, radio_group, switch, text_view, theme,
};
use nsh_core::{element::Spring, platform::Os, prelude::*};

use crate::ui::icons::{Icon, icon_view};
use crate::ui::motion::{FAST_MS, INSTANT_MS, PRESS_SCALE};
use crate::ui::theme::{
    SemanticTone, brand_tone, caution_tone, grabber_color, primary_button_bg, primary_button_fg,
    switch_thumb, switch_track_off, text_subtle,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Clone, Copy)]
pub enum DisclosureTriggerStyle {
    Factors,
    Guidance,
    SettingsRow,
    WeatherSource,
}

pub fn app_button(
    label: impl IntoReactive<SharedString>,
    variant: ButtonVariant,
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    let bg = move || match variant {
        ButtonVariant::Primary => primary_button_bg(),
        ButtonVariant::Secondary => theme().secondary,
        ButtonVariant::Ghost => theme().muted,
        ButtonVariant::Danger => theme().destructive,
    };
    let fg = move || match variant {
        ButtonVariant::Primary => primary_button_fg(),
        ButtonVariant::Secondary => theme().secondary_foreground,
        ButtonVariant::Ghost => theme().foreground,
        ButtonVariant::Danger => theme()
            .color("destructive-foreground")
            .unwrap_or(theme().primary_foreground),
    };
    button()
        .min_h(px(44.0))
        .px_4()
        .py_2()
        .items_center()
        .justify_center()
        .rounded(move || theme().radius)
        .bg(bg)
        .transition_transform()
        .duration(FAST_MS)
        .hover(|s| s.opacity(0.92))
        .when(!reduce_motion(), |el| el.active(|s| s.scale(PRESS_SCALE)))
        .when(reduce_motion(), |el| el.active(|s| s.opacity(0.8)))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
        .disabled_style(|s| s.opacity(0.5))
        .on_press(on_press)
        .child(
            text(label)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg),
        )
}

/// A suggested question as a compact pill, as the official chat example
/// draws its suggestions: 36 pt tall on iOS and 40 dp on Android, with a
/// 4 pt hit slop that makes up the platform's 44 pt / 48 dp target.
pub fn prompt_chip_button(
    label: impl Fn() -> SharedString + Copy + 'static,
    test_id: &'static str,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    button()
        .test_id(test_id)
        .accessibility_label(move || Some(label()))
        .disabled(disabled)
        .h(px(if os() == Os::Android { 40.0 } else { 36.0 }))
        .hit_slop(EdgeInsets::all(px(4.0)))
        .min_w(px(0.0))
        .max_w(px(280.0))
        .px(px(14.0))
        .justify_center()
        .rounded_full()
        .border_curve(BorderCurve::Continuous)
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .transition_transform()
        .duration(FAST_MS)
        .hover(|style| style.opacity(0.92))
        .when(!reduce_motion(), |el| el.active(|s| s.scale(PRESS_SCALE)))
        .when(reduce_motion(), |el| el.active(|s| s.opacity(0.8)))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
        .disabled_style(|style| style.opacity(0.5))
        .on_press(on_press)
        .child(
            text(label)
                .min_w(px(0.0))
                .text_size(px(13.0))
                .max_w(px(252.0))
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().card_foreground),
        )
}

pub fn single_choice_chip(
    label: impl IntoReactive<SharedString>,
    is_selected: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn() + 'static,
) -> RadioElement {
    single_choice_radio(is_selected, on_select)
        .min_h(px(36.0))
        .px(px(14.0))
        .py_1()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(move || {
            if is_selected() {
                primary_button_bg()
            } else {
                theme().card
            }
        })
        .transition_colors()
        .duration(INSTANT_MS)
        .when(!reduce_motion(), |el| el.active(|s| s.scale(PRESS_SCALE)))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
        .child(
            text(label)
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    if is_selected() {
                        primary_button_fg()
                    } else {
                        theme().foreground
                    }
                }),
        )
}

pub fn surface_card() -> View {
    view()
        .p_4()
        .gap_3()
        .rounded(px(20.0))
        .bg(move || theme().card)
}

pub fn grouped_card(radius: f32) -> View {
    view()
        .rounded(px(radius))
        .bg(move || theme().card)
        .overflow_hidden()
}

pub fn list_divider() -> View {
    view().w_full().h(px(1.0)).bg(move || theme().border)
}

pub fn sheet_grabber() -> View {
    view().w_full().items_center().pt_2().pb_1().child(
        view()
            .w(px(36.0))
            .h(px(5.0))
            .rounded_full()
            .bg(grabber_color),
    )
}

pub fn segmented_option(
    label: impl IntoReactive<SharedString>,
    test_id: &'static str,
    is_selected: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn() + 'static,
) -> RadioElement {
    single_choice_radio(is_selected, on_select)
        .test_id(test_id)
        .flex_1()
        .h_full()
        .min_h(px(34.0))
        .items_center()
        .justify_center()
        .rounded(px(8.0))
        .transition_colors()
        .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
        .bg(move || {
            if is_selected() {
                theme().card
            } else {
                theme().muted.opacity(0.0)
            }
        })
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
        .child(
            text(label)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || {
                    if is_selected() {
                        theme().foreground
                    } else {
                        theme().muted_foreground
                    }
                }),
        )
}

pub fn single_choice_group(
    accessibility_label: impl Fn() -> Option<SharedString> + Copy + 'static,
) -> RadioGroupElement {
    // Radio provides checked and selected states. Toggle only exposes pressed.
    radio_group().accessibility_label(accessibility_label)
}

pub fn single_choice_row(
    test_id: &'static str,
    is_selected: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn() + 'static,
) -> RadioElement {
    single_choice_radio(is_selected, on_select)
        .test_id(test_id)
        .flex_row()
        .items_center()
        .gap_3()
        .min_h(px(46.0))
        .px_4()
        .py_2()
        .hover(|style| style.bg(|| theme().muted))
        .active(|style| style.bg(|| theme().accent))
        .focus_visible(|style| style.bg(|| theme().accent))
}

fn single_choice_radio(
    is_selected: impl Fn() -> bool + 'static,
    on_select: impl Fn() + 'static,
) -> RadioElement {
    radio()
        .checked(is_selected)
        .on_change(move |checked: &bool| {
            if *checked {
                on_select();
            }
        })
}

pub fn disclosure_trigger(
    expanded: Signal<bool>,
    test_id: &'static str,
    accessibility_label: impl Fn() -> Option<SharedString> + Copy + 'static,
    style: DisclosureTriggerStyle,
    content: impl IntoElement,
) -> View {
    let trigger = view()
        .test_id(test_id)
        .role(AccessibilityRole::Button)
        .optional_label(accessibility_label)
        .accessibility_state(move || AccessibilityState {
            expanded: Some(expanded.get()),
            ..AccessibilityState::default()
        })
        .on_press(move || expanded.update(|open| *open = !*open));

    let trigger = match style {
        DisclosureTriggerStyle::Factors => trigger
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .min_h(px(48.0))
            .px_4()
            .py(px(14.0))
            .transition_colors()
            .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
            .hover(|state| state.bg(|| theme().muted))
            .active(|state| state.bg(|| theme().accent))
            .focus_visible(|state| state.outline(px(2.0)).outline_color(|| theme().ring)),
        DisclosureTriggerStyle::Guidance => trigger
            .flex_row()
            .items_center()
            .gap_3()
            .min_h(px(64.0))
            .p_4()
            .transition_colors()
            .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
            .hover(|state| state.bg(|| theme().muted))
            .active(|state| state.bg(|| theme().accent))
            .focus_visible(|state| state.outline(px(2.0)).outline_color(|| theme().ring)),
        DisclosureTriggerStyle::SettingsRow => trigger
            .flex_row()
            .items_center()
            .gap_3()
            .min_h(px(46.0))
            .px_4()
            .py_2()
            .hover(|state| state.bg(|| theme().muted))
            .active(|state| state.bg(|| theme().accent))
            .focus_visible(|state| state.bg(|| theme().accent)),
        DisclosureTriggerStyle::WeatherSource => trigger
            .flex_row()
            .items_start()
            .gap_1()
            .min_h(px(44.0))
            .px_1()
            .pt_2()
            .rounded_md()
            .hover(|state| state.bg(|| theme().muted))
            .active(|state| state.bg(|| theme().accent))
            .focus_visible(|state| state.outline(px(2.0)).outline_color(|| theme().ring)),
    };

    trigger.child(content)
}

pub fn collapsible_section(
    expanded: Signal<bool>,
    trigger: impl IntoElement,
    content: impl IntoElement,
) -> impl IntoElement {
    collapsible_region(move || expanded.get(), trigger, content)
}

pub fn hour_disclosure_section(
    expanded: impl Fn() -> bool + Copy + 'static,
    highlighted: impl Fn() -> bool + Copy + 'static,
    test_id: &str,
    accessibility_label: impl Fn() -> Option<SharedString> + Copy + 'static,
    on_press: impl Fn() + 'static,
    trigger_content: impl IntoElement,
    reveal_content: impl IntoElement,
) -> impl IntoElement {
    let trigger = view()
        .test_id(test_id)
        .role(AccessibilityRole::Button)
        .optional_label(accessibility_label)
        .accessibility_state(move || AccessibilityState {
            selected: expanded(),
            expanded: Some(expanded()),
            ..AccessibilityState::default()
        })
        .on_press(on_press)
        .min_h(px(56.0))
        .px_4()
        .py(px(8.0))
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .bg(move || {
            if highlighted() {
                theme().accent
            } else {
                theme().card
            }
        })
        .transition_colors()
        .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
        .hover(|style| style.bg(move || theme().accent))
        .active(|style| style.bg(move || theme().secondary))
        .focus_visible(|style| style.outline(px(2.0)).outline_color(move || theme().ring))
        .child(trigger_content);

    collapsible_region(expanded, trigger, reveal_content)
}

pub fn collapsible_region(
    expanded: impl Fn() -> bool + Copy + 'static,
    trigger: impl IntoElement,
    content: impl IntoElement,
) -> impl IntoElement {
    // The closed reveal region stays in the tree at height zero, so this root must not add a gap.
    collapsible()
        .open(expanded)
        .reveal(true)
        .reveal_spring(Some(Spring::new(FAST_MS)))
        .content(content)
        .child(trigger)
}

pub fn segmented_container(
    accessibility_label: impl Fn() -> Option<SharedString> + Copy + 'static,
) -> RadioGroupElement {
    single_choice_group(accessibility_label)
        .flex_row()
        .h(px(40.0))
        .p(px(3.0))
        .gap(px(3.0))
        .rounded(px(10.0))
        .bg(move || theme().muted)
}

pub fn status_badge(
    label: impl IntoReactive<SharedString>,
    tone: impl Fn() -> SemanticTone + Copy + 'static,
) -> View {
    badge_root(tone).child(badge_label(label, tone))
}

pub fn status_badge_with_icon(
    label: impl IntoReactive<SharedString>,
    icon: impl Fn() -> crate::ui::icons::Icon + Copy + 'static,
    tone: impl Fn() -> SemanticTone + Copy + 'static,
) -> View {
    badge_root(tone)
        .child(crate::ui::icons::dynamic_icon_view(icon, 12.0, move || {
            tone().on_surface
        }))
        .child(badge_label(label, tone))
}

/// The answer's conclusion: verdict and window first, context and note below.
pub fn verdict_card(
    tone: impl Fn() -> SemanticTone + Copy + 'static,
    icon: impl Fn() -> Icon + Copy + 'static,
    status: impl Fn() -> SharedString + Copy + 'static,
    window: impl Fn() -> SharedString + Copy + 'static,
    context: impl Fn() -> SharedString + Copy + 'static,
    note: impl Fn() -> Option<SharedString> + Copy + 'static,
    recommended: impl Fn() -> Option<SharedString> + Copy + 'static,
) -> View {
    view()
        .w_full()
        .flex_row()
        .items_start()
        .gap_3()
        .p(px(14.0))
        .rounded(px(16.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || tone().surface)
        .border_1()
        .border_color(move || tone().on_surface.opacity(0.12))
        .child(
            view()
                .size(px(32.0))
                .rounded(px(10.0))
                .border_curve(BorderCurve::Continuous)
                .bg(move || tone().solid.opacity(0.16))
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(crate::ui::icons::dynamic_icon_view(icon, 18.0, move || {
                    tone().solid
                })),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(2.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .min_h(px(22.0))
                        .child(
                            text(status)
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(13.0))
                                .line_height(px(18.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || tone().on_surface),
                        )
                        .child(when(
                            move || recommended().is_some(),
                            move || {
                                status_badge_with_icon(
                                    move || recommended().unwrap_or_default(),
                                    || Icon::Check,
                                    brand_tone,
                                )
                            },
                        )),
                )
                .child(
                    text(window)
                        .text_size(px(22.0))
                        .line_height(px(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme().foreground)
                        .tabular_nums(),
                )
                .child(
                    text(context)
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .text_color(move || theme().muted_foreground)
                        .tabular_nums(),
                )
                .child(when(
                    move || note().is_some(),
                    move || {
                        text(move || note().unwrap_or_default())
                            .pt_1()
                            .text_xs()
                            .line_height(px(16.0))
                            .text_color(move || theme().muted_foreground)
                            .tabular_nums()
                    },
                )),
        )
}

/// Quiet heading over the evidence rows under an answer.
pub fn evidence_heading(label: impl IntoReactive<SharedString>) -> View {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .pt_3()
        .border_t_1()
        .border_t_color(move || theme().border)
        .child(icon_view(Icon::ShieldCheck, 14.0, text_subtle))
        .child(section_title(label))
}

fn badge_root(tone: impl Fn() -> SemanticTone + Copy + 'static) -> View {
    view()
        .min_h(px(26.0))
        .px(px(10.0))
        .py_1()
        .gap_1()
        .flex_row()
        .items_center()
        .justify_center()
        .rounded(px(13.0))
        .border_curve(BorderCurve::Continuous)
        .border_1()
        .border_color(move || tone().on_surface.opacity(0.14))
        .bg(move || tone().surface)
}

fn badge_label(
    label: impl IntoReactive<SharedString>,
    tone: impl Fn() -> SemanticTone + Copy + 'static,
) -> Text {
    text(label)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(move || tone().on_surface)
}

pub fn assistant_empty_state(message: impl IntoReactive<SharedString>) -> View {
    view()
        .p_6()
        .gap_3()
        .items_center()
        .justify_center()
        .child(crate::ui::icons::icon_tile(
            crate::ui::icons::Icon::Sparkles,
            22.0,
            44.0,
            13.0,
            move || theme().card,
            move || theme().primary,
        ))
        .child(
            text(message)
                .text_sm()
                .text_color(move || theme().muted_foreground),
        )
}

pub fn assistant_title(label: impl IntoReactive<SharedString>) -> Text {
    text(label).text_lg().font_weight(FontWeight::BOLD)
}

pub fn assistant_context_caption(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .test_id("assistant-context-caption")
        .truncate()
        .text_size(px(13.0))
        .text_color(move || theme().muted_foreground)
}

pub fn assistant_loading(label: impl IntoReactive<SharedString>) -> View {
    view()
        .test_id("assistant-loading")
        .flex_row()
        .items_center()
        .gap_2()
        .child(assistant_spinner(14.0))
        .child(
            text(label)
                .text_sm()
                .text_color(move || theme().muted_foreground),
        )
}

pub fn assistant_reply_header(
    message_id: u64,
    source: impl Fn() -> SharedString + Copy + 'static,
    verdict: impl Fn() -> Option<Action> + Copy + 'static,
    tone: impl Fn() -> SemanticTone + Copy + 'static,
) -> View {
    view()
        .test_id(&format!("assistant-msg-header-{message_id}"))
        .flex_row()
        .items_center()
        .gap_2()
        .min_h(px(26.0))
        .child(crate::ui::icons::icon_tile(
            Icon::Sparkles,
            14.0,
            26.0,
            8.0,
            move || theme().card,
            move || theme().primary,
        ))
        .child(
            text(source)
                .test_id(&format!("assistant-msg-source-{message_id}"))
                .flex_1()
                .min_w(px(0.0))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().muted_foreground)
                .truncate(),
        )
        .child(when(
            move || verdict().is_some(),
            move || {
                status_badge_with_icon(
                    move || match verdict() {
                        Some(Action::Go) => t!("action_go"),
                        Some(Action::Delay) => t!("action_delay"),
                        Some(Action::NoGo) => t!("action_nogo"),
                        None => String::new(),
                    },
                    move || match verdict() {
                        Some(Action::Go) => Icon::CircleCheck,
                        Some(Action::Delay) => Icon::Hourglass,
                        Some(Action::NoGo) => Icon::OctagonX,
                        None => Icon::Sparkles,
                    },
                    tone,
                )
            },
        ))
}

pub fn user_message_bubble(message: impl IntoReactive<SharedString>) -> View {
    // Fixed margins, not percentages: a list row is measured before a
    // percentage can resolve, and the row would come out too short.
    view()
        .ml(px(56.0))
        .px(px(14.0))
        .py(px(10.0))
        .rounded(px(20.0))
        .rounded_br(px(6.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
        .child(
            text(message)
                .select_text()
                .text_size(px(15.0))
                .line_height(px(21.0))
                .text_color(move || theme().foreground)
                .tabular_nums(),
        )
}

pub fn assistant_fallback_notice(message_id: u64, label: impl IntoReactive<SharedString>) -> View {
    view()
        .test_id(&format!("assistant-fallback-notice-{message_id}"))
        .mr(px(20.0))
        .min_h(px(44.0))
        .px_3()
        .py_2()
        .flex_row()
        .items_center()
        .gap_2()
        .rounded(px(14.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || theme().muted)
        .border_1()
        .border_color(move || theme().border)
        .child(icon_view(Icon::WifiOff, 18.0, text_subtle))
        .child(
            text(label)
                .flex_1()
                .text_size(px(13.0))
                .text_color(move || theme().muted_foreground)
                .tabular_nums(),
        )
}

pub fn assistant_spinner(size: f32) -> View {
    view()
        .size(px(size))
        .rounded(px(size / 2.0))
        .border_2()
        .border_color(move || theme().border)
        .border_t_color(move || theme().primary)
        .when(!reduce_motion(), |spinner| {
            spinner.animation(KeyframeAnimation::new(Keyframes::Spin).duration(800.0))
        })
}

pub fn composer_input(placeholder: impl IntoReactive<String>, value: Signal<String>) -> Input {
    input()
        .value(move || value.get())
        .on_change(move |next: &str| value.set(next.to_owned()))
        .placeholder(placeholder)
        .placeholder_color(|| color(theme().muted_foreground))
        .caret_color(|| color(theme().primary))
        .min_h(px(48.0))
        .min_w(px(0.0))
        .flex_1()
        .px_2()
        .text_base()
        .text_color(move || theme().foreground)
        .bg(move || theme().card)
}

pub fn composer_bar(input: impl IntoElement, send_button: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap_2()
        .p(px(6.0))
        .rounded(px(24.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
        // The rounded bar shows the input's focus, not a square ring inside it.
        .focus_within(|style| style.border_color(move || theme().ring))
        .child(input)
        .child(send_button)
}

pub fn composer_send_button(
    label: impl Fn() -> SharedString + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    button()
        .test_id("assistant-send-btn")
        .accessibility_label(move || Some(label()))
        .disabled(disabled)
        .min_h(px(48.0))
        .px_4()
        .py_2()
        .gap_2()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(22.0))
        .border_curve(BorderCurve::Continuous)
        .bg(move || {
            if disabled() {
                theme().muted
            } else {
                primary_button_bg()
            }
        })
        .transition_colors()
        .duration(FAST_MS)
        .hover(|style| style.opacity(0.92))
        .when(!reduce_motion(), |el| el.active(|s| s.scale(PRESS_SCALE)))
        .when(reduce_motion(), |el| el.active(|s| s.opacity(0.8)))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
        .on_press(on_press)
        .child(
            text(label)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || {
                    if disabled() {
                        text_subtle()
                    } else {
                        primary_button_fg()
                    }
                }),
        )
        .child(icon_view(Icon::Send, 16.0, move || {
            if disabled() {
                text_subtle()
            } else {
                primary_button_fg()
            }
        }))
}

pub fn chat_markdown(
    test_id: String,
    markdown: impl Fn() -> Option<SharedString> + Copy + 'static,
) -> impl IntoElement {
    use TextViewPart as Part;

    provide_context(
        TextViewParts::new()
            .part(Part::Heading1, |style| {
                style.text_size(px(20.0)).line_height(px(26.0))
            })
            .part(Part::Heading2, |style| {
                style.text_size(px(17.0)).line_height(px(22.0))
            })
            .part(Part::Heading3, |style| {
                style.text_size(px(15.0)).line_height(px(22.0))
            }),
    );
    text_view()
        .test_id(&test_id)
        .markdown(markdown)
        .selectable(true)
        .gap_3()
        .text_size(px(15.0))
        .line_height(px(22.0))
        .text_color(move || theme().foreground)
}

/// One piece of evidence: a quiet row that opens to the tool's summary.
pub fn tool_disclosure_card(
    card_identity: (u64, String),
    title: impl Fn() -> SharedString + Copy + 'static,
    summary: impl Fn() -> SharedString + Copy + 'static,
    succeeded: impl Fn() -> bool + Copy + 'static,
    expanded_tools: Signal<BTreeSet<(u64, String)>>,
) -> impl IntoElement {
    let (message_id, id) = card_identity;
    let expanded_id = (message_id, id.clone());
    let expanded = move || expanded_tools.with(|ids| ids.contains(&expanded_id));
    let button_id = (message_id, id.clone());
    let button_expanded = move || expanded_tools.with(|ids| ids.contains(&button_id));
    let icon_id = (message_id, id.clone());
    let icon_expanded = move || expanded_tools.with(|ids| ids.contains(&icon_id));
    let toggle_id = (message_id, id.clone());
    let on_toggle = move || {
        expanded_tools.update(|ids| {
            if !ids.remove(&toggle_id) {
                ids.insert(toggle_id.clone());
            }
        });
    };
    let trigger_id = format!("tool-card-{id}");
    let summary_id = format!("tool-card-summary-{id}");
    collapsible()
        .open(expanded)
        .reveal(true)
        .content(
            view()
                .test_id(&summary_id)
                .ml(px(7.0))
                .mb_2()
                .pl(px(15.0))
                .border_l(px(2.0))
                .border_l_color(move || theme().border)
                .child(
                    text(summary)
                        .select_text()
                        .text_xs()
                        .line_height(px(18.0))
                        .text_color(move || theme().muted_foreground)
                        .tabular_nums(),
                ),
        )
        .child(
            // ButtonElement exposes selected, but not Collapsible's expanded state.
            view()
                .test_id(&trigger_id)
                .role(AccessibilityRole::Button)
                .optional_label(move || Some(title()))
                .accessibility_state(move || AccessibilityState {
                    expanded: Some(button_expanded()),
                    ..AccessibilityState::default()
                })
                .w_full()
                .min_h(px(44.0))
                .flex_row()
                .items_center()
                .gap_2()
                .rounded(px(10.0))
                .focus_visible(|style| style.outline(px(2.0)).outline_color(move || theme().ring))
                .when(!reduce_motion(), |button| {
                    button.active(|style| style.opacity(0.6))
                })
                .on_press(on_toggle)
                .child(crate::ui::icons::dynamic_icon_view(
                    move || {
                        if succeeded() {
                            Icon::CircleCheck
                        } else {
                            Icon::TriangleAlert
                        }
                    },
                    14.0,
                    move || {
                        if succeeded() {
                            text_subtle()
                        } else {
                            caution_tone().solid
                        }
                    },
                ))
                .child(
                    text(title)
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .text_color(move || theme().muted_foreground)
                        .tabular_nums()
                        .truncate(),
                )
                .child(
                    view()
                        .style_with(move |style| {
                            style.rotate(deg(if icon_expanded() { 0.0 } else { -90.0 }))
                        })
                        .transition_transform()
                        .duration(if reduce_motion() { 0.0 } else { 220.0 })
                        .ease_out()
                        .child(icon_view(Icon::ChevronDown, 14.0, text_subtle)),
                ),
        )
}

pub fn section_title(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || theme().muted_foreground)
}

pub fn styled_input(placeholder: impl IntoReactive<String>, value: Signal<String>) -> Input {
    input()
        .value(move || value.get())
        .on_change(move |next: &str| value.set(next.to_owned()))
        .placeholder(placeholder)
        .placeholder_color(|| color(theme().muted_foreground))
        .caret_color(|| color(theme().primary))
        .min_h(px(44.0))
        .px_3()
        .py_2()
        .text_sm()
        .rounded(move || theme().radius)
        .border_1()
        .border_color(move || theme().input)
        .bg(move || theme().card)
        .text_color(move || theme().foreground)
        .focus(|s| s.border_color(move || theme().ring))
}

pub fn styled_switch(
    label: impl IntoReactive<SharedString>,
    checked: Signal<bool>,
    on_change: impl Fn(bool) + 'static,
) -> SwitchElement {
    switch()
        .checked(checked)
        .on_change(move |next: &bool| on_change(*next))
        .flex_row()
        .items_center()
        .gap_3()
        .min_h(px(44.0))
        .track_style(|s| {
            s.w(px(51.0))
                .h(px(31.0))
                .rounded_full()
                .p(px(2.0))
                .bg(switch_track_off)
                .checked(|c| c.bg(move || theme().primary))
        })
        .thumb_style(|s| {
            s.w(px(27.0))
                .h(px(27.0))
                .rounded_full()
                .bg(switch_thumb)
                .checked(|c| c.translate_x(px(20.0)))
        })
        .child(text(label).text_sm().font_weight(FontWeight::MEDIUM))
}

pub fn alert_banner(
    title: impl IntoReactive<SharedString>,
    body: impl IntoReactive<SharedString>,
    tone: impl Fn() -> SemanticTone + Copy + 'static,
) -> View {
    view()
        .p_3()
        .gap_1()
        .rounded(px(14.0))
        .bg(move || tone().surface)
        .child(
            text(title)
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .text_color(move || tone().on_surface),
        )
        .child(text(body).text_xs().text_color(move || tone().on_surface))
}

pub fn empty_state(message: impl IntoReactive<SharedString>) -> View {
    view()
        .p_6()
        .items_center()
        .justify_center()
        .rounded(px(16.0))
        .bg(move || theme().card)
        .child(
            text(message)
                .text_sm()
                .text_color(move || theme().muted_foreground),
        )
}
