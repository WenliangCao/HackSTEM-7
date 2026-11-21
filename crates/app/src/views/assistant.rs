use hackstem_core::{Action, LocaleCode, TaskId};
use hackstem_providers::AiProtocolKind;
use nsh_base::{button, theme};
use nsh_core::prelude::*;

use crate::state::{ChatMessage, ToolCardEntry, ai_protocol_display_name, app_store};
use crate::ui::controls::{empty_state, prompt_button, styled_input};
use crate::ui::icons::{Icon, dynamic_icon_view, icon_view};
use crate::ui::motion::{FAST_MS, PRESS_SCALE, enter_fade_up};
use crate::ui::theme::{
    action_tone, brand_tone, caution_tone, go_tone, primary_button_bg, primary_button_fg,
    text_subtle,
};

pub fn assistant_view() -> impl IntoElement {
    let store = app_store();
    let conversation_ref = element_ref();
    effect(move || {
        let has_messages = store.chat_messages.with(|messages| !messages.is_empty());
        let loading = store.loading_ai.get();
        if has_messages || loading {
            let animated = !reduce_motion();
            spawn(async move {
                timer(std::time::Duration::from_millis(100)).await;
                conversation_ref.scroll_to_end(animated);
            });
        }
    });
    let draft = signal(String::new());
    let submit = move || {
        let question = draft.get_untracked().trim().to_owned();
        if question.is_empty() || store.loading_ai.get_untracked() {
            return;
        }
        store.ask_what_if_freeform(question);
        draft.set(String::new());
    };
    let quick_action = move |key: &'static str, id: &'static str| {
        prompt_button(
            move || t!(key).into(),
            id,
            move || store.loading_ai.get(),
            move || {
                if !store.loading_ai.get_untracked() {
                    store.ask_what_if_freeform(t!(key));
                }
            },
        )
    };

    view()
        .flex_1()
        .min_h(px(0.0))
        .gap_3()
        .p_4()
        .child(
            text(move || t!("assistant_title"))
                .text_lg()
                .font_weight(FontWeight::BOLD),
        )
        .child(
            text(move || {
                let locale = store.locale.get();
                let task = store.task_id.get();
                let task_name = short_task_label(&task, &store.task_spec(&task).name, locale);
                let source = store.ai_config.with(|config| {
                    if store.offline_mode.get() || config.protocol == AiProtocolKind::Offline {
                        ai_protocol_display_name(AiProtocolKind::Offline, locale).to_owned()
                    } else if config.model.trim().is_empty() {
                        ai_protocol_display_name(config.protocol, locale).to_owned()
                    } else {
                        config.model.trim().to_owned()
                    }
                });
                format!("{} · {task_name} · {source}", store.current_site().name)
            })
            .test_id("assistant-context-caption")
            .truncate()
            .text_size(px(13.0))
            .text_color(move || theme().muted_foreground),
        )
        .child(
            scroll()
                .element_ref(&conversation_ref)
                .flex_1()
                .min_h(px(0.0))
                .test_id("assistant-conversation")
                .child(
                    view()
                        .gap_3()
                        .child(when(
                            move || store.chat_messages.with(Vec::is_empty),
                            || empty_state(move || t!("assistant_empty")),
                        ))
                        .child(each(
                            store.chat_messages,
                            |message: &ChatMessage| message.id,
                            |message, _| message_bubble(message),
                        ))
                        .child(when(
                            move || store.loading_ai.get(),
                            || {
                                text(move || t!("assistant_evaluating"))
                                    .test_id("assistant-loading")
                                    .text_sm()
                                    .text_color(move || theme().muted_foreground)
                            },
                        )),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .flex_shrink_0()
                .gap_2()
                .child(quick_action("chip_move_tomorrow", "chip-move-tomorrow"))
                .child(quick_action("chip_two_tasks", "chip-two-tasks"))
                .child(quick_action("chip_earliest", "chip-earliest")),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .gap_2()
                .child(
                    styled_input(move || t!("assistant_placeholder"), draft)
                        .test_id("assistant-input")
                        .label(move || t!("assistant_placeholder"))
                        .flex_1()
                        .min_w(px(0.0))
                        .return_key_type(ReturnKeyType::Send)
                        .on_submit(move |_: &str| submit()),
                )
                .child({
                    let send_disabled =
                        move || store.loading_ai.get() || draft.with(|text| text.trim().is_empty());
                    button()
                        .test_id("assistant-send-btn")
                        .accessibility_label(move || Some(t!("assistant_send").into()))
                        .disabled(send_disabled)
                        .min_h(px(44.0))
                        .px_4()
                        .py_2()
                        .items_center()
                        .justify_center()
                        .rounded(move || theme().radius)
                        .bg(move || {
                            if send_disabled() {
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
                        .on_press(submit)
                        .child(
                            text(move || t!("assistant_send"))
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || {
                                    if send_disabled() {
                                        text_subtle()
                                    } else {
                                        primary_button_fg()
                                    }
                                }),
                        )
                }),
        )
}

fn message_bubble(message: ReadSignal<ChatMessage>) -> impl IntoElement {
    let entrance = enter_fade_up();
    let is_user = move || message.with(|message| message.is_user);
    view()
        .style_with(move |style| {
            if is_user() {
                style.items_end()
            } else {
                style.items_start()
            }
        })
        .bind_motion(&entrance)
        .child(
            when(is_user, move || {
                view()
                    .max_w(percentage(0.94))
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(18.0))
                    .rounded_br(px(4.0))
                    .bg(primary_button_bg)
                    .child(
                        text(move || message.with(|message| message.text.clone()))
                            .text_size(px(15.0))
                            .text_color(primary_button_fg)
                            .tabular_nums(),
                    )
            })
            .otherwise(move || assistant_answer_column(message)),
        )
}

fn answer_bubble(message: ReadSignal<ChatMessage>) -> impl IntoElement {
    let message_id = message.with(|message| message.id);
    let verdict = move || message.with(|message| message.verdict);
    let tone = move || verdict().map_or_else(brand_tone, action_tone);
    view()
        .test_id(&format!("assistant-message-bubble-{message_id}"))
        .max_w(percentage(0.94))
        .flex_row()
        .rounded(px(18.0))
        .rounded_bl(px(4.0))
        .overflow_hidden()
        .bg(move || theme().card)
        .child(
            view()
                .w(px(4.0))
                .flex_shrink_0()
                .self_stretch()
                .bg(move || tone().bar),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .px(px(14.0))
                .py(px(10.0))
                .gap_1()
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(when(
                            move || verdict().is_some(),
                            move || {
                                text(move || match verdict() {
                                    Some(Action::Go) => t!("action_go"),
                                    Some(Action::Delay) => t!("action_delay"),
                                    Some(Action::NoGo) => t!("action_nogo"),
                                    None => String::new(),
                                })
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || tone().on_surface)
                            },
                        )),
                )
                .child(
                    text(move || message.with(|message| message.text.clone()))
                        .test_id(&format!("assistant-msg-text-{message_id}"))
                        .w(percentage(1.0))
                        .min_w(px(0.0))
                        .text_size(px(15.0))
                        .text_color(move || theme().foreground)
                        .tabular_nums(),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .pt_1()
                        .child(
                            text(move || t!("assistant_source_prefix", source = ""))
                                .text_xs()
                                .text_color(text_subtle),
                        )
                        .child(
                            text(move || message.with(|message| message.source.clone()))
                                .test_id(&format!("assistant-msg-source-{message_id}"))
                                .text_xs()
                                .text_color(text_subtle),
                        ),
                ),
        )
}

