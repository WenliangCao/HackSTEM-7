use hackstem_core::WhatIfIntentKind;
use hackstem_providers::AiProtocolKind;
use nsh_base::theme;
use nsh_core::prelude::*;

use crate::state::{ChatMessage, app_store};
use crate::ui::controls::{
    ButtonVariant, app_button, chip_button, empty_state, status_badge, styled_input, surface_card,
};
use crate::ui::motion::enter_fade_up;
use crate::ui::theme::{go_tone, neutral_tone};

pub fn assistant_view() -> impl IntoElement {
    let store = app_store();
    let draft = signal(String::new());
    let submit = move || {
        let question = draft.get_untracked().trim().to_owned();
        if question.is_empty() || store.loading_ai.get_untracked() {
            return;
        }
        store.ask_what_if_freeform(question);
        draft.set(String::new());
    };
    let quick_action = move |key: &'static str, id: &'static str, intent| {
        chip_button(
            move || t!(key),
            || false,
            move || store.ask_what_if_chip(intent, t!(key)),
        )
        .min_h(px(44.0))
        .test_id(id)
        .accessibility_label(move || Some(t!(key).into()))
        .disabled(move || store.loading_ai.get())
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
        .child(status_badge(
            move || {
                format!(
                    "{} · {} · {}",
                    store.current_site().name,
                    store.task_id.get().short_label(),
                    if store.offline_mode.get()
                        || store.ai_config.with(|config| config.protocol == AiProtocolKind::Offline)
                    {
                        "Offline Deterministic".to_owned()
                    } else {
                        store.ai_config.with(|config| format!("{} ({:?})", config.model, config.protocol))
                    }
                )
            },
            move || {
                if store.offline_mode.get()
                    || store.ai_config.with(|config| config.protocol == AiProtocolKind::Offline)
                {
                    neutral_tone()
                } else {
                    go_tone()
                }
            },
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(quick_action(
                    "chip_move_tomorrow",
                    "chip-move-tomorrow",
                    WhatIfIntentKind::Reschedule,
                ))
                .child(quick_action(
                    "chip_two_tasks",
                    "chip-two-tasks",
                    WhatIfIntentKind::ChainTasks,
                ))
                .child(quick_action(
                    "chip_earliest",
                    "chip-earliest",
                    WhatIfIntentKind::EarliestWindow,
                )),
        )
        .child(
            scroll().flex_1().min_h(px(0.0)).test_id("assistant-conversation").child(
                view()
                    .gap_3()
                    .child(when(
                        move || store.chat_messages.with(Vec::is_empty),
                        || empty_state("Choose a what-if question above or ask about your current task."),
                    ))
                    .child(each(
                        store.chat_messages,
                        |message: &ChatMessage| message.id,
                        |message, _| message_bubble(message),
                    ))
                    .child(when(
                        move || store.loading_ai.get(),
                        || {
                            text("Evaluating your question…")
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
                .child(
                    app_button(move || t!("assistant_send"), ButtonVariant::Primary, submit)
                        .test_id("assistant-send-btn")
                        .accessibility_label(move || Some(t!("assistant_send").into()))
                        .disabled(move || {
                            store.loading_ai.get() || draft.with(|text| text.trim().is_empty())
                        }),
                ),
        )
}

fn message_bubble(message: ReadSignal<ChatMessage>) -> impl IntoElement {
    let entrance = enter_fade_up();
    view()
        .style_with(move |style| {
            if message.with(|message| message.is_user) {
                style.items_end()
            } else {
                style.items_start()
            }
        })
        .bind_motion(&entrance)
        .child(
            surface_card()
                .max_w(percentage(0.94))
                .bg(move || {
                    if message.with(|message| message.is_user) {
                        theme().primary
                    } else {
                        theme().card
                    }
                })
                .child(when(
                    move || !message.with(|message| message.is_user),
                    move || {
                        status_badge(
                            move || message.with(|message| message.source.clone()),
                            neutral_tone,
                        )
                    },
                ))
                .child(
                    text(move || message.with(|message| message.text.clone()))
                        .text_base()
                        .text_color(move || {
                            if message.with(|message| message.is_user) {
                                theme().primary_foreground
                            } else {
                                theme().foreground
                            }
                        }),
                ),
        )
}
