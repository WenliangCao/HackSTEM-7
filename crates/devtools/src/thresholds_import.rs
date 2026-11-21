use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use hackstem_core::config::{encode_base64_url, parse_tasks_config};

#[derive(Debug, Clone, Serialize)]
struct Bound {
    limit: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    warn: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
struct ExtraBound {
    limit: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    warn: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Hours {
    start_hour: u8,
    end_hour: u8,
}

#[derive(Debug, Clone, Serialize)]
struct OutputTask {
    id: String,
    role: String,
    priority: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_consecutive_hours: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    working_hours: Option<Hours>,
    thresholds: Value,
    rationales: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
struct OutputConfig {
    tasks: Vec<OutputTask>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportResult {
    pub toml: String,
    pub deeplink: String,
    pub task_count: usize,
}

const FIELDS: &[(&str, &str, bool)] = &[
    ("wind_speed_ms", "wind_speed_ms", false),
    ("wind_gust_ms", "wind_gust_ms", false),
    (
        "lightning_probability_pct",
        "lightning_probability_pct",
        false,
    ),
    ("precipitation_mm_h", "precipitation_mm_h", false),
    ("temperature_min_c", "temperature_min_c", true),
    ("temperature_max_c", "temperature_max_c", false),
    ("relative_humidity_pct", "relative_humidity_pct", false),
    ("visibility_min_m", "visibility_min_m", true),
    ("snowfall_cm_h", "snowfall_cm_h", false),
];

pub fn import_file(path: &std::path::Path) -> Result<ImportResult, String> {
    let input = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    import_text(&input, extension.eq_ignore_ascii_case("json"))
}

pub fn import_text(input: &str, json_input: bool) -> Result<ImportResult, String> {
    let tasks = if json_input {
        parse_json_tasks(input)?
    } else {
        parse_csv_tasks(input)?
    };
    if tasks.is_empty() {
        return Err("input has no tasks".into());
    }
    let mut seen_ids = BTreeSet::new();
    for task in &tasks {
        if !seen_ids.insert(task.id.clone()) {
            return Err(format!("duplicate task id {:?}", task.id));
        }
    }
    let config = OutputConfig { tasks };
    let toml = toml::to_string(&config).map_err(|error| error.to_string())?;
    parse_tasks_config(&toml)
        .map_err(|error| format!("generated tasks.toml failed validation: {error}"))?;
    let deeplink = format!(
        "fieldsafety://config?tasks={}",
        encode_base64_url(toml.as_bytes())
    );
    Ok(ImportResult {
        toml,
        deeplink,
        task_count: config.tasks.len(),
    })
}

fn parse_json_tasks(input: &str) -> Result<Vec<OutputTask>, String> {
    let value: Value = serde_json::from_str(input).map_err(|error| error.to_string())?;
    let rows = value
        .as_array()
        .or_else(|| value.get("tasks").and_then(Value::as_array))
        .ok_or("JSON must be a task array or contain a tasks array")?;
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            parse_task(
                row.as_object()
                    .ok_or_else(|| format!("task {} must be an object", index + 1))?,
                index + 1,
            )
        })
        .collect()
}

fn parse_csv_tasks(input: &str) -> Result<Vec<OutputTask>, String> {
    let mut lines = input.lines().filter(|line| !line.trim().is_empty());
    let headers = csv_line(lines.next().ok_or("CSV is empty")?)?;
    let mut tasks = Vec::new();
    for (index, line) in lines.enumerate() {
        let values = csv_line(line)?;
        if values.len() != headers.len() {
            return Err(format!(
                "CSV row {} has {} values; expected {}",
                index + 2,
                values.len(),
                headers.len()
            ));
        }
        let row: serde_json::Map<String, Value> = headers
            .iter()
            .cloned()
            .zip(values.into_iter().map(|value| {
                if value.is_empty() {
                    Value::Null
                } else {
                    Value::String(value)
                }
            }))
            .collect();
        tasks.push(parse_task(&row, index + 2)?);
    }
    Ok(tasks)
}

fn csv_line(line: &str) -> Result<Vec<String>, String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = line.trim_end_matches('\r').chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                cells.push(cell.trim().to_owned());
                cell.clear();
            }
            _ => cell.push(ch),
        }
    }
    if quoted {
        return Err("unterminated CSV quote".into());
    }
    cells.push(cell.trim().to_owned());
    Ok(cells)
}

