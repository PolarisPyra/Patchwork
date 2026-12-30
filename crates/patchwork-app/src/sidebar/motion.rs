//! Smooth, purposeful transitions for the sidebar tree: accordion disclosures, inline filter
//! reveal, FLIP vertical glides on pin/sort reorder, and collapsing archived or filtered rows.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Window, canvas, div, prelude::*, px};
use patchwork_ui::Theme;

use crate::sidebar::chat_row::TREE_ROW_H;

const OPEN_MS: u64 = 180;
const CLOSE_MS: u64 = 150;
const GLIDE_MS: u64 = 180;
const EXIT_MS: u64 = 150;
/// Cap collapsed exit height so archiving an expanded project still feels snappy.
const MAX_EXIT_H: f32 = 160.;

fn ease_out_quint(t: f32) -> f32 {
    let inv = 1. - t.clamp(0., 1.);
    1. - inv * inv * inv * inv * inv
}

#[derive(Debug, Clone)]
struct Disclosure {
    open: bool,
    from: f32,
    since: Instant,
    measured: Rc<Cell<f32>>,
}

impl Disclosure {
    fn progress(&self, now: Instant) -> (f32, bool) {
        let dur = Duration::from_millis(if self.open { OPEN_MS } else { CLOSE_MS });
        let elapsed = now.duration_since(self.since);
        let target = if self.open { 1. } else { 0. };
        if elapsed >= dur {
            return (target, false);
        }
        let t = (elapsed.as_secs_f32() / dur.as_secs_f32()).clamp(0., 1.);
        let eased = ease_out_quint(t);
        (self.from + (target - self.from) * eased, true)
    }
}

#[derive(Debug, Clone, Copy)]
struct Glide {
    delta_y: f32,
    since: Instant,
}

