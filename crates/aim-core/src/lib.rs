//! Core of the CS2 aim tracker: demo parsing, aim metrics and insights.
//! Has no UI dependencies so it can be tested and used from the CLI.

pub mod advanced;
pub mod heat;
pub mod impact;
pub mod review;
pub mod insights;
pub mod metrics;
pub mod model;
pub mod parse;
pub mod practice;

pub use insights::{insights, Insight, InsightKind};
pub use metrics::{analyze_match, AimCounts, PlayerAimStats, Ratio};
pub use model::{MatchData, SteamId};
pub use parse::{is_demo_file_name, parse_demo_bytes, parse_demo_file};
