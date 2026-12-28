//! Building a project: the plan (which tools run, with which arguments), Dragon's rules, the outcome rules,
//! the status line, and the run itself as a reducer. See docs/rust/parity.md, sections Build, Dragon and stock
//! carry, and Batch builds.
//!
//! Ported from `MainWindowViewModel.BuildCommandList`/`AddLinkCommands`/`PlanBuildAsync`/`RunBuildAsync`,
//! `Services/BuildService.cs`, `Services/DragonLinker.cs`, `Services/LinkerProgress.cs`, `Services/GdtDbGate.cs`
//! and `Models/BuildCommand.cs`. Processes, pipes, hashing and file reads stay in bb-services: they report
//! back as [`run::BuildEvent`]s.

pub mod batch;
pub mod command;
pub mod crucible;
pub mod dragon;
pub mod gate;
pub mod lang;
pub mod mode;
pub mod modules;
pub mod outcome;
pub mod plan;
pub mod preset;
pub mod progress;
pub mod run;
pub mod steps;
pub mod text;

pub use command::{Command, LinkOutcome, LinkStep, Linker, Step, StepKind};
pub use lang::BuildLanguage;
pub use mode::BuildMode;
pub use outcome::BuildStatus;
pub use plan::{BuildPlan, PlanInputs};
pub use run::{BuildEffect, BuildEvent, BuildState, reduce};
