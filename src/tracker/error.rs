// SPDX-FileCopyrightText: 2025 The superseedr Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Errors produced by native tracker communication.

use thiserror::Error;

#[derive(Error, Debug)]
pub(crate) enum TrackerError {
    #[error("Tracker announce timed out")]
    Timeout,

    #[error("Request failed networking with tracker.")]
    Request(#[from] reqwest::Error),

    #[error("Tracker I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Failed to parse bencoded tracker response")]
    Bencode(#[from] serde_bencode::Error),

    #[error("Tracker returned a failure reason: {0}")]
    Tracker(String),

    #[error("Invalid tracker URL: {0}")]
    InvalidUrl(String),

    #[error("Tracker protocol error: {0}")]
    Protocol(String),
}

impl TrackerError {
    // Network errors and remote failure messages can contain the entire announce URL.
    pub(crate) fn diagnostic(&self) -> &'static str {
        match self {
            Self::Timeout => "tracker request timed out",
            Self::Request(error) if error.is_timeout() => "tracker request timed out",
            Self::Request(_) => "tracker HTTP request failed",
            Self::Io(_) => "tracker I/O failed",
            Self::Bencode(_) => "invalid tracker response",
            Self::Tracker(_) => "tracker rejected announce",
            Self::InvalidUrl(_) => "invalid tracker URL",
            Self::Protocol(_) => "tracker protocol error",
        }
    }
}
