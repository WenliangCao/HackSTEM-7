use chrono::{Datelike, Duration, NaiveDate, Weekday};

use crate::config::TasksConfig;
use crate::model::{ParsedIntent, Role, Site, TaskId, WhatIfIntentKind};

/// Parse a what-if question without network access, using runtime sites and tasks.
pub fn parse_offline_intent(
    question: &str,
    today: NaiveDate,
    current_role: Role,
    current_task: &TaskId,
    current_site_id: &str,
    sites: &[Site],
    tasks: &TasksConfig,
) -> ParsedIntent {
    let normalized = normalize(question);
    let resolved_date = resolve_target_date(question, today);
    let matched_tasks = resolve_tasks(question, tasks);
    let site = resolve_site_id(question, current_site_id, sites);

    let intent = if has_earliest_cue(&normalized) {
        WhatIfIntentKind::EarliestWindow
    } else if has_chain_cue(&normalized) || matched_tasks.len() > 1 {
        WhatIfIntentKind::ChainTasks
    } else if has_reschedule_cue(&normalized) || resolved_date.is_some() {
        WhatIfIntentKind::Reschedule
    } else {
        WhatIfIntentKind::Explain
    };

    let task = matched_tasks
        .first()
        .cloned()
        .unwrap_or_else(|| current_task.clone());
    let second_task = if intent == WhatIfIntentKind::ChainTasks {
        Some(
            matched_tasks
                .get(1)
                .cloned()
                .unwrap_or_else(|| pick_companion_task(&task, current_role, tasks)),
        )
    } else {
        None
    };
    let target_day = match intent {
        WhatIfIntentKind::ChainTasks => Some(resolved_date.unwrap_or(today)),
        WhatIfIntentKind::Reschedule => {
            resolved_date.or_else(|| today.checked_add_days(chrono::Days::new(1)))
        }
        WhatIfIntentKind::EarliestWindow | WhatIfIntentKind::Explain => None,
    };

    ParsedIntent {
        intent,
        task,
        site,
        target_day,
        second_task,
    }
}

/// Resolve an explicit date, relative day, or named weekday in a question.
pub fn resolve_target_date(question: &str, today: NaiveDate) -> Option<NaiveDate> {
    resolve_target_date_from(question, today)
}

/// Resolve a date relative to a contextual date, such as the date from a prior turn.
pub fn resolve_target_date_from(question: &str, reference_date: NaiveDate) -> Option<NaiveDate> {
    let normalized = normalize(question);
    if let Some(date) = find_iso_date(question) {
        return Some(date);
    }
    if let Some(date) = find_short_date(question, reference_date) {
        return Some(date);
    }
    if let Some(date) = find_named_month_date(question, reference_date) {
        return Some(date);
    }

    if contains_any(
        &normalized,
        &[
            "day after tomorrow",
            "pasado manana",
            "uebermorgen",
            "ubermorgen",
        ],
    ) {
        return reference_date.checked_add_days(chrono::Days::new(2));
    }

    let next_week = contains_any(
        &normalized,
        &[
            "next week",
            "nachste woche",
            "naechste woche",
            "proxima semana",
            "semana que viene",
        ],
    );
    let weekday_matches = find_weekdays(question, &normalized);
    if next_week {
        if let Some((weekday, _)) = choose_weekday(question, &normalized, &weekday_matches) {
            let next_monday_offset =
                7_i64 - i64::from(reference_date.weekday().num_days_from_monday());
            let weekday_offset = i64::from(weekday.num_days_from_monday());
            return reference_date
                .checked_add_signed(Duration::days(next_monday_offset + weekday_offset));
        }
        let days = 7_i64 - i64::from(reference_date.weekday().num_days_from_monday());
        return reference_date.checked_add_signed(Duration::days(days));
    }

    if let Some((weekday, explicit_next)) = choose_weekday(question, &normalized, &weekday_matches)
    {
        let today_index = i64::from(reference_date.weekday().num_days_from_monday());
        let target_index = i64::from(weekday.num_days_from_monday());
        let mut days = (target_index - today_index).rem_euclid(7);
        if days == 0 && explicit_next {
            days = 7;
        }
        return reference_date.checked_add_signed(Duration::days(days));
    }

    if contains_any(&normalized, &["tomorrow", "manana"])
        || contains_phrase(&normalized, "morgen") && !contains_phrase(&normalized, "am morgen")
    {
        return reference_date.checked_add_days(chrono::Days::new(1));
    }
    if contains_any(&normalized, &["today", "heute", "hoy"]) {
        return Some(reference_date);
    }
    None
}

