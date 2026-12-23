//! The maintainers' tool. It turns `sources.json`, which people write, into
//! `catalogue.json`, which the app reads: it downloads each file once, compares it with the
//! hash that GitHub publishes, measures it and looks into every kext. For macOS itself it asks
//! Apple what it has, and downloads no image.
//!
//! It is never part of the app. See `engine/fetch/CATALOGUE.md`.

mod apple;
mod github;
mod inspect;
mod limits;
mod make;
mod sources;
mod store;

pub use limits::Limits;
pub use make::{make, Digest, Job, Made, Measured};
pub use sources::{Download, From, Sources, State, Take, TakeFile};

/// Why the tool stopped. Then it has written no catalogue.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Stop(pub String);

/// Adds what it was about to an error.
pub(crate) trait Naming<T> {
    fn named(self, what: impl std::fmt::Display) -> Result<T, Stop>;
}

impl<T, E: std::fmt::Display> Naming<T> for Result<T, E> {
    fn named(self, what: impl std::fmt::Display) -> Result<T, Stop> {
        self.map_err(|error| Stop(format!("{what}: {error}")))
    }
}

impl<T> Naming<T> for Option<T> {
    fn named(self, what: impl std::fmt::Display) -> Result<T, Stop> {
        self.ok_or_else(|| Stop(what.to_string()))
    }
}
