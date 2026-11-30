// SPDX-License-Identifier: GPL-3.0-only

//! Files' and folders' icons from the vscode-icons pack, the one Troy's
//! editor shows: its own SVGs and its own map of names, extensions and
//! language ids to them (`dist/src/vsicons-icon-theme.json` in the pack's
//! release), looked up the way VS Code does. The pack is wherever
//! `CABIN_FILE_ICONS` says (the package's wrapper sets it; dev: run-dev.env).

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

use cosmic::widget::svg;

use super::fs::Entry;

struct Pack {
    icons: PathBuf,
    /// Icon id to its SVG's file name.
    files: HashMap<String, String>,
    file_names: HashMap<String, String>,
    file_extensions: HashMap<String, String>,
    folder_names: HashMap<String, String>,
    language_ids: HashMap<String, String>,
    file: String,
    folder: String,
}

static PACK: OnceLock<Option<Pack>> = OnceLock::new();

/// Reads the pack's map (a few ms; done once, off the UI thread at start).
pub fn load() {
    PACK.get_or_init(|| {
        let root = PathBuf::from(std::env::var_os("CABIN_FILE_ICONS")?);
        let text = std::fs::read_to_string(root.join("dist/src/vsicons-icon-theme.json"))
            .map_err(|err| tracing::warn!("files: no vscode-icons map in {}: {err}", root.display()))
            .ok()?;
        let theme: serde_json::Value = serde_json::from_str(&text).ok()?;
        let map = |key: &str| -> HashMap<String, String> {
            theme[key]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, v)| Some((k.to_lowercase(), v.as_str()?.to_owned())))
                        .collect()
                })
                .unwrap_or_default()
        };
        let files = theme["iconDefinitions"]
            .as_object()?
            .iter()
            .filter_map(|(id, def)| {
                let path = def["iconPath"].as_str()?;
                Some((id.clone(), path.rsplit('/').next()?.to_owned()))
            })
            .collect();
        Some(Pack {
            icons: root.join("icons"),
            files,
            file_names: map("fileNames"),
            file_extensions: map("fileExtensions"),
            folder_names: map("folderNames"),
            language_ids: map("languageIds"),
            file: theme["file"].as_str().unwrap_or("_file").to_owned(),
            folder: theme["folder"].as_str().unwrap_or("_folder").to_owned(),
        })
    });
}

/// VS Code's own languages (its built-in extensions name them), by
/// extension or by whole name: the pack maps most everyday files through
/// these (Rust, shell, Markdown…), not through their extensions.
const LANGUAGES: &[(&str, &[&str])] = &[
    ("rust", &["rs"]),
    ("shellscript", &["sh", "bash", "zsh", "ksh", ".bashrc", ".zshrc", ".profile", ".bash_profile", ".bash_logout"]),
    ("javascript", &["js", "mjs", "cjs"]),
    ("typescript", &["ts", "mts", "cts"]),
    ("typescriptreact", &["tsx"]),
    ("javascriptreact", &["jsx"]),
    ("markdown", &["md", "markdown"]),
    ("toml", &["toml"]),
    ("json", &["json", "jsonl"]),
    ("jsonc", &["jsonc"]),
    ("yaml", &["yml", "yaml"]),
    ("python", &["py", "pyi", "pyw"]),
    ("c", &["c", "h"]),
    ("cpp", &["cpp", "cc", "cxx", "hpp", "hh", "hxx"]),
    ("csharp", &["cs"]),
    ("go", &["go"]),
    ("html", &["html", "htm", "xhtml"]),
    ("css", &["css"]),
    ("scss", &["scss"]),
    ("less", &["less"]),
    ("xml", &["xml", "xsd", "xsl", "plist"]),
    ("java", &["java"]),
    ("lua", &["lua"]),
    ("ruby", &["rb"]),
    ("php", &["php"]),
    ("sql", &["sql"]),
    ("makefile", &["mk", "makefile", "gnumakefile"]),
    ("dockerfile", &["dockerfile", "containerfile"]),
    ("ini", &["ini"]),
    ("properties", &["conf", "cfg", "properties"]),
    ("diff", &["diff"]),
    ("log", &["log"]),
    ("plaintext", &["txt"]),
    ("nix", &["nix"]),
    ("dotenv", &["env", ".env"]),
    ("powershell", &["ps1", "psm1"]),
    ("bat", &["bat", "cmd"]),
    ("perl", &["pl", "pm"]),
    ("r", &["r"]),
    ("swift", &["swift"]),
    ("kotlin", &["kt", "kts"]),
    ("dart", &["dart"]),
    ("haskell", &["hs"]),
    ("elixir", &["ex", "exs"]),
    ("erlang", &["erl"]),
    ("clojure", &["clj", "cljs", "edn"]),
    ("scala", &["scala"]),
    ("groovy", &["groovy", "gradle"]),
    ("vue", &["vue"]),
    ("svelte", &["svelte"]),
    ("zig", &["zig"]),
    ("ocaml", &["ml", "mli"]),
    ("latex", &["tex"]),
    ("bibtex", &["bib"]),
    ("csv", &["csv"]),
    ("meson", &["meson.build"]),
    ("cmake", &["cmake", "cmakelists.txt"]),
    ("glsl", &["glsl", "vert", "frag"]),
    ("wgsl", &["wgsl"]),
    ("nushell", &["nu"]),
    ("terraform", &["tf"]),
    ("hcl", &["hcl"]),
    ("graphql", &["graphql", "gql"]),
    ("proto", &["proto"]),
    ("qml", &["qml"]),
];