/// Resolve an explicitly stated hour or hour range. A single hour means one hour of work.
pub fn resolve_time_period(question: &str) -> Option<(u32, u32)> {
    let normalized = normalize(question);
    let afternoon = contains_any(
        &normalized,
        &["afternoon", "nachmittag", "tarde", "por la tarde"],
    );

    let tokens = clock_tokens(question);
    let date_components = date_component_tokens(question, &tokens);
    let mut hours = Vec::new();
    for (index, (_, _, token)) in tokens.iter().enumerate() {
        if date_components[index] {
            continue;
        }
        let (hour, minute, explicit_clock) = if let Some((hour, minute)) = token.split_once(':') {
            let (Ok(hour), Ok(minute)) = (hour.parse::<u32>(), minute.parse::<u32>()) else {
                continue;
            };
            (hour, minute, true)
        } else {
            let numeric = token.strip_suffix('h').unwrap_or(token);
            let Ok(hour) = numeric.parse::<u32>() else {
                continue;
            };
            let unit_suffix = numeric.len() != token.len();
            let previous = index.checked_sub(1).and_then(|i| tokens.get(i));
            let previous_word = previous.map(|(_, _, word)| word.as_str()).unwrap_or("");
            let previous_previous = index
                .checked_sub(2)
                .and_then(|i| tokens.get(i))
                .map(|(_, _, word)| word.as_str())
                .unwrap_or("");
            let next_word = tokens
                .get(index + 1)
                .map(|(_, _, word)| word.as_str())
                .unwrap_or("");
            let has_unit = matches!(
                next_word,
                "uhr" | "h" | "hour" | "hours" | "hr" | "hrs" | "hora" | "horas"
            );
            let has_marker = matches!(
                previous_word,
                "at" | "around"
                    | "from"
                    | "between"
                    | "ab"
                    | "um"
                    | "von"
                    | "de"
                    | "desde"
                    | "entre"
                    | "las"
                    | "to"
                    | "until"
                    | "and"
                    | "bis"
                    | "a"
                    | "hasta"
            ) || previous_word == "las" && previous_previous == "a";
            let adjacent_range = tokens
                .get(index.wrapping_sub(1))
                .filter(|(_, end, previous)| {
                    previous.parse::<u32>().is_ok()
                        && question[*end..tokens[index].0].contains(['-', '–', '—'])
                })
                .is_some()
                || tokens.get(index + 1).is_some_and(|(start, _, next)| {
                    next.parse::<u32>().is_ok()
                        && question[tokens[index].1..*start].contains(['-', '–', '—'])
                });
            (
                hour,
                0,
                unit_suffix || has_unit || has_marker || adjacent_range,
            )
        };

        if hour > 23 || minute > 59 || !explicit_clock {
            continue;
        }
        hours.push((hour, minute));
    }

    match hours.as_slice() {
        [(start_hour, _start_minute), (end_hour, end_minute), ..] => {
            let start = *start_hour;
            let end = end_hour + u32::from(*end_minute > 0);
            (end > start).then_some((start, end.min(24)))
        }
        [(hour, minute)] => {
            let start = *hour;
            let end = hour + u32::from(*minute > 0) + 1;
            Some((start, end.min(24)))
        }
        _ if afternoon => Some((12, 16)),
        _ => None,
    }
}

/// Identify a weekday-only follow-up such as "What about Thursday?".
pub fn is_weekday_follow_up(question: &str) -> bool {
    let normalized = normalize(question);
    let weekday_count = find_weekdays(question, &normalized).len();
    weekday_count == 1 && !has_reschedule_cue(&normalized)
}

