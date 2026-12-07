use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::parse_quote;
use tinc_cel::{CelEnum, CelError, CelValue, CelValueConv, NumberTy};

use super::CelType;
use crate::types::{
    ProtoModifiedValueType, ProtoPath, ProtoType, ProtoTypeRegistry, ProtoValueType,
    ProtoWellKnownType,
};

/// An expression folded to a value at build time, or code that computes it at runtime.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum CompiledExpr {
    Constant(CelValue<'static>),
    Runtime { expr: syn::Expr, ty: CelType },
}

impl std::fmt::Debug for CompiledExpr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Constant(value) => f.debug_tuple("Constant").field(value).finish(),
            Self::Runtime { expr, ty } => f
                .debug_struct("Runtime")
                .field("ty", ty)
                .field("expr", &expr.to_token_stream().to_string())
                .finish(),
        }
    }
}

impl CompiledExpr {
    pub(crate) fn constant(value: impl CelValueConv<'static>) -> Self {
        Self::Constant(value.conv())
    }

    pub(crate) fn runtime(ty: CelType, expr: syn::Expr) -> Self {
        Self::Runtime { expr, ty }
    }

    pub(crate) fn bool(expr: syn::Expr) -> Self {
        Self::runtime(CelType::bool(), expr)
    }

    pub(crate) fn as_constant(&self) -> Option<&CelValue<'static>> {
        match self {
            Self::Constant(value) => Some(value),
            Self::Runtime { .. } => None,
        }
    }

    /// The values of `exprs` when every one of them is a constant.
    pub(crate) fn constants(exprs: &[Self]) -> Option<Vec<CelValue<'static>>> {
        exprs
            .iter()
            .map(|expr| expr.as_constant().cloned())
            .collect()
    }

    /// CEL truthiness. A message that is present is always true.
    pub(crate) fn into_bool(self, compiler: &Compiler) -> Result<Self, CompileError> {
        let to_bool =
            |expr: &dyn ToTokens| Self::bool(parse_quote!(::tinc::__private::cel::to_bool(#expr)));
        Ok(match self {
            Self::Constant(CelValue::Enum(e)) => {
                let valid = compiler
                    .registry
                    .get_enum(&e.tag)
                    .is_some_and(|en| en.variants.values().any(|v| v.value == e.value));
                Self::constant(valid)
            }
            Self::Constant(value) => Self::constant(value.to_bool()),
            Self::Runtime {
                ty: CelType::Proto(ProtoType::Value(ProtoValueType::Message(_))),
                ..
            } => Self::constant(true),
            Self::Runtime {
                expr,
                ty: CelType::Proto(ProtoType::Modified(ProtoModifiedValueType::OneOf(_))),
            } => Self::bool(parse_quote!((#expr).is_some())),
            Self::Runtime {
                expr,
                ty: CelType::Proto(ProtoType::Modified(ProtoModifiedValueType::Optional(ty))),
            } => {
                let inner = Self::runtime(CelType::value(ty), parse_quote!(___to_bool_value))
                    .into_bool(compiler)?;
                Self::bool(parse_quote!(match #expr {
                    ::core::option::Option::Some(___to_bool_value) => #inner,
                    ::core::option::Option::None => false,
                }))
            }

            Self::Runtime {
                expr,
                ty:
                    CelType::CelValue
                    | CelType::Proto(
                        ProtoType::Value(
                            ProtoValueType::Bool | ProtoValueType::String | ProtoValueType::Bytes,
                        )
                        | ProtoType::Modified(
                            ProtoModifiedValueType::Repeated(_) | ProtoModifiedValueType::Map(..),
                        ),
                    ),
            } => to_bool(&expr),
            // Numbers, enums and well-known types take their truthiness from the CEL value.
            runtime => to_bool(&runtime.into_cel(compiler)?),
        })
    }

    /// Converts a runtime value into a `CelValue`. Constants are already one.
    pub(crate) fn into_cel(self, compiler: &Compiler) -> Result<Self, CompileError> {
        let Self::Runtime {
            expr,
            ty: CelType::Proto(ty),
        } = self
        else {
            return Ok(self);
        };

        let error = |message: &str| CompileError::TypeConversion {
            ty: Box::new(CelType::Proto(ty.clone())),
            message: message.to_owned(),
        };

        let item_to_cel = |ty: &ProtoValueType, ident: &str| {
            let ident = format_ident!("{ident}");

            Self::runtime(CelType::value(ty.clone()), parse_quote!(#ident)).into_cel(compiler)
        };

        let expr: syn::Expr = match &ty {
            ProtoType::Value(ProtoValueType::Enum(path)) => {
                let vtable = enum_vtable(compiler.registry, path);
                let tag = path.as_ref();

                parse_quote! {
                    ::tinc::__private::cel::CelValue::cel_to_enum(
                        #expr,
                        ::tinc::__private::cel::CelString::Borrowed(#tag),
                        #vtable,
                    )?
                }
            }
            ProtoType::Value(ProtoValueType::Message(_)) => {
                return Err(error("message types cannot be converted into cel types"));
            }
            ProtoType::Value(ProtoValueType::WellKnown(ProtoWellKnownType::Any)) => {
                return Err(error("any cannot be converted into cel types"));
            }
            ProtoType::Value(ProtoValueType::WellKnown(_)) => parse_quote! {{
                use ::tinc::__private::WellKnownToCel as _;
                (#expr).to_cel()
            }},
            ProtoType::Value(_) => parse_quote!(::tinc::__private::cel::CelValueConv::conv(#expr)),
            ProtoType::Modified(ProtoModifiedValueType::OneOf(_)) => {
                return Err(error("oneofs cannot be converted into cel types"));
            }
            ProtoType::Modified(ProtoModifiedValueType::Optional(some)) => {
                let some = item_to_cel(some, "item")?;

                parse_quote! {
                    match (#expr) {
                        ::core::option::Option::Some(item) => #some,
                        ::core::option::Option::None => ::tinc::__private::cel::CelValue::Null,
                    }
                }
            }
            ProtoType::Modified(ProtoModifiedValueType::Repeated(item)) => {
                let item = item_to_cel(item, "item")?;

                parse_quote!(::tinc::__private::cel::CelValue::List((#expr).into_iter().map(|item| #item).collect()))
            }
            ProtoType::Modified(ProtoModifiedValueType::Map(key, value)) => {
                let key = item_to_cel(key, "key")?;
                let value = item_to_cel(value, "value")?;

                parse_quote! {
                    ::tinc::__private::cel::CelValue::Map(
                        (#expr).into_iter().map(|(key, value)| (#key, #value)).collect()
                    )
                }
            }
        };

        Ok(Self::runtime(CelType::CelValue, expr))
    }
}

/// A `static` vtable built from the registry, so a runtime enum value can print its name and
/// check that it is a known variant.
pub(crate) fn enum_vtable(registry: &ProtoTypeRegistry, path: &ProtoPath) -> TokenStream {
    let Some(enum_) = registry.get_enum(path) else {
        return quote!(::core::option::Option::None);
    };

    let values: Vec<_> = enum_.variants.values().map(|v| v.value).collect();
    let proto_names = enum_.variants.keys();
    let serde_names: Vec<_> = enum_
        .variants
        .values()
        .map(|v| match enum_.options.repr_enum {
            true => quote!(::tinc::__private::cel::CelValueConv::conv(value)),
            false => {
                let name = &v.options.serde_name;

                quote!(::tinc::__private::cel::CelValueConv::conv(#name))
            }
        })
        .collect();

    quote! {{
        #[allow(unreachable_patterns)]
        static VTABLE: ::tinc::__private::cel::EnumVtable = ::tinc::__private::cel::EnumVtable {
            is_valid: |value| matches!(value, #(#values)|*),
            to_serde: |value| match value {
                #(#values => #serde_names,)*
                _ => ::tinc::__private::cel::CelValue::Null,
            },
            to_proto: |value| match value {
                #(#values => ::tinc::__private::cel::CelValueConv::conv(#proto_names),)*
                _ => ::tinc::__private::cel::CelValue::Null,
            },
        };

        ::core::option::Option::Some(&VTABLE)
    }}
}

fn value_to_tokens(value: &CelValue) -> TokenStream {
    let cel = quote!(::tinc::__private::cel);

    match value {
        CelValue::Bool(b) => quote!(#cel::CelValue::Bool(#b)),
        CelValue::Bytes(b) => {
            let b = syn::LitByteStr::new(b.as_ref(), proc_macro2::Span::call_site());

            quote!(#cel::CelValue::Bytes(#cel::CelBytes::Borrowed(#b)))
        }
        CelValue::Enum(CelEnum { tag, value, .. }) => {
            let tag = tag.as_ref();

            quote!(#cel::CelValue::Enum(#cel::CelEnum::new(#cel::CelString::Borrowed(#tag), #value)))
        }
        CelValue::List(list) => {
            let list = list.iter().map(value_to_tokens);

            quote!(#cel::CelValue::List([#(#list),*].into_iter().collect()))
        }
        CelValue::Map(map) => {
            let entries = map.iter().map(|(key, value)| {
                let key = value_to_tokens(key);
                let value = value_to_tokens(value);

                quote!((#key, #value))
            });

            quote!(#cel::CelValue::Map([#(#entries),*].into_iter().collect()))
        }
        CelValue::Null => quote!(#cel::CelValue::Null),
        CelValue::Number(number) => {
            let number = match number {
                NumberTy::F64(f) => quote!(F64(#f)),
                NumberTy::I64(i) => quote!(I64(#i)),
                NumberTy::U64(u) => quote!(U64(#u)),
            };

            quote!(#cel::CelValue::Number(#cel::NumberTy::#number))
        }
        CelValue::String(s) => {
            let s = s.as_ref();

            quote!(#cel::CelValue::String(#cel::CelString::Borrowed(#s)))
        }
        CelValue::Duration(d) => {
            let secs = d.num_seconds();
            // Negative durations have negative sub-second nanoseconds.
            let nanos = d.subsec_nanos() as i64;
            quote! {
                #cel::CelValue::Duration(
                    ::tinc::reexports::chrono::Duration::seconds(#secs)
                        + ::tinc::reexports::chrono::Duration::nanoseconds(#nanos)
                )
            }
        }
        CelValue::Timestamp(ts) => {
            let offset = ts.offset().local_minus_utc();
            let secs = ts.timestamp();
            let nanos = ts.timestamp_subsec_nanos();

            quote! {
                #cel::CelValue::Timestamp(
                    ::tinc::reexports::chrono::TimeZone::timestamp_opt(
                        &::tinc::reexports::chrono::offset::FixedOffset::east_opt(#offset).expect("offset was valid at build"),
                        #secs,
                        #nanos,
                    ).unwrap()
                )
            }
        }
    }
}

impl ToTokens for CompiledExpr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Self::Constant(value) => value_to_tokens(value).to_tokens(tokens),
            Self::Runtime { expr, .. } => expr.to_tokens(tokens),
        }
    }
}

/// Resolves CEL expressions. Children see the variables of their parents.
#[derive(Clone)]
pub(crate) struct Compiler<'a> {
    parent: Option<&'a Compiler<'a>>,
    registry: &'a ProtoTypeRegistry,
    /// The proto package of the module the generated code goes into, for relative type paths.
    package: &'a str,
    serde_target: bool,
    enum_hint: Option<ProtoPath>,
    variables: BTreeMap<String, CompiledExpr>,
}

impl<'a> Compiler<'a> {
    pub(crate) fn new(registry: &'a ProtoTypeRegistry, package: &'a str) -> Self {
        Self {
            parent: None,
            registry,
            package,
            serde_target: false,
            enum_hint: None,
            variables: BTreeMap::new(),
        }
    }

    pub(crate) fn child(&self) -> Compiler<'_> {
        Compiler {
            parent: Some(self),
            registry: self.registry,
            package: self.package,
            serde_target: self.serde_target,
            enum_hint: None,
            variables: BTreeMap::new(),
        }
    }

    /// Folds enum names to their serde names, for output read only through serde such as the
    /// OpenAPI schema.
    pub(crate) fn set_serde_target(&mut self) {
        self.serde_target = true;
    }

    pub(crate) fn serde_target(&self) -> bool {
        self.serde_target
    }

    /// Lets `.enum()` without a path name the enum type of `ty`.
    pub(crate) fn hint_enum(&mut self, ty: &ProtoValueType) {
        if let ProtoValueType::Enum(path) = ty {
            self.enum_hint = Some(path.clone());
        }
    }

    pub(crate) fn enum_hint(&self) -> Option<&ProtoPath> {
        self.enum_hint.as_ref().or_else(|| self.parent?.enum_hint())
    }

    pub(crate) fn add_variable(&mut self, name: &str, expr: CompiledExpr) {
        self.variables.insert(name.to_owned(), expr);
    }

    pub(crate) fn get_variable(&self, name: &str) -> Option<&CompiledExpr> {
        self.variables
            .get(name)
            .or_else(|| self.parent?.get_variable(name))
    }

    pub(crate) fn package(&self) -> &'a str {
        self.package
    }

    pub(crate) fn registry(&self) -> &'a ProtoTypeRegistry {
        self.registry
    }

    pub(crate) fn resolve(
        &self,
        expr: &cel_parser::Expression,
    ) -> Result<CompiledExpr, CompileError> {
        super::resolve::resolve(self, expr)
    }

    /// Calls `CelValue::<func>` on the CEL forms of `args`. When every arg is a constant, `fold`
    /// runs the same function now and no code is emitted.
    pub(crate) fn call<const N: usize, R: CelValueConv<'static>>(
        &self,
        ty: CelType,
        func: &str,
        args: [CompiledExpr; N],
        fold: impl FnOnce([CelValue<'static>; N]) -> Result<R, CelError<'static>>,
    ) -> Result<CompiledExpr, CompileError> {
        let args = args
            .into_iter()
            .map(|arg| arg.into_cel(self))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(values) = CompiledExpr::constants(&args) {
            let values = values
                .try_into()
                .unwrap_or_else(|_| unreachable!("one value per argument"));
            return Ok(CompiledExpr::constant(fold(values)?));
        }

        let func = format_ident!("{func}");

        Ok(CompiledExpr::runtime(
            ty,
            parse_quote!(::tinc::__private::cel::CelValue::#func(#(#args),*)?),
        ))
    }
}

/// A function call being compiled: its receiver, its unresolved arguments and a child scope.
pub(crate) struct CompilerCtx<'a> {
    pub this: Option<CompiledExpr>,
    pub args: &'a [cel_parser::Expression],
    compiler: Compiler<'a>,
}

impl<'a> CompilerCtx<'a> {
    pub(crate) fn new(
        compiler: Compiler<'a>,
        this: Option<CompiledExpr>,
        args: &'a [cel_parser::Expression],
    ) -> Self {
        Self {
            this,
            args,
            compiler,
        }
    }
}

impl<'a> std::ops::Deref for CompilerCtx<'a> {
    type Target = Compiler<'a>;

    fn deref(&self) -> &Self::Target {
        &self.compiler
    }
}

impl std::ops::DerefMut for CompilerCtx<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.compiler
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub(crate) enum CompileError {
    #[error("not implemented")]
    NotImplemented,
    #[error("invalid syntax: {message} - {syntax}")]
    InvalidSyntax {
        message: String,
        syntax: &'static str,
    },
    #[error("type conversion error on type {ty:?}: {message}")]
    TypeConversion { ty: Box<CelType>, message: String },
    #[error("member access error on type {ty:?}: {message}")]
    MemberAccess { ty: Box<CelType>, message: String },
    #[error("variable not found: {0}")]
    VariableNotFound(String),
    #[error("function not found: {0}")]
    FunctionNotFound(String),
    #[error("unsupported function call identifier type: {0:?}")]
    UnsupportedFunctionCallIdentifierType(cel_parser::Expression),
    #[error("missing message: {0}")]
    MissingMessage(ProtoPath),
}

impl From<CelError<'_>> for CompileError {
    fn from(value: CelError<'_>) -> Self {
        Self::TypeConversion {
            ty: Box::new(CelType::CelValue),
            message: value.to_string(),
        }
    }
}
