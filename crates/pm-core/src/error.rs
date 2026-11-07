//! Errors raised while validating the configurable parts of the domain.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("no active age band defined")]
    NoBands,

    #[error("at least {expected} active age bands are required, found {found}")]
    TooFewBands { expected: usize, found: usize },

    #[error("at most {expected} active age bands are allowed, found {found}")]
    TooManyBands { expected: usize, found: usize },

    #[error("age coverage must start at 0, the lowest band starts at {0}")]
    DoesNotStartAtZero(i32),

    #[error("gap in age coverage between {from} and {to}")]
    Gap { from: i32, to: i32 },

    #[error("bands {first} and {second} overlap")]
    Overlap { first: String, second: String },

    #[error("only the highest band may be open-ended")]
    OpenEndedNotLast,

    #[error("duplicate band code `{0}`")]
    DuplicateCode(String),

    #[error("band `{code}` has an invalid range: min {min} is greater than max {max}")]
    InvalidRange { code: String, min: i32, max: i32 },

    #[error("band `{code}` is still referenced by {count} room/unit policies")]
    BandStillReferenced { code: String, count: usize },
}
