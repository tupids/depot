use cel_parser::{ArithmeticOp, Atom, Expression, Member, RelationOp, UnaryOp};
use quote::quote;
use syn::parse_quote;
use tinc_cel::{CelError, CelValue};

use super::compiler::{CompileError, CompiledExpr, Compiler, CompilerCtx};
use super::{CelType, functions};
use crate::types::{ProtoModifiedValueType, ProtoPath, ProtoType, ProtoValueType};

type Fold<R> = fn(CelValue<'static>, CelValue<'static>) -> Result<R, CelError<'static>>;

pub(crate) fn resolve(ctx: &Compiler, expr: &Expression) -> Result<CompiledExpr, CompileError> {
    match expr {
        Expression::And(left, right) => resolve_logic(ctx, left, right, true),
        Expression::Or(left, right) => resolve_logic(ctx, left, right, false),
        Expression::Arithmetic(left, op, right) => {
            let (func, fold): (_, Fold<CelValue<'static>>) = match op {
                ArithmeticOp::Add => ("cel_add", |l, r| CelValue::cel_add(l, r)),
                ArithmeticOp::Subtract => ("cel_sub", |l, r| CelValue::cel_sub(l, r)),
                ArithmeticOp::Divide => ("cel_div", |l, r| CelValue::cel_div(l, r)),
                ArithmeticOp::Multiply => ("cel_mul", |l, r| CelValue::cel_mul(l, r)),
                ArithmeticOp::Modulus => ("cel_rem", |l, r| CelValue::cel_rem(l, r)),
            };

            let args = [ctx.resolve(left)?, ctx.resolve(right)?];

            ctx.call(CelType::CelValue, func, args, |[l, r]| fold(l, r))
        }
        Expression::Atom(atom) => Ok(match atom {
            Atom::Int(v) => CompiledExpr::constant(*v),
            Atom::UInt(v) => CompiledExpr::constant(*v),
            Atom::Float(v) => CompiledExpr::constant(*v),
            Atom::String(v) => CompiledExpr::constant(CelValue::String(v.to_string().into())),
            Atom::Bytes(v) => CompiledExpr::constant(CelValue::Bytes(v.to_vec().into())),
            Atom::Bool(v) => CompiledExpr::constant(*v),
            Atom::Null => CompiledExpr::constant(CelValue::Null),
        }),
        Expression::FunctionCall(func, this, args) => {
            let Expression::Ident(name) = &**func else {
                return Err(CompileError::UnsupportedFunctionCallIdentifierType(
                    (**func).clone(),
                ));
            };

            let function = functions::lookup(name)
                .ok_or_else(|| CompileError::FunctionNotFound(name.to_string()))?;
            let this = this.as_deref().map(|this| ctx.resolve(this)).transpose()?;

            function.compile(CompilerCtx::new(ctx.child(), this, args))
        }
        Expression::Ident(ident) => ctx
            .get_variable(ident)
            .cloned()
            .ok_or_else(|| CompileError::VariableNotFound(ident.to_string())),
        Expression::List(items) => {
            let items = items
                .iter()
                .map(|item| ctx.resolve(item)?.into_cel(ctx))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(match CompiledExpr::constants(&items) {
                Some(values) => CompiledExpr::constant(CelValue::List(values.into())),
                None => CompiledExpr::runtime(
                    CelType::CelValue,
                    parse_quote!(::tinc::__private::cel::CelValue::List([#(#items),*].into_iter().collect())),
                ),
            })
        }
        Expression::Map(entries) => {
            let mut keys = Vec::new();
            let mut values = Vec::new();

            for (key, value) in entries {
                keys.push(ctx.resolve(key)?.into_cel(ctx)?);
                values.push(ctx.resolve(value)?.into_cel(ctx)?);
            }

            Ok(
                match (
                    CompiledExpr::constants(&keys),
                    CompiledExpr::constants(&values),
                ) {
                    (Some(keys), Some(values)) => CompiledExpr::constant(CelValue::Map(
                        keys.into_iter().zip(values).collect(),
                    )),
                    _ => CompiledExpr::runtime(
                        CelType::CelValue,
                        parse_quote!(::tinc::__private::cel::CelValue::Map([#((#keys, #values)),*].into_iter().collect())),
                    ),
                },
            )
        }
        Expression::Member(container, member) => {
            // Well-known structs, lists and values are read as dynamic `CelValue`s.
            let container = match ctx.resolve(container)? {
                container @ CompiledExpr::Runtime {
                    ty: CelType::Proto(ProtoType::Value(ProtoValueType::WellKnown(_))),
                    ..
                } => container.into_cel(ctx)?,
                container => container,
            };

            match &**member {
                Member::Attribute(attr) => resolve_attribute(ctx, container, attr),
                Member::Index(idx) => {
                    resolve_index(ctx, container, ctx.resolve(idx)?.into_cel(ctx)?)
                }
                Member::Fields(_) => Err(CompileError::NotImplemented),
            }
        }
        Expression::Relation(left, op, right) => resolve_relation(ctx, left, op, right),
        Expression::Ternary(cond, left, right) => {
            let cond = ctx.resolve(cond)?.into_bool(ctx)?;
            let left = ctx.resolve(left)?.into_cel(ctx)?;
            let right = ctx.resolve(right)?.into_cel(ctx)?;

            Ok(match cond.as_constant() {
                Some(cond) if cond.to_bool() => left,
                Some(_) => right,
                None => CompiledExpr::runtime(
                    CelType::CelValue,
                    parse_quote!(if #cond { #left } else { #right }),
                ),
            })
        }
        Expression::Unary(op, expr) => {
            let expr = ctx.resolve(expr)?;

            match op {
                UnaryOp::Not => Ok(match expr.into_bool(ctx)? {
                    CompiledExpr::Constant(value) => CompiledExpr::constant(!value.to_bool()),
                    expr => CompiledExpr::bool(parse_quote!(!(#expr))),
                }),
                UnaryOp::DoubleNot => expr.into_bool(ctx),
                UnaryOp::Minus => ctx.call(CelType::CelValue, "cel_neg", [expr], |[v]| {
                    CelValue::cel_neg(v)
                }),
                UnaryOp::DoubleMinus => Ok(expr),
            }
        }
    }
}

/// `&&` when `is_and`, else `||`. A constant side settles the result or leaves the other side.
fn resolve_logic(
    ctx: &Compiler,
    left: &Expression,
    right: &Expression,
    is_and: bool,
) -> Result<CompiledExpr, CompileError> {
    let left = ctx.resolve(left)?.into_bool(ctx)?;
    let right = ctx.resolve(right)?.into_bool(ctx)?;
    let settle = |constant: &CelValue, other: CompiledExpr| match constant.to_bool() == is_and {
        true => other,
        false => CompiledExpr::constant(!is_and),
    };

    Ok(match (left.as_constant(), right.as_constant()) {
        (Some(constant), _) => settle(constant, right),
        (_, Some(constant)) => settle(constant, left),
        _ if is_and => CompiledExpr::bool(parse_quote!((#left) && (#right))),
        _ => CompiledExpr::bool(parse_quote!((#left) || (#right))),
    })
}

fn resolve_relation(
    ctx: &Compiler,
    left: &Expression,
    op: &RelationOp,
    right: &Expression,
) -> Result<CompiledExpr, CompileError> {
    let left = ctx.resolve(left)?.into_cel(ctx)?;
    let right = ctx.resolve(right)?;

    if let RelationOp::In = op
        && let Some(contains) = functions::native_contains(&right, &left)
    {
        return Ok(contains);
    }

    let (func, fold): (_, Fold<bool>) = match op {
        RelationOp::LessThan => ("cel_lt", |l, r| CelValue::cel_lt(l, r)),
        RelationOp::LessThanEq => ("cel_lte", |l, r| CelValue::cel_lte(l, r)),
        RelationOp::GreaterThan => ("cel_gt", |l, r| CelValue::cel_gt(l, r)),
        RelationOp::GreaterThanEq => ("cel_gte", |l, r| CelValue::cel_gte(l, r)),
        RelationOp::Equals => ("cel_eq", |l, r| CelValue::cel_eq(l, r)),
        RelationOp::NotEquals => ("cel_neq", |l, r| CelValue::cel_neq(l, r)),
        RelationOp::In => ("cel_in", |l, r| CelValue::cel_in(l, r)),
    };

    ctx.call(CelType::bool(), func, [left, right], |[l, r]| fold(l, r))
}

/// Returns early from the generated function when an optional or oneof value is missing.
fn unwrap_or_bad_access(expr: &syn::Expr, field: &syn::Ident, attr: &str) -> syn::Expr {
    parse_quote! {
        match (#expr) {
            Some(value) => &value.#field,
            None => return Err(::tinc::__private::cel::CelError::BadAccess {
                member: ::tinc::__private::cel::CelValue::String(::tinc::__private::cel::CelString::Borrowed(#attr)),
                container: ::tinc::__private::cel::CelValue::Null,
            }),
        }
    }
}

fn resolve_attribute(
    ctx: &Compiler,
    container: CompiledExpr,
    attr: &str,
) -> Result<CompiledExpr, CompileError> {
    let ty = match &container {
        CompiledExpr::Runtime {
            ty: CelType::Proto(ty),
            ..
        } => ty.clone(),
        _ => {
            let key = CompiledExpr::constant(CelValue::String(attr.to_owned().into()));

            return ctx.call(
                CelType::CelValue,
                "cel_access",
                [container, key],
                |[c, k]| CelValue::cel_access(c, k),
            );
        }
    };

    let CompiledExpr::Runtime { expr, .. } = container else {
        unreachable!("matched above");
    };

    let message_field = |full_name: &ProtoPath| {
        let message = ctx
            .registry()
            .get_message(full_name)
            .ok_or_else(|| CompileError::MissingMessage(full_name.clone()))?;
        message
            .fields
            .get(attr)
            .ok_or_else(|| CompileError::MemberAccess {
                ty: Box::new(CelType::Proto(ty.clone())),
                message: format!("message {} does not have field {attr}", message.full_name),
            })
    };

    match &ty {
        ProtoType::Modified(ProtoModifiedValueType::Optional(ProtoValueType::Message(
            full_name,
        ))) => {
            let field = message_field(full_name)?;

            Ok(CompiledExpr::runtime(
                CelType::Proto(field.ty.clone()),
                unwrap_or_bad_access(&expr, &field.rust_ident(), attr),
            ))
        }
        ProtoType::Value(ProtoValueType::Message(full_name)) => {
            let field = message_field(full_name)?;
            let ident = field.rust_ident();

            Ok(CompiledExpr::runtime(
                CelType::Proto(field.ty.clone()),
                parse_quote!(&(#expr).#ident),
            ))
        }
        ProtoType::Modified(ProtoModifiedValueType::OneOf(oneof)) => {
            let field = oneof
                .fields
                .get(attr)
                .ok_or_else(|| CompileError::MemberAccess {
                    ty: Box::new(CelType::Proto(ty.clone())),
                    message: format!("oneof {} does not have field {attr}", oneof.full_name),
                })?;
            let oneof_path = oneof.rust_path(ctx.package());
            let variant = field.rust_ident();
            Ok(CompiledExpr::runtime(
                CelType::value(field.ty.clone()),
                parse_quote! {
                    match (#expr) {
                        ::core::option::Option::Some(#oneof_path::#variant(value)) => value,
                        _ => return Err(::tinc::__private::cel::CelError::BadAccess {
                            member: ::tinc::__private::cel::CelValue::String(::tinc::__private::cel::CelString::Borrowed(#attr)),
                            container: ::tinc::__private::cel::CelValue::Null,
                        }),
                    }
                },
            ))
        }
        ProtoType::Modified(ProtoModifiedValueType::Map(ProtoValueType::String, value_ty)) => {
            Ok(CompiledExpr::runtime(
                CelType::value(value_ty.clone()),
                parse_quote!(::tinc::__private::cel::map_access(#expr, #attr)?),
            ))
        }
        _ => Err(CompileError::MemberAccess {
            ty: Box::new(CelType::Proto(ty)),
            message: "can only access attributes on messages and maps with string keys".to_string(),
        }),
    }
}

fn resolve_index(
    ctx: &Compiler,
    container: CompiledExpr,
    idx: CompiledExpr,
) -> Result<CompiledExpr, CompileError> {
    let (func, value_ty, expr) = match &container {
        CompiledExpr::Runtime {
            expr,
            ty: CelType::Proto(ProtoType::Modified(ProtoModifiedValueType::Repeated(item))),
        } => (quote!(array_access), item, expr),
        CompiledExpr::Runtime {
            expr,
            ty: CelType::Proto(ProtoType::Modified(ProtoModifiedValueType::Map(_, value))),
        } => (quote!(map_access), value, expr),
        CompiledExpr::Runtime {
            ty: ty @ CelType::Proto(_),
            ..
        } => {
            return Err(CompileError::MemberAccess {
                ty: Box::new(ty.clone()),
                message: "cannot index into non-repeated and non-map values".to_string(),
            });
        }
        _ => {
            return ctx.call(
                CelType::CelValue,
                "cel_access",
                [container, idx],
                |[c, i]| CelValue::cel_access(c, i),
            );
        }
    };

    Ok(CompiledExpr::runtime(
        CelType::value(value_ty.clone()),
        parse_quote!(::tinc::__private::cel::#func(#expr, #idx)?),
    ))
}
