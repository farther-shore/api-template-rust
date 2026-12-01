//! The rules of the business. Nothing here knows about HTTP, so it is easy
//! to test and to reuse from a job or a CLI.

/// A message a member wants echoed back: 1 to 280 characters, trimmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Greeting(String);

/// Why a message was not accepted.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidGreeting {
    /// Nothing but whitespace.
    #[error("message must not be empty")]
    Empty,
    /// Over the limit.
    #[error("message must be at most {} characters", Greeting::MAX_CHARS)]
    TooLong,
}

impl Greeting {
    /// The longest message accepted.
    pub const MAX_CHARS: usize = 280;

    /// Validates a message.
    pub fn parse(message: &str) -> Result<Self, InvalidGreeting> {
        let message = message.trim();
        if message.is_empty() {
            return Err(InvalidGreeting::Empty);
        }
        if message.chars().count() > Self::MAX_CHARS {
            return Err(InvalidGreeting::TooLong);
        }
        Ok(Self(message.to_owned()))
    }

    /// The validated text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for Greeting {
    fn default() -> Self {
        Self("Hello".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greeting_is_trimmed_and_bounded() {
        assert_eq!(
            Greeting::parse("  Hi  ").map(|g| g.as_str().to_owned()),
            Ok("Hi".to_owned())
        );
        assert_eq!(Greeting::parse("   "), Err(InvalidGreeting::Empty));
        assert!(Greeting::parse(&"é".repeat(280)).is_ok());
        assert_eq!(
            Greeting::parse(&"é".repeat(281)),
            Err(InvalidGreeting::TooLong)
        );
    }
}