fn parse_task(row: &serde_json::Map<String, Value>, line: usize) -> Result<OutputTask, String> {
    let field = |key: &str| row.get(key).and_then(nonempty_string);
    let id = field("id").ok_or_else(|| format!("row {line}: missing id"))?;
    if !valid_snake_case(&id) {
        return Err(format!(
            "row {line}: id {id:?} must be non-empty snake_case"
        ));
    }
    let role_raw = field("role")
        .ok_or_else(|| format!("row {line}: missing role"))?
        .to_ascii_lowercase();
    let role = match role_raw.as_str() {
        "site_manager" | "manager" => "site_manager",
        "site_technician" | "technician" => "site_technician",
        _ => return Err(format!("row {line}: invalid role {role_raw:?}")),
    }
    .to_owned();
    let priority = field("priority")
        .ok_or_else(|| format!("row {line}: missing priority"))?
        .to_ascii_lowercase();
    if !matches!(priority.as_str(), "critical" | "high" | "medium") {
        return Err(format!("row {line}: invalid priority {priority:?}"));
    }
    let name = field("name").unwrap_or_else(|| id.replace('_', " "));
    let min_consecutive_hours = row.get("min_consecutive_hours").and_then(parse_usize);
    if row
        .get("min_consecutive_hours")
        .is_some_and(|value| !value.is_null())
    {
        let hours = min_consecutive_hours
            .ok_or_else(|| format!("row {line}: min_consecutive_hours must be an integer"))?;
        if !(1..=24).contains(&hours) {
            return Err(format!("row {line}: min_consecutive_hours must be 1..=24"));
        }
    }
    let start = row.get("working_start_hour").and_then(parse_u8);
    let end = row.get("working_end_hour").and_then(parse_u8);
    if row
        .get("working_start_hour")
        .is_some_and(|value| !value.is_null())
        && start.is_none()
    {
        return Err(format!("row {line}: invalid working_start_hour"));
    }
    if row
        .get("working_end_hour")
        .is_some_and(|value| !value.is_null())
        && end.is_none()
    {
        return Err(format!("row {line}: invalid working_end_hour"));
    }
    if start.is_some() != end.is_some() {
        return Err(format!("row {line}: working hours need both start and end"));
    }
    let working_hours = match (start, end) {
        (Some(start_hour), Some(end_hour)) if start_hour < end_hour && end_hour <= 24 => {
            Some(Hours {
                start_hour,
                end_hour,
            })
        }
        (Some(_), Some(_)) => {
            return Err(format!(
                "row {line}: working hours must satisfy start < end <= 24"
            ));
        }
        _ => None,
    };

    let wind_unit = field("wind_unit").unwrap_or_else(|| "m/s".into());
    let wind_factor = match wind_unit.as_str() {
        "m/s" | "ms" | "" => 1.0,
        "km/h" => 1.0 / 3.6,
        "knots" => 0.514444,
        _ => return Err(format!("row {line}: unsupported wind_unit {wind_unit:?}")),
    };
    let temp_unit = field("temp_unit").unwrap_or_else(|| "C".into());
    if !matches!(temp_unit.as_str(), "C" | "K" | "F" | "") {
        return Err(format!("row {line}: unsupported temp_unit {temp_unit:?}"));
    }
    let mut thresholds = serde_json::Map::new();
    let nested_thresholds = row.get("thresholds").and_then(Value::as_object);
    for (column, metric, is_min) in FIELDS {
        let limit_column = format!("{column}_limit");
        let warn_column = format!("{column}_warn");
        let nested_bound = nested_thresholds
            .and_then(|table| table.get(*metric))
            .and_then(Value::as_object);
        let mut limit = match nested_bound {
            Some(bound) => number(bound.get("limit"), &limit_column, line)?,
            None => number(row.get(&limit_column), &limit_column, line)?,
        };
        let mut warn = match nested_bound {
            Some(bound) => number(bound.get("warn"), &warn_column, line)?,
            None => number(row.get(&warn_column), &warn_column, line)?,
        };
        if limit.is_none() && warn.is_some() {
            return Err(format!(
                "row {line}: {warn_column} provided without {limit_column}"
            ));
        }
        if *column == "wind_speed_ms" || *column == "wind_gust_ms" {
            limit = limit.map(|value| value * wind_factor);
            warn = warn.map(|value| value * wind_factor);
        }
        if column.starts_with("temperature_") && temp_unit == "K" {
            limit = limit.map(|value| value - 273.15);
            warn = warn.map(|value| value - 273.15);
        }
        if column.starts_with("temperature_") && temp_unit == "F" {
            limit = limit.map(|value| (value - 32.0) / 1.8);
            warn = warn.map(|value| (value - 32.0) / 1.8);
        }
        if let Some(limit) = limit {
            if let Some(warn) = warn {
                validate_order(*is_min, limit, warn, &limit_column, line)?;
            }
            thresholds.insert(
                (*metric).to_owned(),
                serde_json::to_value(Bound { limit, warn }).map_err(|error| error.to_string())?,
            );
        }
    }

    let mut extras: BTreeMap<String, ExtraBound> = BTreeMap::new();
    if let Some(extra) = row
        .get("extra")
        .or_else(|| nested_thresholds.and_then(|table| table.get("extra")))
        .and_then(Value::as_object)
    {
        for (var_id, bounds) in extra {
            if let Some(bounds) = bounds.as_object() {
                insert_extra(&mut extras, var_id, bounds, line)?;
            }
        }
    }
    let mut extra_columns: BTreeMap<String, serde_json::Map<String, Value>> = BTreeMap::new();
    for (key, value) in row {
        if let Some(remainder) = key.strip_prefix("extra.")
            && let Some((var_id, property)) = remainder.rsplit_once('.')
        {
            extra_columns
                .entry(var_id.into())
                .or_default()
                .insert(property.into(), value.clone());
        }
    }
    for (var_id, bounds) in extra_columns {
        insert_extra(&mut extras, &var_id, &bounds, line)?;
    }
    if !extras.is_empty() {
        let mut serialized = serde_json::Map::new();
        for (var_id, bound) in extras {
            serialized.insert(
                var_id,
                serde_json::to_value(bound).map_err(|error| error.to_string())?,
            );
        }
        thresholds.insert("extra".into(), Value::Object(serialized));
    }
    let mut rationales = BTreeMap::new();
    for (key, value) in row {
        if let Some(metric) = key.strip_prefix("rationale.")
            && let Some(text) = nonempty_string(value)
        {
            rationales.insert(metric.into(), text);
        }
    }
    if let Some(values) = row.get("rationales").and_then(Value::as_object) {
        for (metric, value) in values {
            if let Some(text) = nonempty_string(value) {
                rationales.insert(metric.clone(), text);
            }
        }
    }
    Ok(OutputTask {
        id,
        role,
        priority,
        name,
        min_consecutive_hours,
        working_hours,
        thresholds: Value::Object(thresholds),
        rationales,
    })
}

