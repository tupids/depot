use prost::Message;
use prost_types::FileDescriptorSet;

fn main() {
    println!("cargo:rerun-if-changed=./annotations.proto");

    let descriptor_out =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("tinc.annotations.pb");

    if let Ok(pre_compiled_fd) = std::env::var("TINC_COMPILED_FD") {
        let data = std::fs::read(pre_compiled_fd).unwrap();
        prost_build::Config::new()
            .compile_fds(FileDescriptorSet::decode(data.as_slice()).unwrap())
            .unwrap_or_else(|e| panic!("Failed to compile annotations.proto: {e}"));

        std::fs::write(descriptor_out, data).unwrap();
    } else {
        let mut compiler = protox::Compiler::new(["."])
            .unwrap_or_else(|e| panic!("Failed to compile annotations.proto: {e}"));
        compiler
            .include_source_info(true)
            .include_imports(true)
            .open_file("annotations.proto")
            .unwrap_or_else(|e| panic!("Failed to compile annotations.proto: {e}"));
        // Encoded by protox itself, since prost-types drops extension options.
        std::fs::write(descriptor_out, compiler.encode_file_descriptor_set()).unwrap();
        prost_build::Config::new()
            .compile_fds(compiler.file_descriptor_set())
            .unwrap_or_else(|e| panic!("Failed to compile annotations.proto: {e}"));
    }
}
