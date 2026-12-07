fn main() {
    let mut config = tinc_build::Config::new();
    config
        .btree_map(".")
        .float_with_non_finite_vals(".floats.FloatMessageWithNonFinite")
        .float_with_non_finite_vals(
            ".floats.FloatMessageWithSomeNonFinite.f32_with_non_finite_serializer",
        )
        .float_with_non_finite_vals(
            ".floats.FloatMessageWithSomeNonFinite.f64_with_non_finite_serializer",
        )
        .float_with_non_finite_vals(".expressions.FloatExpressions")
        .float_with_non_finite_vals(".expressions.DoubleExpressions");

    let mut protos: Vec<_> = std::fs::read_dir("pb")
        .expect("pb directory")
        .map(|entry| entry.expect("pb entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "proto"))
        .collect();
    protos.sort();
    config.compile_protos(&protos, &["pb"]).unwrap();
}