fn assistant_answer_column(message: ReadSignal<ChatMessage>) -> impl IntoElement {
    let message_id = message.with(|message| message.id);
    view()
        .gap_2()
        .child(answer_bubble(message))
        .child(when(
            move || message.with(|message| !message.tool_cards.is_empty()),
            move || {
                view()
                    .max_w(percentage(0.94))
                    .gap_1()
                    .child(
                        text(move || t!("assistant_checked_tools"))
                            .px_1()
                            .text_xs()
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(each(
                        move || message.with(|message| message.tool_cards.clone()),
                        |card| card.id.clone(),
                        |card, _| tool_card(card),
                    ))
            },
        ))
        .child(when(
            move || message.with(|message| message.fallback_notice.is_some()),
            move || fallback_notice(message, message_id),
        ))
}

fn tool_card(card: ReadSignal<ToolCardEntry>) -> impl IntoElement {
    let expanded = signal(false);
    let card_id = card.with(|card| card.id.to_string());
    let ok = move || card.with(|card| card.ok);
    view()
        .gap_1()
        .child(
            button()
                .test_id(&format!("tool-card-{card_id}"))
                .accessibility_label(move || Some(card.with(|card| card.title.clone())))
                .min_h(px(44.0))
                .px_3()
                .py_2()
                .flex_row()
                .items_center()
                .gap_2()
                .rounded(px(12.0))
                .bg(move || theme().muted)
                .hover(|style| style.bg(|| theme().card))
                .focus_visible(|style| style.outline(px(2.0)).outline_color(move || theme().ring))
                .on_press(move || expanded.update(|value| *value = !*value))
                .child(dynamic_icon_view(
                    move || {
                        if ok() {
                            Icon::CircleCheck
                        } else {
                            Icon::TriangleAlert
                        }
                    },
                    18.0,
                    move || {
                        if ok() {
                            go_tone().on_surface
                        } else {
                            caution_tone().on_surface
                        }
                    },
                ))
                .child(
                    text(move || card.with(|card| card.title.clone()))
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme().foreground)
                        .tabular_nums(),
                )
                .child(dynamic_icon_view(
                    move || {
                        if expanded.get() {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        }
                    },
                    16.0,
                    text_subtle,
                )),
        )
        .child(when(
            move || expanded.get(),
            move || {
                view()
                    .test_id(&format!("tool-card-summary-{card_id}"))
                    .when(!reduce_motion(), |content| {
                        content.bind_motion(&enter_fade_up())
                    })
                    .px_3()
                    .py_2()
                    .rounded(px(12.0))
                    .bg(move || theme().card)
                    .child(
                        text(move || card.with(|card| card.summary.clone()))
                            .text_size(px(13.0))
                            .text_color(move || theme().muted_foreground)
                            .tabular_nums(),
                    )
            },
        ))
}

