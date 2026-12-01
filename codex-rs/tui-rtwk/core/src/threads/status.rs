//! The `/status` cells of a transcript: the card of a command is an entry of the thread it ran in,
//! found again by the refresh of the limits it asked for and by the copy picker.

use std::rc::Rc;

use super::{Item, ItemKey, Transcript};
use crate::screens::status::{Limits, StatusSnapshot};

impl Transcript {
    /// The card selected by the Copy feature's per-thread source, including its latest refresh.
    pub(crate) fn status_at(&self, key: &ItemKey) -> Option<(&Rc<StatusSnapshot>, Option<u64>)> {
        match self.item(key)? {
            Item::Status { snapshot, request } => Some((snapshot, *request)),
            _ => None,
        }
    }

    /// The card of the newest `/status` entry (oracle `last_status_copy_targets`:
    /// the copy picker offers the last one).
    pub fn last_status(&self) -> Option<(&Rc<StatusSnapshot>, Option<u64>)> {
        self.order.iter().rev().find_map(|key| self.status_at(key))
    }

    /// The refreshes the cells of this transcript still wait for.
    pub fn waiting_status(&self) -> Vec<u64> {
        self.order
            .iter()
            .filter_map(|key| self.status_at(key)?.1)
            .collect()
    }

    /// The refresh `request` ended: its cell takes `limits` (and any corrected billing plan) and
    /// stops waiting. A request nobody waits for (an earlier account's, a cell already finished)
    /// changes nothing (oracle `finish_status_rate_limit_refresh`).
    pub(super) fn finish_status(
        &mut self,
        request: u64,
        limits: Limits,
        plan: Option<codex_protocol::account::PlanType>,
    ) {
        let Some((key, snapshot)) = self.order.iter().find_map(|key| {
            let (snapshot, waiting) = self.status_at(key)?;
            (waiting == Some(request)).then(|| (key.clone(), snapshot.clone()))
        }) else {
            return;
        };
        let mut snapshot = snapshot;
        let snap = Rc::make_mut(&mut snapshot);
        snap.limits = limits;
        if let (Some(plan), Some(crate::screens::status::Account::ChatGpt { plan: held, .. })) =
            (plan, snap.account.as_mut())
        {
            *held = Some(plan);
        }
        self.upsert(
            key,
            Item::Status {
                snapshot,
                request: None,
            },
        );
    }
}
