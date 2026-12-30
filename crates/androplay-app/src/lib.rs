//! Shared, UI/CLI-agnostic application services for AndroPlay.
//!
//! `androplay-ui` and `androplay-cli` are thin adapters over these modules.

pub mod adb_target;
pub mod doctor;
pub mod instances;
pub mod keymapper;
pub mod store;
pub mod update;
