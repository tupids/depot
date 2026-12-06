//! An app's container, reached through house_arrest. The phone opens it only
//! for an app signed for development, as Xcode installs one.

use android::data::{Kind, Store};
use async_trait::async_trait;
use ios::idevice::afc::AfcClient;
use ios::idevice::house_arrest::HouseArrestClient;
use plist::Value;

use super::Iphone;
use super::apps::text;
use super::files::{names, read_file};
use crate::views::data::Data;

const HOUSE_ARREST: &str = "com.apple.mobile.house_arrest";
/// The folders below the container's top searched for stores. Apps rarely
/// keep one deeper.
const DEPTH: usize = 4;
const DATABASES: [&str; 3] = [".sqlite", ".sqlite3", ".db"];

fn failed(error: impl std::fmt::Display) -> String {
    format!("database failed: {error}")
}

/// True if `name`, a path the address carries, stays inside the container.
fn valid(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('/') && !name.split('/').any(|part| part == "..")
}

impl Iphone {
    async fn container(&self, app: &str) -> Result<AfcClient, String> {
        HouseArrestClient::new(self.service(HOUSE_ARREST).await?)
            .vend_container(app)
            .await
            .map_err(|error| {
                failed(format!(
                    "{error}. Only an app built for development can be opened"
                ))
            })
    }
}

#[async_trait(?Send)]
impl Data for Iphone {
    async fn user_apps(&self) -> Result<Vec<String>, String> {
        Ok(self
            .browse()
            .await?
            .iter()
            .filter(|app| text(app, "ApplicationType") == Some("User"))
            .filter_map(|app| text(app, "CFBundleIdentifier"))
            .map(str::to_owned)
            .collect())
    }

    async fn stores(&self, app: &str) -> Result<Vec<Store>, String> {
        let mut afc = self.container(app).await?;
        let mut stores = Vec::new();
        let mut folders = vec![("Documents".to_owned(), 0), ("Library".to_owned(), 0)];

        while let Some((folder, depth)) = folders.pop() {
            // A folder the app has not made is left out.
            let Ok(listed) = names(&mut afc, &format!("/{folder}")).await else {
                continue;
            };

            for name in listed {
                let path = format!("{folder}/{name}");
                let Ok(info) = afc.get_file_info(format!("/{path}")).await else {
                    continue;
                };

                if info.st_ifmt == "S_IFDIR" {
                    if depth < DEPTH && path != "Library/Caches" {
                        folders.push((path, depth + 1));
                    }

                    continue;
                }

                let kind = if DATABASES.iter().any(|end| name.ends_with(end)) {
                    Kind::Database
                } else if folder == "Library/Preferences" && name.ends_with(".plist") {
                    Kind::Preferences
                } else {
                    continue;
                };

                stores.push(Store { kind, name: path });
            }
        }

        stores.sort_by(|one, other| one.name.cmp(&other.name));

        Ok(stores)
    }

    // shortcut: read-only, as on Android (crates/android/src/data.rs).
    async fn query(
        &self,
        app: &str,
        database: &str,
        sql: &str,
    ) -> Result<Vec<Vec<String>>, String> {
        if !valid(database) {
            return Err(failed("invalid database name"));
        }

        let mut afc = self.container(app).await?;
        let file = read_file(&mut afc, &format!("/{database}")).await?;
        // The write-ahead log holds changes not yet checkpointed into the file.
        let wal = read_file(&mut afc, &format!("/{database}-wal"))
            .await
            .unwrap_or_default();

        android::data::ask(android::data::with_wal(file, &wal), sql)
            .map_err(|error| format!("{error:#}"))
    }

    async fn preferences(&self, app: &str, file: &str) -> Result<Vec<Vec<String>>, String> {
        if !valid(file) {
            return Err(failed("invalid preferences file name"));
        }

        let mut afc = self.container(app).await?;
        let read = read_file(&mut afc, &format!("/{file}")).await?;
        let Value::Dictionary(entries) = plist::from_bytes(&read).map_err(failed)? else {
            return Err(failed("the preferences are not a dictionary"));
        };
        let head = ["Name", "Type", "Value"].map(str::to_owned).to_vec();
        let rows = entries
            .into_iter()
            .map(|(name, value)| vec![name, kind(&value).to_owned(), shown(&value)]);

        Ok(std::iter::once(head).chain(rows).collect())
    }
}

/// The type as a plist names it.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Array(_) => "array",
        Value::Dictionary(_) => "dict",
        Value::Boolean(_) => "bool",
        Value::Data(_) => "data",
        Value::Date(_) => "date",
        Value::Real(_) => "real",
        Value::Integer(_) => "integer",
        Value::String(_) => "string",
        Value::Uid(_) => "uid",
        _ => "unknown",
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(shown).collect::<Vec<_>>().join(", ")
        ),
        Value::Dictionary(entries) => format!(
            "{{{}}}",
            entries
                .iter()
                .map(|(name, value)| format!("{name}: {}", shown(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Boolean(on) => on.to_string(),
        Value::Data(bytes) => format!("{} bytes", bytes.len()),
        Value::Date(date) => date.to_xml_format(),
        Value::Real(number) => number.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Uid(uid) => uid.get().to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_stays_in_the_container() {
        assert!(valid("Documents/app.sqlite"));
        assert!(!valid("/etc/passwd"));
        assert!(!valid("Documents/../../x.db"));
        assert!(!valid(""));
    }

    #[test]
    fn a_preference_is_shown_as_text() {
        let value = Value::Array(vec![Value::from("a"), Value::from(true)]);

        assert_eq!(shown(&value), "[a, true]");
        assert_eq!(kind(&value), "array");
    }
}
