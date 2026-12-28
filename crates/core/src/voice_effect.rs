//! How a track's voice is changed (ADR-131).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceEffect {
    Deep,
    High,
    Helium,
    Giant,
    Robot,
    Telephone,
    Megaphone,
    Echo,
    Hall,
    Underwater,
    /// A later version's: kept, and played as it was recorded.
    #[serde(untagged)]
    Other(String),
}

impl VoiceEffect {
    pub const ALL: [VoiceEffect; 10] = [
        VoiceEffect::Deep,
        VoiceEffect::High,
        VoiceEffect::Helium,
        VoiceEffect::Giant,
        VoiceEffect::Robot,
        VoiceEffect::Telephone,
        VoiceEffect::Megaphone,
        VoiceEffect::Echo,
        VoiceEffect::Hall,
        VoiceEffect::Underwater,
    ];

    pub fn name(&self) -> &str {
        match self {
            VoiceEffect::Deep => "Deep",
            VoiceEffect::High => "High",
            VoiceEffect::Helium => "Helium",
            VoiceEffect::Giant => "Giant",
            VoiceEffect::Robot => "Robot",
            VoiceEffect::Telephone => "Telephone",
            VoiceEffect::Megaphone => "Megaphone",
            VoiceEffect::Echo => "Echo",
            VoiceEffect::Hall => "Hall",
            VoiceEffect::Underwater => "Underwater",
            VoiceEffect::Other(id) => id,
        }
    }
}