fn insert_extra(
    extras: &mut BTreeMap<String, ExtraBound>,
    id: &str,
    row: &serde_json::Map<String, Value>,
    line: usize,
) -> Result<(), String> {
    let limit = number(row.get("limit"), "extra limit", line)?
        .ok_or_else(|| format!("row {line}: extra.{id}.limit is required"))?;
    let warn = number(row.get("warn"), "extra warn", line)?;
    let direction = row
        .get("direction")
        .and_then(nonempty_string)
        .map(|value| value.to_ascii_lowercase());
    let direction = match direction.as_deref() {
        None | Some("max") => Some("max".into()),
        Some("min") => Some("min".into()),
        Some(other) => {
            return Err(format!(
                "row {line}: invalid extra.{id}.direction {other:?}"
            ));
        }
    };
    if let Some(warn) = warn {
        validate_order(
            direction.as_deref() == Some("min"),
            limit,
            warn,
            &format!("extra.{id}"),
            line,
        )?;
    }
    let unit = row.get("unit").and_then(nonempty_string);
    let label = row.get("label").and_then(nonempty_string);
    extras.insert(
        id.into(),
        ExtraBound {
            limit,
            warn,
            direction,
            unit,
            label,
        },
    );
    Ok(())
}

fn nonempty_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().into()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}
fn parse_usize(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
        .or_else(|| value.as_str()?.parse().ok())
}
fn parse_u8(value: &Value) -> Option<u8> {
    value
        .as_u64()
        .and_then(|number| u8::try_from(number).ok())
        .or_else(|| value.as_str()?.parse().ok())
}
fn number(value: Option<&Value>, field: &str, line: usize) -> Result<Option<f64>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(value) => {
            let number = value
                .as_f64()
                .or_else(|| value.as_str()?.trim().parse::<f64>().ok())
                .ok_or_else(|| format!("row {line}: {field} must be numeric"))?;
            if !number.is_finite() {
                return Err(format!("row {line}: {field} must be finite"));
            }
            Ok(Some(number))
        }
    }
}
fn validate_order(
    is_min: bool,
    limit: f64,
    warn: f64,
    field: &str,
    line: usize,
) -> Result<(), String> {
    if (is_min && warn < limit) || (!is_min && warn > limit) {
        Err(format!(
            "row {line}: {field} warn/limit ordering is invalid"
        ))
    } else {
        Ok(())
    }
}
fn valid_snake_case(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('_')
        && !id.ends_with('_')
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        && !id.contains("__")
}
