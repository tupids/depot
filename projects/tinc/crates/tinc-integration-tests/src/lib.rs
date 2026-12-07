#![cfg(test)]

mod advanced_service;
mod bool_expressions;
mod bytes_service;
mod cel_access;
mod cel_functions;
mod errors;
mod expressions;
mod flattened;
mod floats;
mod message_cel;
mod nested;
mod oneof;
mod optional_fields;
mod recursive;
mod renamed;
mod sfixed_sint;
mod simple;
mod simple_enum;
mod simple_service;
mod visibility;
mod well_known;
mod well_known_path;

use tinc::__private::{
    TincValidate, Tracker, TrackerDeserializer, TrackerSharedState, deserialize_tracker_target,
};

/// Deserializes `json` into a `T` and validates it, as a JSON request body is.
fn deserialize<T>(json: &str) -> (TrackerSharedState, T, T::Tracker)
where
    T: TincValidate + Default,
    T::Tracker: Default
        + Tracker<Target = T>
        + for<'de> TrackerDeserializer<'de>
        + tinc::__private::TrackerWrapper,
{
    let mut message = T::default();
    let mut tracker = T::Tracker::default();
    let mut state = TrackerSharedState::default();
    let mut de = serde_json::Deserializer::from_str(json);
    deserialize_tracker_target(&mut state, &mut de, &mut tracker, &mut message).unwrap();
    state.in_scope(|| message.validate(Some(&tracker)).unwrap());
    (state, message, tracker)
}