fn fallback_notice(message: ReadSignal<ChatMessage>, message_id: u64) -> impl IntoElement {
    view()
        .test_id(&format!("assistant-fallback-notice-{message_id}"))
        .max_w(percentage(0.94))
        .min_h(px(44.0))
        .px_3()
        .py_2()
        .flex_row()
        .items_center()
        .gap_2()
        .rounded(px(12.0))
        .bg(move || theme().muted)
        .child(icon_view(Icon::WifiOff, 18.0, text_subtle))
        .child(
            text(move || {
                message.with(|message| message.fallback_notice.clone().unwrap_or_default())
            })
            .flex_1()
            .text_size(px(13.0))
            .text_color(move || theme().muted_foreground)
            .tabular_nums(),
        )
}

fn short_task_label(task: &TaskId, fallback_name: &str, locale: LocaleCode) -> String {
    let (german, spanish) = match task {
        TaskId::SiteAccess => ("Standortzugang", "Acceso al sitio"),
        TaskId::MajorCorrectiveMaintenance => ("Große Instandsetzung", "Mantenimiento mayor"),
        TaskId::CraneOperation => ("Kranbetrieb", "Operación de grúa"),
        TaskId::BladeReplacement => ("Rotorblattaustausch", "Sustitución de pala"),
        TaskId::BladeDelaminationRepair => ("Rotorblattreparatur", "Reparación de pala"),
        TaskId::TowerNacelleInspection => ("Turminspektion", "Inspección de torre"),
        TaskId::Custom(_) => return fallback_name.to_owned(),
    };
    match locale {
        LocaleCode::De => german.to_owned(),
        LocaleCode::Es => spanish.to_owned(),
        LocaleCode::En => task.short_label().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use nsh_core::platform::Os;
    use nsh_engine::{ColorScheme, EngineConfig, Root};
    use nsh_testing::{Headless, MemoryStorage};

    use super::*;
    use crate::App;
    use crate::state::{AppStore, embedded_translations};
    use crate::ui::theme::embedded_theme_tokens;

    #[component]
    fn AssistantCardsHarness() -> impl IntoElement {
        let store = AppStore::new();
        provide_context(store);
        view()
            .flex_1()
            .child(
                button()
                    .test_id("push-assistant-card-fixture")
                    .min_h(px(44.0))
                    .on_press(move || {
                        store.push_chat_with_tools(
                            false,
                            "The repair can proceed during the checked window.".to_owned(),
                            "test-model".into(),
                            Some(Action::Go),
                            vec![
                                ToolCardEntry {
                                    id: "1".into(),
                                    title: "Check Wednesday 06–20 blade repair".into(),
                                    summary:
                                        "Wind 6 m/s · gusts 9 m/s · suitable from 06:00 to 20:00."
                                            .into(),
                                    ok: true,
                                },
                                ToolCardEntry {
                                    id: "2".into(),
                                    title: "Check crew access".into(),
                                    summary: "Access conditions are suitable.".into(),
                                    ok: false,
                                },
                            ],
                            Some(t!("assistant_offline_fallback").into()),
                        );
                    })
                    .child(text("Add assistant fixture")),
            )
            .child(assistant_view())
    }

    #[test]
    fn assistant_keeps_suggestions_by_the_composer_and_labels_verdicts() -> Result<(), String> {
        let root = Root::of::<App>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut config = EngineConfig::new(root);
        config.viewport = Size::new(px(402.0), px(874.0));
        config.environment.os = Os::MacOs;
        config.environment.reduce_motion = true;
        config.storage = Some(MemoryStorage::new([
            ("hackstem.offline_mode.v1".to_owned(), "1".to_owned()),
            ("hackstem.language_pref.v1".to_owned(), "es".to_owned()),
        ]));
        let mut app = Headless::start(config).map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:nav-tab-assistant")?;
        app.wait_for("id:assistant-context-caption")?;
        app.wait_for("Hardegsen Wind Farm · Reparación de pala · Asesor sin conexión")?;
        app.wait_for("Elige una pregunta abajo o consulta sobre tu tarea actual.")?;

        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            app.set_environment("appearance and text size", |environment| {
                environment.color_scheme = scheme;
                environment.font_scale = 1.3;
            })?;
            let nodes = app.screen().layout_nodes();
            let bounds = |id| {
                nodes
                    .iter()
                    .find(|node| node.test_id.as_deref() == Some(id))
                    .expect("view bounds")
                    .bounds
            };
            let conversation = bounds("assistant-conversation");
            let input = bounds("assistant-input");
            for chip in ["chip-move-tomorrow", "chip-two-tasks", "chip-earliest"] {
                let chip = bounds(chip);
                assert!(conversation.origin.y + conversation.size.height <= chip.origin.y);
                assert!(chip.origin.y + chip.size.height <= input.origin.y);
            }
        }

        app.type_text("id:assistant-input", "Earliest safe window")?;
        app.submit("id:assistant-input")?;
        app.wait_for("text:ADELANTE")?;
        app.wait_for("text:Asesor sin conexión")?;
        assert_eq!(app.screen().input_text("id:assistant-input")?, Some(""));
        Ok(())
    }

    #[test]
    fn assistant_renders_expandable_tool_cards_source_footer_and_fallback_notice()
    -> Result<(), String> {
        let root = Root::of::<AssistantCardsHarness>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut config = EngineConfig::new(root);
        config.viewport = Size::new(px(402.0), px(874.0));
        config.environment.os = Os::MacOs;
        config.environment.reduce_motion = true;
        let mut app = Headless::start(config).map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:push-assistant-card-fixture")?;
        app.wait_for("text:The repair can proceed during the checked window.")?;
        app.wait_for("text:test-model")?;
        app.wait_for("id:assistant-fallback-notice-1")?;

        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            app.set_environment("appearance and text size", |environment| {
                environment.color_scheme = scheme;
                environment.font_scale = 1.3;
            })?;
            let nodes = app.screen().layout_nodes();
            let bounds = |id: &str| {
                nodes
                    .iter()
                    .find(|node| node.test_id.as_deref() == Some(id))
                    .unwrap_or_else(|| panic!("missing layout node {id}"))
                    .bounds
            };
            let bubble = bounds("assistant-message-bubble-1");
            let answer = bounds("assistant-msg-text-1");
            let source = bounds("assistant-msg-source-1");
            let first_card = bounds("tool-card-1");
            let second_card = bounds("tool-card-2");
            let fallback = bounds("assistant-fallback-notice-1");
            assert!(bubble.origin.y + bubble.size.height <= first_card.origin.y);
            assert!(answer.origin.y + answer.size.height <= source.origin.y);
            assert!(first_card.size.height >= px(44.0));
            assert!(second_card.size.height >= px(44.0));
            assert!(fallback.size.height >= px(44.0));
            assert!(!app.shows("id:tool-card-summary-1"));

            app.press("id:tool-card-1")?;
            app.wait_for("id:tool-card-summary-1")?;
            app.wait_for("text:Wind 6 m/s · gusts 9 m/s · suitable from 06:00 to 20:00.")?;
            app.press("id:tool-card-1")?;
            assert!(!app.shows("id:tool-card-summary-1"));
        }
        Ok(())
    }
}
