//! The functions of a rule, and what each is handed.
//!
//! The nix library calls a function such as `{ event }: { pr =
//! event.number; }` with a stand-in for each argument, so the plan holds
//! what it returns with a `$ref` for each value it read. The schema says
//! what to hand it under `x-args`, or `x-arg` for a function of one value.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};

use crate::builtin::State;
use crate::expr::Special;
use crate::plan::{Node, Secret, Vault};
use crate::types::Type;

/// What a function that is handed `A` returns.
pub struct Function<A, R>(pub R, PhantomData<fn(A)>);

impl<A, R: fmt::Debug> fmt::Debug for Function<A, R> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<A, R: Default> Default for Function<A, R> {
    fn default() -> Self {
        Function(R::default(), PhantomData)
    }
}

impl<'de, A, R: Deserialize<'de>> Deserialize<'de> for Function<A, R> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        R::deserialize(deserializer).map(|returns| Function(returns, PhantomData))
    }
}

impl<A: JsonSchema, R: JsonSchema> JsonSchema for Function<A, R> {
    fn schema_name() -> Cow<'static, str> {
        format!("Function_{}_{}", A::schema_name(), R::schema_name()).into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let mut schema = generator.subschema_for::<R>();
        schema.insert(
            "x-args".to_owned(),
            generator.subschema_for::<A>().to_value(),
        );

        schema
    }
}

/// The one value a function is handed, and the name a reference to it
/// starts with.
pub trait Bound: JsonSchema {
    const NAME: &'static str;
}

/// What a function of the one value `A` returns, as in `prev: step { … }`.
pub struct Given<A, R>(pub R, PhantomData<fn(A)>);

impl<A, R: fmt::Debug> fmt::Debug for Given<A, R> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<A, R: Default> Default for Given<A, R> {
    fn default() -> Self {
        Given(R::default(), PhantomData)
    }
}

impl<'de, A, R: Deserialize<'de>> Deserialize<'de> for Given<A, R> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        R::deserialize(deserializer).map(|returns| Given(returns, PhantomData))
    }
}

impl<A: Bound, R: JsonSchema> JsonSchema for Given<A, R> {
    fn schema_name() -> Cow<'static, str> {
        format!("Given_{}_{}", A::schema_name(), R::schema_name()).into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let mut schema = generator.subschema_for::<R>();
        let arg = generator.subschema_for::<A>().to_value();
        schema.insert("x-arg".to_owned(), serde_json::json!({ A::NAME: arg }));

        schema
    }
}

/// A value for each system a step runs on. The nix library calls a
/// function such as `{ system }:` once for each.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct PerSystem<R>(pub BTreeMap<String, R>);

impl<R: JsonSchema> JsonSchema for PerSystem<R> {
    fn schema_name() -> Cow<'static, str> {
        format!("PerSystem_{}", R::schema_name()).into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "additionalProperties": generator.subschema_for::<R>(),
            "x-per-system": true,
        })
    }
}

/// What the rules of a project are written with: a function for each kind
/// of step and special value, for each type under `types`, and for each
/// kind of secret under `secret`.
pub struct Kit;

impl JsonSchema for Kit {
    fn schema_name() -> Cow<'static, str> {
        "Kit".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "x-make": [
                generator.subschema_for::<Node>(),
                generator.subschema_for::<Special>(),
            ],
            "x-define": "define",
            "properties": {
                "types": {
                    "x-make": [generator.subschema_for::<Type>()],
                },
                "secret": {
                    "x-make": [generator.subschema_for::<Secret>()],
                },
                "vaults": {
                    "x-make": [generator.subschema_for::<Vault>()],
                },
            },
        })
    }
}

/// Every secret a project declares, by name.
pub struct Handles;

impl JsonSchema for Handles {
    fn schema_name() -> Cow<'static, str> {
        "Handles".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "object",
            "x-make-each": [generator.subschema_for::<Special>()],
        })
    }
}

/// An argument that refers to a part of the rules themselves, such as the
/// steps of a job.
macro_rules! declared {
    ($(#[$doc:meta])* $name:ident = $at:tt) => {
        $(#[$doc])*
        #[derive(JsonSchema)]
        #[schemars(extend("x-declared" = $at))]
        pub struct $name {}
    };
}

declared!(
    /// What started the job, with the fields of the job's one trigger.
    Event = ["job", "on"]
);

declared!(
    /// The steps of the job, by name.
    JobSteps = ["job", "steps"]
);

declared!(
    /// The steps next to the one a value is in, by name.
    OwnSteps = ["self"]
);

declared!(
    /// What `create` or `update` wrote when the resource was last applied.
    Prev = ["resource"]
);

impl Bound for Prev {
    const NAME: &'static str = "prev";
}

declared!(
    /// The commands of a `together` that have an `id`, by it.
    Inner = ["together", "commands"]
);

impl Bound for Inner {
    const NAME: &'static str = "self";
}

/// One element of the list an `each` goes over.
pub struct Item;

impl JsonSchema for Item {
    fn schema_name() -> Cow<'static, str> {
        "Item".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "x-declared": ["each", "over"], "x-item": true })
    }
}

impl Bound for Item {
    const NAME: &'static str = "item";
}

/// The state of the step a `follow` follows, or of each of them by name.
/// It is a union with an arm for each [`State`].
pub struct Followed;

impl JsonSchema for Followed {
    fn schema_name() -> Cow<'static, str> {
        "Followed".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "x-declared": ["follow", "of"],
            "x-union": generator.subschema_for::<State>(),
        })
    }
}

impl Bound for Followed {
    const NAME: &'static str = "state";
}

#[derive(JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct JobArgs {
    pub event: Event,
    pub steps: OwnSteps,
    pub secrets: Handles,
}

/// What the `require` of a pull request job is handed.
#[derive(JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GateArgs {
    pub event: Event,
    pub steps: JobSteps,
}
