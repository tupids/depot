//! The CEL functions and methods tinc supports. Each folds at build time when its inputs are
//! constants and otherwise calls the matching `tinc_cel::CelValue::cel_*` function at runtime.

use cel_parser::Expression;
use quote::{format_ident, quote};
use syn::parse_quote;
use tinc_cel::{CelString, CelValue};

use super::CelType;
use super::compiler::{CompileError, CompiledExpr, Compiler, CompilerCtx, enum_vtable};
use crate::types::{
    ProtoModifiedValueType, ProtoPath, ProtoType, ProtoValueType, ProtoWellKnownType,
};

pub(crate) struct Function {
    pub name: &'static str,
    syntax: &'static str,
    compile: fn(&Function, CompilerCtx) -> Result<CompiledExpr, CompileError>,
}

impl Function {
    pub(crate) fn compile(&self, ctx: CompilerCtx) -> Result<CompiledExpr, CompileError> {
        (self.compile)(self, ctx)
    }

    fn error(&self, message: impl std::fmt::Display) -> CompileError {
        CompileError::InvalidSyntax {
            message: message.to_string(),
            syntax: self.syntax,
        }
    }
}

pub(crate) fn lookup(name: &str) -> Option<&'static Function> {
    FUNCTIONS.iter().find(|f| f.name == name)
}

impl CompilerCtx<'_> {
    /// The receiver of a method call.
    fn receiver(&mut self, f: &Function) -> Result<CompiledExpr, CompileError> {
        self.this.take().ok_or_else(|| f.error("missing this"))
    }

    /// The arguments of a call, resolved, when there are exactly `N`.
    fn resolve_args<const N: usize>(
        &self,
        f: &Function,
    ) -> Result<[CompiledExpr; N], CompileError> {
        let Ok(args) = <&[Expression; N]>::try_from(self.args) else {
            return Err(match N {
                0 => f.error("takes no arguments"),
                1 => f.error("takes exactly one argument"),
                _ => f.error(format!("takes exactly {N} arguments")),
            });
        };

        let args = args
            .iter()
            .map(|arg| self.resolve(arg))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(args
            .try_into()
            .unwrap_or_else(|_| unreachable!("one value per argument")))
    }
}

/// `<this>.name()`, calling `CelValue::$func(this)`.
macro_rules! method {
    ($name:literal, $func:ident, $ty:expr) => {
        Function {
            name: $name,
            syntax: concat!("<this>.", $name, "()"),
            compile: |f, mut ctx| {
                let this = ctx.receiver(f)?;
                let [] = ctx.resolve_args(f)?;

                ctx.call($ty, stringify!($func), [this], |[this]| {
                    CelValue::$func(this)
                })
            },
        }
    };
    ($name:literal(arg), $func:ident, $ty:expr) => {
        Function {
            name: $name,
            syntax: concat!("<this>.", $name, "(<arg>)"),
            compile: |f, mut ctx| {
                let this = ctx.receiver(f)?;
                let [arg] = ctx.resolve_args(f)?;

                ctx.call($ty, stringify!($func), [this, arg], |[this, arg]| {
                    CelValue::$func(this, arg)
                })
            },
        }
    };
}

/// A comprehension over the items of a list or the keys of a map.
macro_rules! comprehension {
    ($name:literal, $kind:ident) => {
        Function {
            name: $name,
            syntax: concat!("<this>.", $name, "(<ident>, <expr>)"),
            compile: |f, ctx| compile_comprehension(Comprehension::$kind, f, ctx),
        }
    };
}

