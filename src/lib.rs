//! ShadowBrowser: browse, filter, search and export files from Windows shadow copies.
//!
//! Snapshots are read straight from their device path
//! (`\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopyN\`). Nothing is ever mounted on a
//! drive letter, so there is no mount state that can break when switching snapshots.

pub mod export;
pub mod filter;
pub mod fsread;
pub mod icons;
pub mod logging;
pub mod search;
pub mod selftest;
pub mod settings;
pub mod timefmt;
pub mod ui;
pub mod vss;
