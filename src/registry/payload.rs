//! A value of a type that only the entry of a registry knows (EXT-047): the state of a source's view
//! (`Social(Option<FeedRef>)` once was a variant of `app::View`), or what an open action carries.
//!
//! The core passes a [`Payload`] around, clones it, compares it and prints it; the entry that made it
//! gets its type back with [`Payload::get`]. A payload of another type is never equal and never
//! downcasts, so a handle that does not fit is a `None`, not a panic.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

trait Erased: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn same(&self, other: &dyn Erased) -> bool;
    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result;
}

/// A value that can be compared and printed.
struct Typed<T>(T);

/// A value that can be neither: it is never equal to another payload.
struct Opaque<T>(T);

impl<T: Any + fmt::Debug + PartialEq + Send + Sync> Erased for Typed<T> {
    fn as_any(&self) -> &dyn Any {
        &self.0
    }

    fn same(&self, other: &dyn Erased) -> bool {
        other.as_any().downcast_ref::<T>().is_some_and(|o| *o == self.0)
    }

    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl<T: Any + Send + Sync> Erased for Opaque<T> {
    fn as_any(&self) -> &dyn Any {
        &self.0
    }

    fn same(&self, _: &dyn Erased) -> bool {
        false
    }

    fn show(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("..")
    }
}

/// Nothing, or one value of a type of the registry entry's own.
#[derive(Clone, Default)]
pub struct Payload(Option<Arc<dyn Erased>>);

impl Payload {
    /// No value.
    pub fn none() -> Payload {
        Payload(None)
    }

    /// A value that is compared (by value) and printed.
    pub fn new<T: Any + fmt::Debug + PartialEq + Send + Sync>(value: T) -> Payload {
        Payload(Some(Arc::new(Typed(value))))
    }

    /// A value of a type that is not comparable or printable (a message summary, a post): the payload
    /// of an open action, which is run and never compared.
    pub fn opaque<T: Any + Send + Sync>(value: T) -> Payload {
        Payload(Some(Arc::new(Opaque(value))))
    }

    /// The value, when there is one of type `T`.
    pub fn get<T: Any>(&self) -> Option<&T> {
        self.0.as_ref().and_then(|v| v.as_any().downcast_ref::<T>())
    }

    #[cfg(test)]
    pub fn is_none(&self) -> bool {
        self.0.is_none()
    }
}

impl PartialEq for Payload {
    fn eq(&self, other: &Payload) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(&**b),
            _ => false,
        }
    }
}

impl fmt::Debug for Payload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            None => f.write_str("Payload(none)"),
            Some(v) => {
                f.write_str("Payload(")?;
                v.show(f)?;
                f.write_str(")")
            }
        }
    }
}
