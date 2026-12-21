use gpui::{Transformation, point, px, radians, size};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

pub(crate) type Part = (&'static str, Transformation);

struct Grid(f32);

impl Grid {
    fn about(
        &self,
        (x, y): (f32, f32),
        angle: f32,
        (sx, sy): (f32, f32),
        (dx, dy): (f32, f32),
    ) -> Transformation {
        let k = self.0 / 256.;
        let (ox, oy) = ((x - 128.) * k, (y - 128.) * k);
        let (sin, cos) = angle.sin_cos();
        let mx = cos * sx * ox - sin * sy * oy;
        let my = sin * sx * ox + cos * sy * oy;
        Transformation::rotate(radians(angle))
            .with_scaling(size(sx, sy))
            .with_translation(point(px(ox - mx + dx * k), px(oy - my + dy * k)))
    }

    fn turn(&self, at: (f32, f32), angle: f32) -> Transformation {
        self.about(at, angle, (1., 1.), (0., 0.))
    }

    fn grow(&self, at: (f32, f32), s: f32) -> Transformation {
        self.about(at, 0., (s, s), (0., 0.))
    }

    fn shift(&self, dx: f32, dy: f32) -> Transformation {
        self.about((128., 128.), 0., (1., 1.), (dx, dy))
    }
}

fn span(p: f32, a: f32, b: f32) -> f32 {
    ((p - a) / (b - a)).clamp(0., 1.)
}

fn out(x: f32) -> f32 {
    1. - (1. - x).powi(3)
}

fn in_out(x: f32) -> f32 {
    if x < 0.5 {
        4. * x.powi(3)
    } else {
        1. - (-2. * x + 2.).powi(3) / 2.
    }
}

fn land(x: f32) -> f32 {
    let q = x - 1.;
    1. + 2.7 * q.powi(3) + 1.7 * q.powi(2)
}

fn there_and_back(x: f32) -> f32 {
    (PI * x).sin()
}

fn swing(x: f32, n: f32) -> f32 {
    (TAU * n * x).sin() * (1. - x).powi(2)
}

fn pop(g: &Grid, at: (f32, f32), x: f32, spin: f32) -> Transformation {
    let s = land(x).max(0.);
    g.about(at, spin * (1. - x), (s, s), (0., 0.))
        .with_alpha((x * 3.).min(1.))
}

pub(crate) fn parts(id: &str, p: f32, side: f32) -> Vec<Part> {
    let g = Grid(side);
    let still = Transformation::default();
    match id {
        "general" | "bar-settings" => vec![(
            "icons/nav-general-gear.svg",
            g.turn((128., 128.), land(span(p, 0., 0.75)) * PI / 3.),
        )],
        "terminal" => {
            // The prompt nudges right as if typed, then the cursor blinks twice.
            let nudge = 18. * there_and_back(span(p, 0., 0.4));
            let blink = |a: f32| there_and_back(span(p, a, a + 0.15));
            vec![
                ("icons/nav-terminal-frame.svg", still),
                ("icons/nav-terminal-prompt.svg", g.shift(nudge, 0.)),
                (
                    "icons/nav-terminal-cursor.svg",
                    Transformation::alpha(1. - blink(0.4) - blink(0.7)),
                ),
            ]
        }
        "models" => {
            // The cube's top lifts off and lands back with a small bounce.
            let lift = there_and_back(span(p, 0., 0.5));
            let settle = 6. * swing(span(p, 0.5, 1.), 1.5);
            vec![
                ("icons/nav-models-base.svg", still),
                (
                    "icons/nav-models-top.svg",
                    g.shift(0., -28. * lift + settle),
                ),
            ]
        }
        "appearance" => {
            let dot =
                |at: (f32, f32), i: f32| pop(&g, at, span(p, 0.08 + 0.14 * i, 0.4 + 0.14 * i), 0.);
            vec![
                ("icons/nav-appearance-board.svg", still),
                ("icons/nav-appearance-dot3.svg", dot((90., 150.), 0.)),
                ("icons/nav-appearance-dot2.svg", dot((90., 94.), 1.)),
                ("icons/nav-appearance-dot1.svg", dot((134., 70.), 2.)),
                ("icons/nav-appearance-dot4.svg", dot((178., 94.), 3.)),
            ]
        }
        "shortcuts" => {
            let press = |start: f32| {
                let d = there_and_back(span(p, start, start + 0.28));
                g.shift(0., 8. * d).with_alpha(1. - 0.6 * d)
            };
            vec![
                ("icons/nav-shortcuts-frame.svg", still),
                ("icons/nav-shortcuts-key1.svg", still),
                ("icons/nav-shortcuts-key2.svg", still),
                ("icons/nav-shortcuts-key3.svg", press(0.)),
                ("icons/nav-shortcuts-key5.svg", press(0.32)),
                ("icons/nav-shortcuts-key4.svg", press(0.64)),
            ]
        }
        "notifications" => {
            let top = (128., 30.);
            let body = 0.32 * swing(p, 2.);
            let clapper = 0.5 * swing(span(p, 0.08, 1.), 2.);
            vec![
                ("icons/nav-notifications-body.svg", g.turn(top, body)),
                ("icons/nav-notifications-clapper.svg", g.turn(top, clapper)),
            ]
        }
        "voice" => {
            let level = (TAU * 1.5 * p).sin().abs() * (1. - p);
            vec![
                (
                    "icons/nav-voice-capsule.svg",
                    g.about(
                        (128., 128.),
                        0.,
                        (1. + 0.1 * level, 1. + 0.1 * level),
                        (0., -10. * level),
                    ),
                ),
                ("icons/nav-voice-stand.svg", still),
            ]
        }
        "providers" => {
            let twist = span(p, 0., 0.6);
            let shrink = 1. - 0.25 * there_and_back(twist);
            vec![
                (
                    "icons/nav-providers-star.svg",
                    g.about(
                        (112., 144.),
                        FRAC_PI_2 * out(twist),
                        (shrink, shrink),
                        (0., 0.),
                    ),
                ),
                (
                    "icons/nav-providers-big.svg",
                    pop(&g, (172., 40.), span(p, 0.25, 0.6), FRAC_PI_2),
                ),
                (
                    "icons/nav-providers-small.svg",
                    pop(&g, (228., 88.), span(p, 0.4, 0.75), FRAC_PI_2),
                ),
            ]
        }
        "permissions" => {
            let press = 1. - 0.06 * there_and_back(span(p, 0., 0.3));
            let short = out(span(p, 0.15, 0.4));
            let long = out(span(p, 0.38, 0.75));
            vec![
                (
                    "icons/nav-permissions-shield.svg",
                    g.grow((128., 140.), press),
                ),
                (
                    "icons/nav-permissions-short.svg",
                    g.about((96., 128.), FRAC_PI_4, (short, 1.), (0., 0.))
                        .with_alpha(short.min(0.05) * 20.),
                ),
                (
                    "icons/nav-permissions-long.svg",
                    g.about((120., 152.), -FRAC_PI_4, (long, 1.), (0., 0.))
                        .with_alpha(long.min(0.05) * 20.),
                ),
            ]
        }
        "agents" => {
            let look = -12. * there_and_back(span(p, 0.05, 0.32))
                + 12. * there_and_back(span(p, 0.3, 0.57));
            let blink = 1. - 0.9 * there_and_back(span(p, 0.65, 0.85));
            let eye = |x: f32| g.about((x, 114.), 0., (1., blink), (look, 0.));
            vec![
                ("icons/nav-agents-head.svg", still),
                ("icons/nav-agents-eye1.svg", eye(78.)),
                ("icons/nav-agents-eye2.svg", eye(166.)),
            ]
        }
        "skills" => vec![
            (
                "icons/nav-skills-wand.svg",
                g.turn((48., 208.), -0.35 * there_and_back(span(p, 0., 0.45))),
            ),
            (
                "icons/nav-skills-spark1.svg",
                pop(&g, (76., 64.), span(p, 0.3, 0.6), FRAC_PI_2),
            ),
            (
                "icons/nav-skills-spark2.svg",
                pop(&g, (216., 152.), span(p, 0.42, 0.72), FRAC_PI_2),
            ),
            (
                "icons/nav-skills-spark3.svg",
                pop(&g, (168., 200.), span(p, 0.54, 0.84), FRAC_PI_2),
            ),
        ],
        "hooks" => {
            let turn =
                0.45 * (there_and_back(span(p, 0., 0.45)) + there_and_back(span(p, 0.45, 0.9)));
            vec![("icons/nav-hooks-wrench.svg", g.turn((180., 76.), turn))]
        }
        "mcp" => {
            let push = 1. - 0.1 * there_and_back(span(p, 0., 0.3));
            let burst = span(p, 0.15, 0.6);
            let reach = 0.4 + 0.6 * land(burst);
            let spark = |(x, y): (f32, f32)| {
                g.shift((x - 128.) * (reach - 1.), (y - 128.) * (reach - 1.))
                    .with_alpha((burst * 3.).min(1.))
            };
            vec![
                ("icons/nav-mcp-plugs.svg", g.grow((128., 128.), push)),
                ("icons/nav-mcp-spark1.svg", spark((100., 42.))),
                ("icons/nav-mcp-spark2.svg", spark((40., 100.))),
                ("icons/nav-mcp-spark3.svg", spark((216., 156.))),
                ("icons/nav-mcp-spark4.svg", spark((156., 214.))),
            ]
        }
        "projects" => {
            let open = in_out(span(p, 0.1, 0.3)) - in_out(span(p, 0.7, 0.9));
            vec![
                (
                    "icons/nav-projects-closed.svg",
                    Transformation::alpha(1. - open),
                ),
                ("icons/nav-projects-open.svg", Transformation::alpha(open)),
            ]
        }
        "scheduled" => {
            let time = in_out(p);
            vec![
                ("icons/nav-scheduled-face.svg", still),
                (
                    "icons/nav-scheduled-minute.svg",
                    g.turn((128., 128.), TAU * time),
                ),
                (
                    "icons/nav-scheduled-hour.svg",
                    g.turn((128., 128.), PI / 6. * time),
                ),
            ]
        }
        "devices" => {
            let away = there_and_back(span(p, 0., 0.7));
            vec![
                ("icons/nav-devices-monitor.svg", still),
                (
                    "icons/nav-devices-edge.svg",
                    Transformation::alpha((2. * away).min(1.)),
                ),
                (
                    "icons/nav-devices-phone.svg",
                    g.shift(30. * away, -6. * away),
                ),
            ]
        }
        "ssh" => {
            let upper = g.shift(26. * there_and_back(span(p, 0., 0.45)), 0.);
            let lower = g.shift(26. * there_and_back(span(p, 0.2, 0.65)), 0.);
            let blink = |a: f32| {
                1. - 0.85
                    * (there_and_back(span(p, a, a + 0.1))
                        + there_and_back(span(p, a + 0.2, a + 0.3)))
            };
            vec![
                ("icons/nav-ssh-upper.svg", upper),
                ("icons/nav-ssh-light1.svg", upper.with_alpha(blink(0.55))),
                ("icons/nav-ssh-lower.svg", lower),
                ("icons/nav-ssh-light2.svg", lower.with_alpha(blink(0.62))),
            ]
        }
        "chat-apps" | "bar-tasks" => vec![
            (
                "icons/nav-chat-apps-front.svg",
                pop(&g, (32., 180.), span(p, 0., 0.4), 0.),
            ),
            (
                "icons/nav-chat-apps-back.svg",
                pop(&g, (224., 226.), span(p, 0.25, 0.65), 0.),
            ),
        ],
        "usage" => {
            let bar = |x: f32, i: f32| {
                let h = land(span(p, 0.12 * i, 0.4 + 0.12 * i)).max(0.);
                g.about((x, 204.), 0., (1., h), (0., 0.))
            };
            vec![
                ("icons/nav-usage-base.svg", still),
                ("icons/nav-usage-bar1.svg", bar(72., 0.)),
                ("icons/nav-usage-bar2.svg", bar(120., 1.)),
                ("icons/nav-usage-bar3.svg", bar(180., 2.)),
            ]
        }
        "vault" => {
            let arc = |i: f32| {
                Transformation::alpha(1. - 0.8 * there_and_back(span(p, 0.08 * i, 0.08 * i + 0.4)))
            };
            vec![
                ("icons/nav-vault-arc2.svg", arc(0.)),
                ("icons/nav-vault-arc3.svg", arc(1.)),
                ("icons/nav-vault-arc5.svg", arc(2.)),
                ("icons/nav-vault-arc6.svg", arc(3.)),
                ("icons/nav-vault-arc7.svg", arc(4.)),
                ("icons/nav-vault-arc1.svg", arc(5.)),
                ("icons/nav-vault-arc4.svg", arc(6.)),
            ]
        }
        "logs" => {
            let line = |y: f32, a: f32| {
                let w = out(span(p, a, a + 0.35));
                g.about((96., y), 0., (w, 1.), (0., 0.))
                    .with_alpha(w.min(0.05) * 20.)
            };
            vec![
                ("icons/nav-logs-page.svg", still),
                ("icons/nav-logs-line1.svg", line(136., 0.1)),
                ("icons/nav-logs-line2.svg", line(168., 0.35)),
            ]
        }
        "about" => {
            let leave = span(p, 0., 0.4);
            let come = span(p, 0.4, 0.9);
            let arrow = if p < 0.4 {
                g.shift(0., -36. * leave.powi(2)).with_alpha(1. - leave)
            } else {
                g.shift(0., 36. * (1. - out(come))).with_alpha(come)
            };
            vec![
                ("icons/nav-about-circle.svg", still),
                ("icons/nav-about-arrow.svg", arrow),
            ]
        }
        "bar-board" => {
            let line = |i: f32| {
                let w = land(span(p, 0.1 + 0.15 * i, 0.55 + 0.15 * i)).max(0.);
                g.about((120., 64. + 64. * i), 0., (w, 1.), (0., 0.))
            };
            vec![
                ("icons/bar-board-check1.svg", still),
                ("icons/bar-board-check2.svg", still),
                ("icons/bar-board-check3.svg", still),
                ("icons/bar-board-line1.svg", line(0.)),
                ("icons/bar-board-line2.svg", line(1.)),
                ("icons/bar-board-line3.svg", line(2.)),
            ]
        }
        "bar-changes" => vec![
            (
                "icons/bar-changes-left.svg",
                g.shift(0., 20. * there_and_back(span(p, 0., 0.5))),
            ),
            (
                "icons/bar-changes-right.svg",
                g.shift(0., -20. * there_and_back(span(p, 0.2, 0.7))),
            ),
        ],
        "bar-archived" => {
            let lift = there_and_back(span(p, 0., 0.7));
            vec![
                ("icons/bar-archived-box.svg", still),
                (
                    "icons/bar-archived-lid.svg",
                    g.about((240., 104.), 0.3 * lift, (1., 1.), (0., -20. * lift)),
                ),
            ]
        }
        _ => Vec::new(),
    }
}
