use quote::ToTokens;
use syn::parse_quote;
use tinc_cel::{CelValue, CelValueConv};

use super::CelType;
use super::compiler::{CompileError, CompiledExpr, Compiler};
use crate::types::test_registry;

/// Resolves `expr` with `x` bound to a runtime `CelValue` named `x`.
fn compile(expr: &str) -> Result<CompiledExpr, CompileError> {
    let registry = test_registry();
    let mut compiler = Compiler::new(&registry, "");

    compiler.add_variable(
        "x",
        CompiledExpr::runtime(CelType::CelValue, parse_quote!(x)),
    );
    compiler.resolve(&cel_parser::parse(expr).unwrap())
}

fn constant(expr: &str) -> CelValue<'static> {
    match compile(expr) {
        Ok(CompiledExpr::Constant(value)) => value,
        other => panic!("{expr} did not fold: {other:?}"),
    }
}

fn runtime(expr: &str) -> String {
    match compile(expr) {
        Ok(CompiledExpr::Runtime { expr, .. }) => {
            expr.to_token_stream().to_string().replace(' ', "")
        }
        other => panic!("{expr} folded: {other:?}"),
    }
}

#[test]
fn folds_constants() {
    let cases: &[(&str, CelValue)] = &[
        ("1 + 2 * 3", 7i64.conv()),
        ("10 - 4", 6i64.conv()),
        ("7 % 4", 3i64.conv()),
        ("'a' + 'b'", CelValue::String("ab".to_owned().into())),
        ("1 < 2 && 2 <= 2", true.conv()),
        ("1 in [1, 2]", true.conv()),
        ("!false", true.conv()),
        ("-(5)", (-5i64).conv()),
        ("true ? 1 : 2", 1i64.conv()),
        ("{'a': 1}.a", 1i64.conv()),
        ("[1, 2][1]", 2i64.conv()),
        ("'a@example.com'.isEmail()", true.conv()),
        ("'127.0.0.1'.isIpv4()", true.conv()),
        ("'hello'.startsWith('he')", true.conv()),
        ("'hello'.endsWith('lo')", true.conv()),
        ("'hello'.matches('^h')", true.conv()),
        ("'hello'.size()", 5u64.conv()),
        ("[1, 2].contains(2)", true.conv()),
        ("'12'.int()", 12i64.conv()),
        ("1.string()", CelValue::String("1".to_owned().into())),
        ("[1, 2, 3].all(i, i > 0)", true.conv()),
        ("[1, 2, 3].exists(i, i > 2)", true.conv()),
        ("[1, 2, 3].existsOne(i, i > 1)", false.conv()),
        (
            "[1, 2, 3].filter(i, i > 1)",
            CelValue::List([2i64.conv(), 3i64.conv()].into()),
        ),
        (
            "[1, 2].map(i, i * 2)",
            CelValue::List([2i64.conv(), 4i64.conv()].into()),
        ),
        ("{'a': 1}.all(k, k == 'a')", true.conv()),
        ("has(x)", true.conv()),
        ("has(y)", false.conv()),
    ];

    for (expr, expected) in cases {
        assert_eq!(&constant(expr), expected, "{expr}");
    }
}

#[test]
fn constant_side_settles_logic() {
    assert_eq!(constant("false && x"), false.conv());
    assert_eq!(constant("true || x"), true.conv());
    assert_eq!(runtime("true && x"), "::tinc::__private::cel::to_bool(x)");
    assert_eq!(runtime("x || false"), "::tinc::__private::cel::to_bool(x)");
}

#[test]
fn runtime_calls_keep_operand_order() {
    assert!(runtime("x - 1").starts_with("::tinc::__private::cel::CelValue::cel_sub(x,"));
    assert!(runtime("1 / x").ends_with(",x)?"));
    assert!(runtime("x < 2").starts_with("::tinc::__private::cel::CelValue::cel_lt(x,"));
}

#[test]
fn runtime_function_calls() {
    assert_eq!(
        runtime("x.isUuid()"),
        "::tinc::__private::cel::CelValue::cel_is_uuid(x)?"
    );
    assert!(
        runtime("x.all(i, i > 1)")
            .starts_with("::tinc::__private::cel::CelValue::cel_all(x,|item|")
    );
    assert!(runtime("x.matches('a+')").contains("LazyLock"));
    assert!(runtime("[1, x].size()").contains("cel_size"));
    assert!(runtime("dyn(1)").contains("NumberTy::I64(1i64)"));
    assert!(runtime("{'a': x}").contains("CelValue::Map("));
}

#[test]
fn errors() {
    let syntax = |expr: &str| match compile(expr) {
        Err(CompileError::InvalidSyntax { message, .. }) => message,
        other => panic!("{expr}: {other:?}"),
    };

    assert_eq!(syntax("'a'.size(1)"), "takes no arguments");
    assert_eq!(syntax("'a'.startsWith()"), "takes exactly one argument");
    assert_eq!(syntax("size()"), "missing this");
    assert_eq!(
        syntax("'a'.matches(x)"),
        "regex must be known at compile time string"
    );
    assert_eq!(syntax("'a'.matches('(')").split(' ').next(), Some("bad"));
    assert_eq!(
        syntax("[1].all(1, true)"),
        "expected an identifier and an expression"
    );
    assert_eq!(
        syntax("1.enum()"),
        "unable to determine enum type, try providing an explicit path"
    );
    assert!(matches!(
        compile("nope()"),
        Err(CompileError::FunctionNotFound(_))
    ));
    assert!(matches!(
        compile("y"),
        Err(CompileError::VariableNotFound(_))
    ));
    assert!(matches!(
        compile("1.all(i, true)"),
        Err(CompileError::TypeConversion { .. })
    ));
    assert!(matches!(
        compile("1 + 'a'"),
        Err(CompileError::TypeConversion { .. })
    ));
}
