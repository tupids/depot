use std::cell::RefCell;
use std::fmt::{Debug, Write};
use std::marker::PhantomData;
use std::thread::LocalKey;

type PathBuffer = RefCell<Vec<PathItem>>;

thread_local! {
    static SERDE_PATH_BUFFER: PathBuffer = const { RefCell::new(Vec::new()) };
    static PROTO_PATH_BUFFER: PathBuffer = const { RefCell::new(Vec::new()) };
    static STATE: RefCell<Option<InternalTrackerState>> = const { RefCell::new(None) };
}

enum PathItem {
    Field(&'static str),
    Index(usize),
    Key(&'static dyn Debug),
}

/// Keeps one segment on the current path until dropped. The segment may borrow for `'a`, and the
/// token cannot outlive that borrow or leave the thread.
pub struct PathToken<'a> {
    buffer: &'static LocalKey<PathBuffer>,
    previous: Option<PathItem>,
    _marker: PhantomData<(&'a (), *const ())>,
}

impl<'a> PathToken<'a> {
    fn push(buffer: &'static LocalKey<PathBuffer>, item: PathItem) -> Self {
        buffer.with_borrow_mut(|items| items.push(item));
        Self {
            buffer,
            previous: None,
            _marker: PhantomData,
        }
    }

    fn field(buffer: &'static LocalKey<PathBuffer>, field: &'a str) -> Self {
        // SAFETY: the token borrows `field` for `'a` and pops it on drop, so the buffer never holds
        // it past its lifetime. The buffer is private to this module.
        let field = unsafe { std::mem::transmute::<&'a str, &'static str>(field) };

        Self::push(buffer, PathItem::Field(field))
    }

    fn key(buffer: &'static LocalKey<PathBuffer>, key: &'a dyn Debug) -> Self {
        // SAFETY: as in `field`, the token pops the key before `'a` ends.
        let key = unsafe { std::mem::transmute::<&'a dyn Debug, &'static dyn Debug>(key) };

        Self::push(buffer, PathItem::Key(key))
    }
}

impl Drop for PathToken<'_> {
    fn drop(&mut self) {
        self.buffer.with_borrow_mut(|items| {
            items.pop();
            items.extend(self.previous.take());
        });
    }
}

fn format_path(buffer: &'static LocalKey<PathBuffer>) -> String {
    buffer.with_borrow(|items| {
        let mut path = String::new();
        let mut first_field = true;

        for item in items {
            match item {
                PathItem::Field(field) => {
                    if !std::mem::take(&mut first_field) {
                        path.push('.');
                    }

                    path.push_str(field);
                }
                PathItem::Index(index) => write!(path, "[{index}]").unwrap(),
                PathItem::Key(key) => write!(path, "[{key:?}]").unwrap(),
            }
        }

        path
    })
}

macro_rules! path_tokens {
    ($($(#[$doc:meta])* $name:ident => $buffer:ident),*) => {$(
        $(#[$doc])*
        pub struct $name;

        impl $name {
            pub fn push_field(field: &str) -> PathToken<'_> {
                PathToken::field(&$buffer, field)
            }

            pub fn push_index(index: usize) -> PathToken<'static> {
                PathToken::push(&$buffer, PathItem::Index(index))
            }

            pub fn push_key(key: &dyn Debug) -> PathToken<'_> {
                PathToken::key(&$buffer, key)
            }

            /// Swaps the last segment for `field` until the token drops.
            pub fn replace_field(field: &str) -> PathToken<'_> {
                let previous = $buffer.with_borrow_mut(Vec::pop);

                PathToken {
                    previous,
                    ..PathToken::field(&$buffer, field)
                }
            }

            pub fn current_path() -> String {
                format_path(&$buffer)
            }
        }
    )*};
}

path_tokens!(
    /// The path in JSON field names, for errors while deserializing.
    SerdePathToken => SERDE_PATH_BUFFER,
    /// The path in proto field names, for errors while validating a message from gRPC.
    ProtoPathToken => PROTO_PATH_BUFFER
);

struct InternalTrackerState {
    irrecoverable: bool,
    unwinding: bool,
    inner: TrackerSharedState,
}

