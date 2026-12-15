//! Checks the rules against the schema of the format, and says what does not fit.
//!
//! Every problem comes from the kind of the failed keyword and the part of the rules it failed
//! on, so no message of a reader or a validator is read back.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use jsonschema::error::{TypeKind, ValidationErrorKind};
use jsonschema::{JsonType, ValidationError, Validator};
use serde::Deserialize;
use serde_json::Value;

use crate::Problem;
use crate::expr::Special;

static SCHEMA: LazyLock<Value> = LazyLock::new(|| crate::schema().to_value());

static VALIDATOR: LazyLock<Validator> = LazyLock::new(|| {
    jsonschema::draft202012::new(&SCHEMA).expect("the schema of the format is a JSON Schema")
});

/// What does not fit the schema in `plan`, one problem for each part.
pub(crate) fn problems(plan: &Value) -> Vec<Problem> {
    let mut seen = BTreeSet::new();

    let mut found: Vec<Found> = VALIDATOR
        .iter_errors(plan)
        .flat_map(|error| best(&error, plan).0)
        .collect();
    // One part can fail several keywords, such as `type` and `enum`. The one that lists the
    // values it takes says the most, so it goes first and is the one kept.
    found.sort_by_key(|found| (found.problem.pointer.clone(), !found.lists));

    found
        .into_iter()
        .map(|found| found.problem)
        .filter(|problem| seen.insert(problem.pointer.clone()))
        .collect()
}

/// A problem, and true if it lists the values its part takes.
struct Found {
    problem: Problem,
    lists: bool,
}

impl Found {
    fn of(error: &ValidationError<'_>, plan: &Value) -> Found {
        Found {
            problem: describe(error, plan),
            lists: matches!(
                error.kind(),
                ValidationErrorKind::Enum { .. } | ValidationErrorKind::Constant { .. }
            ),
        }
    }

    fn plain(problem: Problem) -> Found {
        Found {
            problem,
            lists: false,
        }
    }
}

/// The problems an error is about, and true if they were found in a form whose tag, such as
/// its `kind` or `type`, the value does not have.
///
/// A value that fits none of several forms is judged by the form it was meant as: one whose tag
/// it has, and of those the one whose problem is deepest in it. That is how a step is judged
/// by the kind it says it is.
fn best(error: &ValidationError<'_>, plan: &Value) -> (Vec<Found>, bool) {
    let (ValidationErrorKind::AnyOf { context } | ValidationErrorKind::OneOfNotValid { context }) =
        error.kind()
    else {
        return (vec![Found::of(error, plan)], false);
    };

    let pointer = error.instance_path().to_string();
    if let Some(problem) = unknown_special(&pointer, plan) {
        return (vec![Found::plain(problem)], false);
    }

    let tag = |error: &ValidationError<'_>| {
        matches!(error.kind(), ValidationErrorKind::Constant { .. })
            && depth(&error.instance_path().to_string()) == depth(&pointer) + 1
    };

    // A tag no form has is the problem, whatever else is wrong.
    let tags: Vec<&ValidationError<'_>> = context
        .iter()
        .map(|branch| branch.iter().find(|error| tag(error)))
        .collect::<Option<_>>()
        .unwrap_or_default();
    let field = tags.first().map(|error| error.instance_path().to_string());
    if let Some(field) = field.filter(|field| {
        tags.iter()
            .all(|error| error.instance_path().to_string() == *field)
    }) {
        let options: Vec<String> = tags
            .iter()
            .filter_map(|error| match error.kind() {
                ValidationErrorKind::Constant { expected_value } => Some(shown(expected_value)),
                _ => None,
            })
            .collect();
        let value = plan
            .pointer(&field)
            .map(|value| got(value, &["string"]))
            .unwrap_or_default();
        let given = plan
            .pointer(&field)
            .and_then(Value::as_str)
            .unwrap_or_default();
        let help = closest(&options, given);
        let problem = Problem {
            pointer: field,
            message: format!("expected {}, got {value}", one_of(&options, given)),
            help,
            value: true,
        };

        return (
            vec![Found {
                problem,
                lists: true,
            }],
            true,
        );
    }

    // Every problem of the form a value was meant as is reported, not only the deepest.
    context
        .iter()
        .map(|branch| {
            let mut untagged = branch.iter().any(tag);
            let mut problems = Vec::new();
            for error in branch {
                let (found, deeper) = best(error, plan);
                untagged |= deeper;
                problems.extend(found);
            }

            let deepest = problems
                .iter()
                .map(|found| depth(&found.problem.pointer))
                .max()
                .unwrap_or_default();

            ((!untagged, deepest), (problems, untagged))
        })
        // The first of the forms that rank the same is the one kept.
        .rev()
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, found)| found)
        .filter(|(problems, _)| !problems.is_empty())
        .unwrap_or_else(|| (vec![Found::of(error, plan)], false))
}

fn depth(pointer: &str) -> usize {
    pointer.matches('/').count()
}

