fn main() {
    println!("cargo:rerun-if-changed=annotations.proto");

    let mut compiler = protox::Compiler::new(["."]).expect("protox compiler");

    compiler
        .include_source_info(true)
        .include_imports(true)
        .open_file("annotations.proto")
        .unwrap_or_else(|e| panic!("failed to compile annotations.proto: {e}"));
    prost_build::Config::new()
        .compile_fds(compiler.file_descriptor_set())
        .unwrap_or_else(|e| panic!("failed to compile annotations.proto: {e}"));
}
