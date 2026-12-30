//! The health area of the window state: the report over the open vault, which kind is open (PM-25, PM-25b),
//! and the breach-check switch.

use beebeeb_pass::health::HealthReport;

use super::*;
use crate::flow::health::{self as fh, Kind};

pub struct HealthState {
    pub report: Option<HealthReport>,
    /// The vault the report is about.
    pub of: Option<Uuid>,
    /// Items in the vault when the report ran.
    pub total: usize,
    /// When the report ran, in milliseconds.
    pub at_ms: i64,
    /// "Check for breaches": a five-character hash prefix per password goes out while it is on.
    pub breach_on: bool,
    pub detail: Option<Kind>,
    pub problem: Option<String>,
}

impl HealthState {
    pub fn new() -> Self {
        HealthState {
            report: None,
            of: None,
            total: 0,
            at_ms: 0,
            breach_on: true,
            detail: None,
            problem: None,
        }
    }
}

impl State {
    pub fn open_health(&mut self) {
        self.touch();
        self.health.detail = None;
        self.screen = Screen::Health;
        // A report of another vault never stands in for this one. While another job runs, `drain` checks after that one.
        let now = self.open.as_ref().map(|o| o.vault_id);
        let checks = self.health.breach_on || self.is_local();
        if self.health.of != now || (self.busy && checks) {
            self.health.report = None;
        }
        self.health_run();
    }

    pub fn close_health(&mut self) {
        self.health.detail = None;
        self.health.problem = None;
        self.screen = if self.open.is_some() {
            Screen::Vault
        } else {
            Screen::Locked
        };
    }

    /// Run the check. Without the breach switch it does not run: the crate has no check that skips breaches.
    pub fn health_run(&mut self) {
        let Some(open) = &self.open else { return };
        self.health.problem = None;
        if !self.health.breach_on && !self.is_local() {
            return;
        }
        let total = open
            .items
            .iter()
            .filter(|(_, i)| i.trashed.is_none())
            .count();
        let vault_id = open.vault_id;
        let vaults = vec![vault_id];
        // Not `tools_job`: that one refuses in local mode, and Health runs on this device.
        self.tools_job_any(move |s| match fh::run(s, vaults, now_ms()) {
            Ok(report) => Box::new(move |st| {
                st.health.report = Some(report);
                st.health.of = Some(vault_id);
                st.health.total = total;
                st.health.at_ms = now_ms();
            }),
            Err(f) => {
                let words = f.words().to_string();
                Box::new(move |st| st.health.problem = Some(words))
            }
        });
    }

    pub fn health_breach_toggle(&mut self) {
        self.touch();
        self.health.breach_on = !self.health.breach_on;
        if self.health.breach_on && self.health.report.is_none() {
            self.health_run();
        }
    }

    pub fn health_show(&mut self, kind: Option<Kind>) {
        self.health.detail = kind;
    }

    /// The titles of the items a kind points at, with their position in the open vault.
    pub fn health_items(&self, kind: Kind) -> Vec<(usize, Uuid, String)> {
        let (Some(report), Some(open)) = (&self.health.report, &self.open) else {
            return Vec::new();
        };
        fh::flagged(report, kind)
            .into_iter()
            .filter_map(|(v, id)| {
                if v != open.vault_id {
                    return None;
                }
                let i = open.items.iter().position(|(x, _)| *x == id)?;
                Some((i, id, open.items[i].1.title.clone()))
            })
            .collect()
    }

    /// "Change": leave the screen and open the item in the editor.
    pub fn health_change(&mut self, index: usize) {
        self.touch();
        self.health.detail = None;
        self.screen = Screen::Vault;
        if self.still_editing() {
            return;
        }
        self.pick(index);
        self.edit_item();
    }

    /// "Generate new passwords": the generator in the vault.
    pub fn health_generate(&mut self) {
        self.touch();
        self.health.detail = None;
        self.screen = Screen::Vault;
        if self.still_editing() {
            return;
        }
        self.open_generator();
    }
}