static FUNCTIONS: &[Function] = &[
    method!("startsWith"(arg), cel_starts_with, CelType::bool()),
    method!("endsWith"(arg), cel_ends_with, CelType::bool()),
    method!("bytes", cel_to_bytes, CelType::CelValue),
    method!("int", cel_to_int, CelType::CelValue),
    method!("uint", cel_to_uint, CelType::CelValue),
    method!("double", cel_to_double, CelType::CelValue),
    method!("isIpv4", cel_is_ipv4, CelType::bool()),
    method!("isIpv6", cel_is_ipv6, CelType::bool()),
    method!("isUuid", cel_is_uuid, CelType::bool()),
    method!("isUlid", cel_is_ulid, CelType::bool()),
    method!("isHostname", cel_is_hostname, CelType::bool()),
    method!("isUri", cel_is_uri, CelType::bool()),
    method!("isEmail", cel_is_email, CelType::bool()),
    method!("isNaN", cel_is_nan, CelType::bool()),
    method!("isInf", cel_is_inf, CelType::bool()),
    comprehension!("all", All),
    comprehension!("exists", Exists),
    comprehension!("existsOne", ExistsOne),
    comprehension!("filter", Filter),
    comprehension!("map", Map),
    Function {
        name: "size",
        syntax: "<this>.size()",
        compile: |f, mut ctx| {
            let this = ctx.receiver(f)?;
            let [] = ctx.resolve_args(f)?;

            if let CompiledExpr::Runtime {
                expr,
                ty:
                    CelType::Proto(ProtoType::Modified(
                        ProtoModifiedValueType::Repeated(_) | ProtoModifiedValueType::Map(..),
                    )),
            } = &this
            {
                return Ok(CompiledExpr::runtime(
                    CelType::value(ProtoValueType::UInt64),
                    parse_quote!(((#expr).len() as u64)),
                ));
            }

            ctx.call(
                CelType::value(ProtoValueType::UInt64),
                "cel_size",
                [this],
                |[this]| CelValue::cel_size(this),
            )
        },
    },
    Function {
        name: "contains",
        syntax: "<this>.contains(<arg>)",
        compile: |f, mut ctx| {
            let this = ctx.receiver(f)?;
            let [arg] = ctx.resolve_args(f)?;
            let arg = arg.into_cel(&ctx)?;

            if let Some(contains) = native_contains(&this, &arg) {
                return Ok(contains);
            }

            ctx.call(
                CelType::bool(),
                "cel_contains",
                [this, arg],
                |[this, arg]| CelValue::cel_contains(this, arg),
            )
        },
    },
    Function {
        name: "matches",
        syntax: "<this>.matches(<const regex>)",
        compile: |f, mut ctx| {
            let this = ctx.receiver(f)?.into_cel(&ctx)?;
            let [regex] = ctx.resolve_args(f)?;
            let Some(CelValue::String(regex)) = regex.into_cel(&ctx)?.as_constant().cloned() else {
                return Err(f.error("regex must be known at compile time string"));
            };

            if regex.is_empty() {
                return Err(f.error("regex cannot be an empty string"));
            }

            let compiled =
                regex::Regex::new(&regex).map_err(|err| f.error(format!("bad regex {err}")))?;
            if let Some(value) = this.as_constant() {
                return Ok(CompiledExpr::constant(CelValue::cel_matches(
                    value.clone(),
                    &compiled,
                )?));
            }

            let regex = regex.as_ref();

            Ok(CompiledExpr::bool(parse_quote! {{
                static REGEX: ::std::sync::LazyLock<::tinc::reexports::regex::Regex> = ::std::sync::LazyLock::new(|| {
                    ::tinc::reexports::regex::Regex::new(#regex).expect("regex was valid at build")
                });

                ::tinc::__private::cel::CelValue::cel_matches(#this, &*REGEX)?
            }}))
        },
    },
    Function {
        name: "string",
        syntax: "<this>.string()",
        compile: |f, mut ctx| {
            let this = ctx.receiver(f)?;
            let [] = ctx.resolve_args(f)?;

            to_string(&ctx, this)
        },
    },
    Function {
        name: "bool",
        syntax: "<this>.bool()",
        compile: |f, mut ctx| {
            let this = ctx.receiver(f)?;
            let [] = ctx.resolve_args(f)?;

            this.into_bool(&ctx)
        },
    },
    Function {
        name: "enum",
        syntax: "<this>.enum() | <this>.enum(<path>)",
        compile: |f, mut ctx| {
            let this = ctx.receiver(f)?;
            let path = match ctx.args {
                [] => match (&this, ctx.enum_hint()) {
                    (
                        CompiledExpr::Runtime {
                            ty:
                                CelType::Proto(
                                    ProtoType::Value(ProtoValueType::Enum(path))
                                    | ProtoType::Modified(ProtoModifiedValueType::Optional(
                                        ProtoValueType::Enum(path),
                                    )),
                                ),
                            ..
                        },
                        _,
                    )
                    | (_, Some(path)) => path.clone(),
                    _ => {
                        return Err(f.error(
                            "unable to determine enum type, try providing an explicit path",
                        ));
                    }
                },
                [path] => match ctx.resolve(path)?.as_constant() {
                    Some(CelValue::String(path)) => ProtoPath::new(path.as_ref()),
                    _ => return Err(f.error("the enum path must be a constant string")),
                },
                _ => return Err(f.error("invalid number of arguments")),
            };

            let this = this.into_cel(&ctx)?;

            if let Some(value) = this.as_constant() {
                let tag = CelString::Owned(path.0.clone());

                return Ok(CompiledExpr::constant(CelValue::cel_to_enum(
                    value.clone(),
                    tag,
                    None,
                )?));
            }

            let vtable = enum_vtable(ctx.registry(), &path);
            let tag = path.as_ref();

            Ok(CompiledExpr::runtime(
                CelType::CelValue,
                parse_quote! {
                    ::tinc::__private::cel::CelValue::cel_to_enum(
                        #this,
                        ::tinc::__private::cel::CelString::Borrowed(#tag),
                        #vtable,
                    )?
                },
            ))
        },
    },
    Function {
        name: "has",
        syntax: "has(<field accessor>)",
        compile: |f, ctx| {
            if ctx.this.is_some() {
                return Err(f.error("function has no this"));
            }

            let [field] = ctx.args else {
                return Err(f.error("takes exactly one argument"));
            };

            Ok(CompiledExpr::constant(ctx.resolve(field).is_ok()))
        },
    },
    Function {
        name: "dyn",
        syntax: "dyn(<expr>)",
        compile: |f, ctx| {
            if ctx.this.is_some() {
                return Err(f.error("function has no this"));
            }

            // Wraps the value in runtime code so it is not folded.
            let [value] = ctx.resolve_args(f)?;
            let ty = match &value {
                CompiledExpr::Constant(_) => CelType::CelValue,
                CompiledExpr::Runtime { ty, .. } => ty.clone(),
            };
            Ok(CompiledExpr::runtime(ty, parse_quote!(#value)))
        },
    },
];

/// `array_contains` or `map_contains` straight on a repeated or map field, without converting
/// it to a `CelValue` first.
pub(crate) fn native_contains(
    container: &CompiledExpr,
    item: &CompiledExpr,
) -> Option<CompiledExpr> {
    let CompiledExpr::Runtime {
        expr,
        ty: CelType::Proto(ProtoType::Modified(container_ty)),
    } = container
    else {
        return None;
    };

    let func = match container_ty {
        ProtoModifiedValueType::Repeated(item) if !matches!(item, ProtoValueType::Message(_)) => {
            quote!(array_contains)
        }
        ProtoModifiedValueType::Map(..) => quote!(map_contains),
        _ => return None,
    };

    Some(CompiledExpr::bool(
        parse_quote!(::tinc::__private::cel::#func(#expr, #item)),
    ))
}

/// `this.string()`. Constant enums take their names from the registry.
pub(crate) fn to_string(ctx: &Compiler, this: CompiledExpr) -> Result<CompiledExpr, CompileError> {
    Ok(match this.into_cel(ctx)? {
        CompiledExpr::Constant(value) => constant_to_string(ctx, &value),
        this => CompiledExpr::runtime(
            CelType::CelValue,
            parse_quote!(::tinc::__private::cel::CelValue::cel_to_string(#this)),
        ),
    })
}

fn constant_to_string(ctx: &Compiler, value: &CelValue<'static>) -> CompiledExpr {
    match value {
        CelValue::List(list) => {
            let items: Vec<_> = list
                .iter()
                .map(|item| constant_to_string(ctx, item))
                .collect();
            match CompiledExpr::constants(&items) {
                Some(values) => {
                    CompiledExpr::constant(CelValue::cel_to_string(CelValue::List(values.into())))
                }
                None => CompiledExpr::runtime(
                    CelType::CelValue,
                    parse_quote! {
                        ::tinc::__private::cel::CelValue::cel_to_string(
                            ::tinc::__private::cel::CelValue::List([#(#items),*].into_iter().collect())
                        )
                    },
                ),
            }
        }
        CelValue::Map(map) => {
            let keys: Vec<_> = map
                .iter()
                .map(|(key, _)| constant_to_string(ctx, key))
                .collect();
            let values: Vec<_> = map
                .iter()
                .map(|(_, value)| constant_to_string(ctx, value))
                .collect();
            match (
                CompiledExpr::constants(&keys),
                CompiledExpr::constants(&values),
            ) {
                (Some(keys), Some(values)) => CompiledExpr::constant(CelValue::cel_to_string(
                    CelValue::Map(keys.into_iter().zip(values).collect()),
                )),
                _ => CompiledExpr::runtime(
                    CelType::CelValue,
                    parse_quote! {
                        ::tinc::__private::cel::CelValue::cel_to_string(
                            ::tinc::__private::cel::CelValue::Map([#((#keys, #values)),*].into_iter().collect())
                        )
                    },
                ),
            }
        }
        CelValue::Enum(cel_enum) => {
            let variant = ctx
                .registry()
                .get_enum(&cel_enum.tag)
                .and_then(|e| e.variants.iter().find(|(_, v)| v.value == cel_enum.value));
            let Some((proto_name, variant)) = variant else {
                return CompiledExpr::constant(CelValue::cel_to_string(cel_enum.value));
            };

            let serde_name = &variant.options.serde_name;

            if ctx.serde_target() {
                return CompiledExpr::constant(CelValue::String(serde_name.clone().into()));
            }

            CompiledExpr::runtime(
                CelType::CelValue,
                parse_quote! {
                    match ::tinc::__private::cel::CelMode::current() {
                        ::tinc::__private::cel::CelMode::Serde => ::tinc::__private::cel::CelValueConv::conv(#serde_name),
                        ::tinc::__private::cel::CelMode::Proto => ::tinc::__private::cel::CelValueConv::conv(#proto_name),
                    }
                },
            )
        }
        value => CompiledExpr::constant(CelValue::cel_to_string(value.clone())),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Comprehension {
    All,
    Exists,
    ExistsOne,
    Filter,
    Map,
}

impl Comprehension {
    fn result_ty(self) -> CelType {
        match self {
            Self::Filter | Self::Map => CelType::CelValue,
            Self::All | Self::Exists | Self::ExistsOne => CelType::bool(),
        }
    }

    /// Combines the item values with the body's value for each, both constants.
    fn fold(
        self,
        items: Vec<CelValue<'static>>,
        results: Vec<CelValue<'static>>,
    ) -> CelValue<'static> {
        let mut truthy = results.iter().map(CelValue::to_bool);

        match self {
            Self::All => CelValue::Bool(truthy.all(|b| b)),
            Self::Exists => CelValue::Bool(truthy.any(|b| b)),
            Self::ExistsOne => CelValue::Bool(truthy.filter(|b| *b).count() == 1),
            Self::Filter => CelValue::List(
                items
                    .into_iter()
                    .zip(truthy)
                    .filter(|(_, b)| *b)
                    .map(|(i, _)| i)
                    .collect(),
            ),
            Self::Map => CelValue::List(results.into()),
        }
    }

    /// A loop over native items, each bound to `item` while `body` runs.
    fn native_loop(
        self,
        iter: proc_macro2::TokenStream,
        body: &CompiledExpr,
        item_to_cel: &CompiledExpr,
    ) -> syn::Expr {
        let cel = quote!(::tinc::__private::cel);
        let (setup, on_item, on_end) = match self {
            Self::All => (quote!(), quote!(if !(#body) { break false; }), quote!(true)),
            Self::Exists => (quote!(), quote!(if #body { break true; }), quote!(false)),
            Self::ExistsOne => (
                quote!(let mut seen = false;),
                quote!(if #body { if seen { break false; } seen = true; }),
                quote!(seen),
            ),
            Self::Filter => (
                quote!(let mut collected = Vec::new();),
                quote!(if #body { collected.push(#item_to_cel); }),
                quote!(#cel::CelValue::List(collected.into())),
            ),
            Self::Map => (
                quote!(let mut collected = Vec::new();),
                quote!(collected.push(#body);),
                quote!(#cel::CelValue::List(collected.into())),
            ),
        };

        parse_quote!({
            #setup
            let mut iter = (#iter).into_iter();

            loop {
                let Some(item) = iter.next() else {
                    break #on_end;
                };

                #on_item
            }
        })
    }
}

fn compile_comprehension(
    kind: Comprehension,
    f: &Function,
    mut ctx: CompilerCtx,
) -> Result<CompiledExpr, CompileError> {
    let this = ctx.receiver(f)?;
    let [Expression::Ident(variable), body] = ctx.args else {
        return Err(f.error("expected an identifier and an expression"));
    };

    let compile_body = |item: CompiledExpr| {
        let mut child = ctx.child();

        child.add_variable(variable, item);
        let body = child.resolve(body)?;

        match kind {
            Comprehension::Map => body.into_cel(&child),
            _ => body.into_bool(&child),
        }
    };

    if let CompiledExpr::Constant(value) = &this {
        let items: Vec<_> = match value {
            CelValue::List(items) => items.to_vec(),
            CelValue::Map(map) => map.iter().map(|(key, _)| key.clone()).collect(),
            value => {
                return Err(CompileError::TypeConversion {
                    ty: Box::new(CelType::CelValue),
                    message: format!("{value:?} cannot be iterated over"),
                });
            }
        };

        let results = items
            .iter()
            .map(|item| compile_body(CompiledExpr::constant(item.clone())))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(results) = CompiledExpr::constants(&results) {
            return Ok(CompiledExpr::constant(kind.fold(items, results)));
        }
    }

    // A constant whose body needs runtime values, and a well-known list, struct or value, are
    // iterated as a runtime `CelValue`.
    let this = match this {
        CompiledExpr::Runtime {
            ty:
                CelType::Proto(ProtoType::Value(ProtoValueType::WellKnown(
                    ProtoWellKnownType::ListValue
                    | ProtoWellKnownType::Struct
                    | ProtoWellKnownType::Value,
                ))),
            ..
        } => this.into_cel(&ctx)?,
        this => this,
    };

    let (expr, ty): (syn::Expr, _) = match this {
        CompiledExpr::Constant(_) => (parse_quote!(#this), CelType::CelValue),
        CompiledExpr::Runtime { expr, ty } => (expr, ty),
    };

    match ty {
        CelType::CelValue => {
            let body = compile_body(CompiledExpr::runtime(CelType::CelValue, parse_quote!(item)))?;
            let func = format_ident!(
                "{}",
                match kind {
                    Comprehension::All => "cel_all",
                    Comprehension::Exists => "cel_exists",
                    Comprehension::ExistsOne => "cel_exists_one",
                    Comprehension::Filter => "cel_filter",
                    Comprehension::Map => "cel_map",
                }
            );
            Ok(CompiledExpr::runtime(
                kind.result_ty(),
                parse_quote! {
                    ::tinc::__private::cel::CelValue::#func(#expr, |item| ::core::result::Result::Ok(#body))?
                },
            ))
        }

        CelType::Proto(ProtoType::Modified(
            ref container @ (ProtoModifiedValueType::Repeated(ref item_ty)
            | ProtoModifiedValueType::Map(ref item_ty, _)),
        )) => {
            let item = CompiledExpr::runtime(CelType::value(item_ty.clone()), parse_quote!(item));
            let body = compile_body(item.clone())?;
            let item_to_cel = item.into_cel(&ctx)?;
            let iter = match container {
                ProtoModifiedValueType::Map(..) => quote!((#expr).keys()),
                _ => quote!((#expr).iter()),
            };
            Ok(CompiledExpr::runtime(
                kind.result_ty(),
                kind.native_loop(iter, &body, &item_to_cel),
            ))
        }
        ty => Err(CompileError::TypeConversion {
            ty: Box::new(ty),
            message: "type cannot be iterated over".to_string(),
        }),
    }
}