/// Match a site by its configured ID, name, or distinctive name tokens.
pub fn resolve_site_id(question: &str, current_site_id: &str, sites: &[Site]) -> String {
    let normalized = normalize(question);
    if let Some(site) = sites.iter().find(|site| {
        let id = normalize(&site.id.replace('_', " "));
        !id.is_empty() && contains_phrase(&normalized, &id)
    }) {
        return site.id.clone();
    }
    if let Some(site) = sites
        .iter()
        .find(|site| contains_phrase(&normalized, &normalize(&site.name)))
    {
        return site.id.clone();
    }

    for (alias, id) in [("nordsee", "north_sea"), ("mar del norte", "north_sea")] {
        if contains_phrase(&normalized, alias)
            && let Some(site) = sites.iter().find(|site| site.id == id)
        {
            return site.id.clone();
        }
    }

    let query_tokens = tokens(&normalized);
    let mut best = None;
    for (index, site) in sites.iter().enumerate() {
        let normalized_name = normalize(&site.name);
        let distinctive: Vec<&str> = tokens(&normalized_name)
            .into_iter()
            .map(|(_, token)| token)
            .filter(|token| !is_generic_site_word(token))
            .collect();
        let matched = distinctive
            .iter()
            .filter(|token| query_tokens.iter().any(|(_, query)| *query == **token))
            .count();
        if matched > 0 && best.is_none_or(|(_, best_count)| matched > best_count) {
            best = Some((index, matched));
        }
    }
    best.map(|(index, _)| sites[index].id.clone())
        .unwrap_or_else(|| current_site_id.to_owned())
}

/// Match explicitly mentioned configured tasks, ordered by their first mention.
pub fn resolve_tasks(question: &str, tasks: &TasksConfig) -> Vec<TaskId> {
    let normalized = normalize(question);
    let mut matches = Vec::new();
    for (task_index, task) in tasks.tasks.iter().enumerate() {
        let mut phrases = Vec::new();
        let slug_phrase = normalize(&task.id.slug().replace('_', " "));
        if !slug_phrase.is_empty() {
            phrases.push((slug_phrase, 80));
        }
        let short_label = normalize(task.id.short_label());
        if !short_label.is_empty() {
            phrases.push((short_label, 80));
        }
        let name_phrase = normalize(&task.name);
        if !name_phrase.is_empty() {
            phrases.push((name_phrase.clone(), 100));
            for (_, token) in tokens(&name_phrase) {
                if token.chars().count() >= 4 && !is_task_stop_word(token) {
                    phrases.push((token.to_owned(), 15));
                }
            }
        }
        for (phrase, weight) in task_aliases(&task.id) {
            phrases.push((normalize(phrase), weight));
        }
        phrases.sort();
        phrases.dedup();

        for (phrase, weight) in phrases {
            for (start, end) in phrase_occurrences(&normalized, &phrase) {
                let phrase_words = tokens(&phrase).len();
                let score = weight + i32::try_from(phrase_words.min(20)).unwrap_or(20);
                matches.push(TaskMatch {
                    task_index,
                    start,
                    end,
                    score,
                });
            }
        }
    }

    matches.sort_by_key(|matched| {
        (
            matched.start,
            std::cmp::Reverse(matched.score),
            matched.task_index,
        )
    });
    let all_matches = matches.clone();
    matches.retain(|matched| {
        !all_matches.iter().any(|other| {
            other.task_index != matched.task_index
                && other.score > matched.score
                && other.start <= matched.start
                && other.end >= matched.end
        })
    });

    let mut selected = Vec::new();
    let mut claimed_spans = Vec::new();
    for matched in matches {
        if selected.contains(&matched.task_index) {
            continue;
        }
        if claimed_spans
            .iter()
            .any(|(start, end)| *start == matched.start && *end == matched.end)
        {
            continue;
        }
        claimed_spans.push((matched.start, matched.end));
        selected.push(matched.task_index);
    }
    selected
        .into_iter()
        .map(|index| tasks.tasks[index].id.clone())
        .collect()
}

fn pick_companion_task(task: &TaskId, role: Role, tasks: &TasksConfig) -> TaskId {
    let task_index = tasks
        .tasks
        .iter()
        .position(|candidate| candidate.id == *task);
    let candidates = task_index
        .map(|index| tasks.tasks.iter().skip(index + 1).collect::<Vec<_>>())
        .unwrap_or_else(|| tasks.tasks.iter().collect());
    candidates
        .iter()
        .copied()
        .find(|candidate| candidate.id != *task && candidate.role == role)
        .or_else(|| {
            tasks
                .tasks
                .iter()
                .find(|candidate| candidate.id != *task && candidate.role == role)
        })
        .or_else(|| tasks.tasks.iter().find(|candidate| candidate.id != *task))
        .map(|candidate| candidate.id.clone())
        .unwrap_or_else(|| task.clone())
}

