use std::path::{Component, Path, PathBuf};

/// `path` relative to `base`, using `..` where it lies outside.
pub(crate) fn relative(base: &Path, path: &Path) -> String {
    let base: Vec<Component> = base.components().collect();
    let path: Vec<Component> = path.components().collect();
    let shared = base
        .iter()
        .zip(&path)
        .take_while(|(left, right)| left == right)
        .count();
    let mut result = PathBuf::new();

    for _ in shared..base.len() {
        result.push("..");
    }

    for component in &path[shared..] {
        result.push(component);
    }

    if result.as_os_str().is_empty() {
        ".".to_string()
    } else {
        result.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative(Path::new("/ws"), Path::new("/ws/crates/a")),
            "crates/a"
        );
        assert_eq!(relative(Path::new("/ws"), Path::new("/ws")), ".");
        assert_eq!(
            relative(Path::new("/ws/a"), Path::new("/ws/b/src")),
            "../b/src"
        );
    }
}
