//! The types the checker gives values, and what each one can be read as.

use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ty {
    String,
    Int,
    Number,
    Bool,
    Path,
    Enum(Vec<String>),
    List(Box<Ty>),
    Attrs(Box<Ty>),
    /// The union of `none` and `some`.
    Optional(Box<Ty>),
    Record(BTreeMap<String, Field>),
    Union(BTreeMap<String, Ty>),
    Secret(Box<Ty>),
    /// A step, as another step mentions it whole.
    Node(Kind),
    /// A value that text can be made of, as an argument of a program is.
    Plain,
    /// A type that is not known. It fits everywhere, so that one mistake
    /// is reported once.
    Any,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Field {
    pub(super) ty: Ty,
    pub(super) required: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Step,
    Resource,
    Together,
    Changed,
    Coverage,
    Approval,
    Each,
    Follow,
    /// A command of a `together`, which only the commands after it read.
    Command,
}

impl Kind {
    pub(super) fn of(node: &Node) -> Kind {
        match node {
            Node::Step(_) => Kind::Step,
            Node::Resource(_) => Kind::Resource,
            Node::Together(_) => Kind::Together,
            Node::Changed(_) => Kind::Changed,
            Node::Coverage(_) => Kind::Coverage,
            Node::Approval(_) => Kind::Approval,
            Node::Each(_) => Kind::Each,
            Node::Follow(_) => Kind::Follow,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Kind::Step => "a `step`",
            Kind::Resource => "a `resource`",
            Kind::Together => "a `together`",
            Kind::Command => "a command",
            Kind::Changed => "a `changed`",
            Kind::Coverage => "a `coverage`",
            Kind::Approval => "an `approval`",
            Kind::Each => "an `each`",
            Kind::Follow => "a `follow`",
        }
    }
}

impl Ty {
    pub(super) fn list(of: Ty) -> Ty {
        Ty::List(Box::new(of))
    }

    pub(super) fn attrs(of: Ty) -> Ty {
        Ty::Attrs(Box::new(of))
    }

    pub(super) fn secret(of: Ty) -> Ty {
        Ty::Secret(Box::new(of))
    }

    pub(super) fn optional(of: Ty) -> Ty {
        match of {
            Ty::Optional(_) | Ty::Any => of,
            of => Ty::Optional(Box::new(of)),
        }
    }

    pub(super) fn record(fields: impl IntoIterator<Item = (String, Ty)>) -> Ty {
        Ty::Record(
            fields
                .into_iter()
                .map(|(name, ty)| (name, Field { ty, required: true }))
                .collect(),
        )
    }

    pub(super) fn holds_secret(&self) -> bool {
        match self {
            Ty::Secret(_) => true,
            Ty::List(of) | Ty::Attrs(of) | Ty::Optional(of) => of.holds_secret(),
            Ty::Record(fields) => fields.values().any(|field| field.ty.holds_secret()),
            Ty::Union(arms) => arms.values().any(Ty::holds_secret),
            _ => false,
        }
    }

    /// The type without `optional` around it.
    pub(super) fn inner(&self) -> &Ty {
        match self {
            Ty::Optional(of) => of,
            other => other,
        }
    }

    /// Read from the JSON Schema of a Rust type, so that the types in
    /// `builtin.rs` are the ones a plan is checked against.
    pub(super) fn of<T: JsonSchema>() -> Ty {
        let schema = SchemaSettings::draft2020_12()
            .into_generator()
            .into_root_schema_for::<T>()
            .to_value();

        Ty::from_schema(&schema, &schema["$defs"])
    }

    pub(super) fn from_schema(schema: &Value, defs: &Value) -> Ty {
        let read = |schema: &Value| Ty::from_schema(schema, defs);
        if let Some(name) = schema["$ref"]
            .as_str()
            .and_then(|name| name.strip_prefix("#/$defs/"))
        {
            return read(&defs[name]);
        }

        // schemars writes `Option<T>` as `T` or null.
        if let Some([of, null]) = schema["anyOf"].as_array().map(Vec::as_slice)
            && null["type"] == "null"
        {
            return Ty::optional(read(of));
        }

        // schemars lists the values of an enum under `enum`. A variant
        // with a doc comment is a kind of its own, with its value as `const`.
        let values = |schema: &Value| match (&schema["enum"], &schema["const"]) {
            (Value::Array(values), _) => Some(values.clone()),
            (_, value @ Value::String(_)) => Some(vec![value.clone()]),
            _ => None,
        };
        let kinds = schema["oneOf"].as_array().and_then(|kinds| {
            let all: Option<Vec<_>> = kinds.iter().map(values).collect();

            Some(all?.concat())
        });
        if let Some(values) = values(schema).or(kinds) {
            return Ty::Enum(
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            );
        }

        match schema["type"].as_str() {
            Some("integer") => Ty::Int,
            Some("number") => Ty::Number,
            Some("boolean") => Ty::Bool,
            Some("string") => Ty::String,
            Some("array") => Ty::list(read(&schema["items"])),
            Some("object") => {
                let required = schema["required"].as_array();

                Ty::Record(
                    schema["properties"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(name, field)| {
                            let field = Field {
                                ty: read(field),
                                required: required.is_some_and(|required| {
                                    required.contains(&Value::from(name.as_str()))
                                }),
                            };

                            (name.clone(), field)
                        })
                        .collect(),
                )
            }
            _ => Ty::Any,
        }
    }

    pub(super) fn declared(ty: &Type) -> Ty {
        match ty {
            Type::String => Ty::String,
            Type::Int => Ty::Int,
            Type::Number => Ty::Number,
            Type::Bool => Ty::Bool,
            Type::Path => Ty::Path,
            Type::Enum { values } => Ty::Enum(values.clone()),
            Type::List { of } => Ty::list(Ty::declared(of)),
            Type::Attrs { of } => Ty::attrs(Ty::declared(of)),
            Type::Optional { of } => Ty::optional(Ty::declared(of)),
            Type::Record { fields } => Ty::Record(
                fields
                    .iter()
                    .map(|(name, ty)| {
                        let field = Field {
                            ty: Ty::declared(ty),
                            required: !matches!(ty, Type::Optional { .. }),
                        };

                        (name.clone(), field)
                    })
                    .collect(),
            ),
            Type::Union { arms } => Ty::Union(
                arms.iter()
                    .map(|(name, ty)| (name.clone(), Ty::declared(ty)))
                    .collect(),
            ),
        }
    }

    /// The arms a `match` on a value of this type can have.
    pub(super) fn arms(&self) -> Option<BTreeMap<String, Ty>> {
        let nothing = || Ty::Record(BTreeMap::new());

        match self {
            Ty::Union(arms) => Some(arms.clone()),
            Ty::Optional(of) => Some(
                [
                    ("none".to_owned(), nothing()),
                    ("some".to_owned(), of.as_ref().clone()),
                ]
                .into(),
            ),
            Ty::Enum(values) => Some(
                values
                    .iter()
                    .map(|value| (value.clone(), nothing()))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// `secrets` is true where a secret can stand in for a value, which is
    /// in the `args` and `env` of a step.
    pub(super) fn takes(&self, have: &Ty, secrets: bool) -> bool {
        match (self, have) {
            (Ty::Any, _) | (_, Ty::Any) => true,
            (Ty::Secret(want), Ty::Secret(have)) => want.takes(have, secrets),
            (want, Ty::Secret(have)) => secrets && want.takes(have, secrets),
            (Ty::Secret(_), _) => false,
            (Ty::Plain, Ty::Optional(have)) => self.takes(have, secrets),
            (Ty::Plain, have) => have.is_text(),
            (Ty::Optional(want), have) => want.takes(have.inner(), secrets),
            (_, Ty::Optional(_)) => false,
            (Ty::String, Ty::String | Ty::Enum(_)) => true,
            (Ty::Path, Ty::Path | Ty::String | Ty::Enum(_)) => true,
            (Ty::Number, Ty::Number | Ty::Int) => true,
            (Ty::Int, Ty::Int) | (Ty::Bool, Ty::Bool) => true,
            (Ty::Enum(want), Ty::Enum(have)) => have.iter().all(|value| want.contains(value)),
            (Ty::List(want), Ty::List(have)) => want.takes(have, secrets),
            (Ty::Attrs(want), Ty::Attrs(have)) => want.takes(have, secrets),
            (Ty::Attrs(want), Ty::Record(have)) => {
                have.values().all(|field| want.takes(&field.ty, secrets))
            }
            (Ty::Record(want), Ty::Record(have)) => {
                have.iter().all(|(name, given)| {
                    want.get(name)
                        .is_some_and(|field| field.ty.takes(&given.ty, secrets))
                }) && want
                    .iter()
                    .all(|(name, field)| !field.required || have.contains_key(name))
            }
            (Ty::Union(want), Ty::Union(have)) => have
                .iter()
                .all(|(name, given)| want.get(name).is_some_and(|arm| arm.takes(given, secrets))),
            _ => false,
        }
    }

    pub(super) fn is_text(&self) -> bool {
        matches!(
            self.inner(),
            Ty::String | Ty::Int | Ty::Number | Ty::Bool | Ty::Path | Ty::Enum(_) | Ty::Any
        )
    }

    /// The type with an article, as in "expected an integer".
    pub(super) fn named(&self) -> String {
        let label = self.label();
        match self {
            Ty::String | Ty::Int | Ty::Number | Ty::Bool | Ty::Path | Ty::Optional(_) => {
                let article = if label.starts_with(['a', 'e', 'i', 'o', 'u']) {
                    "an"
                } else {
                    "a"
                };

                format!("{article} {label}")
            }
            _ => label,
        }
    }

    pub(super) fn label(&self) -> String {
        match self {
            Ty::String => "string".to_owned(),
            Ty::Int => "integer".to_owned(),
            Ty::Number => "number".to_owned(),
            Ty::Bool => "boolean".to_owned(),
            Ty::Path => "path".to_owned(),
            Ty::Enum(values) => format!("one of {}", values.join(", ")),
            Ty::List(of) => format!("a list of {}", of.label()),
            Ty::Attrs(of) => format!("a set of {}", of.label()),
            Ty::Optional(of) => format!("{} or nothing", of.label()),
            Ty::Record(_) => "a set".to_owned(),
            Ty::Union(arms) => format!(
                "a union of {}",
                arms.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
            Ty::Secret(_) => "a secret".to_owned(),
            Ty::Node(_) => "a step".to_owned(),
            Ty::Plain => "a string, a number or a boolean".to_owned(),
            Ty::Any => "a value".to_owned(),
        }
    }
}

/// A regular expression that has to match a whole string.
pub(super) fn pattern(pattern: &str) -> Result<Regex, regex::Error> {
    Regex::new(&format!("^(?:{pattern})$"))
}
