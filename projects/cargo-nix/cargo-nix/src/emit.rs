use cargo_platform::{Cfg, CfgExpr, Platform};
use minijinja::value::{Value, ValueKind};

/// Writes any template value as a Nix expression on one line.
pub fn nix(value: &Value) -> String {
    match value.kind() {
        ValueKind::Undefined | ValueKind::None => "null".to_string(),
        ValueKind::Bool => value.is_true().to_string(),
        // Nix has no syntax for every way JSON and TOML write a number, such
        // as an exponent without a decimal point, so only integers stay
        // numbers.
        ValueKind::Number => match i64::try_from(value.clone()) {
            Ok(integer) => integer.to_string(),
            Err(_) => quote(&value.to_string()),
        },
        ValueKind::Seq | ValueKind::Iterable => {
            let items: Vec<String> = value
                .try_iter()
                .into_iter()
                .flatten()
                .map(|item| nix(&item))
                .collect();

            if items.is_empty() {
                return "[ ]".to_string();
            }

            format!("[ {} ]", items.join(" "))
        }
        ValueKind::Map => {
            let entries: Vec<String> = value
                .try_iter()
                .into_iter()
                .flatten()
                .map(|key| {
                    let entry = value.get_item(&key).unwrap_or_default();

                    format!("{} = {};", attr_name(&key.to_string()), nix(&entry))
                })
                .collect();

            if entries.is_empty() {
                return "{ }".to_string();
            }

            format!("{{ {} }}", entries.join(" "))
        }
        _ => value
            .as_str()
            .map_or_else(|| quote(&value.to_string()), quote),
    }
}

pub fn quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);

    quoted.push('"');

    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            // A bare `${` would start an interpolation.
            '$' => quoted.push_str("\\$"),
            other => quoted.push(other),
        }
    }

    quoted.push('"');

    quoted
}

pub fn attr_name(name: &str) -> String {
    const KEYWORDS: [&str; 10] = [
        "if", "then", "else", "assert", "with", "let", "in", "rec", "inherit", "or",
    ];

    let mut characters = name.chars();
    let starts_plain = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    let rest_plain = characters.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');

    if starts_plain && rest_plain && !KEYWORDS.contains(&name) {
        name.to_string()
    } else {
        quote(name)
    }
}

/// Translates a dependency's `[target.<platform>]` key into a Nix predicate
/// over a toolchain's cfg set. The set holds `names` and `values` in the shape
/// of `nix/toolchain/targets.nix`, and the `triple`.
pub fn platform_predicate(platform: &Platform) -> String {
    let body = match platform {
        Platform::Name(triple) => format!("cfg.triple == {}", quote(triple)),
        Platform::Cfg(expression) => cfg_expression(expression),
    };

    format!("cfg: {body}")
}

fn cfg_expression(expression: &CfgExpr) -> String {
    match expression {
        CfgExpr::Not(inner) => format!("!({})", cfg_expression(inner)),
        CfgExpr::All(parts) => join(parts, " && ", "true"),
        CfgExpr::Any(parts) => join(parts, " || ", "false"),
        CfgExpr::Value(Cfg::Name(name)) => {
            format!("builtins.elem {} cfg.names", quote(name.as_str()))
        }
        CfgExpr::Value(Cfg::KeyPair(key, value)) => format!(
            "builtins.elem {} (cfg.values.{} or [ ])",
            quote(value),
            quote(key.as_str())
        ),
        CfgExpr::True => "true".to_string(),
        CfgExpr::False => "false".to_string(),
    }
}

fn join(parts: &[CfgExpr], operator: &str, empty: &str) -> String {
    if parts.is_empty() {
        return empty.to_string();
    }

    let rendered: Vec<String> = parts.iter().map(cfg_expression).collect();

    format!("({})", rendered.join(operator))
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn predicate(platform: &str) -> String {
        platform_predicate(&Platform::from_str(platform).unwrap())
    }

    #[test]
    fn translates_cfg_expressions() {
        assert_eq!(
            predicate("cfg(unix)"),
            r#"cfg: builtins.elem "unix" cfg.names"#
        );
        assert_eq!(
            predicate(r#"cfg(target_os = "linux")"#),
            r#"cfg: builtins.elem "linux" (cfg.values."target_os" or [ ])"#
        );
        assert_eq!(
            predicate(r#"cfg(all(unix, not(target_os = "macos")))"#),
            r#"cfg: (builtins.elem "unix" cfg.names && !(builtins.elem "macos" (cfg.values."target_os" or [ ])))"#
        );
        assert_eq!(
            predicate("cfg(any(windows, unix))"),
            r#"cfg: (builtins.elem "windows" cfg.names || builtins.elem "unix" cfg.names)"#
        );
        assert_eq!(predicate("cfg(all())"), "cfg: true");
        assert_eq!(predicate("cfg(any())"), "cfg: false");
    }

    #[test]
    fn translates_named_triples() {
        assert_eq!(
            predicate("x86_64-pc-windows-gnu"),
            r#"cfg: cfg.triple == "x86_64-pc-windows-gnu""#
        );
    }

    #[test]
    fn escapes_strings_and_attribute_names() {
        assert_eq!(quote("a\"b\\c${d}"), r#""a\"b\\c\${d}""#);
        assert_eq!(attr_name("serde-1.0.210"), r#""serde-1.0.210""#);
        assert_eq!(attr_name("default"), "default");
        assert_eq!(attr_name("or"), r#""or""#);
        assert_eq!(attr_name("2d"), r#""2d""#);
    }

    #[test]
    fn writes_values() {
        let value: serde_json::Value = serde_json::from_str(
            r#"{"docs": {"rs": {"all-features": true, "targets": ["a", "b"]}}, "count": 3, "ratio": 1.5, "none": null, "empty": []}"#,
        )
        .unwrap();

        assert_eq!(
            nix(&Value::from(minijinja::value::Serde(value))),
            r#"{ count = 3; docs = { rs = { all-features = true; targets = [ "a" "b" ]; }; }; empty = [ ]; none = null; ratio = "1.5"; }"#
        );
    }
}
