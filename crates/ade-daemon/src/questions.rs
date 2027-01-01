//! Questions from an agent: reads the form of ACP, which is a small part of JSON Schema, and
//! checks what the user answers. Everything in a form comes from the agent.

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use serde_json::{Number, json};

use crate::acp::Elicitation;
use crate::describe::{visible_line, visible_text};
use crate::model::{Content, Field, FieldKind, Pick, Value};

const MAX_FIELDS: usize = 20;
const MAX_OPTIONS: usize = 50;
/// Everything in a question, and everything in an answer.
const MAX_BYTES: usize = 256 * 1024;
/// What agents add to the key of a field, for the key of the text field that goes with it.
const OWN_ANSWER: [&str; 2] = ["_custom", "_note"];

pub struct Question {
    pub message: String,
    pub fields: Vec<Field>,
}

/// A JSON object that keeps its order.
struct Ordered(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> Visitor<'de> for Entries {
            type Value = Ordered;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }
        deserializer.deserialize_map(Entries)
    }
}

#[derive(Deserialize)]
struct Form {
    properties: Option<Ordered>,
    required: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Property {
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    description: Option<String>,
    default: Option<serde_json::Value>,
    max_length: Option<u64>,
    #[serde(rename = "enum")]
    values: Option<Vec<String>>,
    one_of: Option<Vec<Titled>>,
    items: Option<Items>,
    min_items: Option<u64>,
    max_items: Option<u64>,
    minimum: Option<Number>,
    maximum: Option<Number>,
}

#[derive(Deserialize)]
struct Titled {
    #[serde(rename = "const")]
    value: String,
    title: Option<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Items {
    #[serde(rename = "enum")]
    values: Option<Vec<String>>,
    any_of: Option<Vec<Titled>>,
}

/// Reads a question. Nothing if ADE cannot show all of it.
pub fn read(ask: &Elicitation) -> Option<Question> {
    if ask.mode != "form" {
        return None;
    }
    let form: Form = serde_json::from_str(ask.requested_schema.as_ref()?.get()).ok()?;
    let required = form.required.unwrap_or_default();
    let mut fields: Vec<Field> = Vec::new();
    let mut keys = HashSet::new();
    for (key, property) in form.properties.map(|entries| entries.0).unwrap_or_default() {
        if !keys.insert(key.clone()) {
            return None;
        }
        let property: Property = serde_json::from_str(property.get()).ok()?;
        let field = Field {
            required: required.contains(&key),
            title: visible_line(property.title.as_deref().unwrap_or(&key)).into_owned(),
            description: visible_text(property.description.as_deref().unwrap_or_default())
                .into_owned(),
            kind: kind(property)?,
            key,
        };
        if let Some(custom) = fields.last_mut().and_then(|last| own_answer(last, &field)) {
            *custom = Some(field.key);
        } else {
            fields.push(field);
        }
    }
    let question = Question {
        message: visible_text(&ask.message).into_owned(),
        fields,
    };
    let bytes = serde_json::to_string(&question.fields).ok()?.len() + question.message.len();
    let fits = (1..=MAX_FIELDS).contains(&question.fields.len()) && bytes <= MAX_BYTES;
    fits.then_some(question)
}

fn kind(property: Property) -> Option<FieldKind> {
    let default = property.default;
    let text = |default: Option<serde_json::Value>| Some(default?.as_str()?.to_owned());
    Some(match property.kind.as_str() {
        "string" => match picks(property.one_of, property.values) {
            Some(options) => FieldKind::Choice {
                default: text(default).filter(|value| has(&options, value)),
                options: checked(options)?,
                custom: None,
            },
            None => FieldKind::Text {
                default: text(default),
                max_length: property.max_length,
            },
        },
        "array" => {
            let items = property.items?;
            let options = checked(picks(items.any_of, items.values)?)?;
            let mut default: Vec<String> = default
                .and_then(|default| serde_json::from_value(default).ok())
                .unwrap_or_default();
            default.retain(|value| has(&options, value));
            FieldKind::Choices {
                options,
                default,
                min: property.min_items,
                max: property.max_items,
                custom: None,
            }
        }
        "number" | "integer" => FieldKind::Number {
            integer: property.kind == "integer",
            default: match default {
                Some(serde_json::Value::Number(number)) => Some(number),
                _ => None,
            },
            min: property.minimum,
            max: property.maximum,
        },
        "boolean" => FieldKind::YesNo {
            default: default.and_then(|default| default.as_bool()),
        },
        _ => return None,
    })
}

fn picks(titled: Option<Vec<Titled>>, values: Option<Vec<String>>) -> Option<Vec<Pick>> {
    let pick = |value: String, title: Option<String>, description: Option<String>| Pick {
        title: visible_line(title.as_ref().unwrap_or(&value)).into_owned(),
        description: visible_text(&description.unwrap_or_default()).into_owned(),
        value,
    };
    match (titled, values) {
        (Some(titled), _) => Some(
            titled
                .into_iter()
                .map(|option| pick(option.value, option.title, option.description))
                .collect(),
        ),
        (None, Some(values)) => Some(values.into_iter().map(|v| pick(v, None, None)).collect()),
        (None, None) => None,
    }
}

/// Nothing if there are no options, too many, or two with the same value.
fn checked(options: Vec<Pick>) -> Option<Vec<Pick>> {
    let mut values = HashSet::new();
    let unique = options.iter().all(|option| values.insert(&option.value));
    (unique && (1..=MAX_OPTIONS).contains(&options.len())).then_some(options)
}

fn has(options: &[Pick], value: &str) -> bool {
    options.iter().any(|option| option.value == value)
}

/// The place for the key of `field`, if it is where the user can write an own answer to the
/// choice before it.
fn own_answer<'a>(choice: &'a mut Field, field: &Field) -> Option<&'a mut Option<String>> {
    let suffix = field.key.strip_prefix(choice.key.as_str())?;
    if field.required
        || !matches!(field.kind, FieldKind::Text { .. })
        || !OWN_ANSWER.contains(&suffix)
    {
        return None;
    }
    match &mut choice.kind {
        FieldKind::Choice { custom, .. } | FieldKind::Choices { custom, .. } => {
            custom.is_none().then_some(custom)
        }
        _ => None,
    }
}