#[derive(Clone)]
struct TaskMatch {
    task_index: usize,
    start: usize,
    end: usize,
    score: i32,
}

fn task_aliases(task: &TaskId) -> Vec<(&'static str, i32)> {
    match task {
        TaskId::SiteAccess => vec![
            ("site access", 90),
            ("work authorization", 90),
            ("site access authorization", 90),
            ("authorization", 70),
            ("zugang", 70),
            ("freigabe", 70),
            ("acceso", 70),
            ("autorizacion", 70),
        ],
        TaskId::MajorCorrectiveMaintenance => vec![
            ("major corrective", 90),
            ("major maintenance", 90),
            ("instandsetzung", 75),
            ("grosse instandsetzung", 90),
            ("mantenimiento mayor", 90),
        ],
        TaskId::CraneOperation => vec![
            ("crane operation", 90),
            ("crane", 70),
            ("kran", 70),
            ("grua", 70),
        ],
        TaskId::BladeReplacement => vec![
            ("blade replacement", 90),
            ("blattaustausch", 80),
            ("rotorblattaustausch", 80),
            ("sustitucion de pala", 90),
            ("replacement", 75),
            ("burnout", 75),
        ],
        TaskId::BladeDelaminationRepair => vec![
            ("blade repair", 90),
            ("blade delamination repair", 95),
            ("delamination", 80),
            ("blattreparatur", 80),
            ("rotorblattreparatur", 80),
            ("reparacion de pala", 90),
        ],
        TaskId::TowerNacelleInspection => vec![
            ("tower inspection", 90),
            ("tower nacelle inspection", 95),
            ("nacelle inspection", 90),
            ("troubleshooting", 80),
            ("turm gondel inspektion", 90),
            ("turm", 70),
            ("gondel", 70),
            ("inspektion", 75),
            ("inspeccion", 75),
            ("inspection", 75),
            ("torre", 70),
            ("gondola", 70),
        ],
        TaskId::Custom(_) => Vec::new(),
    }
}

fn has_earliest_cue(question: &str) -> bool {
    contains_any(
        question,
        &[
            "earliest",
            "soonest",
            "first window",
            "first safe",
            "next safe window",
            "when can",
            "when is the best",
            "fruhest",
            "erstes zeitfenster",
            "wann kann",
            "mas temprana",
            "primera ventana",
            "cuando puedo",
            "lo antes posible",
        ],
    ) || tokens(question)
        .iter()
        .any(|(_, token)| token.starts_with("fruhest") || token.starts_with("fruehest"))
}

fn has_chain_cue(question: &str) -> bool {
    contains_any(
        question,
        &[
            "two tasks",
            "both tasks",
            "2 tasks",
            "two jobs",
            "back to back",
            "chain",
            "zwei aufgaben",
            "beide aufgaben",
            "2 aufgaben",
            "nacheinander",
            "dos tareas",
            "ambas tareas",
            "2 tareas",
            "seguidas",
            "encadenar",
            "beide arbeiten",
        ],
    )
}

fn has_reschedule_cue(question: &str) -> bool {
    tokens(question).iter().any(|(_, token)| {
        [
            "move",
            "moved",
            "moving",
            "shift",
            "shifted",
            "reschedule",
            "postpone",
            "delay",
            "verschieb",
            "umplan",
            "verleg",
            "mover",
            "reprogram",
            "aplaz",
            "cambiar",
        ]
        .iter()
        .any(|cue| token.starts_with(cue))
    })
}

fn find_iso_date(question: &str) -> Option<NaiveDate> {
    for candidate in question.split_whitespace() {
        let candidate = candidate
            .trim_matches(|character: char| !character.is_ascii_digit() && character != '-');
        if candidate.len() == 10
            && candidate.as_bytes().get(4) == Some(&b'-')
            && candidate.as_bytes().get(7) == Some(&b'-')
            && let Ok(date) = NaiveDate::parse_from_str(candidate, "%Y-%m-%d")
        {
            return Some(date);
        }
    }
    None
}

