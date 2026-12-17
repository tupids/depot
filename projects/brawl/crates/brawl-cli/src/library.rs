//! brawl's nix library, embedded in the binary and added to the store by its hash.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command as Process;

use anyhow::Context;
use include_dir::{Dir, DirEntry, include_dir};

// shortcut: stable cargo does not see a change to these files, so a local `cargo build` can keep
// an older library until a Rust file changes. The nix build always has the current one.
/// The nix library brawl is built with.
static LIBRARY: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/nix");

/// A file or a folder of the library.
pub(crate) enum Node {
    File(Vec<u8>),
    Folder(BTreeMap<String, Node>),
}

pub(crate) fn folder(dir: &Dir) -> BTreeMap<String, Node> {
    dir.entries()
        .iter()
        .map(|entry| {
            let name = entry
                .path()
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let node = match entry {
                DirEntry::Dir(dir) => Node::Folder(folder(dir)),
                DirEntry::File(file) => Node::File(file.contents().to_vec()),
            };

            (name, node)
        })
        .collect()
}

/// The library `brawl plan` hands nix: the embedded folder, and the JSON Schema of a plan it
/// reads as `schema.json`.
pub(crate) fn library() -> Node {
    let mut files = folder(&LIBRARY);
    let schema = format!("{:#}", brawl_rules::schema().as_value());
    files.insert("schema.json".into(), Node::File(schema.into_bytes()));

    Node::Folder(files)
}

/// `node` as a NAR, the archive nix hashes a folder by. Its entries are sorted by name, as nix
/// sorts them.
pub(crate) fn nar(node: &Node) -> Vec<u8> {
    fn string(out: &mut Vec<u8>, text: &[u8]) {
        out.extend_from_slice(&(text.len() as u64).to_le_bytes());
        out.extend_from_slice(text);
        out.resize(out.len().next_multiple_of(8), 0);
    }

    fn write(out: &mut Vec<u8>, node: &Node) {
        match node {
            Node::File(contents) => {
                for part in ["(", "type", "regular", "contents"] {
                    string(out, part.as_bytes());
                }

                string(out, contents);
            }
            Node::Folder(entries) => {
                for part in ["(", "type", "directory"] {
                    string(out, part.as_bytes());
                }

                for (name, child) in entries {
                    for part in ["entry", "(", "name", name, "node"] {
                        string(out, part.as_bytes());
                    }

                    write(out, child);
                    string(out, b")");
                }
            }
        }

        string(out, b")");
    }

    let mut out = Vec::new();
    string(&mut out, b"nix-archive-1");
    write(&mut out, node);

    out
}

/// Writes `node` to `path`, which has to be missing.
pub(crate) fn write_node(path: &Path, node: &Node) -> std::io::Result<()> {
    match node {
        Node::File(contents) => std::fs::write(path, contents),
        Node::Folder(entries) => {
            std::fs::create_dir(path)?;
            for (name, child) in entries {
                write_node(&path.join(name), child)?;
            }

            Ok(())
        }
    }
}

/// What `nix-store` prints, or `None` when it fails, which it has said why on standard error.
pub(crate) fn nix_store(args: &[&str]) -> anyhow::Result<Option<String>> {
    let output = Process::new("nix-store")
        .args(args)
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("cannot run nix-store")?;
    if !output.status.success() {
        return Ok(None);
    }

    let text =
        String::from_utf8(output.stdout).context("nix-store printed text that is not UTF-8")?;

    Ok(Some(text.trim().to_owned()))
}

/// The store path of `library`, whose NAR has the hash `hex`. It is added to the store only
/// when it is not there yet, so a brawl that has planned once writes nothing.
pub(crate) fn store(library: &Node, hex: &str) -> anyhow::Result<Option<String>> {
    let fixed = [
        "--print-fixed-path",
        "--recursive",
        "sha256",
        hex,
        "brawl-nix",
    ];
    let Some(path) = nix_store(&fixed)? else {
        return Ok(None);
    };

    if Path::new(&path).exists() {
        return Ok(Some(path));
    }

    // `nix-store --add-fixed` names the path after the folder it adds, so the library is
    // written as `brawl-nix` in a folder of its own. `create_dir` refuses a folder that is
    // already there, so nobody else's files are added.
    let dir = std::env::temp_dir().join(format!("brawl-{}", std::process::id()));
    std::fs::create_dir(&dir).with_context(|| format!("cannot make {}", dir.display()))?;
    let copy = dir.join("brawl-nix");
    let added = write_node(&copy, library)
        .context("cannot write brawl's nix library")
        .and_then(|()| {
            let copy = copy
                .to_str()
                .context("the folder for temporary files is not UTF-8")?;
            nix_store(&["--add-fixed", "--recursive", "sha256", copy])
        });
    let _ = std::fs::remove_dir_all(&dir);
    let Some(added) = added? else {
        return Ok(None);
    };

    anyhow::ensure!(
        added == path,
        "nix added brawl's nix library as {added}, and its hash gives {path}"
    );

    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sha2::{Digest, Sha256};

    use super::Node;

    #[test]
    fn nar_hashes_as_nix_does() {
        let sub = BTreeMap::from([("c".to_owned(), Node::File(b"hello".to_vec()))]);
        let root = Node::Folder(BTreeMap::from([
            ("a".to_owned(), Node::File(b"b".to_vec())),
            ("sub".to_owned(), Node::Folder(sub)),
        ]));
        let hex: String = Sha256::digest(super::nar(&root))
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();

        assert_eq!(
            hex,
            "27b35d036897dbac00717df1e32707fd8dff9c3e1bf0fc6d2d038e6834ce0656"
        );
    }
}
