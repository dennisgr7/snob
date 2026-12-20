pub mod automation;
pub mod budget;
pub mod clock;
pub mod doc;
pub mod duration;
pub mod filters;
pub mod flags;
pub mod model;
pub mod outcome;
pub mod secret;
pub mod session;
pub mod sets;
pub mod telemetry;
pub mod watch;

pub use clock::{Epoch, EpochMs};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct Pk(u64);

impl Pk {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for Pk {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl std::fmt::Display for Pk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl std::str::FromStr for Pk {
    type Err = std::num::ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::Pk;

    #[test]
    fn an_id_is_still_written_as_a_plain_number() {
        let pk = Pk::new(4_340_136_074);

        assert_eq!(pk.to_string(), "4340136074");
        assert_eq!(serde_json::to_string(&pk).unwrap(), "4340136074");
        assert_eq!(
            serde_json::from_str::<Pk>("4340136074").unwrap(),
            pk,
            "and reads back the same way"
        );
        assert_eq!("4340136074".parse::<Pk>().unwrap(), pk);
    }
}
