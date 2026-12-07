pub mod const_macros;
pub mod wrapper;

pub use tinc_cel as cel;
pub use tinc_proc_macro::Tracker;

mod containers;
mod error;
mod http;
mod identifier;
mod leaf;
mod oneof;
mod tracker;
mod validation;
mod well_known;

pub use containers::*;
pub use error::*;
pub use http::*;
pub use identifier::*;
pub use leaf::*;
pub use oneof::*;
pub use tracker::*;
pub use validation::*;
pub use well_known::*;

#[macro_export]
#[doc(hidden)]
macro_rules! __tinc_field_from_str {
    (
        $s:expr,
        $($literal:literal => $expr:expr),*
        $(,flattened: [$($ident:ident),*$(,)?])?
        $(,)?
    ) => {
        match $s {
            $($literal => Ok($expr),)*
            _ => {
                $($(
                    if let Ok(result) = ::core::str::FromStr::from_str($s) {
                        return Ok(Self::$ident(result));
                    }
                )*)?

                Err(())
            },
        }
    };
}

#[inline(always)]
pub fn tracker_allow_duplicates<T: Tracker>(tracker: Option<&T>) -> bool {
    tracker.is_none_or(|tracker| tracker.allow_duplicates())
}

#[inline(always)]
pub fn serde_ser_skip_default<T: Default + PartialEq>(value: &T) -> bool {
    value == &T::default()
}

pub fn deserialize_tracker_target<'de, D, T>(
    state: &mut TrackerSharedState,
    de: D,
    tracker: &mut T,
    target: &mut T::Target,
) -> Result<(), D::Error>
where
    D: serde::Deserializer<'de>,
    T: TrackerDeserializer<'de>,
{
    tinc_cel::CelMode::Serde.set();
    state.in_scope(|| {
        <T as TrackerDeserializer>::deserialize(
            tracker,
            target,
            SerdeDeserializer(wrapper::DeserializerWrapper::new(de)),
        )
    })
}
