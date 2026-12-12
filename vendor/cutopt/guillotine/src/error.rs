//! Errors of the port.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Result alias used across the crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Errors raised while building or optimizing an instance.
#[derive(Debug)]
pub enum Error {
    /// A file could not be read or written.
    Io {
        path: Option<PathBuf>,
        source: io::Error,
    },
    /// An invalid value or combination of values.
    Invalid(String),
    /// A required column is missing from a CSV table.
    MissingColumn { table: String, column: &'static str },
    /// A value could not be parsed.
    Parse {
        table: String,
        column: String,
        value: String,
    },
    /// The parser recognized the file but not this construct.
    Unsupported(String),
}

impl Error {
    pub fn invalid(message: impl Into<String>) -> Self {
        Error::Invalid(message.into())
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Error::Unsupported(message.into())
    }

    pub fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Error::Io {
            path: Some(path.into()),
            source,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => match path {
                Some(path) => write!(f, "{}: {}", path.display(), source),
                None => write!(f, "{}", source),
            },
            Error::Invalid(message) => write!(f, "{}", message),
            Error::MissingColumn { table, column } => {
                write!(f, "missing \"{}\" column in \"{}\"", column, table)
            }
            Error::Parse {
                table,
                column,
                value,
            } => write!(
                f,
                "invalid value \"{}\" for column \"{}\" in \"{}\"",
                value, column, table
            ),
            Error::Unsupported(message) => write!(f, "unsupported: {}", message),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(source: io::Error) -> Self {
        Error::Io { path: None, source }
    }
}
