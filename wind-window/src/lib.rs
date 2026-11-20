//! wind-window: a pure Rust NSH sample forecast reader.
#![forbid(unsafe_code)]

mod forecast;
mod ui;

use nsh_core::prelude::*;
use forecast::{BOUNDARY, HEIGHTS, HOURS, SITES, Site, Source, Unit, model_status, power_mw, range};

#[native_module("wind-window/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route { Farms, Settings, Detail(usize) }

#[derive(Clone, Copy)]
struct Preferences {
    height: Signal<u16>,
    unit: Signal<Unit>,
    source: Signal<Source>,
}

/// The Rust root used by NSH on every platform.
#[component]
pub fn App() -> impl IntoElement {
    let route = signal(Route::Farms);
    let prefs = Preferences { height: signal(120), unit: signal(Unit::Mps), source: signal(Source::Sample) };
    ui::surface().child(view().flex_1().p_safe_area()
        .child(view().flex_1().style_when(move || route.get() != Route::Farms, |s| s.hidden()).child(farms(route, prefs)))
        .child(view().flex_1().style_when(move || route.get() != Route::Settings, |s| s.hidden()).child(settings(prefs)))
        .child(dynamic(move || match route.get() {
            Route::Detail(index) => Some(detail(SITES[index], route, prefs)),
            _ => None,
        }))
        .child(when(move || !matches!(route.get(), Route::Detail(_)), move || {
            view().flex_row().gap_2().px_5().py_2().border_t_1().border_color(|| nsh_base::theme().border)
                .child(ui::action("风场", move || route.get() == Route::Farms, move || route.set(Route::Farms)))
                .child(ui::action("设置", move || route.get() == Route::Settings, move || route.set(Route::Settings)))
        })))
}

fn farms(route: Signal<Route>, prefs: Preferences) -> impl IntoElement {
    scroll().flex_1().child(ui::page()
        .child(view().gap_1().child(ui::heading("风场预报")).child(ui::note(BOUNDARY)))
        .child(view().gap_1().child(ui::section("示例站点 · 5")).child(ui::note(move || {
            format!("{} · {}", prefs.source.get().label(), prefs.source.get().version())
        })))
        .child(view().gap_2().children(SITES.into_iter().enumerate().map(move |(index, site)| {
            let first = move || site.reading(prefs.source.get(), prefs.height.get());
            ui::site_row(site.name, move || route.set(Route::Detail(index)), view().gap_1()
                .child(view().flex_row().justify_between().items_center().gap_2()
                    .child(view().flex_1().min_w(px(0.0)).child(ui::section(site.name)))
                    .child(text(move || prefs.unit.get().reading(first().map(|(_, v)| v)))
                        .font_weight(FontWeight::SEMIBOLD).text_color(|| nsh_base::theme().primary)))
                .child(ui::note(move || {
                    let time = first().map_or_else(|| "无有效样本时间".into(), |(i, _)| site.time(prefs.source.get(), i));
                    format!("{} m · {}（当地）", prefs.height.get(), time)
                }))
                .child(ui::note(move || format!("{} · {}", site.region, model_status(first().map(|(_, v)| v))))))
        }))))
}

fn detail(site: Site, route: Signal<Route>, prefs: Preferences) -> impl IntoElement {
    let source = prefs.source.get_untracked();
    let height = prefs.height.get_untracked();
    let unit = prefs.unit.get_untracked();
    let first = site.reading(source, height);
    let power = range((0..HOURS).map(|i| site.wind(source, height, i).map(power_mw)));
    scroll().flex_1().child(ui::page()
        .child(view().self_start().child(ui::action("返回风场", || false, move || route.set(Route::Farms))))
        .child(view().gap_1().child(ui::heading(site.name)).child(ui::note(BOUNDARY)))
        .child(ui::card().child(ui::section("样本来源与时间"))
            .child(ui::note(format!("{} · {}", source.label(), source.version())))
            .child(ui::note(format!("场站时区：{}", site.timezone())))
            .child(ui::note(format!("{} 至 {}（当地）", site.time(source, 0), site.time(source, HOURS - 1)))))
        .child(ui::card().child(ui::section(format!("轮毂高度 · {height} m")))
            .child(ui::reading(unit.reading(first.map(|(_, v)| v))))
            .child(ui::note(first.map_or_else(|| "该高度暂无数据".into(), |(i, v)| {
                format!("首条有效样本 · {}（当地） · {}", site.time(source, i), model_status(Some(v)))
            })))
            .child(ui::note("非实测 · 10 m 阵风未提供")))
        .child(ui::card().child(ui::section("72 小时风速摘要"))
            .child(ui::note("每小时一条，以下为有效样本最小值–最大值。"))
            .children(HEIGHTS.map(|h| {
                let data = range((0..HOURS).map(|i| site.wind(source, h, i)));
                let values = data.limits.map_or_else(|| "暂无数据".to_owned(), |(lo, hi)| {
                    format!("{:.1}–{:.1} {}", unit.value(lo), unit.value(hi), unit.label())
                });
                ui::note(format!("{h} m · {values} · {}/72 小时{}", data.points, if data.points < HOURS { "（有缺测）" } else { "" }))
            })))
        .child(ui::card().child(ui::section("单机估算功率"))
            .child(ui::note(format!("{height} m · 3 MW 示例功率曲线，不是实际发电量。")))
            .child(ui::reading(first.map_or_else(|| "—".to_owned(), |(_, v)| format!("{:.2} MW", power_mw(v)))))
            .child(ui::note(power.limits.map_or_else(|| "该高度暂无可估算功率的样本".to_owned(), |(lo, hi)| {
                format!("72 小时范围：{lo:.2}–{hi:.2} MW · {}/72 小时", power.points)
            })))
            .child(ui::note("缺测不计入功率，也不视为 0 MW。"))))
}

fn settings(prefs: Preferences) -> impl IntoElement {
    let about = signal(false);
    scroll().flex_1().child(ui::page()
        .child(view().gap_1().child(ui::heading("设置")).child(ui::note("更改风场列表与详情的显示方式。")))
        .child(ui::card().child(ui::section("轮毂高度"))
            .child(ui::note(move || format!("当前高度：{} m", prefs.height.get())))
            .child(view().flex_row().gap_2().children([(80,"80 m"),(120,"120 m"),(180,"180 m")].map(|(h,label)| {
                ui::action(label, move || prefs.height.get() == h, move || prefs.height.set(h))
            }))))
        .child(ui::card().child(ui::section("风速单位"))
            .child(ui::note(move || format!("当前单位：{}", prefs.unit.get().label())))
            .child(view().flex_row().gap_2().children([Unit::Mps, Unit::Kph].map(|unit| {
                ui::action(unit.label(), move || prefs.unit.get() == unit, move || prefs.unit.set(unit))
            }))))
        .child(ui::card().child(ui::section("数据来源"))
            .child(ui::note(move || format!("当前来源：{}", prefs.source.get().label())))
            .child(ui::note("两个来源均为合成数据，不联网，不是实时预报。"))
            .children([Source::Sample, Source::Snapshot].map(|source| {
                ui::action(source.label(), move || prefs.source.get() == source, move || prefs.source.set(source))
            })))
        .child(ui::action("关于演示数据…", || false, move || about.set(true)))
        .child(ui::about(about)))
}
