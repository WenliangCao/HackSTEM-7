use nsh_base::{button, sheet, theme, SheetEvent};
use nsh_core::prelude::*;

pub fn surface() -> View {
    view().flex_1().bg(|| theme().background).text_color(|| theme().foreground)
}

pub fn page() -> View { view().px_5().py_4().gap_4() }
pub fn card() -> View { view().p_4().gap_2().rounded(|| theme().radius).bg(|| theme().card).border_1().border_color(|| theme().border) }
pub fn heading(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(label).text_size(px(28.0)).font_weight(FontWeight::SEMIBOLD)
}
pub fn section(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(label).text_lg().font_weight(FontWeight::SEMIBOLD)
}
pub fn note(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(label).text_sm().text_color(|| theme().muted_foreground)
}
pub fn reading(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    text(label).text_size(px(32.0)).font_weight(FontWeight::SEMIBOLD).text_color(|| theme().primary)
}
pub fn action(label: &'static str, selected: impl Fn() -> bool + 'static, on_press: impl Fn() + 'static) -> impl IntoElement {
    button().accessibility_label(label).selected(selected).on_press(on_press)
        .min_h(px(44.0)).px_3().py_2().justify_center().items_center().rounded_lg()
        .border_1().border_color(|| theme().border)
        .hover(|s| s.bg(|| theme().accent)).active(|s| s.bg(|| theme().border))
        .selected_style(|s| s.bg(|| theme().accent).border_color(|| theme().ring))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(|| theme().ring))
        .child(text(label).text_sm().font_weight(FontWeight::MEDIUM))
}
pub fn site_row(label: &'static str, on_press: impl Fn() + 'static, content: impl IntoElement) -> impl IntoElement {
    button().accessibility_label(label).on_press(on_press).min_h(px(64.0)).p_4().gap_1()
        .rounded(|| theme().radius).bg(|| theme().card).border_1().border_color(|| theme().border)
        .hover(|s| s.bg(|| theme().accent)).active(|s| s.bg(|| theme().border))
        .focus_visible(|s| s.outline(px(2.0)).outline_color(|| theme().ring)).child(content)
}
pub fn about(open: Signal<bool>) -> impl IntoElement {
    sheet().open(move || Some(open.get())).on_open_change(move |event: &SheetEvent| {
        if let SheetEvent::OpenChange(value, _) = event { open.set(*value); }
    })
    .backdrop_style(|s| s.bg(|| theme().color("overlay").unwrap_or(theme().background)))
    .child(view().p_5().pb_safe_area_plus(px(20.0)).gap_3().bg(|| theme().card).text_color(|| theme().foreground)
        .child(section("关于演示数据"))
        .child(note("两个来源均为固定合成数据，不是实测，也不是 Open-Meteo 的在线预报或缓存。"))
        .child(note("功率由 3 MW 示例曲线估算，不是实际发电量；不用于现场安全决策。"))
        .child(action("关闭", || false, move || open.set(false))))
}
