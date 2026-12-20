#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Error,
    NoSession,
    Challenge,
    RateLimited,
    Interrupted,
}

impl Outcome {
    pub const ALL: [Outcome; 6] = [
        Self::Ok,
        Self::Error,
        Self::NoSession,
        Self::Challenge,
        Self::RateLimited,
        Self::Interrupted,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
            Self::NoSession => "no_session",
            Self::Challenge => "challenge",
            Self::RateLimited => "rate_limited",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|outcome| outcome.as_str() == token)
    }
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedOutcome {
    Known(Outcome),
    Unknown(String),
}

impl RecordedOutcome {
    pub fn from_token(token: &str) -> Self {
        match Outcome::from_token(token) {
            Some(outcome) => Self::Known(outcome),
            None => Self::Unknown(token.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Known(outcome) => outcome.as_str(),
            Self::Unknown(token) => token,
        }
    }

    pub fn known(&self) -> Option<Outcome> {
        match self {
            Self::Known(outcome) => Some(*outcome),
            Self::Unknown(_) => None,
        }
    }
}

impl From<Outcome> for RecordedOutcome {
    fn from(outcome: Outcome) -> Self {
        Self::Known(outcome)
    }
}

impl PartialEq<Outcome> for RecordedOutcome {
    fn eq(&self, other: &Outcome) -> bool {
        self.known() == Some(*other)
    }
}

impl std::fmt::Display for RecordedOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outcome_reads_back_from_the_token_it_writes() {
        assert_eq!(Outcome::ALL.len(), 6, "an outcome was added or dropped");
        for outcome in Outcome::ALL {
            assert_eq!(
                Outcome::from_token(outcome.as_str()),
                Some(outcome),
                "{outcome:?} writes {:?} and does not read back from it",
                outcome.as_str()
            );
        }
    }

    #[test]
    fn no_two_outcomes_are_spelled_the_same() {
        let mut tokens: Vec<&str> = Outcome::ALL.iter().map(|o| o.as_str()).collect();
        tokens.sort_unstable();
        tokens.dedup();
        assert_eq!(tokens.len(), Outcome::ALL.len(), "a token is shared");
    }

    #[test]
    fn a_token_from_another_build_stays_the_token_it_was() {
        let read = RecordedOutcome::from_token("rate-limited");
        assert_eq!(read, RecordedOutcome::Unknown("rate-limited".into()));
        assert_eq!(read.known(), None);
        assert_ne!(read, Outcome::RateLimited);
        assert_ne!(read, Outcome::Ok);
        assert_eq!(
            read.as_str(),
            "rate-limited",
            "what is printed back is what is really in the column"
        );
    }

    #[test]
    fn a_token_this_build_writes_reads_back_as_the_outcome() {
        let read = RecordedOutcome::from_token("rate_limited");
        assert_eq!(read.known(), Some(Outcome::RateLimited));
        assert_eq!(read, Outcome::RateLimited);
        assert_eq!(read.to_string(), "rate_limited");
    }
}
