use std::collections::HashMap;

use anyhow::Context;
use compiler::{CompiledExpr, Compiler};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use tinc_cel::CelValue;

use crate::types::{ProtoType, ProtoValueType};

pub(crate) mod compiler;
pub(crate) mod functions;
mod resolve;
#[cfg(test)]
mod tests;

/// The type of a compiled expression: a proto field type, or a `CelValue`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CelType {
    CelValue,
    Proto(ProtoType),
}

impl CelType {
    pub(crate) fn value(ty: ProtoValueType) -> Self {
        Self::Proto(ProtoType::Value(ty))
    }

    pub(crate) fn bool() -> Self {
        Self::value(ProtoValueType::Bool)
    }
}

/// Builds the message of a failed expression. Each `{key}` in `msg` is itself a CEL expression.
/// Keys that fold to constants are written in at build time, the rest are formatted at runtime.
pub(crate) fn eval_message_fmt(
    field_full_name: &str,
    msg: &str,
    ctx: &Compiler<'_>,
) -> anyhow::Result<TokenStream> {
    let fmt = runtime_format::ParsedFmt::new(msg)
        .map_err(|err| anyhow::anyhow!("failed to parse message format: {err}"))?;

    // Runtime values are marked with `\0{index}\0` in the rendered text and spliced in after.
    let mut runtime_args = Vec::new();
    let mut args = HashMap::new();

    for key in fmt.keys() {
        let expr = cel_parser::parse(key).context("failed to parse cel expression")?;
        let value = match functions::to_string(ctx, ctx.resolve(&expr)?)? {
            CompiledExpr::Constant(value) => value,
            CompiledExpr::Runtime { expr, .. } => {
                let ident = format_ident!("arg_{}", runtime_args.len());
                let marker = format!("\0{}\0", runtime_args.len());

                runtime_args.push(quote! {
                    let #ident = (|| ::core::result::Result::Ok::<_, ::tinc::__private::cel::CelError>(#expr))()
                        .map_err(|err| ::tinc::__private::ValidationError::Expression {
                            error: err.to_string().into_boxed_str(),
                            field: #field_full_name,
                            expression: #key,
                        })?
                        .to_string();
                });

                CelValue::String(marker.into())
            }
        };

        args.insert(key, value);
    }

    let rendered = fmt.with_args(&args).to_string();

    if runtime_args.is_empty() {
        return Ok(quote!(#rendered));
    }

    let parts = rendered
        .split('\0')
        .enumerate()
        .map(|(i, part)| match i % 2 {
            0 => quote!(#part),
            _ => {
                let ident = format_ident!("arg_{part}");

                quote!(&#ident)
            }
        });

    Ok(quote!({
        #(#runtime_args)*
        [#(#parts),*].concat()
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CelExpression {
    pub message: String,
    pub expression: String,
    pub jsonschemas: Vec<String>,
    pub this: Option<CelValue<'static>>,
}

#[derive(Debug, PartialEq, Clone, Default)]
pub(crate) struct CelExpressions {
    pub field: Vec<CelExpression>,
    pub map_key: Vec<CelExpression>,
    pub map_value: Vec<CelExpression>,
    pub repeated_item: Vec<CelExpression>,
}
