use std::collections::BTreeSet;

use hackstem_core::{Action, LocaleCode, TaskId};
use hackstem_providers::AiProtocolKind;
use nsh_core::prelude::*;

use crate::state::{ChatMessage, ai_protocol_display_name, app_store};
use crate::ui::controls::{
    assistant_context_caption, assistant_empty_state, assistant_fallback_notice, assistant_loading,
    assistant_reply_header, assistant_title, assistant_verdict_row, chat_markdown, composer_bar,
    composer_input, composer_send_button, prompt_button, prompt_chip_button, tool_disclosure_card,
    user_message_bubble,
};
use crate::ui::icons::Icon;
use crate::ui::motion::enter_fade_up;
use crate::ui::theme::{action_tone, neutral_tone};

pub fn assistant_view() -> impl IntoElement {
    let store = app_store();
    let conversation_ref = element_ref();
    let following = signal(true);
    let dragging = stored(false);
    let shown_message_ids: Stored<BTreeSet<u64>> = stored(BTreeSet::new());
    let expanded_tools = signal(BTreeSet::<(u64, String)>::new());
    let scroll_to_latest = move || {
        following.set(true);
        conversation_ref.scroll_to_end(!reduce_motion());
    };
    effect(move || {
        let has_messages = store.chat_messages.with(|messages| !messages.is_empty());
        let loading = store.loading_ai.get();
        if following.get() && (has_messages || loading) {
            let animated = !reduce_motion();
            spawn(async move {
                timer(std::time::Duration::from_millis(100)).await;
                if following.get() {
                    conversation_ref.scroll_to_end(animated);
                }
            });
        }
    });
    let draft = signal(String::new());
    let submit = move || {
        let question = draft.get_untracked().trim().to_owned();
        if question.is_empty() || store.loading_ai.get_untracked() {
            return;
        }
        scroll_to_latest();
        store.ask_what_if_freeform(question);
        draft.set(String::new());
    };
    let quick_action = move |key: &'static str, id: &'static str, compact: bool| {
        let label = move || t!(key).into();
        let disabled = move || store.loading_ai.get();
        let on_press = move || {
            if !store.loading_ai.get_untracked() {
                scroll_to_latest();
                store.ask_what_if_freeform(t!(key));
            }
        };
        if compact {
            prompt_chip_button(label, id, disabled, on_press)
        } else {
            prompt_button(label, id, disabled, on_press)
        }
    };

    view()
        .flex_1()
        .min_h(px(0.0))
        .gap_3()
        .p_4()
        .child(assistant_title(move || {
            SharedString::from(t!("assistant_title"))
        }))
        .child(assistant_context_caption(move || {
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
            SharedString::from(format!(
                "{} · {task_name} · {source}",
                store.current_site().name
            ))
        }))
        .child(
            virtual_list(
                move || store.chat_messages.with(Vec::len),
                move |at| {
                    let message = computed(move || {
                        store
                            .chat_messages
                            .with(|messages| messages.get(at.index()).cloned())
                    });
                    let message_id =
                        computed(move || message.with(|message| message.as_ref().map(|m| m.id)));
                    dynamic(move || {
                        let message_id = message_id.get()?;
                        let first_appearance = shown_message_ids.with(|ids| ids.insert(message_id));
                        Some(untracked(|| {
                            message_bubble(message, message_id, expanded_tools, first_appearance)
                        }))
                    })
                },
            )
            .keys(move || {
                store.chat_messages.with(|messages| {
                    messages
                        .iter()
                        .map(|message| message.id)
                        .collect::<Vec<_>>()
                })
            })
            .estimated_item_size(px(140.0))
            .row_gap(px(12.0))
            .empty(assistant_empty_state(move || {
                SharedString::from(t!("assistant_empty"))
            }))
            .footer(when(
                move || store.loading_ai.get(),
                || assistant_loading(move || SharedString::from(t!("assistant_evaluating"))),
            ))
            .flex_1()
            .min_h(px(0.0))
            .follow_end(px(40.0))
            .event_throttle(100.0)
            .element_ref(&conversation_ref)
            .on_scroll_drag_start(move |_: &Point<Points>| {
                dragging.replace(true);
            })
            .on_scroll(move |event: &ScrollEvent| {
                if dragging.get() {
                    following.set(
                        event.offset.y + event.size.height >= event.content_size.height - px(40.0),
                    );
                }
            })
            .on_scroll_end(move |_: &Point<Points>| {
                dragging.replace(false);
            })
            .on_momentum_end(move |_: &Point<Points>| {
                dragging.replace(false);
            })
            .test_id("assistant-conversation"),
        )
        .child(when(
            move || store.chat_messages.with(Vec::is_empty),
            move || {
                view()
                    .test_id("assistant-quick-actions-empty")
                    .flex_row()
                    .flex_wrap()
                    .flex_shrink_0()
                    .gap_2()
                    .child(quick_action(
                        "chip_move_tomorrow",
                        "chip-move-tomorrow",
                        false,
                    ))
                    .child(quick_action("chip_two_tasks", "chip-two-tasks", false))
                    .child(quick_action("chip_earliest", "chip-earliest", false))
            },
        ))
        .child(when(
            move || store.chat_messages.with(|messages| !messages.is_empty()),
            move || {
                scroll()
                    .test_id("assistant-quick-actions")
                    .horizontal()
                    .scrollbar(false)
                    .h(px(48.0))
                    .flex_shrink_0()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(quick_action(
                                "chip_move_tomorrow",
                                "chip-move-tomorrow",
                                true,
                            ))
                            .child(quick_action("chip_two_tasks", "chip-two-tasks", true))
                            .child(quick_action("chip_earliest", "chip-earliest", true)),
                    )
            },
        ))
        .child(composer_bar(
            composer_input(move || t!("assistant_placeholder"), draft)
                .test_id("assistant-input")
                .label(move || t!("assistant_placeholder"))
                .return_key_type(ReturnKeyType::Send)
                .on_submit(move |_: &str| submit()),
            composer_send_button(
                move || t!("assistant_send").into(),
                move || store.loading_ai.get() || draft.with(|text| text.trim().is_empty()),
                submit,
            ),
        ))
}

