//! The type of each value, and what each reference in it reads.

use super::*;

/// Checks a value against the type its place takes.
pub(super) fn value(cx: &mut Cx, at: &str, expr: &Expr, scope: &Scope, want: &Ty) {
    let mismatch = |cx: &mut Cx, given: &str| {
        cx.wrong(at, format!("expected {}, got {given}", want.named()));
    };

    match (expr, want.inner()) {
        (Expr::Special(_), _) | (_, Ty::Any) => {
            let have = infer(cx, at, expr, scope);
            if !want.takes(&have, scope.secrets) {
                mismatch(cx, &have.named());
            }
        }
        (Expr::Null, _) if matches!(want, Ty::Optional(_) | Ty::Plain) => {}
        (Expr::Null, _) => mismatch(cx, "nothing"),
        (Expr::Bool(_), Ty::Bool | Ty::Plain) => {}
        (Expr::Int(_), Ty::Int | Ty::Number | Ty::Plain) => {}
        (Expr::Number(_), Ty::Number | Ty::Plain) => {}
        (Expr::String(_), Ty::String | Ty::Path | Ty::Plain) => {}
        (Expr::String(text), Ty::Enum(values)) => {
            if !values.contains(text) {
                mismatch(cx, &format!("`{text}`"));
            }
        }
        (Expr::List(items), Ty::List(of)) => {
            for (index, item) in items.iter().enumerate() {
                value(cx, &child(at, &index.to_string()), item, scope, of);
            }
        }
        (Expr::Map(fields), Ty::Record(_)) => record(cx, at, fields, scope, want.inner()),
        (Expr::Map(fields), Ty::Attrs(of)) => {
            for (name, field) in fields {
                value(cx, &child(at, name), field, scope, of);
            }
        }
        (Expr::Bool(bool), _) => mismatch(cx, &format!("`{bool}` (boolean)")),
        (Expr::Int(int), _) => mismatch(cx, &format!("`{int}` (integer)")),
        (Expr::Number(number), _) => mismatch(cx, &format!("`{number}` (number)")),
        (Expr::String(text), _) => mismatch(cx, &format!("`{text}` (string)")),
        (Expr::List(_), _) => mismatch(cx, "a list"),
        (Expr::Map(_), _) => mismatch(cx, "a set"),
    }
}

pub(super) fn record(
    cx: &mut Cx,
    at: &str,
    given: &BTreeMap<String, Expr>,
    scope: &Scope,
    want: &Ty,
) {
    let Ty::Record(fields) = want else {
        return;
    };

    for (name, written) in given {
        match fields.get(name) {
            Some(field) => value(cx, &child(at, name), written, scope, &field.ty),
            None => cx.wrong(&child(at, name), "is not known here"),
        }
    }

    for (name, field) in fields {
        if field.required && !given.contains_key(name) {
            cx.wrong(&child(at, name), "is missing");
        }
    }
}

/// Checks something that holds or does not: a bool, or a list of them,
/// which holds if all of them do. A secret is never one.
pub(super) fn cond(cx: &mut Cx, at: &str, expr: &Expr, scope: &Scope) {
    if let Expr::List(all) = expr {
        for (index, one) in all.iter().enumerate() {
            cond(cx, &child(at, &index.to_string()), one, scope);
        }

        return;
    }

    let have = infer(cx, at, expr, &scope.with_secrets(false));
    if !matches!(have, Ty::Bool | Ty::Any) {
        cx.wrong(at, format!("expected a condition, got {}", have.named()));
    }
}

/// The one type several values are of, or any value if they differ.
pub(super) fn common(types: impl Iterator<Item = Ty>) -> Ty {
    let types: Vec<Ty> = types.collect();
    let secret = types.iter().any(Ty::holds_secret);
    let mut types = types.into_iter();
    let Some(first) = types.next() else {
        return Ty::Any;
    };

    let merged = types.fold(first, |known, next| {
        if known.takes(&next, true) {
            known
        } else if next.takes(&known, true) {
            next
        } else if known.is_text() && next.is_text() {
            Ty::String
        } else {
            Ty::Plain
        }
    });

    // Nothing says which of the values is read, so a secret among them
    // makes what is read one.
    if secret && !merged.holds_secret() {
        Ty::secret(merged)
    } else {
        merged
    }
}