/// The problem one failed keyword says.
fn describe(error: &ValidationError<'_>, plan: &Value) -> Problem {
    let pointer = error.instance_path().to_string();
    let value = error.instance();
    let at = |pointer: String, message: String| Problem {
        pointer,
        message,
        help: None,
        value: true,
    };

    if let Some(problem) = unknown_special(&pointer, plan) {
        return problem;
    }

    // A value only known once a job runs, where the plan needs one written out.
    let dynamic = value
        .as_object()
        .is_some_and(|fields| fields.keys().any(|name| name.starts_with('$')))
        && Special::deserialize(value.as_ref()).is_ok();
    let wanted = expected(error.kind());
    if dynamic {
        let expected = wanted.as_ref().map_or_else(
            || "a static value".to_owned(),
            |wanted| format!("static {}", wanted.bare()),
        );

        let accepted = wanted.as_ref().map(Wanted::types).unwrap_or_default();

        return at(
            pointer,
            format!("expected {expected}, got {}", got(value, &accepted)),
        );
    }

    match error.kind() {
        ValidationErrorKind::AdditionalProperties { unexpected } => {
            let field = unexpected.first().cloned().unwrap_or_default();
            let fields = fields_in(error.schema_path().to_string());
            let expected = if fields.is_empty() {
                "another field".to_owned()
            } else {
                one_of(&fields, &field)
            };

            Problem {
                pointer: format!("{pointer}/{}", escape(&field)),
                message: format!("expected {expected}, got `{field}`"),
                help: closest(&fields, &field),
                value: false,
            }
        }
        ValidationErrorKind::PropertyNames { error: name } => {
            let key = name.instance().as_str().unwrap_or_default().to_owned();
            let wanted = expected(name.kind());
            let expected = wanted.as_ref().map_or_else(
                || "another name".to_owned(),
                |wanted| wanted.with_article(&key),
            );

            Problem {
                pointer: format!("{pointer}/{}", escape(&key)),
                message: format!("expected {expected}, got `{key}`"),
                help: wanted.as_ref().and_then(|wanted| wanted.closest(&key)),
                value: false,
            }
        }
        ValidationErrorKind::Required { property } => Problem {
            pointer,
            message: format!("expected a field {}, got none", shown(property)),
            help: None,
            value: false,
        },
        ValidationErrorKind::Enum { .. }
        | ValidationErrorKind::Constant { .. }
        | ValidationErrorKind::Type { .. } => Problem {
            pointer,
            message: format!(
                "expected {}, got {}",
                wanted
                    .as_ref()
                    .map(|wanted| wanted.with_article(value.as_str().unwrap_or_default()))
                    .unwrap_or_default(),
                got(
                    value,
                    &wanted.as_ref().map(Wanted::types).unwrap_or_default()
                )
            ),
            help: wanted
                .as_ref()
                .zip(value.as_str())
                .and_then(|(wanted, given)| wanted.closest(given)),
            value: true,
        },
        // The other keywords are rare in the format, and the validator words them well.
        _ => at(pointer, error.to_string()),
    }
}

/// A `$` name no value of brawl has, which would otherwise read as fitting none of the forms of
/// a value.
fn unknown_special(pointer: &str, plan: &Value) -> Option<Problem> {
    static KNOWN: LazyLock<BTreeSet<String>> = LazyLock::new(|| {
        SCHEMA["$defs"]["Special"]["oneOf"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|form| form["properties"].as_object())
            .flat_map(|properties| properties.keys().cloned())
            .collect()
    });

    let name = plan
        .pointer(pointer)?
        .as_object()?
        .keys()
        .find(|name| name.starts_with('$') && !KNOWN.contains(*name))?;

    let known: Vec<String> = KNOWN.iter().map(|name| format!("`{name}`")).collect();

    Some(Problem {
        pointer: format!("{pointer}/{}", escape(name)),
        message: format!("expected one of brawl's values, got `{name}`"),
        help: closest(&known, name),
        value: false,
    })
}

/// What a keyword wants: some types, or some values.
enum Wanted {
    Types(Vec<&'static str>),
    /// The values as an author reads them, and their types.
    Values(Vec<String>, Vec<&'static str>),
}

impl Wanted {
    /// As in "expected a boolean or a string".
    fn with_article(&self, given: &str) -> String {
        match self {
            Wanted::Types(types) => types
                .iter()
                .map(|name| format!("{} {name}", article(name)))
                .collect::<Vec<_>>()
                .join(" or "),
            Wanted::Values(values, _) => one_of(values, given),
        }
    }

    /// The wanted value closest to a misspelt one.
    fn closest(&self, given: &str) -> Option<String> {
        match self {
            Wanted::Types(_) => None,
            Wanted::Values(values, _) => closest(values, given),
        }
    }

    /// The types of what is wanted, which a given value is told apart from.
    fn types(&self) -> Vec<&'static str> {
        match self {
            Wanted::Types(types) | Wanted::Values(_, types) => types.clone(),
        }
    }

    /// As in "expected static boolean or string".
    fn bare(&self) -> String {
        match self {
            Wanted::Types(types) => types.join(" or "),
            Wanted::Values(values, _) => one_of(values, ""),
        }
    }
}

fn article(name: &str) -> &'static str {
    if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// What a keyword wants, as an author reads it.
fn expected(kind: &ValidationErrorKind) -> Option<Wanted> {
    match kind {
        ValidationErrorKind::Enum { options } => {
            let options = options.as_array()?;

            Some(Wanted::Values(
                options.iter().map(shown).collect(),
                options.iter().filter_map(type_of).collect(),
            ))
        }
        ValidationErrorKind::Constant { expected_value } => Some(Wanted::Values(
            vec![shown(expected_value)],
            type_of(expected_value).into_iter().collect(),
        )),
        // An optional field is left out, so its schema also taking null says nothing.
        ValidationErrorKind::Type { kind } => {
            let types: Vec<&'static str> = match kind {
                TypeKind::Single(single) => vec![type_name(*single)],
                TypeKind::Multiple(several) => several
                    .iter()
                    .filter(|ty| *ty != JsonType::Null)
                    .map(type_name)
                    .collect(),
            };

            Some(Wanted::Types(types))
        }
        _ => None,
    }
}

