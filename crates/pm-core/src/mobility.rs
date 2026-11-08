//! Patient mobility as an ordered scale.
//!
//! Mobility is not a yes/no. What a ward, a porter and a driver each need to
//! know is *what has to be ready for this person*, and those answers sit on a
//! ladder: a patient who walks unaided needs nothing, a patient in a
//! stretcher needs a vehicle with somewhere to lay them. Ordering the levels
//! is what makes that comparison possible rather than a pile of flags that
//! can contradict each other.
//!
//! The scale stops short of anything clinical. It says how the person moves,
//! not why — no diagnosis, no treatment, nothing that would turn this module
//! into a medical record.

use serde::{Deserialize, Serialize};

/// How a patient moves, from least to most supported.
///
/// Serialized as the snake_case code so the JSON the API speaks is the same
/// string the database column holds — two spellings for one concept is how
/// drift starts.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum Mobility {
    /// Walks unaided.
    #[default]
    Autonomous,
    /// Walks with a cane or walker. Still seated for transport, but can get there.
    WalkingAid,
    /// Cannot walk the distance; travels seated in a wheelchair.
    Wheelchair,
    /// Travels lying down on a stretcher.
    Stretcher,
    /// Moved as a bed — needs a transfer bed or an ambulance with a dock.
    BedTransfer,
}

impl Mobility {
    /// Every level, least supported first.
    pub const ALL: [Mobility; 5] = [
        Mobility::Autonomous,
        Mobility::WalkingAid,
        Mobility::Wheelchair,
        Mobility::Stretcher,
        Mobility::BedTransfer,
    ];

    /// The stored text for a level.
    pub fn as_str(&self) -> &'static str {
        match self {
            Mobility::Autonomous => "autonomous",
            Mobility::WalkingAid => "walking_aid",
            Mobility::Wheelchair => "wheelchair",
            Mobility::Stretcher => "stretcher",
            Mobility::BedTransfer => "bed_transfer",
        }
    }

    /// Parse a stored or submitted level.
    pub fn parse(raw: &str) -> Option<Mobility> {
        match raw.trim() {
            "autonomous" => Some(Mobility::Autonomous),
            "walking_aid" => Some(Mobility::WalkingAid),
            "wheelchair" => Some(Mobility::Wheelchair),
            "stretcher" => Some(Mobility::Stretcher),
            "bed_transfer" => Some(Mobility::BedTransfer),
            _ => None,
        }
    }

    /// Position on the ladder, `Autonomous` = 0.
    pub fn rank(&self) -> u8 {
        match self {
            Mobility::Autonomous => 0,
            Mobility::WalkingAid => 1,
            Mobility::Wheelchair => 2,
            Mobility::Stretcher => 3,
            Mobility::BedTransfer => 4,
        }
    }

    /// Whether the patient travels seated in a wheelchair or worse.
    ///
    /// This is what the old `needs_wheelchair` flag meant, kept as a derived
    /// read so existing consumers keep working while the level becomes the
    /// thing that is actually recorded.
    pub fn needs_wheelchair(&self) -> bool {
        self.rank() >= Mobility::Wheelchair.rank()
    }

    /// Whether the patient cannot be simply seated — the trip needs a surface
    /// to lie on, not a seatbelt.
    pub fn needs_lying(&self) -> bool {
        self.rank() >= Mobility::Stretcher.rank()
    }
}

/// The minimum a vehicle must be able to do to carry this patient.
///
/// Kept separate from [`Mobility`] because a vehicle's capability is a
/// different thing from a person's condition: a wheelchair bus serves a
/// wheelchair patient and a walker patient alike, but cannot take a
/// stretcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleCapability {
    /// Seated passengers only.
    Seated,
    /// Ramps or lift — wheelchair accessible.
    WheelchairAccessible,
    /// Can secure a stretcher.
    Stretcher,
    /// Can dock a transfer bed.
    BedDock,
}

impl VehicleCapability {
    pub fn rank(&self) -> u8 {
        match self {
            VehicleCapability::Seated => 0,
            VehicleCapability::WheelchairAccessible => 2,
            VehicleCapability::Stretcher => 3,
            VehicleCapability::BedDock => 4,
        }
    }
}

/// Whether a vehicle of `capability` can carry a patient at `mobility`.
pub fn vehicle_can_carry(capability: VehicleCapability, mobility: Mobility) -> bool {
    capability.rank() >= mobility.rank()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_ordered_weakest_first() {
        let ranks: Vec<u8> = Mobility::ALL.iter().map(|m| m.rank()).collect();
        let mut sorted = ranks.clone();
        sorted.sort();
        assert_eq!(ranks, sorted);
    }

    #[test]
    fn round_trips_through_storage() {
        for m in Mobility::ALL {
            assert_eq!(Mobility::parse(m.as_str()), Some(m));
        }
        assert_eq!(Mobility::parse("bed"), None);
    }

    #[test]
    fn wheelchair_flag_is_derived_from_the_ladder() {
        assert!(!Mobility::Autonomous.needs_wheelchair());
        assert!(!Mobility::WalkingAid.needs_wheelchair());
        assert!(Mobility::Wheelchair.needs_wheelchair());
        assert!(Mobility::Stretcher.needs_wheelchair());
    }

    #[test]
    fn a_seated_vehicle_cannot_take_a_stretcher() {
        assert!(vehicle_can_carry(
            VehicleCapability::WheelchairAccessible,
            Mobility::WalkingAid
        ));
        assert!(!vehicle_can_carry(
            VehicleCapability::WheelchairAccessible,
            Mobility::Stretcher
        ));
        assert!(vehicle_can_carry(
            VehicleCapability::Stretcher,
            Mobility::Stretcher
        ));
    }
}