fn message_bubble(
    message: Memo<Option<ChatMessage>>,
    message_id: u64,
    expanded_tools: Signal<BTreeSet<(u64, String)>>,
    first_appearance: bool,
) -> View {
    let is_user =
        move || message.with(|message| message.as_ref().is_some_and(|message| message.is_user));
    let bubble = view()
        .style_with(move |style| {
            if is_user() {
                style.items_end()
            } else {
                style.items_start()
            }
        })
        .child(
            when(is_user, move || {
                user_message_bubble(move || {
                    message.with(|message| {
                        message
                            .as_ref()
                            .map(|message| message.text.clone())
                            .unwrap_or_default()
                    })
                })
            })
            .otherwise(move || assistant_answer_column(message, message_id, expanded_tools)),
        );
    if first_appearance && !reduce_motion() {
        bubble.bind_motion(&enter_fade_up())
    } else {
        bubble
    }
}

fn answer_bubble(message: Memo<Option<ChatMessage>>, message_id: u64) -> View {
    let verdict = move || {
        message.with(|message| {
            message.as_ref().and_then(|message| {
                message
                    .verdict_lines
                    .is_empty()
                    .then_some(message.verdict)
                    .flatten()
            })
        })
    };
    let tone = move || verdict().map_or_else(neutral_tone, action_tone);
    view()
        .test_id(&format!("assistant-message-bubble-{message_id}"))
        .max_w(percentage(0.94))
        .gap_2()
        .child(assistant_reply_header(
            message_id,
            move || {
                message.with(|message| {
                    message
                        .as_ref()
                        .map(|message| message.source.clone())
                        .unwrap_or_default()
                })
            },
            verdict,
            tone,
        ))
        .child(when(
            move || {
                message.with(|message| {
                    message
                        .as_ref()
                        .is_some_and(|message| !message.verdict_lines.is_empty())
                })
            },
            move || {
                view()
                    .test_id(&format!("assistant-verdict-lines-{message_id}"))
                    .w_full()
                    .gap_2()
                    .child(each(
                        move || {
                            message.with(|message| {
                                message
                                    .as_ref()
                                    .map(|message| message.verdict_lines.clone())
                                    .unwrap_or_default()
                            })
                        },
                        |line| line.clone(),
                        move |line, index| {
                            let action = move || line.with(|line| parse_verdict_line(line).0);
                            let detail = move || {
                                line.with(|line| SharedString::from(parse_verdict_line(line).1))
                            };
                            let recommended = move || line.with(|line| parse_verdict_line(line).2);
                            let status = move || -> SharedString {
                                match action() {
                                    Some(Action::Go) => t!("action_go"),
                                    Some(Action::Delay) => t!("action_delay"),
                                    Some(Action::NoGo) => t!("action_nogo"),
                                    None => t!("assistant_verdict_info"),
                                }
                                .into()
                            };
                            let tone = move || action().map_or_else(neutral_tone, action_tone);
                            assistant_verdict_row(status, detail, tone, recommended, move || {
                                SharedString::from(t!("assistant_recommended"))
                            })
                            .test_id(&format!(
                                "assistant-verdict-line-{message_id}-{}",
                                index.get_untracked()
                            ))
                        },
                    ))
            },
        ))
        .child(when(
            move || {
                message.with(|message| {
                    message.as_ref().is_some_and(|message| {
                        !visible_markdown(&message.text, &message.verdict_lines)
                            .trim()
                            .is_empty()
                    })
                })
            },
            move || {
                chat_markdown(format!("assistant-msg-text-{message_id}"), move || {
                    message.with(|message| {
                        message.as_ref().map(|message| {
                            SharedString::from(visible_markdown(
                                &message.text,
                                &message.verdict_lines,
                            ))
                        })
                    })
                })
            },
        ))
}