/// A JSON type as nix names its values.
fn type_name(ty: JsonType) -> &'static str {
    match ty {
        JsonType::Array => "list",
        JsonType::Boolean => "boolean",
        JsonType::Integer => "integer",
        JsonType::Null => "null",
        JsonType::Number => "number",
        JsonType::Object => "set",
        JsonType::String => "string",
    }
}

/// A value an author gave, as in "got `write2`". Its type is only named when it is not one of
/// the `accepted` types, as in "got `1` (integer)", and so is whether it is dynamic.
fn got(value: &Value, accepted: &[&str]) -> String {
    let ty = type_of(value);
    let named = ty.filter(|ty| !accepted.contains(ty));
    if Special::deserialize(value).is_ok() {
        return match named {
            Some(ty) => format!("dynamic {ty}"),
            None => "a dynamic value".to_owned(),
        };
    }

    let written = match value {
        Value::Array(_) => return "a list".to_owned(),
        Value::Object(_) => return "a set".to_owned(),
        Value::String(text) => format!("`{text}`"),
        other => format!("`{other}`"),
    };

    match named {
        Some(ty) => format!("{written} ({ty})"),
        None => written,
    }
}

/// The type of a value, or the one a dynamic value always has.
fn type_of(value: &Value) -> Option<&'static str> {
    if let Ok(special) = Special::deserialize(value) {
        return produces(&special);
    }

    Some(match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "list",
        Value::Object(_) => "set",
    })
}

/// The type a value only known once a job runs always has, where that does not depend on what
/// it reads.
fn produces(special: &Special) -> Option<&'static str> {
    Some(match special {
        Special::Concat(_) | Special::Text { .. } | Special::ToJson(_) => "string",
        Special::Build { .. } | Special::Data(_) => "path",
        Special::Secret { .. } => "secret",
        Special::Eq(..)
        | Special::Gt(..)
        | Special::Gte(..)
        | Special::Lt(..)
        | Special::Lte(..)
        | Special::Matches(..)
        | Special::Is(..)
        | Special::Not(_)
        | Special::Any(_)
        | Special::All(_)
        | Special::Contains(..)
        | Special::ParseBool(_) => "boolean",
        Special::Length(_) => "integer",
        Special::ParseNumber(_) => "number",
        Special::Map { .. } | Special::Filter { .. } => "list",
        _ => return None,
    })
}

/// The fields the schema at the place of an `additionalProperties` keyword has, as an author
/// reads them.
fn fields_in(keyword: String) -> Vec<String> {
    keyword
        .strip_suffix("/additionalProperties")
        .and_then(|object| SCHEMA.pointer(object))
        .and_then(|schema| schema["properties"].as_object())
        .map(|properties| properties.keys().map(|name| format!("`{name}`")).collect())
        .unwrap_or_default()
}

/// A long list of options is cut to the ones closest to the name given.
const LISTED: usize = 5;

fn one_of(options: &[String], given: &str) -> String {
    if options.len() > LISTED {
        let mut near: Vec<&String> = options.iter().collect();
        near.sort_by_key(|option| strsim::damerau_levenshtein(option.trim_matches('`'), given));
        let near: Vec<&str> = near[..LISTED]
            .iter()
            .map(|option| option.as_str())
            .collect();

        return format!(
            "one of {}, or {} more",
            near.join(", "),
            options.len() - LISTED
        );
    }

    match options {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => format!("one of {}, or {last}", rest.join(", ")),
    }
}

/// The option closest to a misspelt name. As in rustc, a name is close when at most a third
/// of its characters differ.
fn closest(options: &[String], given: &str) -> Option<String> {
    options
        .iter()
        .map(|option| {
            let name = option.trim_matches('`');
            (strsim::damerau_levenshtein(name, given), option)
        })
        .filter(|(distance, _)| *distance <= given.chars().count().max(3) / 3)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, option)| format!("did you mean {option}?"))
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => format!("`{text}`"),
        Value::Object(_) => "a set".to_owned(),
        Value::Array(_) => "a list".to_owned(),
        other => format!("`{other}`"),
    }
}

fn escape(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}
