//! The error every command returns. The frontend shows its message in a toast,
//! so messages are written for the person using the app.

use serde::{Serialize, Serializer};

#[derive(Debug)]
pub struct CommandError(pub String);

pub type CommandResult<T> = Result<T, CommandError>;

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A message meant for the user, from validation and the like.
impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for CommandError {
    fn from(message: &str) -> Self {
        Self(message.to_string())
    }
}

/// An unexpected failure: logged in full, shown briefly.
impl From<anyhow::Error> for CommandError {
    fn from(err: anyhow::Error) -> Self {
        tracing::error!("command failed: {err:#}");
        Self(format!("Something went wrong: {err}"))
    }
}

impl From<sqlx::Error> for CommandError {
    fn from(err: sqlx::Error) -> Self {
        anyhow::Error::from(err).into()
    }
}
