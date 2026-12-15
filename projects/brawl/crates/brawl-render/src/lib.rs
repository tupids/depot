//! How the `brawl` command shows step graphs: the diff of two, and a drawing of one.

use brawl_rules::plan::Vault;

pub mod diff;
pub mod draw;

#[cfg(test)]
mod tests;

/// A secret by its vault and key, as `repo/github-app`.
pub(crate) fn vault_label(vault: &Vault, key: &str) -> String {
    match vault {
        Vault::Project => format!("project/{key}"),
        Vault::Repo => format!("repo/{key}"),
        Vault::Custom { name } => format!("{name}/{key}"),
    }
}
