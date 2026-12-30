//! What the Costs pane holds, and loading and exporting its report.

use std::sync::Arc;

use gpui::Context;
use patchwork_client::local::core::costs::{CostFilter, CostRange, CostReport, CostSnapshot};

use crate::settings::SettingsDialog;

/// What the overview and the charts measure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum CostMetric {
    #[default]
    Cost,
    Tokens,
}

/// The latest report, the cached reply snapshot, the range it covers, and the chart bar picked.
#[derive(Default)]
pub struct CostsState {
    pub(super) report: Option<CostReport>,
    /// Counted replies from the last database load, reused across range and filter changes.
    snapshot: Option<Arc<CostSnapshot>>,
    /// Bumped on every invalidation so an older off-thread load cannot overwrite newer state.
    generation: u64,
    /// Set once a report has been asked for since the pane opened or the replies changed.
    asked: bool,
    pub(super) range: CostRange,
    pub(super) metric: CostMetric,
    /// The provider, model or project the page is narrowed to.
    pub(super) filter: Option<CostFilter>,
    /// The bar under the pointer or picked with the arrow keys, whose figures the chart shows.
    pub(super) bar: Option<usize>,
}

impl CostsState {
    /// Drops the cached reply snapshot so the next load reads fresh data from the store.
    pub(crate) fn invalidate(&mut self) {
        self.snapshot = None;
        self.asked = false;
        self.generation = self.generation.wrapping_add(1);
    }
}

impl SettingsDialog {
    /// Makes a new report off the UI thread when none was asked for since the last change. The
    /// last one stays up until it is ready.
    pub(super) fn load_costs(&mut self, cx: &mut Context<Self>) {
        if self
            .costs
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| !snapshot.is_today())
        {
            self.costs.invalidate();
        }
        if self.costs.asked {
            return;
        }
        self.costs.asked = true;
        let generation = self.costs.generation;
        let range = self.costs.range;
        let filter = self.costs.filter.clone();
        if let Some(snapshot) = self.costs.snapshot.as_ref().map(Arc::clone) {
            self.run(
                move || snapshot.report(range, filter),
                move |d, report, _| {
                    // A report for a range, filter or snapshot since left is dropped; the newer
                    // one is on its way.
                    if d.costs.generation == generation
                        && report.range == d.costs.range
                        && report.filter == d.costs.filter
                    {
                        d.costs.report = Some(report);
                    }
                },
                cx,
            );
            return;
        }
        let core = Arc::clone(&self.core);
        self.run(
            move || {
                let snapshot = Arc::new(core.cost_snapshot());
                let report = snapshot.report(range, filter);
                (snapshot, report)
            },
            move |d, (snapshot, report), _| {
                if d.costs.generation != generation {
                    return;
                }
                d.costs.snapshot = Some(snapshot);
                // A report for a range or filter since left is dropped; the newer one is on its
                // way.
                if report.range == d.costs.range && report.filter == d.costs.filter {
                    d.costs.report = Some(report);
                }
            },
            cx,
        );
    }

    pub(super) fn set_cost_range(&mut self, range: CostRange, cx: &mut Context<Self>) {
        if self.costs.range == range {
            return;
        }
        self.costs.range = range;
        self.costs.bar = None;
        self.costs.asked = false;
        cx.notify();
    }

    pub(super) fn set_cost_metric(&mut self, metric: CostMetric, cx: &mut Context<Self>) {
        self.costs.metric = metric;
        cx.notify();
    }

    /// Narrows the page to `filter`, or back to every reply when it is the one already set.
    pub(super) fn toggle_cost_filter(
        &mut self,
        filter: Option<CostFilter>,
        cx: &mut Context<Self>,
    ) {
        self.costs.filter = if self.costs.filter == filter {
            None
        } else {
            filter
        };
        self.costs.bar = None;
        self.costs.asked = false;
        cx.notify();
    }

    /// Adds the costs up again, as a reply finished.
    pub fn refresh_costs(&mut self, cx: &mut Context<Self>) {
        self.costs.invalidate();
        if self.section == "usage" {
            cx.notify();
        }
    }

    /// Asks where to save the report as CSV, and writes it there.
    pub(super) fn export_costs(&mut self, cx: &mut Context<Self>) {
        let Some(report) = self.costs.report.as_ref() else {
            return;
        };
        let text = report.csv();
        let name = format!(
            "patchwork-costs-{}.csv",
            report.range.label().to_ascii_lowercase().replace(' ', "-")
        );
        let home = patchwork_services::platform::files::paths::home_dir().unwrap_or_default();
        let picked = cx.prompt_for_new_path(&home, Some(&name));
        let core = Arc::clone(&self.core);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let saved = cx
                .background_executor()
                .spawn(async move { core.save_text_file(&path, &text) })
                .await;
            if let Err(e) = saved {
                let _ = this.update(cx, |d, cx| {
                    d.error = Some(e.to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
