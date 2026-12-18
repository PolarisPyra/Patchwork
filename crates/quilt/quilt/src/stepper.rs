//! Navigation through a sequence of steps.
use gpui::{Div, div, prelude::*};
use crate::{Button, Selectable, Sizable, ButtonVariants};

/// Spread the steps evenly and highlight the current one.
pub fn stepper(current: usize, steps: impl IntoIterator<Item = Button>) -> Div {
    div().flex().w_full().justify_between().children(
        steps
            .into_iter()
            .enumerate()
            .map(|(index, step)| step.small().ghost().selected(index == current)),
    )
}
