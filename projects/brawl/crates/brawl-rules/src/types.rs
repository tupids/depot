//! The types a rule declares its outputs and dispatch fields with.
//!
//! A type says the shape of a value and nothing more. A constraint such as
//! a pattern is a field of the dispatch field that needs it.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Type {
    String,
    Int,
    Number,
    Bool,
    /// A file brawl stores and hands to every step that reads it.
    Path,

    #[schemars(extend("x-params" = ["values"]))]
    Enum {
        #[schemars(extend("x-view" = "values"))]
        values: Vec<String>,
    },

    #[schemars(extend("x-params" = ["of"]))]
    List {
        #[schemars(extend("x-view" = "item"))]
        of: Box<Type>,
    },

    #[schemars(extend("x-params" = ["of"]))]
    Attrs {
        of: Box<Type>,
    },

    /// The union of `none` and `some`.
    #[schemars(extend("x-params" = ["of"]))]
    Optional {
        #[schemars(extend("x-view" = {"arm": "some", "with": ["none"]}))]
        of: Box<Type>,
    },

    #[schemars(extend("x-params" = ["fields"]))]
    Record {
        #[schemars(extend("x-view" = "flat"))]
        fields: BTreeMap<String, Type>,
    },

    /// One of several values, each under the name of its arm.
    #[schemars(extend("x-params" = ["arms"]))]
    Union {
        #[schemars(extend("x-view" = "arms"))]
        arms: BTreeMap<String, Type>,
    },
}
