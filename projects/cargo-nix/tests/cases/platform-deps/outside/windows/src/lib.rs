// Compiling this anywhere but Windows means a platform-specific dependency
// leaked into the build.
#[cfg(not(windows))]
compile_error!("only for Windows");