fn language(key: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .find(|(_, keys)| keys.contains(&key))
        .map(|(language, _)| *language)
}

impl Pack {
    /// The icon id VS Code would pick: the whole name, then the longest
    /// extension ("test.ts" before "ts"), then the language, then a kind of
    /// file by its type, then the plain file.
    fn file_id(&self, name: &str, mime: &str) -> &str {
        if let Some(id) = self.file_names.get(name) {
            return id;
        }
        for (i, _) in name.match_indices('.') {
            if let Some(id) = self.file_extensions.get(&name[i + 1..]) {
                return id;
            }
        }
        let extension = name.rsplit_once('.').map(|(_, e)| e);
        let by_language = language(name)
            .or_else(|| extension.and_then(language))
            .and_then(|l| self.language_ids.get(l));
        if let Some(id) = by_language {
            return id;
        }
        let by_type = match mime.split('/').next() {
            Some("image") => "_f_image",
            Some("video") => "_f_video",
            Some("audio") => "_f_audio",
            Some("text") => "_f_text",
            _ if mime == "application/pdf" => "_f_pdf",
            _ => "",
        };
        if self.files.contains_key(by_type) {
            return by_type;
        }
        &self.file
    }

    fn id(&self, entry: &Entry) -> &str {
        let name = entry.name.to_lowercase();
        if entry.dir {
            self.folder_names.get(&name).unwrap_or(&self.folder)
        } else {
            self.file_id(&name, entry.mime)
        }
    }
}

/// An entry's icon, once the pack is read (none before, or without a pack:
/// the glyphs stand in).
pub fn icon(entry: &Entry) -> Option<svg::Handle> {
    static HANDLES: Mutex<Option<HashMap<String, svg::Handle>>> = Mutex::new(None);
    let pack = PACK.get()?.as_ref()?;
    let id = pack.id(entry);
    // The pack's plain page where the glyphs know better (a disc, a disk
    // image, an AppImage, a package, an archive): the glyph.
    let specific = ["disc", "device-floppy", "app-window", "package", "stack-2", "archive", "file-zip"];
    if id == pack.file && specific.contains(&super::mime::look(entry.mime).icon) {
        return None;
    }
    let file = pack.files.get(id)?;
    let mut handles = HANDLES.lock().ok()?;
    Some(
        handles
            .get_or_insert_default()
            .entry(file.clone())
            .or_insert_with(|| svg::Handle::from_path(pack.icons.join(file)))
            .clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack() -> Pack {
        let map = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        Pack {
            icons: PathBuf::new(),
            files: map(&[("_f_image", "file_type_image.svg"), ("_f_text", "file_type_text.svg")]),
            file_names: map(&[("flake.lock", "_f_nix")]),
            file_extensions: map(&[("test.ts", "_f_testts"), ("png", "_f_image")]),
            folder_names: map(&[("src", "_fd_src")]),
            language_ids: map(&[("rust", "_f_rust"), ("typescript", "_f_typescript"), ("dotenv", "_f_dotenv")]),
            file: "_file".into(),
            folder: "_folder".into(),
        }
    }

    #[test]
    fn names_then_extensions_then_languages() {
        let pack = pack();
        assert_eq!(pack.file_id("flake.lock", "text/plain"), "_f_nix");
        assert_eq!(pack.file_id("app.test.ts", "text/plain"), "_f_testts");
        assert_eq!(pack.file_id("main.ts", "text/plain"), "_f_typescript");
        assert_eq!(pack.file_id("main.rs", "text/rust"), "_f_rust");
        assert_eq!(pack.file_id(".env", "text/plain"), "_f_dotenv");
        assert_eq!(pack.file_id("run-dev.env", "text/plain"), "_f_dotenv");
        assert_eq!(pack.file_id("photo.jpeg", "image/jpeg"), "_f_image");
        assert_eq!(pack.file_id("notes", "text/plain"), "_f_text");
        assert_eq!(pack.file_id("blob", "application/octet-stream"), "_file");
    }
}
