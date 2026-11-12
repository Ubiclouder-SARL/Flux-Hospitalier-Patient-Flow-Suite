//! # pm-core
//!
//! Domain model and business rules for non-medical patient and bed flow
//! management.
//!
//! This crate is deliberately free of I/O: no database, no HTTP, no clock. Every
//! rule is a pure function over plain data, which is what lets the whole
//! allocation policy be unit-tested without a running system.
//!
//! ## The ideas that shape the model
//!
//! * **Hierarchy** — `Hospital > Building > Pole > Unit > Room > Bed`.
//! * **Derived state** — a bed's occupancy is computed from stays and blocks at
//!   the instant being viewed, never stored on the bed.
//! * **Configurable age bands** — six shipped bands, editable up to twelve,
//!   always tiling the age axis with no gap and no overlap.
//! * **Stay-profile tags** — a non-clinical vocabulary plus an ordered
//!   compatibility matrix, so "a young patient and an elderly patient should not
//!   share a room" is a row in a table rather than a hard-coded branch.
//! * **Graded beds** — quality computed from attributes with a manual override,
//!   so moving up is easy and moving down is a negotiation.
//! * **Severity, not exceptions** — rules return [`Check`]s graded
//!   `Info / Warn / Approval / Block` so the UI can show everything at once.

pub mod availability;
pub mod bands;
pub mod defaults;
pub mod error;
pub mod grade;
pub mod mobility;
pub mod model;
pub mod placement;
pub mod profiles;
pub mod rules;
pub mod types;

pub use availability::{
    bed_state_at, conflicts_for, earliest_free, is_available, BedState, Conflict,
};
pub use bands::{age_at, is_minor, AgeBand, BandSet, RebandImpact, MAX_BANDS, MIN_BANDS};
pub use error::CoreError;
pub use grade::{effective_grade, GradeWeights, RoomAttributes, MAX_GRADE, MIN_GRADE};
pub use mobility::{vehicle_can_carry, Mobility, VehicleCapability};
pub use model::{
    Bed, BedBlock, BlockKind, Building, Hospital, Movement, MovementStatus, MovementType, Patient,
    Pole, Room, RoomGenderPolicy, Sex, Specialty, Stay, StayStatus, TimeRange, Unit,
};
pub use placement::{rank_candidates, Candidate, Origin, Reason, ScoreWeights};
pub use profiles::{CompatibilityMatrix, Verdict};
pub use rules::{
    can_proceed, evaluate_placement, forbidden_checks, worst_severity, Check, Occupant,
    PlacementRequest, Role, RoomCandidate, Severity,
};
pub use types::CalDate;

/// Crate version, mirrored from `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