fn find_short_date(question: &str, today: NaiveDate) -> Option<NaiveDate> {
    for candidate in question.split_whitespace() {
        let candidate = candidate.trim_matches(|character: char| {
            !character.is_ascii_digit() && character != '.' && character != '/'
        });
        let candidate = candidate.trim_end_matches('.');
        let Some((day, month)) = candidate
            .split_once('.')
            .or_else(|| candidate.split_once('/'))
        else {
            continue;
        };
        if day.is_empty() || month.is_empty() || day.len() > 2 || month.len() > 2 {
            continue;
        }
        if let (Ok(day), Ok(month)) = (day.parse::<u32>(), month.parse::<u32>()) {
            let Some(mut date) = NaiveDate::from_ymd_opt(today.year(), month, day) else {
                continue;
            };
            if date < today && (today - date).num_days() > 180 {
                date = NaiveDate::from_ymd_opt(today.year().checked_add(1)?, month, day)?;
            }
            return Some(date);
        }
    }
    None
}

fn find_named_month_date(question: &str, reference_date: NaiveDate) -> Option<NaiveDate> {
    let normalized = normalize(question);
    let words: Vec<&str> = normalized.split_whitespace().collect();
    for (index, month_word) in words.iter().enumerate() {
        let Some(month) = month_number(month_word) else {
            continue;
        };
        let after = words
            .get(index + 1)
            .and_then(|word| word.parse::<u32>().ok());
        let before = index
            .checked_sub(1)
            .and_then(|i| words[i].parse::<u32>().ok());
        let before_de = index
            .checked_sub(2)
            .filter(|i| words[i + 1] == "de")
            .and_then(|i| words[i].parse::<u32>().ok());
        let (day, year_index) = if after.is_some_and(|day| (1..=31).contains(&day)) {
            (after?, index + 2)
        } else if before.is_some_and(|day| (1..=31).contains(&day)) {
            (before?, index + 1)
        } else if before_de.is_some_and(|day| (1..=31).contains(&day)) {
            (before_de?, index + 1)
        } else {
            continue;
        };

        let explicit_year = words
            .get(year_index)
            .and_then(|word| word.parse::<i32>().ok())
            .filter(|year| (1..=9999).contains(year))
            .or_else(|| {
                let year_after_de = (year_index + 1 < words.len() && words[year_index] == "de")
                    .then(|| words.get(year_index + 1))
                    .flatten();
                year_after_de
                    .and_then(|word| word.parse::<i32>().ok())
                    .filter(|year| (1..=9999).contains(year))
            });
        let year = explicit_year.unwrap_or(reference_date.year());
        let mut date = NaiveDate::from_ymd_opt(year, month, day)?;
        if explicit_year.is_none()
            && date < reference_date
            && (reference_date - date).num_days() > 180
        {
            date = NaiveDate::from_ymd_opt(year.checked_add(1)?, month, day)?;
        }
        return Some(date);
    }
    None
}

fn month_number(word: &str) -> Option<u32> {
    Some(match word {
        "january" | "januar" | "enero" | "ene" => 1,
        "february" | "februar" | "febrero" | "feb" => 2,
        "march" | "maerz" | "marz" | "marzo" | "mar" => 3,
        "april" | "abril" | "abr" => 4,
        "may" | "mai" | "mayo" => 5,
        "june" | "juni" | "junio" | "jun" => 6,
        "july" | "juli" | "julio" | "jul" => 7,
        "august" | "agosto" | "ago" => 8,
        "september" | "septiembre" | "sept" | "sep" => 9,
        "october" | "oktober" | "octubre" | "oct" => 10,
        "november" | "noviembre" | "nov" => 11,
        "december" | "dezember" | "diciembre" | "dic" => 12,
        _ => return None,
    })
}

fn clock_tokens(question: &str) -> Vec<(usize, usize, String)> {
    let mut output = Vec::new();
    let mut start = None;
    for (index, character) in question.char_indices() {
        let in_clock = character.is_ascii_alphanumeric()
            || character == ':'
                && start.is_some_and(|start| {
                    question[start..index]
                        .chars()
                        .all(|prefix| prefix.is_ascii_digit())
                });
        if in_clock {
            start.get_or_insert(index);
        } else if let Some(token_start) = start.take() {
            output.push((
                token_start,
                index,
                question[token_start..index].to_ascii_lowercase(),
            ));
        }
    }
    if let Some(token_start) = start {
        output.push((
            token_start,
            question.len(),
            question[token_start..].to_ascii_lowercase(),
        ));
    }
    output
}

