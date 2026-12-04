use loom_core::{Element, ElementKind, names};
use loom_navigation::Navigator;

/// A navigator element: every route on the stack, all but the top hidden so their state lives
/// on, then each presented route over them.
#[must_use]
pub fn navigator<R>(nav: &Navigator<R>, render: impl Fn(&R) -> Element) -> Element {
    let depth = nav.stack().depth();
    let stack = nav.stack().iter().enumerate().map(|(i, route)| {
        render(route).with_key(format!("route-{i}")).with_prop(
            names::HIDDEN,
            i + 1 != depth || nav.presented().is_presenting(),
        )
    });
    let layers = nav.presented().iter().enumerate().map(|(i, presented)| {
        render(&presented.route)
            .with_key(format!("presented-{i}"))
            .with_prop("presentation", presented.style.name())
            .with_prop(names::ROLE, "dialog")
    });
    Element::new(ElementKind::Navigator)
        .with_prop("depth", i64::try_from(depth).unwrap_or(i64::MAX))
        .with_children(stack)
        .with_children(layers)
}

#[cfg(test)]
mod tests {
    use loom_core::names;
    use loom_navigation::{Navigator, Presentation};

    use super::navigator;
    use crate::text::text;

    #[test]
    fn only_the_visible_route_shows() {
        let mut nav = Navigator::new("home");
        nav.push("chat");
        let element = navigator(&nav, |r| text(r));
        let hidden: Vec<_> = element
            .children()
            .iter()
            .map(|c| c.props().flag(names::HIDDEN))
            .collect();
        assert_eq!(hidden, [true, false]);
        nav.present("share", Presentation::Modal);
        let element = navigator(&nav, |r| text(r));
        assert_eq!(element.children().len(), 3);
        assert!(element.children()[1].props().flag(names::HIDDEN));
        assert_eq!(
            element.children()[2].props().text("presentation"),
            Some("modal")
        );
    }
}