fn parse_verdict_line(line: &str) -> (Option<Action>, String, bool) {
    let lower = line.to_lowercase();
    let (line_without_suffix, recommended) = [" (recommended)", " (empfohlen)", " (recomendado)"]
        .into_iter()
        .find_map(|suffix| {
            lower
                .ends_with(suffix)
                .then(|| (line[..line.len() - suffix.len()].to_owned(), true))
        })
        .unwrap_or_else(|| (line.to_owned(), false));
    let Some((label, detail)) = line_without_suffix.split_once(" · ") else {
        return (None, line_without_suffix, recommended);
    };
    let action = match label.to_lowercase().as_str() {
        "go"
        | "go with caution"
        | "freigabe"
        | "freigabe mit vorsicht"
        | "adelante"
        | "adelante con precaución" => Some(Action::Go),
        "wait" | "warten" | "esperar" => Some(Action::Delay),
        "no-go" | "stopp" | "detener" => Some(Action::NoGo),
        _ => return (None, line_without_suffix, recommended),
    };
    (action, detail.to_owned(), recommended)
}

fn visible_markdown(text: &str, verdict_lines: &[String]) -> String {
    let mut remaining = text;
    let mut removed = false;
    loop {
        let candidate = if removed {
            remaining.trim_start_matches(['\r', '\n'])
        } else {
            remaining
        };
        let (first_line, rest) = candidate.split_once('\n').unwrap_or((candidate, ""));
        if verdict_lines
            .iter()
            .any(|verdict| verdict == first_line.trim_end_matches('\r'))
        {
            remaining = rest;
            removed = true;
            continue;
        }
        return if removed {
            candidate.trim_start_matches(['\r', '\n']).to_owned()
        } else {
            text.to_owned()
        };
    }
}

