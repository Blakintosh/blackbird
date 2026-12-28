//! What the title-bar component chip and its flyout show (BB-COMP-11), exactly as `ComponentUpdates.cs` words it.

use super::{ComponentPhase as P, ComponentUpdates, ItemState, UpdateItem};
use crate::text::join_and;

impl ComponentUpdates {
    /// The chip shows while there is something for the user: downloaded, waiting, installing, done or failed.
    pub fn is_shown(&self) -> bool {
        !self.snoozed
            && matches!(self.phase, P::Downloading | P::Ready | P::Waiting | P::Installing | P::Installed | P::Failed)
    }

    pub fn is_pending(&self) -> bool {
        matches!(self.phase, P::Ready | P::Waiting | P::Installed)
    }

    pub fn is_failed(&self) -> bool {
        self.phase == P::Failed
    }

    pub fn shows_arrow(&self) -> bool {
        !self.is_failed()
    }

    pub fn is_working(&self) -> bool {
        matches!(self.phase, P::Downloading | P::Installing)
    }

    /// What the control talks about: what was just installed, or else what still waits.
    fn shown(&self) -> Vec<&UpdateItem> {
        let installed = self.phase == P::Installed;
        self.items.iter().filter(|i| i.is_installed() == installed).collect()
    }

    /// The failure the flyout talks about.
    fn failed(&self) -> Option<&UpdateItem> {
        self.items.iter().rfind(|i| i.state == ItemState::Failed)
    }

    fn is_or_are(&self) -> &'static str {
        if self.shown().len() == 1 { "is" } else { "are" }
    }

    pub fn chip_text(&self) -> String {
        match self.phase {
            P::Downloading => "Downloading…".into(),
            P::Ready => match self.shown().as_slice() {
                [one] => format!("{} update", one.name()),
                many => format!("{} component updates", many.len()),
            },
            P::Waiting => "Update waiting".into(),
            P::Installing => "Installing…".into(),
            P::Installed => "Components updated".into(),
            P::Failed => "Update failed".into(),
            P::Idle | P::Checking => String::new(),
        }
    }

    /// "Dragon 1.0.1 and Stock Library 1.0.1".
    pub fn names(&self) -> String {
        let titles: Vec<String> = self.shown().iter().map(|i| i.title()).collect();
        join_and(&titles)
    }

    pub fn title(&self) -> String {
        match self.phase {
            P::Downloading => format!("Downloading {}…", self.names()),
            P::Ready => format!("{} {} available", self.names(), self.is_or_are()),
            P::Waiting => format!("{} will install when it can", self.names()),
            P::Installing => format!("Installing {}…", self.names()),
            P::Installed => format!("{} {} installed", self.names(), self.is_or_are()),
            P::Failed => self.failed().map(UpdateItem::failure).unwrap_or_default(),
            P::Idle | P::Checking => String::new(),
        }
    }

    pub fn detail(&self) -> String {
        match self.phase {
            P::Ready if self.blocker.is_empty() => {
                let have: Vec<String> = self
                    .shown()
                    .iter()
                    .map(|i| format!("{} {}", i.name(), i.current.as_deref().unwrap_or("(unknown)")))
                    .collect();
                format!("You have {}.", join_and(&have))
            }
            P::Ready | P::Waiting => self.blocker.clone(),
            P::Installed => "Blackbird uses the new version from the next build.".into(),
            P::Failed => self.failed().map(|i| i.error.clone()).unwrap_or_default(),
            P::Idle | P::Checking | P::Downloading | P::Installing => String::new(),
        }
    }

    /// The average over the items, a finished download counting as whole.
    pub fn progress(&self) -> f64 {
        if self.items.is_empty() {
            return 0.0;
        }
        let sum: f64 = self
            .items
            .iter()
            .map(|i| {
                if matches!(i.state, ItemState::Ready | ItemState::Installing | ItemState::Installed) {
                    1.0
                } else {
                    i.progress
                }
            })
            .sum();
        #[allow(clippy::cast_precision_loss)]
        let count = self.items.len() as f64;
        sum / count
    }

    pub fn shows_progress(&self) -> bool {
        self.is_working()
    }

    pub fn is_progress_indeterminate(&self) -> bool {
        self.phase == P::Installing
    }

    pub fn shows_notes(&self) -> bool {
        matches!(self.phase, P::Ready | P::Waiting)
    }

    pub fn can_install(&self) -> bool {
        matches!(self.phase, P::Ready | P::Failed) && self.items.iter().any(|i| !i.is_installed())
    }

    pub fn shows_install(&self) -> bool {
        matches!(self.phase, P::Ready | P::Failed)
    }

    pub fn shows_later(&self) -> bool {
        matches!(self.phase, P::Ready | P::Waiting | P::Failed | P::Installed)
    }

    /// Why a component's own button in Tools > Components can't run now.
    pub fn row_blocked(&self) -> Option<&'static str> {
        match self.phase {
            P::Checking => Some("Wait for the check to finish."),
            P::Downloading => Some("Wait for the downloads to finish."),
            P::Waiting => Some("An update is already waiting to install."),
            P::Installing => Some("Wait for the update to finish installing."),
            P::Idle | P::Ready | P::Installed | P::Failed => None,
        }
    }

    pub fn install_text(&self) -> &'static str {
        if self.phase == P::Failed {
            "Try again"
        } else if self.blocker.is_empty() {
            "Install"
        } else {
            "Install when free"
        }
    }

    pub fn later_text(&self) -> &'static str {
        match self.phase {
            P::Installed => "Close",
            P::Waiting => "Don't wait",
            _ => "Later",
        }
    }

    /// The Install button's tooltip: why it can't run yet.
    pub fn install_tip(&self) -> Option<&str> {
        (!self.blocker.is_empty()).then_some(self.blocker.as_str())
    }

    /// Check now is enabled.
    pub fn check_now_enabled(&self) -> bool {
        self.phase != P::Checking
    }
}