/// A good answer.
#[derive(Debug, PartialEq)]
pub struct Answer {
    /// As the app knows it: an own answer is among the picked values.
    pub content: Content,
    /// As the agent knows it: an own answer is in its own field.
    pub for_agent: serde_json::Value,
}

/// Checks an answer against the fields. An error is for the user to read.
pub fn check(fields: &[Field], mut given: Content) -> Result<Answer, String> {
    let mut content = Content::new();
    let mut for_agent = BTreeMap::new();
    for field in fields {
        let value = given.remove(&field.key).filter(|value| !is_empty(value));
        let Some(value) = value else {
            if field.required {
                return Err(format!("\"{}\" needs an answer", field.title));
            }
            continue;
        };
        let wrong = || format!("the answer to \"{}\" does not fit", field.title);
        let value = match (&field.kind, value) {
            (FieldKind::Text { max_length, .. }, Value::Text(text)) => {
                let length = text.chars().count() as u64;
                if let Some(max) = max_length
                    && length > *max
                {
                    let title = &field.title;
                    return Err(format!("\"{title}\" can have at most {max} characters"));
                }
                Value::Text(text)
            }
            (
                FieldKind::Choice {
                    options, custom, ..
                },
                Value::Text(text),
            ) => {
                let key = if has(options, &text) {
                    &field.key
                } else {
                    custom.as_ref().ok_or_else(wrong)?
                };
                for_agent.insert(key.clone(), json!(text));
                content.insert(field.key.clone(), Value::Text(text));
                continue;
            }
            (
                FieldKind::Choices {
                    options,
                    min,
                    max,
                    custom,
                    ..
                },
                Value::Texts(texts),
            ) => {
                let unique: HashSet<_> = texts.iter().collect();
                let count = texts.len() as u64;
                if unique.len() != texts.len() {
                    return Err(wrong());
                }
                if min.is_some_and(|min| count < min) || max.is_some_and(|max| count > max) {
                    return Err(format!("choose another number of \"{}\"", field.title));
                }
                let (picked, own): (Vec<_>, Vec<_>) =
                    texts.iter().partition(|text| has(options, text));
                match (own.as_slice(), custom) {
                    ([], _) => {}
                    ([own], Some(key)) if !own.trim().is_empty() => {
                        for_agent.insert(key.clone(), json!(own));
                    }
                    _ => return Err(wrong()),
                }
                if !picked.is_empty() {
                    for_agent.insert(field.key.clone(), json!(picked));
                }
                content.insert(field.key.clone(), Value::Texts(texts));
                continue;
            }
            (
                FieldKind::Number {
                    integer, min, max, ..
                },
                Value::Number(number),
            ) => {
                let value = number.as_f64().ok_or_else(wrong)?;
                let limit = |limit: &Option<Number>| limit.as_ref().and_then(Number::as_f64);
                if *integer && !(number.is_i64() || number.is_u64())
                    || limit(min).is_some_and(|min| value < min)
                    || limit(max).is_some_and(|max| value > max)
                {
                    return Err(wrong());
                }
                Value::Number(number)
            }
            (FieldKind::YesNo { .. }, Value::YesNo(yes)) => Value::YesNo(yes),
            _ => return Err(wrong()),
        };
        for_agent.insert(field.key.clone(), json!(value));
        content.insert(field.key.clone(), value);
    }
    if !given.is_empty() {
        return Err("this answers something that was not asked".to_owned());
    }
    let for_agent = json!(for_agent);
    if for_agent.to_string().len() > MAX_BYTES {
        return Err("this answer is too long".to_owned());
    }
    Ok(Answer { content, for_agent })
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Text(text) => text.trim().is_empty(),
        Value::Texts(texts) => texts.is_empty(),
        Value::YesNo(_) | Value::Number(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(schema: serde_json::Value) -> Option<Question> {
        let ask = json!({ "mode": "form", "message": "Well?", "requestedSchema": schema });
        read(&serde_json::from_value(ask).unwrap())
    }

    fn fields(properties: &str, required: &[&str]) -> Vec<Field> {
        let schema = format!(
            r#"{{"mode":"form","message":"Well?","requestedSchema":{{"type":"object","properties":{properties},"required":{}}}}}"#,
            json!(required)
        );
        read(&serde_json::from_str(&schema).unwrap())
            .unwrap()
            .fields
    }

    fn content(value: serde_json::Value) -> Content {
        serde_json::from_value(value).unwrap()
    }

    const CHOICES: &str = r#"{
        "z": { "type": "string", "title": "Colour", "oneOf": [{ "const": "r", "title": "Red" }] },
        "z_custom": { "type": "string", "title": "Other" },
        "a": { "type": "array", "items": { "enum": ["x", "y"] }, "maxItems": 2 },
        "a_note": { "type": "string" }
    }"#;

    #[test]
    fn an_own_answer_should_be_joined_and_split_again() {
        let fields = fields(CHOICES, &["z"]);
        // In the agent's order.
        let keys: Vec<_> = fields.iter().map(|field| field.key.as_str()).collect();
        assert_eq!(keys, ["z", "a"]);
        assert_eq!(
            serde_json::to_value(&fields[0]).unwrap(),
            json!({
                "key": "z", "title": "Colour", "description": "", "required": true,
                "type": "choice", "default": null, "custom": "z_custom",
                "options": [{ "value": "r", "title": "Red", "description": "" }],
            })
        );

        let given = content(json!({ "z": "Green", "a": ["y", "Mine"] }));
        let answer = check(&fields, given.clone()).unwrap();
        assert_eq!(answer.content, given);
        let expected = json!({ "z_custom": "Green", "a": ["y"], "a_note": "Mine" });
        assert_eq!(answer.for_agent, expected);

        let answer = check(&fields, content(json!({ "z": "r", "a": [] }))).unwrap();
        assert_eq!(answer.for_agent, json!({ "z": "r" }));
    }

    #[test]
    fn answers_that_do_not_fit_should_be_refused() {
        let choices = fields(CHOICES, &["z"]);
        let others = fields(
            r#"{
                "t": { "type": "string", "maxLength": 3 },
                "c": { "type": "string", "enum": ["r"] },
                "n": { "type": "integer", "minimum": 1, "maximum": 5 },
                "y": { "type": "boolean" }
            }"#,
            &[],
        );
        for (fields, bad) in [
            (&choices, json!({})),
            (&choices, json!({ "z": "  " })),
            (&choices, json!({ "z": 1 })),
            (&choices, json!({ "z": "r", "z_custom": "x" })),
            (&choices, json!({ "z": "r", "a": ["x", "x"] })),
            (&choices, json!({ "z": "r", "a": ["one", "two"] })),
            (&choices, json!({ "z": "r", "a": ["x", "y", "mine"] })),
            (&others, json!({ "t": "long" })),
            (&others, json!({ "c": "g" })),
            (&others, json!({ "n": 1.5 })),
            (&others, json!({ "n": 6 })),
            (&others, json!({ "y": "yes" })),
            (&others, json!({ "other": true })),
        ] {
            assert!(check(fields, content(bad.clone())).is_err(), "{bad}");
        }
        let good = json!({ "t": "日本語", "c": "r", "n": 5, "y": false });
        let answer = check(&others, content(good.clone())).unwrap();
        assert_eq!(answer.for_agent, good);
    }

    #[test]
    fn a_question_that_cannot_be_shown_should_be_refused() {
        let text = json!({ "type": "string" });
        let many = |count: usize| {
            let properties: serde_json::Map<_, _> = (0..count)
                .map(|n| (format!("k{n}"), text.clone()))
                .collect();
            json!({ "properties": properties })
        };
        assert_eq!(ask(many(20)).unwrap().fields.len(), 20);
        let one = |property: serde_json::Value| json!({ "properties": { "a": property } });
        let values: Vec<_> = (0..51).map(|n| n.to_string()).collect();
        for bad in [
            many(0),
            many(21),
            one(json!({ "type": "object" })),
            one(json!({ "type": "array", "items": { "type": "number" } })),
            one(json!({ "type": "string", "enum": values })),
            one(json!({ "type": "string", "enum": ["a", "a"] })),
            one(json!({ "type": "string", "title": "x".repeat(MAX_BYTES) })),
        ] {
            assert!(ask(bad).is_none());
        }
    }
}
