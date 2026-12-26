//! Pure typed `wire/v1` client for invoking the `bak` CLI over JSON.
//!
//! This crate has zero GUI, tray, notification, or CAS dependencies so all
//! protocol validation, argv safety, and state coordination remain headless-testable.

pub mod client;
pub mod commands;
pub mod error;
pub mod runner;
pub mod state;
pub mod validate;
pub mod wire;

pub use client::BakClient;
pub use commands::{
    ConfigValueUpdate, ExportAuth, ExportRequest, ImportAuth, ImportRequest, ScheduleInterval,
};
pub use error::ClientError;
pub use runner::{CommandOutput, CommandRequest, CommandRunner, FakeRunner, ProcessRunner};
pub use state::{ConfigSaveTracker, RequestGuard, RestoreTokenContext};
pub use wire::{
    ConfigAction, ConfigData, ConfigKey, DiffData, DiffStatus, DoctorCheckStatus, DoctorCheckWire,
    DoctorData, ExportData, ExportMode, FileDiffWire, ImportData, ImportFileWire, InitData,
    ListData, PlatformKind, RepoState, RestoreAction, RestoreData, RestoreFileWire, RestorePhase,
    ScheduleAction, ScheduleData, SchedulerBackend, SnapData, SnapshotReason, SnapshotSummaryWire,
    StatusData, SymlinkPolicy, WireCommand, WireError, WireErrorCode, WireResponse,
};