/// The type of a value, with everything it refers to checked.
pub(super) fn infer(cx: &mut Cx, at: &str, expr: &Expr, scope: &Scope) -> Ty {
    let special = match expr {
        Expr::Special(special) => special,
        Expr::Null => return Ty::Optional(Box::new(Ty::Any)),
        Expr::Bool(_) => return Ty::Bool,
        Expr::Int(_) => return Ty::Int,
        Expr::Number(_) => return Ty::Number,
        Expr::String(_) => return Ty::String,
        Expr::List(items) => {
            let types: Vec<Ty> = items
                .iter()
                .enumerate()
                .map(|(index, item)| infer(cx, &child(at, &index.to_string()), item, scope))
                .collect();

            return Ty::list(common(types.into_iter()));
        }
        Expr::Map(fields) => {
            let fields: Vec<(String, Ty)> = fields
                .iter()
                .map(|(name, field)| (name.clone(), infer(cx, &child(at, name), field, scope)))
                .collect();

            return Ty::record(fields);
        }
    };

    // A secret anywhere in a value makes what is made of it one.
    let kept = |of: &Ty, made: Ty| {
        if of.holds_secret() {
            Ty::secret(made)
        } else {
            made
        }
    };

    match special {
        Special::Ref(path) => match resolve(cx, at, path, scope) {
            Ok(ty) => ty,
            Err(message) => {
                cx.wrong(at, message);

                Ty::Any
            }
        },
        Special::Concat(parts) => {
            let mut secret = false;
            for (index, part) in parts.iter().enumerate() {
                let at = child(at, &index.to_string());
                let have = infer(cx, &at, part, scope);
                let text = match &have {
                    Ty::Secret(of) if scope.secrets => {
                        secret = true;

                        of.as_ref()
                    }
                    have => have,
                };

                if !text.is_text() {
                    cx.wrong(
                        &at,
                        format!("is {}, which cannot be put in text", have.label()),
                    );
                }
            }

            if secret {
                Ty::secret(Ty::String)
            } else {
                Ty::String
            }
        }
        Special::Text { text, .. } => {
            value(cx, at, text, scope, &Ty::String);

            Ty::String
        }
        Special::Build { .. } => Ty::Path,
        Special::Function(_) => {
            cx.wrong(
                at,
                "is a function, and nothing is handed to a function here",
            );

            Ty::Any
        }
        Special::Data(build) => {
            value(cx, at, build, scope, &Ty::Path);

            Ty::Path
        }
        Special::Secret {
            name,
            scope: asked,
            part,
        } => {
            cx.uses.push(Use {
                at: at.to_owned(),
                source: Source::Declared {
                    name: name.clone(),
                    scope: asked.clone(),
                    part: *part,
                },
            });

            secret(cx, at, name, !asked.is_empty(), *part, scope)
        }
        Special::Eq(left, right) => {
            let left = infer(cx, at, left, scope);
            let right = infer(cx, at, right, scope);
            if !left.inner().takes(right.inner(), false)
                && !right.inner().takes(left.inner(), false)
            {
                cx.wrong(
                    at,
                    format!("compares {} with {}", left.label(), right.label()),
                );
            }

            Ty::Bool
        }
        Special::Gt(left, right)
        | Special::Gte(left, right)
        | Special::Lt(left, right)
        | Special::Lte(left, right) => {
            value(cx, at, left, scope, &Ty::Number);
            value(cx, at, right, scope, &Ty::Number);

            Ty::Bool
        }
        Special::Matches(text, written) => {
            value(cx, at, text, scope, &Ty::String);
            if let Err(error) = pattern(written) {
                cx.wrong(
                    at,
                    format!(
                        "matches against `{written}`, which is not a regular expression: {error}"
                    ),
                );
            }

            Ty::Bool
        }
        Special::Is(of, arm) => {
            let have = infer(cx, at, of, scope);
            match have.arms() {
                Some(arms) if arms.contains_key(arm) => {}
                _ if have == Ty::Any => {}
                _ => cx.wrong(
                    at,
                    format!("asks if {} is `{arm}`, which it never is", have.label()),
                ),
            }

            Ty::Bool
        }
        Special::Not(of) => {
            cond(cx, at, of, scope);

            Ty::Bool
        }
        Special::Any(of) | Special::All(of) => {
            for (index, one) in of.iter().enumerate() {
                cond(cx, &child(at, &index.to_string()), one, scope);
            }

            Ty::Bool
        }
        Special::Pick(held, yes, no) => {
            cond(cx, at, held, scope);
            let yes = infer(cx, at, yes, scope);
            let no = infer(cx, at, no, scope);

            common([yes, no].into_iter())
        }
        Special::Contains(list, item) => {
            let element = list_of(cx, at, list, scope);
            let item = infer(cx, at, item, scope);
            if !element.takes(&item, false) && !item.takes(&element, false) {
                cx.wrong(
                    at,
                    format!(
                        "looks for {} in a list of {}",
                        item.label(),
                        element.label()
                    ),
                );
            }

            Ty::Bool
        }
        Special::Length(of) => {
            match infer(cx, at, of, scope) {
                Ty::List(_) | Ty::String | Ty::Any => {}
                other => cx.wrong(
                    at,
                    format!("takes the length of {}, which has none", other.label()),
                ),
            }

            Ty::Int
        }
        Special::At(list, index) => {
            value(cx, at, index, scope, &Ty::Int);

            list_of(cx, at, list, scope)
        }
        Special::ParseNumber(text) => {
            value(cx, at, text, scope, &Ty::String);

            Ty::Number
        }
        Special::ParseBool(text) => {
            value(cx, at, text, scope, &Ty::String);

            Ty::Bool
        }
        Special::ToJson(of) => {
            let of = infer(cx, at, of, scope);

            kept(&of, Ty::String)
        }
        Special::FromJson { r#type, text } => {
            value(cx, at, text, scope, &Ty::String);

            Ty::declared(r#type)
        }
        Special::Match { of, r#as, arms } => {
            let have = infer(cx, &child(at, "of"), of, scope);
            let known = match have.arms() {
                Some(known) => known,
                None if have == Ty::Any => BTreeMap::new(),
                None => {
                    cx.wrong(
                        at,
                        format!("matches on {}, which has no arms", have.label()),
                    );

                    return Ty::Any;
                }
            };

            let mut types = Vec::new();
            for (arm, gives) in arms {
                let at = child(&child(at, "arms"), arm);
                if have != Ty::Any && !known.contains_key(arm) {
                    cx.wrong(&at, format!("is no arm of {}", have.label()));
                }

                let held = known.get(arm).cloned().unwrap_or(Ty::Any);
                types.push(infer(cx, &at, gives, &scope.naming(r#as, held)));
            }

            let gives = common(types.into_iter());
            if known.keys().all(|arm| arms.contains_key(arm)) {
                gives
            } else {
                // An arm that is left out gives nothing.
                Ty::optional(gives)
            }
        }
        Special::Map { of, r#as, to } => {
            let item = list_of(cx, &child(at, "of"), of, scope);
            let to = infer(cx, &child(at, "to"), to, &scope.naming(r#as, item));

            Ty::list(to)
        }
        Special::Filter { of, r#as, to } => {
            let item = list_of(cx, &child(at, "of"), of, scope);
            cond(cx, &child(at, "to"), to, &scope.naming(r#as, item.clone()));

            Ty::list(item)
        }
    }
}

/// The type of the elements of a value that has to be a list.
pub(super) fn list_of(cx: &mut Cx, at: &str, list: &Expr, scope: &Scope) -> Ty {
    match infer(cx, at, list, scope) {
        Ty::List(of) => *of,
        Ty::Any => Ty::Any,
        other => {
            cx.wrong(at, format!("expected a list, got {}", other.named()));

            Ty::Any
        }
    }
}

/// The type of a secret a step names, by what the project declares it as.
pub(super) fn secret(
    cx: &mut Cx,
    at: &str,
    name: &str,
    scoped: bool,
    part: Option<SecretPart>,
    scope: &Scope,
) -> Ty {
    let Some(declared) = scope.world.secrets.get(name) else {
        cx.wrong(
            at,
            format!("is `{name}`, which this project does not declare"),
        );

        return Ty::secret(Ty::Any);
    };

    match declared {
        Secret::GithubApp { .. } if !scoped => cx.wrong(
            at,
            format!("is the app `{name}`, which is asked for a token of one scope"),
        ),
        Secret::Raw { .. } | Secret::AwsRole { .. } if scoped => cx.wrong(
            at,
            format!("is `{name}`, which is not an app and has no scope to ask for"),
        ),
        _ => {}
    }

    match (declared, part) {
        (Secret::AwsRole { .. }, Some(SecretPart::Env)) => Ty::secret(Ty::attrs(Ty::String)),
        (Secret::AwsRole { .. }, None) => {
            cx.wrong(
                at,
                format!("is the role `{name}`, and a step is given its `env`"),
            );

            Ty::secret(Ty::Any)
        }
        (_, Some(SecretPart::Env)) => {
            cx.wrong(
                at,
                format!("is `{name}`, which is not a role and has no `env`"),
            );

            Ty::secret(Ty::Any)
        }
        (_, None) => Ty::secret(Ty::String),
    }
}

pub(super) fn resolve(cx: &mut Cx, at: &str, path: &[String], scope: &Scope) -> Result<Ty, String> {
    let Some((root, rest)) = path.split_first() else {
        return Err("refers to nothing".to_owned());
    };

    match scope.names.get(root) {
        None => return Err(format!("reads `{root}`, which is not known here")),
        Some(Bound::Value(ty)) => {
            let ty = along(ty, rest, &shown(root));
            // A resource reads its own secret outputs as `prev`.
            if root == "prev" && ty.as_ref().is_ok_and(Ty::holds_secret) {
                cx.uses.push(Use {
                    at: at.to_owned(),
                    source: Source::Output {
                        binder: root.clone(),
                        step: String::new(),
                        field: rest.join("."),
                    },
                });
            }

            return ty;
        }
        Some(Bound::Steps(_)) => {}
    }

    let Some(first) = rest.first() else {
        return Err("reads every step, and has to name one".to_owned());
    };

    let Some((binder, name, info, rest)) = scope.step(path) else {
        return Err(format!("reads the step `{first}`, and there is none"));
    };

    let (what, ty) = match rest {
        [] if info.kind == Kind::Command => {
            return Err(format!(
                "reads the command `{name}` whole, and has to name one of its outputs"
            ));
        }
        [] => (What::State, Ok(Ty::Node(info.kind))),
        [read, further @ ..] => {
            // A command has its outputs and nothing else.
            let builtin = made::<Reads>()
                .remove(read)
                .filter(|_| further.is_empty() && info.kind != Kind::Command);
            match (builtin, read.as_str(), info.out.get(read)) {
                (Some(ty), "log", _) => (What::Log, Ok(ty)),
                (Some(ty), _, _) => (What::State, Ok(ty)),
                (None, _, Some(out)) => {
                    // The results of an `each` are there once every element
                    // has ended, however it did.
                    let what = match info.kind {
                        Kind::Each => What::State,
                        _ => What::Out,
                    };

                    (what, along(out, further, &format!("`{name}`")))
                }
                (None, _, None) => (
                    What::Out,
                    Err(format!(
                        "reads `{}`, which the step `{name}` does not have",
                        rest.join(".")
                    )),
                ),
            }
        }
    };

    if what == What::Out && ty.as_ref().is_ok_and(Ty::holds_secret) {
        cx.uses.push(Use {
            at: at.to_owned(),
            source: Source::Output {
                binder: binder.to_owned(),
                step: name.clone(),
                field: rest.join("."),
            },
        });
    }

    cx.reads.push(Read {
        binder: binder.to_owned(),
        step: name,
        what,
        at: at.to_owned(),
    });

    ty
}

/// A name a value is read under, as an author knows it. The plan names what
/// a `match` or a `map` hands over itself, and no author wrote that name.
pub(super) fn shown(root: &str) -> String {
    match root.split_once('/') {
        Some(("arm", _)) => "the arm".to_owned(),
        Some(("element", _)) => "the element".to_owned(),
        Some((name, _)) => format!("`{name}`"),
        None => format!("`{root}`"),
    }
}

/// `root` is what an error calls the value. What an arm of a union holds
/// is read inside a `match`, under the name that gives it.
pub(super) fn along(ty: &Ty, rest: &[String], root: &str) -> Result<Ty, String> {
    let mut ty = ty.clone();
    // What is read from a value that may not be there may not be there.
    let mut maybe = false;

    for name in rest {
        let missing = || format!("reads `{}`, which {root} does not have", rest.join("."));
        ty = match ty {
            Ty::Any => Ty::Any,
            Ty::Record(mut fields) => fields.remove(name).ok_or_else(missing)?.ty,
            Ty::Attrs(of) => *of,
            Ty::Optional(of) => {
                maybe = true;

                along(&of, std::slice::from_ref(name), root)?
            }
            other => match other.arms() {
                Some(arms) if arms.contains_key(name) => {
                    return Err(format!(
                        "reads the arm `{name}` of {root}, which only a `match` hands over"
                    ));
                }
                _ => return Err(missing()),
            },
        };
    }

    Ok(if maybe { Ty::optional(ty) } else { ty })
}