/// Records `error` and says whether deserialization can go on. It stops when the input can no
/// longer be followed, when an earlier error already stopped it, or on a fatal error in fail-fast
/// mode. Outside a tracking scope every fatal error stops it.
fn report(error: TrackedError) -> bool {
    STATE.with_borrow_mut(|state| {
        let Some(state) = state else {
            return !error.fatal;
        };

        if state.irrecoverable || state.unwinding {
            state.unwinding = true;
            return false;
        }

        let stop = state.inner.fail_fast && error.fatal;

        state.unwinding |= stop;
        state.inner.errors.push(error);
        !stop
    })
}

/// Records a serde error, returning it when deserialization must stop.
pub fn report_de_error<E: serde::de::Error>(error: E) -> Result<(), E> {
    let in_scope = STATE.with_borrow(Option::is_some);

    if in_scope && report(TrackedError::invalid_field(error.to_string())) {
        Ok(())
    } else {
        Err(error)
    }
}

pub fn report_tracked_error<E: serde::de::Error>(error: TrackedError) -> Result<(), E> {
    let message = error.to_string();

    if report(error) {
        Ok(())
    } else {
        Err(E::custom(message))
    }
}

/// Marks the input as unreadable past this point, so every later error stops deserialization.
pub fn set_irrecoverable() {
    STATE.with_borrow_mut(|state| {
        if let Some(state) = state {
            state.irrecoverable = true;
        }
    });
}

#[derive(Debug)]
pub enum TrackedErrorKind {
    DuplicateField,
    UnknownField,
    MissingField,
    InvalidField { message: Box<str> },
}

#[derive(Debug)]
pub struct TrackedError {
    pub kind: TrackedErrorKind,
    pub fatal: bool,
    pub path: Box<str>,
}

impl TrackedError {
    fn new(kind: TrackedErrorKind, fatal: bool) -> Self {
        let path = match tinc_cel::CelMode::current() {
            tinc_cel::CelMode::Serde => SerdePathToken::current_path(),
            tinc_cel::CelMode::Proto => ProtoPathToken::current_path(),
        };

        Self {
            kind,
            fatal,
            path: path.into(),
        }
    }

    pub fn unknown_field(fatal: bool) -> Self {
        Self::new(TrackedErrorKind::UnknownField, fatal)
    }

    pub fn invalid_field(message: impl Into<Box<str>>) -> Self {
        Self::new(
            TrackedErrorKind::InvalidField {
                message: message.into(),
            },
            true,
        )
    }

    pub fn duplicate_field() -> Self {
        Self::new(TrackedErrorKind::DuplicateField, true)
    }

    pub fn missing_field() -> Self {
        Self::new(TrackedErrorKind::MissingField, true)
    }

    pub fn message(&self) -> &str {
        match &self.kind {
            TrackedErrorKind::DuplicateField => "duplicate field",
            TrackedErrorKind::UnknownField => "unknown field",
            TrackedErrorKind::MissingField => "missing field",
            TrackedErrorKind::InvalidField { message } => message,
        }
    }
}

impl std::fmt::Display for TrackedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.kind {
            TrackedErrorKind::DuplicateField => write!(f, "`{}` was already provided", self.path),
            TrackedErrorKind::UnknownField => write!(f, "unknown field `{}`", self.path),
            TrackedErrorKind::MissingField => write!(f, "missing field `{}`", self.path),
            TrackedErrorKind::InvalidField { message } => write!(f, "`{}`: {}", self.path, message),
        }
    }
}

/// The errors collected while deserializing or validating one message.
#[derive(Default, Debug)]
pub struct TrackerSharedState {
    pub fail_fast: bool,
    pub errors: Vec<TrackedError>,
}

impl TrackerSharedState {
    /// Runs `f` with this state receiving the errors that `f` reports.
    pub fn in_scope<R>(&mut self, f: impl FnOnce() -> R) -> R {
        struct Guard<'a>(&'a mut TrackerSharedState);

        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                let state = STATE.take().expect("tracker state scope already ended");

                *self.0 = state.inner;
            }
        }

        STATE.with_borrow_mut(|current| {
            assert!(current.is_none(), "tracker state scope already in use");
            *current = Some(InternalTrackerState {
                irrecoverable: false,
                unwinding: false,
                inner: std::mem::take(self),
            });
        });

        let _guard = Guard(self);

        f()
    }
}
