// SPDX-License-Identifier: FSL-1.1-MIT
//! The panel side of the approval controls: `ControlsUi` over the one `TaggedPanel`. Plan: draft/step-7a-plan.md (f), Q7.

use super::{ControlsUi, DeskControls};
use crate::so::panel::{Line, PanelPayload, ReviewView, TaggedPanel};
use std::sync::Arc;
use std::time::Duration;

/// "Run this later": a delay and a job. Real = a short named thread that sleeps; tests keep the jobs and run them
/// by hand. (`Box<dyn FnOnce()>` = any closure that can be called once.)
pub type Later = Arc<dyn Fn(Duration, Box<dyn FnOnce() + Send>) + Send + Sync>;

/// The real `Later`: one short thread per job, alive only for the delay (nothing idles).
pub fn thread_later() -> Later {
    Arc::new(|after, job| {
        let _ = std::thread::Builder::new()
            .name("so-clear-hide".into())
            .spawn(move || {
                std::thread::sleep(after);
                job();
            });
    })
}

/// Writes the controls' text to the shared `TaggedPanel`, each write under the owner id the caller took.
pub struct PanelUi {
    panel: Arc<TaggedPanel>,
    later: Later,
}

impl PanelUi {
    pub fn new(panel: Arc<TaggedPanel>, later: Later) -> Arc<PanelUi> {
        Arc::new(PanelUi { panel, later })
    }
}

impl ControlsUi for PanelUi {
    fn show_review(&self, owner: u64, view: ReviewView) {
        self.panel.show(
            owner,
            PanelPayload {
                review: Some(view),
                ..PanelPayload::new(Vec::new())
            },
        );
    }

    fn show_lines(&self, owner: u64, lines: Vec<Line>) {
        self.panel.show(owner, PanelPayload::new(lines));
    }

    fn hide_after(&self, owner: u64, secs: u64) {
        let panel = self.panel.clone();
        (self.later)(
            Duration::from_secs(secs),
            Box::new(move || panel.hide(owner)),
        );
    }

    fn review_on_screen(&self) -> bool {
        self.panel.review_on_screen()
    }
}

/// When a hide is applied and an approval is pending, the review comes back. The panel holds the controls only
/// through a `Weak`, so neither keeps the other alive.
pub fn reshow_on_hide(panel: &Arc<TaggedPanel>, controls: &Arc<DeskControls>) {
    let weak = Arc::downgrade(controls);
    panel.set_after_hide(Arc::new(move || {
        if let Some(c) = weak.upgrade() {
            c.panel_hidden();
        }
    }));
}

/// Added to the review's key hint when the swallow set could not be built in full: an approval key would then
/// also reach the app in front. Said with the review itself, where it is never covered. No key names.
pub const KEYS_LEAK_NOTE: &str = " (these keys may also reach the app in front)";

/// Wraps a `ControlsUi`: while `incomplete()` is true, a review's key hint carries `KEYS_LEAK_NOTE`.
pub struct KeyCheckedUi {
    pub inner: Arc<dyn ControlsUi>,
    pub incomplete: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl ControlsUi for KeyCheckedUi {
    fn show_review(&self, owner: u64, mut view: ReviewView) {
        if (self.incomplete)() {
            view.keys.push_str(KEYS_LEAK_NOTE);
        }
        self.inner.show_review(owner, view);
    }

    fn show_lines(&self, owner: u64, lines: Vec<Line>) {
        self.inner.show_lines(owner, lines);
    }

    fn hide_after(&self, owner: u64, secs: u64) {
        self.inner.hide_after(owner, secs);
    }

    fn review_on_screen(&self) -> bool {
        self.inner.review_on_screen()
    }
}
