//! Reports of a limited length. A script can print megabytes, name a thousand
//! parts or give them endless names, and a model has to read the answer.

use mihengir::Report;
use mihengir::script::Severity;
use serde_json::{Map, Value, json};

/// The most characters of what a script prints.
const OUTPUT: usize = 4_000;

/// The most characters of each other section of the text.
const SECTION: usize = 6_000;

/// The most characters of one line or one value.
const LINE: usize = 500;

/// The most characters of the structured content.
const STRUCTURED: usize = 30_000;

/// What stays of the structured content.
#[derive(Clone, Copy)]
struct Limits {
    /// The characters of a value.
    value: usize,
    /// The entries of a list.
    entries: usize,
    /// The characters of what the script prints.
    output: usize,
}

/// If the result is too long with one row, the next one counts.
#[rustfmt::skip]
const STEPS: [Limits; 4] = [
    Limits { value: LINE, entries: 100, output: OUTPUT },
    Limits { value: LINE, entries: 30, output: OUTPUT },
    Limits { value: 200, entries: 10, output: 2_000 },
    Limits { value: 60, entries: 4, output: 500 },
];

/// More fields than any object of a report has. Only the values by the names
/// of parameters can have more entries.
const FIELDS: usize = 20;

/// `text` with at most about `limit` characters and no endless lines. It says
/// how much is left out.
pub(crate) fn shortened(text: &str, limit: usize) -> String {
    let mut short = String::new();
    let mut length = 0;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let line = cut(line, LINE);
        length += line.chars().count() + 1;
        if length > limit {
            let count = lines.count() + 1;
            let plural = if count == 1 { "" } else { "s" };
            return format!("{short}… ({count} more line{plural})");
        }
        short.push_str(&line);
        short.push('\n');
    }
    short.pop();
    short
}

/// The diagnostics in the order in which they matter, for a reader who does
/// not get all of them: what ended the script, the other errors, what it
/// measured wrong, and the warnings.
fn by_weight(report: &Report) -> Vec<usize> {
    let mut places: Vec<_> = (0..report.diagnostics.len()).collect();
    places.sort_by_key(|place| {
        let diagnostic = &report.diagnostics[*place];
        match (diagnostic.severity, diagnostic.code) {
            _ if report.ended_by == Some(*place) => 0,
            (Severity::Error, "E_EXPECTATION_FAILED") => 2,
            (Severity::Error, _) => 1,
            _ => 3,
        }
    });
    places
}

fn cut(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => {
            let left = text[end..].chars().count();
            format!("{}… ({left} more characters)", &text[..end])
        }
        None => text.to_owned(),
    }
}

/// The report as text. It has its usual form as long as it is short.
pub(crate) fn text(report: &Report) -> String {
    let full = report.to_string();
    let brief = report.brief().to_string();
    let (head, output) = full.split_once(&brief).unwrap_or((&full, ""));
    let lines: Vec<_> = report.diagnostics.iter().map(ToString::to_string).collect();
    let all = lines.join("\n");
    let checks = brief.strip_suffix(&all).unwrap_or(&brief);
    let all = if all.chars().count() > SECTION {
        let places = by_weight(report).into_iter();
        places
            .map(|place| lines[place].as_str())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        all
    };
    [
        (head, SECTION),
        (checks, SECTION),
        (&all, SECTION),
        (output, OUTPUT),
    ]
    .iter()
    .map(|(text, limit)| shortened(text.trim_matches('\n'), *limit))
    .filter(|text| !text.is_empty())
    .collect::<Vec<_>>()
    .join("\n")
}

/// The report as JSON. `left_out` counts the entries that are missing from
/// each list.
pub(crate) fn structured(report: &Report) -> Value {
    let mut full = report.to_json();
    let mut short = Value::Null;
    for limits in STEPS {
        if report.diagnostics.len() > limits.entries {
            let places = by_weight(report).into_iter();
            full["diagnostics"] = places
                .map(|place| report.diagnostics[place].to_json())
                .collect();
        }
        let mut left_out = Map::new();
        short = reduced(&full, "", limits, &mut left_out);
        short["output"] = cut(&report.output, limits.output).into();
        short["left_out"] = left_out.into();
        if short.to_string().chars().count() <= STRUCTURED {
            break;
        }
    }
    short
}

fn reduced(value: &Value, path: &str, limits: Limits, left_out: &mut Map<String, Value>) -> Value {
    let mut leave_out = |count: usize| {
        if count > 0 {
            let before = left_out.get(path).and_then(Value::as_u64).unwrap_or(0);
            left_out.insert(path.to_owned(), json!(before + count as u64));
        }
    };
    match value {
        Value::String(text) => cut(text, limits.value).into(),
        Value::Array(list) => {
            leave_out(list.len().saturating_sub(limits.entries));
            list.iter()
                .take(limits.entries)
                .map(|value| reduced(value, path, limits, left_out))
                .collect()
        }
        Value::Object(map) => {
            // The fields of the report itself all stay.
            let entries = if path.is_empty() { map.len() } else { FIELDS };
            leave_out(map.len().saturating_sub(entries));
            let mut short = Map::new();
            for (name, value) in map.iter().take(entries) {
                let name = cut(name, limits.value);
                let below = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}.{name}")
                };
                short.insert(name, reduced(value, &below, limits, left_out));
            }
            short.into()
        }
        other => other.clone(),
    }
}