fn assistant_answer_column(
    message: Memo<Option<ChatMessage>>,
    message_id: u64,
    expanded_tools: Signal<BTreeSet<(u64, String)>>,
) -> View {
    view()
        .gap_3()
        .child(answer_bubble(message, message_id))
        .child(when(
            move || {
                message.with(|message| {
                    message
                        .as_ref()
                        .is_some_and(|message| !message.tool_cards.is_empty())
                })
            },
            move || {
                view().max_w(percentage(0.94)).gap_2().child(each(
                    move || {
                        message.with(|message| {
                            message
                                .as_ref()
                                .map(|message| message.tool_cards.clone())
                                .unwrap_or_default()
                        })
                    },
                    |card| card.id.clone(),
                    move |card, _| {
                        let succeeded = move || card.with(|card| card.ok);
                        let card_id = card.with(|card| card.id.to_string());
                        let title = move || {
                            let id = card.with(|card| card.id.to_string());
                            if id == "preload-today" || id.starts_with("preload-today-") {
                                t!("assistant_preloaded_assessment").into()
                            } else if id.starts_with("verify-") {
                                t!("assistant_recommended_verification").into()
                            } else {
                                card.with(|card| card.title.clone())
                            }
                        };
                        tool_disclosure_card(
                            (message_id, card_id),
                            title,
                            move || t!("assistant_checked_tools").into(),
                            move || card.with(|card| card.summary.clone()),
                            move || {
                                if succeeded() {
                                    Icon::CircleCheck
                                } else {
                                    Icon::TriangleAlert
                                }
                            },
                            succeeded,
                            expanded_tools,
                        )
                    },
                ))
            },
        ))
        .child(when(
            move || {
                message.with(|message| {
                    message
                        .as_ref()
                        .is_some_and(|message| message.fallback_notice.is_some())
                })
            },
            move || {
                assistant_fallback_notice(message_id, move || {
                    message.with(|message| {
                        message
                            .as_ref()
                            .and_then(|message| message.fallback_notice.clone())
                            .unwrap_or_default()
                    })
                })
            },
        ))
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
    use hackstem_core::Action;
    use nsh_core::platform::Os;
    use nsh_engine::{ColorScheme, EngineConfig, Root};
    use nsh_testing::{Headless, MemoryStorage};

    use super::*;
    use crate::App;
    use crate::state::{AppStore, ChatMessageDetails, ToolCardEntry, embedded_translations};
    use crate::ui::controls::{ButtonVariant, app_button};
    use crate::ui::theme::embedded_theme_tokens;

    #[component]
    fn AssistantCardsHarness() -> impl IntoElement {
        let store = AppStore::new();
        provide_context(store);
        view()
            .flex_1()
            .child(
                app_button(
                    "Add assistant fixture",
                    ButtonVariant::Secondary,
                    move || {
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
                    },
                )
                .test_id("push-assistant-card-fixture")
                .min_h(px(44.0)),
            )
            .child(
                app_button(
                    "Add virtual list fixtures",
                    ButtonVariant::Secondary,
                    move || {
                        for index in 0..32 {
                            store.push_chat_with_tools(
                                false,
                                format!("Virtualized reply {index}"),
                                "test-model".into(),
                                None,
                                vec![ToolCardEntry {
                                    id: format!("tool-{index}").into(),
                                    title: format!("Tool {index}").into(),
                                    summary: format!("Summary {index}").into(),
                                    ok: true,
                                }],
                                None,
                            );
                        }
                    },
                )
                .test_id("push-assistant-list-fixture")
                .min_h(px(44.0)),
            )
            .child(
                app_button(
                    "Add duplicate tool cards",
                    ButtonVariant::Secondary,
                    move || {
                        for _ in 0..2 {
                            store.push_chat_with_tools(
                                false,
                                "Repeated assessment reply".to_owned(),
                                "test-model".into(),
                                None,
                                vec![ToolCardEntry {
                                    id: "offline_assess_task_1-0".into(),
                                    title: "Assess the task".into(),
                                    summary: "Conditions are suitable.".into(),
                                    ok: true,
                                }],
                                None,
                            );
                        }
                    },
                )
                .test_id("push-assistant-duplicate-card-fixture")
                .min_h(px(44.0)),
            )
            .child(
                app_button(
                    "Add structured verdict fixture",
                    ButtonVariant::Secondary,
                    move || {
                        store.push_chat_with_verdict_lines(
                            false,
                            "Wait · Blade repair · Thu 2026-12-03 15:00–22:00\n\nGo · Blade repair · Fri 2026-12-04 06:00–14:00 (recommended)\n\nModel body.".to_owned(),
                            "test-model".into(),
                            Some(Action::Delay),
                            ChatMessageDetails {
                                verdict_lines: vec![
                                    "Wait · Blade repair · Thu 2026-12-03 15:00–22:00".into(),
                                    "Go · Blade repair · Fri 2026-12-04 06:00–14:00 (recommended)".into(),
                                ],
                                tool_cards: vec![
                                    ToolCardEntry {
                                    id: "preload-today-0".into(),
                                    title: "Original preload title".into(),
                                    summary: "Preloaded assessment detail.".into(),
                                    ok: true,
                                    },
                                    ToolCardEntry {
                                    id: "verify-0-2".into(),
                                    title: "Original verification title".into(),
                                    summary: "Reassessed recommendation detail.".into(),
                                    ok: true,
                                    },
                                ],
                                fallback_notice: None,
                            },
                        );
                    },
                )
                .test_id("push-assistant-structured-fixture")
                .min_h(px(44.0)),
            )
            .child(
                app_button(
                    "Add verdict-only fixture",
                    ButtonVariant::Secondary,
                    move || {
                        store.push_chat_with_verdict_lines(
                            false,
                            "Wait · Blade repair · Thu 2026-12-03 15:00–22:00".to_owned(),
                            "offline".into(),
                            Some(Action::Delay),
                            ChatMessageDetails {
                                verdict_lines: vec![
                                    "Wait · Blade repair · Thu 2026-12-03 15:00–22:00".into(),
                                ],
                                ..ChatMessageDetails::default()
                            },
                        );
                    },
                )
                .test_id("push-assistant-verdict-only-fixture")
                .min_h(px(44.0)),
            )
            .child(
                app_button(
                    "Add no-go and neutral verdict fixture",
                    ButtonVariant::Secondary,
                    move || {
                        let close_match = "No-go · Blade repair · Thu 2026-12-03 15:00–22:00 because the crew window changed.";
                        store.push_chat_with_verdict_lines(
                            false,
                            close_match.to_owned(),
                            "offline".into(),
                            Some(Action::NoGo),
                            ChatMessageDetails {
                                verdict_lines: vec![
                                    "No-go · Blade repair · Thu 2026-12-03 15:00–22:00".into(),
                                    "No forecast is available for the requested period".into(),
                                ],
                                ..ChatMessageDetails::default()
                            },
                        );
                    },
                )
                .test_id("push-assistant-no-go-neutral-fixture")
                .min_h(px(44.0)),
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
    fn assistant_renders_markdown_reply_header_expandable_tools_and_fallback_notice()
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
        assert_eq!(app.screen().count("text:GO")?, 1);
        assert_eq!(app.screen().count("text:WAIT")?, 0);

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
            let header = bounds("assistant-msg-header-1");
            let answer = bounds("assistant-msg-text-1");
            let source = bounds("assistant-msg-source-1");
            let first_card = bounds("tool-card-1");
            let second_card = bounds("tool-card-2");
            let fallback = bounds("assistant-fallback-notice-1");
            assert!(bubble.origin.y + bubble.size.height <= first_card.origin.y);
            assert!(header.origin.y + header.size.height <= answer.origin.y);
            assert!(source.origin.y >= header.origin.y);
            assert!(answer.origin.y + answer.size.height <= first_card.origin.y);
            assert!(first_card.origin.y + first_card.size.height <= second_card.origin.y);
            assert!(second_card.origin.y + second_card.size.height <= fallback.origin.y);
            assert!(first_card.size.height >= px(44.0));
            assert!(second_card.size.height >= px(44.0));
            assert!(fallback.size.height >= px(44.0));
            assert!(!app.shows("id:tool-card-summary-1"));
            assert_eq!(
                app.screen().accessibility_state("id:tool-card-1")?.expanded,
                Some(false)
            );

            app.press("id:tool-card-1")?;
            app.wait_for("id:tool-card-summary-1")?;
            assert_eq!(
                app.screen().accessibility_state("id:tool-card-1")?.expanded,
                Some(true)
            );
            app.wait_for("text:Wind 6 m/s · gusts 9 m/s · suitable from 06:00 to 20:00.")?;
            app.press("id:tool-card-1")?;
            assert!(!app.shows("id:tool-card-summary-1"));
            assert_eq!(
                app.screen().accessibility_state("id:tool-card-1")?.expanded,
                Some(false)
            );
        }
        Ok(())
    }

    #[test]
    fn assistant_duplicate_tool_ids_expand_only_in_their_message() -> Result<(), String> {
        let root = Root::of::<AssistantCardsHarness>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut config = EngineConfig::new(root);
        config.viewport = Size::new(px(402.0), px(874.0));
        config.environment.os = Os::MacOs;
        config.environment.reduce_motion = true;
        let mut app = Headless::start(config).map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:push-assistant-duplicate-card-fixture")?;
        assert_eq!(
            app.screen().count("id:tool-card-offline_assess_task_1-0")?,
            2
        );

        app.press("id:tool-card-offline_assess_task_1-0 >> nth=0")?;
        assert_eq!(
            app.screen()
                .count("id:tool-card-summary-offline_assess_task_1-0")?,
            1
        );
        Ok(())
    }

    #[test]
    fn assistant_verdict_rows_deduplicate_markdown_and_localize_tool_titles() -> Result<(), String>
    {
        for (locale, wait_label, go_label, recommended, preload, verify) in [
            (
                "en",
                "WAIT",
                "GO",
                "Recommended",
                "Preloaded today's assessment",
                "Recommended window verification",
            ),
            (
                "de",
                "WARTEN",
                "FREIGABE",
                "Empfohlen",
                "Heutige Vorausbewertung",
                "Prüfung des empfohlenen Fensters",
            ),
            (
                "es",
                "ESPERAR",
                "ADELANTE",
                "Recomendado",
                "Evaluación precargada de hoy",
                "Verificación de ventana recomendada",
            ),
        ] {
            let root = Root::of::<AssistantCardsHarness>()
                .tokens(embedded_theme_tokens())
                .translations(embedded_translations());
            let mut config = EngineConfig::new(root);
            config.viewport = Size::new(px(402.0), px(874.0));
            config.environment.os = Os::MacOs;
            config.environment.reduce_motion = true;
            config.storage = Some(MemoryStorage::new([(
                "hackstem.language_pref".to_owned() + ".v1",
                locale.to_owned(),
            )]));
            let mut app = Headless::start(config).map_err(|error| error.to_string())?;
            app.first_render()?;
            app.press("id:push-assistant-structured-fixture")?;
            app.wait_for(wait_label)?;
            app.wait_for(go_label)?;
            app.wait_for(recommended)?;
            app.wait_for("text:Model body.")?;
            app.wait_for(preload)?;
            app.wait_for(verify)?;
            assert_eq!(app.screen().count("text:Model body.")?, 1);
            assert!(!app.shows("Wait · Blade repair · Thu 2026-12-03 15:00–22:00"));
            assert!(!app.shows("Go · Blade repair · Fri 2026-12-04 06:00–14:00 (recommended)"));
            assert!(app.screen().matches("id:assistant-verdict-line-1-0")?);
            assert!(app.screen().matches("id:assistant-verdict-line-1-1")?);
        }
        Ok(())
    }

    #[test]
    fn assistant_verdict_only_reply_does_not_mount_empty_markdown() -> Result<(), String> {
        let root = Root::of::<AssistantCardsHarness>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut config = EngineConfig::new(root);
        config.viewport = Size::new(px(402.0), px(874.0));
        config.environment.os = Os::MacOs;
        config.environment.reduce_motion = true;
        let mut app = Headless::start(config).map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:push-assistant-verdict-only-fixture")?;
        app.wait_for("text:WAIT")?;
        assert!(!app.shows("id:assistant-msg-text-1"));
        assert!(app.screen().matches("id:assistant-verdict-line-1-0")?);
        Ok(())
    }

    #[test]
    fn assistant_renders_no_go_neutral_verdict_and_preserves_similar_body_text()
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
        app.press("id:push-assistant-no-go-neutral-fixture")?;

        app.wait_for("text:NO-GO")?;
        app.wait_for("text:INFO")?;
        app.wait_for(
            "text:No-go · Blade repair · Thu 2026-12-03 15:00–22:00 because the crew window changed.",
        )?;
        assert!(app.screen().matches("id:assistant-verdict-line-1-0")?);
        assert!(app.screen().matches("id:assistant-verdict-line-1-1")?);
        assert!(app.screen().matches("id:assistant-msg-text-1")?);
        Ok(())
    }

    #[test]
    fn assistant_virtual_rows_keep_tool_expansion_by_card_id_when_recycled() -> Result<(), String> {
        let root = Root::of::<AssistantCardsHarness>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut config = EngineConfig::new(root);
        config.viewport = Size::new(px(402.0), px(874.0));
        config.environment.os = Os::MacOs;
        config.environment.reduce_motion = true;
        let mut app = Headless::start(config).map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:push-assistant-list-fixture")?;
        app.wait_for("id:tool-card-tool-31")?;

        app.press("id:tool-card-tool-31")?;
        app.wait_for("id:tool-card-summary-tool-31")?;
        app.scroll("id:assistant-conversation", px(-3_000.0))?;
        assert!(!app.shows("id:tool-card-summary-tool-31"));

        let recycled_card = app
            .screen()
            .layout_nodes()
            .into_iter()
            .filter_map(|node| node.test_id)
            .find_map(|id| {
                id.strip_prefix("tool-card-tool-")
                    .filter(|suffix| *suffix != "31")
                    .map(|suffix| format!("tool-card-summary-tool-{suffix}"))
            })
            .ok_or_else(|| "No recycled tool card was visible after scrolling".to_owned())?;
        assert!(!app.shows(&format!("id:{recycled_card}")));

        app.scroll("id:assistant-conversation", px(3_000.0))?;
        app.wait_for("id:tool-card-summary-tool-31")?;
        Ok(())
    }
}