fn date_component_tokens(question: &str, tokens: &[(usize, usize, String)]) -> Vec<bool> {
    let mut components = vec![false; tokens.len()];
    for index in 0..tokens.len().saturating_sub(2) {
        let (_, first_end, first) = &tokens[index];
        let (second_start, second_end, second) = &tokens[index + 1];
        let (third_start, _, third) = &tokens[index + 2];
        if ![first, second, third]
            .iter()
            .all(|token| token.bytes().all(|byte| byte.is_ascii_digit()))
        {
            continue;
        }

        let first_separator = &question[*first_end..*second_start];
        let second_separator = &question[*second_end..*third_start];
        let is_iso_date = first.len() == 4
            && second.len() == 2
            && third.len() == 2
            && first_separator == "-"
            && second_separator == "-"
            && valid_date(first, second, third);
        let is_day_first_date = (1..=2).contains(&first.len())
            && (1..=2).contains(&second.len())
            && third.len() == 4
            && matches!(first_separator, "." | "/")
            && first_separator == second_separator
            && valid_date(third, second, first);

        if is_iso_date || is_day_first_date {
            components[index..=index + 2].fill(true);
        }
    }
    components
}

fn valid_date(year: &str, month: &str, day: &str) -> bool {
    let (Ok(year), Ok(month), Ok(day)) = (
        year.parse::<i32>(),
        month.parse::<u32>(),
        day.parse::<u32>(),
    ) else {
        return false;
    };
    NaiveDate::from_ymd_opt(year, month, day).is_some()
}

fn find_weekdays(original: &str, normalized: &str) -> Vec<(usize, Weekday)> {
    let original_tokens = tokens(original);
    let normalized_tokens = tokens(normalized);
    let mut found = Vec::new();
    for (index, (start, token)) in normalized_tokens.iter().enumerate() {
        let previous = index
            .checked_sub(1)
            .and_then(|prev| normalized_tokens.get(prev))
            .map(|(_, word)| *word);
        let german_abbreviation_context = matches!(
            previous,
            Some("am" | "auf" | "bis" | "ab" | "fur" | "fuer" | "zum")
        ) || index >= 2
            && matches!(
                normalized_tokens[index - 2].1,
                "naechsten" | "nachsten" | "kommenden"
            );
        let original_token = original_tokens
            .get(index)
            .map(|(_, word)| *word)
            .unwrap_or(token);
        let capitalized_abbreviation = index > 0
            && original_token.chars().count() == 2
            && original_token.chars().all(char::is_uppercase);
        let day = match *token {
            "monday" | "mon" | "montag" | "lunes" | "lun" => Some(Weekday::Mon),
            "tuesday" | "tue" | "tues" | "dienstag" | "martes" | "mar" => Some(Weekday::Tue),
            "wednesday" | "wed" | "mittwoch" | "miercoles" | "mie" | "mié" => Some(Weekday::Wed),
            "thursday" | "thu" | "thur" | "thurs" | "donnerstag" | "jueves" | "jue" => {
                Some(Weekday::Thu)
            }
            "friday" | "fri" | "freitag" | "viernes" | "vie" => Some(Weekday::Fri),
            "saturday" | "sat" | "samstag" | "sonnabend" | "sabado" | "sab" | "sáb" => {
                Some(Weekday::Sat)
            }
            "sunday" | "sun" | "sonntag" | "domingo" | "dom" => Some(Weekday::Sun),
            "mo" if german_abbreviation_context || capitalized_abbreviation => Some(Weekday::Mon),
            "di" if german_abbreviation_context || capitalized_abbreviation => Some(Weekday::Tue),
            "mi" if german_abbreviation_context || capitalized_abbreviation => Some(Weekday::Wed),
            "do" if german_abbreviation_context || capitalized_abbreviation => Some(Weekday::Thu),
            "fr" if german_abbreviation_context || capitalized_abbreviation => Some(Weekday::Fri),
            "sa" if german_abbreviation_context || capitalized_abbreviation => Some(Weekday::Sat),
            "so" if german_abbreviation_context || capitalized_abbreviation => Some(Weekday::Sun),
            _ => None,
        };
        if let Some(day) = day {
            found.push((*start, day));
        }
    }
    found
}

