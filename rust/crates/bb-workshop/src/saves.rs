//! When a Workshop draft may be written. `workshop.json` is in the folder Steam uploads, so from Publish until Steam is
//! finished with the files, however long after the user stopped waiting, nothing writes them but the upload itself.

use crate::flow::PrepareFailure;

/// Whether the draft is on disk as the user left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnDisk {
    /// It is.
    Yes,
    /// A write is on its way, or waits for Steam to finish with the files.
    Waiting,
    /// The last write failed.
    No(PrepareFailure),
}

/// One draft's writes: at most one runs at a time, and none while an upload holds the files. `H` is that hold, which
/// also keeps builds and installs off them.
#[derive(Debug)]
pub struct DraftSaves<H> {
    /// There are changes no write has taken yet.
    behind: bool,
    writing: bool,
    failed: Option<PrepareFailure>,
    hold: Option<H>,
}

impl<H> Default for DraftSaves<H> {
    fn default() -> Self {
        Self { behind: false, writing: false, failed: None, hold: None }
    }
}

impl<H> DraftSaves<H> {
    /// The user changed something.
    pub fn changed(&mut self) {
        self.behind = true;
    }

    /// Whether to write the draft now. True takes the changes so far; the write ends in [`Self::landed`].
    pub fn begin(&mut self) -> bool {
        let now = self.behind && !self.writing && self.hold.is_none();
        if now {
            (self.behind, self.writing) = (false, true);
        }
        now
    }

    /// The upload's own write, the only one allowed under its hold, takes the changes so far.
    pub fn begin_upload(&mut self) {
        (self.behind, self.writing) = (false, true);
    }

    /// A write ended. After a failure its changes are waiting again.
    pub fn landed(&mut self, result: Result<(), PrepareFailure>) {
        self.writing = false;
        self.failed = result.err();
        self.behind |= self.failed.is_some();
    }

    /// An upload has the files.
    pub fn hold(&mut self, hold: H) {
        self.hold = Some(hold);
    }

    /// The upload is finished with the files.
    pub fn release(&mut self) -> Option<H> {
        self.hold.take()
    }

    /// Whether an upload has the files.
    #[must_use]
    pub fn is_held(&self) -> bool {
        self.hold.is_some()
    }

    /// Gives up the changes that aren't on disk. A write already on its way can't be called back.
    pub fn discard(&mut self) {
        (self.behind, self.writing, self.failed) = (false, false, None);
    }

    /// Where the changes are, once [`Self::begin`] has had its say.
    #[must_use]
    pub fn state(&self) -> OnDisk {
        match &self.failed {
            _ if self.writing || (self.behind && self.is_held()) => OnDisk::Waiting,
            Some(failure) => OnDisk::No(failure.clone()),
            None if self.behind => OnDisk::Waiting,
            None => OnDisk::Yes,
        }
    }

    /// Whether anything would be lost, or written later, if the draft went away now.
    #[must_use]
    pub fn outstanding(&self) -> bool {
        self.is_held() || self.behind || self.writing
    }
}