impl Glide {
    fn offset(&self, now: Instant) -> (f32, bool) {
        let dur = Duration::from_millis(GLIDE_MS);
        let elapsed = now.duration_since(self.since);
        if elapsed >= dur {
            return (0., false);
        }
        let t = (elapsed.as_secs_f32() / dur.as_secs_f32()).clamp(0., 1.);
        let remain = 1. - ease_out_quint(t);
        (self.delta_y * remain, true)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ExitingProject {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) after: Option<String>,
    height: f32,
    since: Instant,
}

impl ExitingProject {
    pub(crate) fn progress(&self, now: Instant) -> (f32, bool) {
        let dur = Duration::from_millis(EXIT_MS);
        let elapsed = now.duration_since(self.since);
        if elapsed >= dur {
            return (0., false);
        }
        let t = (elapsed.as_secs_f32() / dur.as_secs_f32()).clamp(0., 1.);
        (1. - ease_out_quint(t), true)
    }
}

pub(crate) enum DisclosurePhase {
    Open,
    Closed,
    Animating {
        progress: f32,
        measured: Rc<Cell<f32>>,
    },
}

#[derive(Debug, Default, PartialEq, Eq)]
enum LastHost {
    #[default]
    Unset,
    Local,
    Remote(String),
}

impl LastHost {
    fn from_host(host: Option<&str>) -> Self {
        match host {
            Some(h) => Self::Remote(h.to_owned()),
            None => Self::Local,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct SidebarMotion {
    disclosures: HashMap<String, Disclosure>,
    measured_disclosures: HashMap<String, Rc<Cell<f32>>>,
    project_heights: Rc<RefCell<HashMap<String, f32>>>,
    last_host: LastHost,
    last_projects_open: bool,
    last_order: Vec<(String, String)>,
    glides: HashMap<String, Glide>,
    exiting: Vec<ExitingProject>,
}

impl SidebarMotion {
    pub(crate) fn toggle_disclosure(&mut self, key: &str, open: bool, reduce_motion: bool) {
        if reduce_motion {
            self.disclosures.remove(key);
            return;
        }
        let now = Instant::now();
        let measured = Rc::clone(
            self.measured_disclosures
                .entry(key.to_string())
                .or_insert_with(|| Rc::new(Cell::new(0.))),
        );
        let from = self
            .disclosures
            .get(key)
            .map_or_else(|| if open { 0. } else { 1. }, |d| d.progress(now).0);
        self.disclosures.insert(
            key.to_string(),
            Disclosure {
                open,
                from,
                since: now,
                measured,
            },
        );
    }

    pub(crate) fn disclosure_phase(
        &self,
        key: &str,
        open: bool,
        now: Instant,
        reduce_motion: bool,
    ) -> DisclosurePhase {
        if reduce_motion {
            return if open {
                DisclosurePhase::Open
            } else {
                DisclosurePhase::Closed
            };
        }
        let Some(d) = self.disclosures.get(key) else {
            return if open {
                DisclosurePhase::Open
            } else {
                DisclosurePhase::Closed
            };
        };
        let (progress, active) = d.progress(now);
        if !active {
            return if open {
                DisclosurePhase::Open
            } else {
                DisclosurePhase::Closed
            };
        }
        DisclosurePhase::Animating {
            progress,
            measured: Rc::clone(&d.measured),
        }
    }

    pub(crate) fn measure_disclosure_slot(&mut self, key: &str) -> Rc<Cell<f32>> {
        Rc::clone(
            self.measured_disclosures
                .entry(key.to_string())
                .or_insert_with(|| Rc::new(Cell::new(0.))),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "syncing project transitions needs host, layout, timing, and motion settings"
    )]
    pub(crate) fn sync_projects(
        &mut self,
        host: Option<&str>,
        projects_open: bool,
        current: &[(String, String)],
        known_on_host: &HashSet<String>,
        default_row_h: f32,
        now: Instant,
        reduce_motion: bool,
    ) {
        let next_host = LastHost::from_host(host);
        if reduce_motion {
            self.glides.clear();
            self.exiting.clear();
            self.last_host = next_host;
            self.last_projects_open = projects_open;
            self.last_order = current.to_vec();
            return;
        }
        let same_host = self.last_host == next_host;
        if !same_host || !projects_open || !self.last_projects_open {
            self.glides.clear();
            self.exiting.clear();
            self.last_host = next_host;
            self.last_projects_open = projects_open;
            self.last_order = current.to_vec();
            return;
        }

        let order_changed = self.last_order.len() != current.len()
            || self
                .last_order
                .iter()
                .zip(current.iter())
                .any(|((a, _), (b, _))| a != b);

        if order_changed && !self.last_order.is_empty() {
            let heights = self.project_heights.borrow();
            let gap = 10.;
            let mut old_y: HashMap<&str, f32> = HashMap::new();
            let mut y = 0.;
            for (ix, (id, _)) in self.last_order.iter().enumerate() {
                if ix > 0 {
                    y += gap;
                }
                let active_shift = self.glides.get(id).map_or(0., |g| g.offset(now).0);
                old_y.insert(id.as_str(), y + active_shift);
                y += heights.get(id).copied().unwrap_or(default_row_h);
            }

            let current_set: HashSet<&str> = current.iter().map(|(id, _)| id.as_str()).collect();
            let mut new_y: HashMap<&str, f32> = HashMap::new();
            let mut y = 0.;
            for (ix, (id, _)) in current.iter().enumerate() {
                if ix > 0 {
                    y += gap;
                }
                new_y.insert(id.as_str(), y);
                y += heights.get(id).copied().unwrap_or(default_row_h);
            }

            for (id, _) in current {
                if let (Some(&oy), Some(&ny)) = (old_y.get(id.as_str()), new_y.get(id.as_str())) {
                    let delta = oy - ny;
                    if delta.abs() > 1. {
                        self.glides.insert(
                            id.clone(),
                            Glide {
                                delta_y: delta,
                                since: now,
                            },
                        );
                    }
                }
                self.exiting.retain(|e| e.id != *id);
            }

            let mut prev_kept: Option<String> = None;
            for (id, name) in &self.last_order {
                if current_set.contains(id.as_str()) {
                    prev_kept = Some(id.clone());
                } else if known_on_host.contains(id.as_str()) {
                    let h = heights
                        .get(id)
                        .copied()
                        .unwrap_or(default_row_h)
                        .min(MAX_EXIT_H);
                    self.exiting.retain(|e| e.id != *id);
                    self.exiting.push(ExitingProject {
                        id: id.clone(),
                        name: name.clone(),
                        after: prev_kept.clone(),
                        height: h,
                        since: now,
                    });
                }
            }
        }

        self.last_host = next_host;
        self.last_projects_open = projects_open;
        self.last_order = current.to_vec();
    }

    pub(crate) fn glide_offset(&self, id: &str, now: Instant, reduce_motion: bool) -> f32 {
        if reduce_motion {
            return 0.;
        }
        self.glides.get(id).map_or(0., |g| g.offset(now).0)
    }

    pub(crate) fn exiting_after(&self, after: Option<&str>) -> Vec<ExitingProject> {
        self.exiting
            .iter()
            .filter(|e| e.after.as_deref() == after)
            .cloned()
            .collect()
    }

    pub(crate) fn project_measure_probe(&self, id: &str) -> AnyElement {
        let heights = Rc::clone(&self.project_heights);
        let id = id.to_string();
        div()
            .absolute()
            .inset_0()
            .child(
                canvas(
                    move |bounds, _, _| {
                        let h = f32::from(bounds.size.height);
                        if h > 1. {
                            heights.borrow_mut().insert(id.clone(), h);
                        }
                    },
                    |_, (), _, _| {},
                )
                .size_full(),
            )
            .into_any_element()
    }

    /// Drops settled animations and schedules the next frame if any animation is still running.
    pub(crate) fn finish_frame(&mut self, now: Instant, reduce_motion: bool, window: &mut Window) {
        if reduce_motion {
            self.disclosures.clear();
            self.glides.clear();
            self.exiting.clear();
            return;
        }
        self.disclosures.retain(|_, d| d.progress(now).1);
        self.glides.retain(|_, g| g.offset(now).1);
        self.exiting.retain(|e| e.progress(now).1);
        if !self.disclosures.is_empty() || !self.glides.is_empty() || !self.exiting.is_empty() {
            window.request_animation_frame();
        }
    }
}

/// Wraps a collapsible body in a height + opacity transition while opening or closing, and
/// records its natural height at rest so the next collapse starts from the exact rendered size.
pub(crate) fn disclosure_box(
    phase: DisclosurePhase,
    rest_measure: Option<Rc<Cell<f32>>>,
    fallback_h: f32,
    build_content: impl FnOnce() -> AnyElement,
) -> Option<AnyElement> {
    match phase {
        DisclosurePhase::Closed => None,
        DisclosurePhase::Open => {
            let content = build_content();
            let Some(slot) = rest_measure else {
                return Some(content);
            };
            let probe = div().absolute().inset_0().child(
                canvas(
                    move |bounds, _, _| {
                        let h = f32::from(bounds.size.height);
                        if h > 1. {
                            slot.set(h);
                        }
                    },
                    |_, (), _, _| {},
                )
                .size_full(),
            );
            Some(
                div()
                    .relative()
                    .flex_none()
                    .child(probe)
                    .child(content)
                    .into_any_element(),
            )
        }
        DisclosurePhase::Animating { progress, measured } => {
            let natural = measured.get();
            let h = if natural > 1. {
                natural
            } else {
                fallback_h.max(1.)
            };
            let shown_h = (h * progress).max(0.);
            let alpha = (0.3 + 0.7 * progress).clamp(0., 1.);
            let slot = Rc::clone(&measured);
            let probe = div().absolute().inset_0().child(
                canvas(
                    move |bounds, _, _| {
                        let measured_h = f32::from(bounds.size.height);
                        if measured_h > 1. {
                            slot.set(measured_h);
                        }
                    },
                    |_, (), _, _| {},
                )
                .size_full(),
            );
            let content = build_content();
            Some(
                div()
                    .relative()
                    .flex_none()
                    .overflow_hidden()
                    .h(px(shown_h))
                    .opacity(alpha)
                    .child(div().w_full().relative().child(probe).child(content))
                    .into_any_element(),
            )
        }
    }
}

/// Renders a project row that just left the active list (archived or filtered out) as it
/// collapses smoothly to zero height.
pub(crate) fn exiting_project_row(
    item: &ExitingProject,
    now: Instant,
    t: &Theme,
) -> Option<AnyElement> {
    let (remain, active) = item.progress(now);
    if !active {
        return None;
    }
    let row_h = patchwork_ui::roomy(TREE_ROW_H);
    let h = (item.height * remain).max(0.);
    Some(
        div()
            .flex_none()
            .overflow_hidden()
            .h(px(h))
            .opacity(remain)
            .child(
                div()
                    .mx_2()
                    .h(px(row_h))
                    .flex()
                    .items_center()
                    .pl_6()
                    .pr_2()
                    .text_color(t.text_muted)
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(div().min_w_0().truncate().child(item.name.clone())),
            )
            .into_any_element(),
    )
}
