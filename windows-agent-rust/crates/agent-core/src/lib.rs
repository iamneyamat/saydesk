//! SayDesk v2 core.
//!
//! Everything except the GUI: wire protocol (v1 phone-compatible),
//! Bangla/Banglish/English command parser, dispatcher with permission
//! gate + routine learning + provider planner hook, direct LAN server,
//! relay client (exact v1 HMAC scheme), adaptive live stream, wake
//! polling logic, sensitive-screen masking, and the Windows platform
//! layer behind a trait (Linux stubs return honest errors).
//!
//! GUI entry point: [`agent::AgentHandle`].

pub mod action_log;
pub mod agent;
pub mod app_launch;
pub mod brain;
pub mod catalog;
pub mod config;
pub mod delivery;
pub mod dispatcher;
pub mod elements;
pub mod masking;
pub mod parser;
pub mod phrases;
pub mod platform;
#[cfg(windows)]
pub mod platform_windows;
pub mod protocol;
pub mod record;
pub mod relay;
pub mod routines;
pub mod secure;
pub mod server;
pub mod stream;
pub mod voice;
pub mod wake;
#[cfg(windows)]
pub mod win_apps;
#[cfg(windows)]
pub mod win_elements;
#[cfg(windows)]
pub mod win_screen;
#[cfg(windows)]
pub mod win_sound;

pub use agent::{AgentHandle, AgentStatus};
pub use brain::{
    BrainAction, BrainConfig, BrainIdentity, BrainOutcome, BrainRouter, BrainRuntime,
    BrainStatus, DualSurfaceChannel, GoalSource, StepDecision, StepPlanner, StepRequest,
};
pub use action_log::ReversibleAction;
pub use config::{AutonomyLevel, UsageCounters};
pub use dispatcher::{
    DispatcherSettings, NoticeSink, PlanOutcome, PlanStep, ProviderError, ProviderPlanner,
    TimerInfo, PRIVATE_MODE_MESSAGE,
};
pub use protocol::{CommandRequest, CommandResult};
pub use voice::LiveVoiceHandler;
