use nsh_base::{ButtonElement, Input, SwitchElement, button, input, switch, theme};
use nsh_core::prelude::*;

use crate::ui::motion::{FAST_MS, INSTANT_MS, PRESS_SCALE};
use crate::ui::theme::{
    SemanticTone, grabber_color, primary_button_bg, primary_button_fg, switch_thumb,
    switch_track_off,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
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

pub fn prompt_button(
    label: impl Fn() -> SharedString + Copy + 'static,
    test_id: &'static str,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    button()
        .test_id(test_id)
        .accessibility_label(move || Some(label()))
        .disabled(disabled)
        .min_h(px(48.0))
        .min_w(px(0.0))
        .max_w(percentage(1.0))
        .px_3()
        .py_2()
        .justify_center()
        .rounded(move || theme().radius)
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
                .text_base()
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().card_foreground),
        )
}

pub fn chip_button(
    label: impl IntoReactive<SharedString>,
    is_selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    button()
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
        .on_press(on_press)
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
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    button()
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
        .selected(is_selected)
        .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
        .on_press(on_press)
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

pub fn segmented_container() -> View {
    view()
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
    view()
        .px_3()
        .py_1()
        .rounded_full()
        .bg(move || tone().surface)
        .child(
            text(label)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || tone().on_surface),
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
