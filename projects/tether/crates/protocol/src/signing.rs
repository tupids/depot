use rkyv::{Archive, Deserialize, Serialize};

/// tetherd's Apple account, which signs apps for iPhones. tetherd keeps the
/// account's session and never the password.
#[derive(Clone, Debug, PartialEq, Archive, Serialize, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub enum Signing {
    /// `error` is why the last sign-in failed or the session ended.
    SignedOut { error: Option<String> },
    SigningIn { email: String },
    /// Apple sent a code to the account's devices, or by text to `texted`.
    /// Without `pending` no code is on its way, and the user picks where one
    /// goes. `error` is why the last code was refused.
    Code {
        email: String,
        pending: bool,
        texted: Option<Phone>,
        phones: Vec<Phone>,
        error: Option<String>,
    },
    /// `team` is None while the account has several and none is picked.
    SignedIn {
        email: String,
        teams: Vec<Team>,
        team: Option<String>,
    },
}

/// A trusted phone number Apple can text a code to.
#[derive(Clone, Debug, PartialEq, Archive, Serialize, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct Phone {
    pub id: u32,
    /// As Apple shows it, with all but the last digits hidden.
    pub number: String,
}

#[derive(Clone, Debug, PartialEq, Archive, Serialize, Deserialize)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct Team {
    pub id: String,
    pub name: String,
}
