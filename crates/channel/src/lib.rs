//! Channels: recipes from authenticated, versioned Git repositories
//! (roadmap Phase 9). `ruix pull` fetches the configured channels,
//! authenticates their new commits ([`auth`]) and records the commits in a
//! lock file as a new pull generation ([`state`]); `ruix describe` prints
//! them and `ruix time-machine` evaluates with other commits.

pub mod auth;
pub mod config;
pub mod git;
pub mod sshsig;
pub mod state;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("key: {0}")]
    Key(String),
    #[error("signature: {0}")]
    Signature(String),
    #[error("{0}")]
    Git(String),
    #[error("{0}")]
    Auth(String),
    #[error("{0}")]
    Config(String),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
}
pub type Result<T> = std::result::Result<T, Error>;