fn choose_weekday(
    question: &str,
    normalized: &str,
    matches: &[(usize, Weekday)],
) -> Option<(Weekday, bool)> {
    let normalized_tokens = tokens(normalized);
    let weekday_matches: Vec<(usize, usize, Weekday)> = matches
        .iter()
        .filter_map(|(start, day)| {
            normalized_tokens
                .iter()
                .position(|(token_start, _)| token_start == start)
                .map(|index| (index, *start, *day))
        })
        .collect();
    if weekday_matches.is_empty() {
        return None;
    }
    let destination_words = [
        "to", "onto", "for", "into", "auf", "an", "am", "fur", "fuer", "zum", "al", "a", "para",
        "el",
    ];
    if let Some((index, _, day)) = weekday_matches.iter().rev().find(|(index, _, _)| {
        index
            .checked_sub(1)
            .and_then(|previous| normalized_tokens.get(previous))
            .is_some_and(|(_, word)| destination_words.contains(word))
    }) {
        let explicit_next = has_next_modifier(&normalized_tokens, *index);
        return Some((*day, explicit_next));
    }
    let has_source = contains_any(normalized, &["from", "von", "del", "desde"]);
    let (_, _, day) = if has_source && weekday_matches.len() > 1 {
        weekday_matches.last()?
    } else {
        weekday_matches.first()?
    };
    let index = weekday_matches
        .iter()
        .find(|(_, _, candidate)| candidate == day)?
        .0;
    let _ = question;
    Some((*day, has_next_modifier(&normalized_tokens, index)))
}

fn has_next_modifier(tokens: &[(usize, &str)], weekday_index: usize) -> bool {
    let start = weekday_index.saturating_sub(2);
    tokens[start..weekday_index].iter().any(|(_, word)| {
        matches!(
            *word,
            "next" | "nachste" | "nachsten" | "kommenden" | "proximo" | "proxima"
        )
    })
}

fn contains_any(question: &str, phrases: &[&str]) -> bool {
    phrases
        .iter()
        .any(|phrase| contains_phrase(question, phrase))
}

fn contains_phrase(question: &str, phrase: &str) -> bool {
    phrase_occurrences(question, phrase).next().is_some()
}

fn phrase_occurrences<'a>(
    question: &'a str,
    phrase: &str,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut occurrences = Vec::new();
    if phrase.is_empty() {
        return occurrences.into_iter();
    }
    for (start, _) in question.match_indices(phrase) {
        let end = start + phrase.len();
        let before_is_word = question[..start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let after_is_word = question[end..]
            .chars()
            .next()
            .is_some_and(char::is_alphanumeric);
        if !before_is_word && !after_is_word {
            occurrences.push((start, end));
        }
    }
    occurrences.into_iter()
}

fn tokens(text: &str) -> Vec<(usize, &str)> {
    let mut output = Vec::new();
    let mut start = None;
    for (index, character) in text.char_indices() {
        if character.is_alphanumeric() {
            start.get_or_insert(index);
        } else if let Some(token_start) = start.take() {
            output.push((token_start, &text[token_start..index]));
        }
    }
    if let Some(token_start) = start {
        output.push((token_start, &text[token_start..]));
    }
    output
}

fn normalize(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    for character in text.chars() {
        let lower = character.to_lowercase().next().unwrap_or(character);
        let folded = match lower {
            'ä' => {
                normalized.push_str("ae");
                continue;
            }
            'ö' => {
                normalized.push_str("oe");
                continue;
            }
            'ü' => {
                normalized.push_str("ue");
                continue;
            }
            'á' | 'à' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            'ß' => {
                normalized.push_str("ss");
                continue;
            }
            '_' => ' ',
            other => other,
        };
        if folded.is_alphanumeric() {
            normalized.push(folded);
        } else {
            normalized.push(' ');
        }
    }
    normalized.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_generic_site_word(word: &str) -> bool {
    matches!(
        word,
        "wind"
            | "farm"
            | "park"
            | "site"
            | "offshore"
            | "onshore"
            | "windpark"
            | "parque"
            | "eolico"
    )
}

fn is_task_stop_word(word: &str) -> bool {
    matches!(
        word,
        "task" | "work" | "after" | "with" | "from" | "this" | "that" | "operation" | "maintenance"
    )
}
