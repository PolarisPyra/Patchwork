//! The media tools: charts and drawings, LaTeX, generated images and the chat's pet, each
//! saved with the chat and shown as a picture.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use patchwork_domain::chats::{CardAction, CardKind, ToolCard};
use serde_json::{Value, json};

use super::browser::with_session;
use super::{Cx, number, open, required, row, spec, text};
use crate::core::Error;

const VISUALIZE: &str = "visualize";
const LATEX: &str = "latex";
const IMAGE_GEN: &str = "image_gen";
const HATCH_PET: &str = "hatch_pet";

/// The colors charts draw series in, picked to tell apart in light and dark.
const PALETTE: [&str; 6] = [
    "#4C78A8", "#F58518", "#54A24B", "#B279A2", "#E45756", "#72B7B2",
];

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            VISUALIZE,
            "Draw a chart, diagram or picture and show it to the person: a bar, line or pie chart from data, or SVG or HTML you write.",
            json!({
                "title": {"type": "string"},
                "chart": {"type": "object", "properties": {
                    "type": {"type": "string", "enum": ["bar", "line", "pie"]},
                    "labels": {"type": "array", "items": {"type": "string"}},
                    "series": {"type": "array", "items": {"type": "object", "properties": {"name": {"type": "string"}, "values": {"type": "array", "items": {"type": "number"}}}}},
                    "unit": {"type": "string"},
                }},
                "svg": {"type": "string"}, "html": {"type": "string"},
                "width": {"type": "integer"}, "height": {"type": "integer"},
            }),
            &[],
        ),
        spec(
            LATEX,
            "Typeset LaTeX and show it as a picture: an equation, or a whole document compiled to PDF.",
            json!({
                "source": {"type": "string", "description": "An equation such as E = mc^2, or a document starting with \\documentclass"},
                "display": {"type": "boolean", "description": "Typeset an equation on its own line, larger"},
            }),
            &["source"],
        ),
        spec(
            IMAGE_GEN,
            "Make a picture from a description with OpenAI's image model, through the person's ChatGPT sign-in in Codex or else their OpenAI API key, after they agree.",
            json!({
                "prompt": {"type": "string"},
                "size": {"type": "string", "enum": ["1024x1024", "1536x1024", "1024x1536"]},
                "quality": {"type": "string", "enum": ["low", "medium", "high"]},
            }),
            &["prompt"],
        ),
        spec(
            HATCH_PET,
            "Hatch the chat's pet: a small creature drawn from its name, the same each time for the same name.",
            json!({"name": {"type": "string"}}),
            &[],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        VISUALIZE => visualize(cx, args),
        LATEX => latex(cx, args),
        IMAGE_GEN => image_gen(cx, args),
        HATCH_PET => hatch_pet(cx, args),
        _ => return None,
    })
}

/// A file name made of `title`'s words.
fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .take(6)
        .collect();
    if words.is_empty() {
        format!("visual-{}", crate::core::system::now_ms())
    } else {
        format!(
            "{}-{}",
            words.join("-"),
            crate::core::system::now_ms() % 100_000
        )
    }
}

/// `text` safe inside SVG or HTML.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A round number for an axis to reach, at least `top`.
fn nice(top: f64) -> f64 {
    if top <= 0.0 {
        return 1.0;
    }
    let step = 10f64.powf(top.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * step)
        .find(|v| *v >= top)
        .unwrap_or(top)
}

/// A number as an axis shows it.
fn short(n: f64) -> String {
    let a = n.abs();
    if a >= 1e9 {
        format!("{:.1}B", n / 1e9)
    } else if a >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if a >= 1e4 {
        format!("{:.0}k", n / 1e3)
    } else if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    }
}

/// A chart as SVG.
pub(super) fn chart_svg(
    chart: &Value,
    title: &str,
    width: f64,
    height: f64,
) -> Result<String, Error> {
    let labels: Vec<String> = chart["labels"]
        .as_array()
        .map(|l| {
            l.iter()
                .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let series: Vec<(String, Vec<f64>)> = chart["series"]
        .as_array()
        .map(|s| {
            s.iter()
                .map(|s| {
                    (
                        text(s, "name").to_string(),
                        s["values"]
                            .as_array()
                            .map(|v| v.iter().filter_map(Value::as_f64).collect())
                            .unwrap_or_default(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    if series.is_empty() || series.iter().all(|(_, v)| v.is_empty()) {
        return Err("Give chart.series with values".into());
    }
    let unit = text(chart, "unit");
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="system-ui, sans-serif" font-size="12"><rect width="100%" height="100%" fill="#ffffff"/>"##
    );
    if !title.is_empty() {
        let _ = write!(
            svg,
            r##"<text x="24" y="30" font-size="16" font-weight="bold" fill="#222">{}</text>"##,
            escape(title)
        );
    }
    let top_pad = if title.is_empty() { 20.0 } else { 52.0 };
    let kind = match text(chart, "type") {
        "" => "bar",
        k => k,
    };
    if kind == "pie" {
        let values = &series[0].1;
        let total: f64 = values.iter().filter(|v| **v > 0.0).sum();
        if total <= 0.0 {
            return Err("A pie needs values above zero".into());
        }
        let (cx, cy) = (width * 0.38, top_pad + (height - top_pad) / 2.0);
        let r = ((height - top_pad) / 2.0 - 16.0).min(width * 0.3);
        let mut angle = -std::f64::consts::FRAC_PI_2;
        for (n, v) in values.iter().enumerate().filter(|(_, v)| **v > 0.0) {
            let sweep = v / total * std::f64::consts::TAU;
            let (x1, y1) = (cx + r * angle.cos(), cy + r * angle.sin());
            let (x2, y2) = (
                cx + r * (angle + sweep).cos(),
                cy + r * (angle + sweep).sin(),
            );
            let large = i32::from(sweep > std::f64::consts::PI);
            let _ = write!(
                svg,
                r##"<path d="M{cx},{cy} L{x1:.2},{y1:.2} A{r},{r} 0 {large} 1 {x2:.2},{y2:.2} Z" fill="{}" stroke="#fff" stroke-width="2"/>"##,
                PALETTE[n % PALETTE.len()]
            );
            let ly = top_pad + 10.0 + n as f64 * 22.0;
            let _ = write!(
                svg,
                r##"<rect x="{}" y="{}" width="12" height="12" rx="2" fill="{}"/><text x="{}" y="{}" fill="#333">{} {:.0}%</text>"##,
                width * 0.72,
                ly,
                PALETTE[n % PALETTE.len()],
                width * 0.72 + 18.0,
                ly + 10.5,
                escape(labels.get(n).map_or("", String::as_str)),
                v / total * 100.0
            );
            angle += sweep;
        }
        svg.push_str("</svg>");
        return Ok(svg);
    }
    let legend = series.len() > 1;
    let (left, right, bottom) = (56.0, 20.0, if legend { 58.0 } else { 36.0 });
    let (plot_w, plot_h) = (width - left - right, height - top_pad - bottom);
    let count = series
        .iter()
        .map(|(_, v)| v.len())
        .max()
        .unwrap_or(0)
        .max(labels.len())
        .max(1);
    let low = series
        .iter()
        .flat_map(|(_, v)| v.iter().copied())
        .fold(0.0f64, f64::min);
    let high = nice(
        series
            .iter()
            .flat_map(|(_, v)| v.iter().copied())
            .fold(0.0f64, f64::max),
    );
    let low = if low < 0.0 { -nice(-low) } else { 0.0 };
    let y_of = |v: f64| top_pad + plot_h - (v - low) / (high - low) * plot_h;
    for tick in 0..=4 {
        let v = low + (high - low) * f64::from(tick) / 4.0;
        let y = y_of(v);
        let _ = write!(
            svg,
            r##"<line x1="{left}" x2="{}" y1="{y:.1}" y2="{y:.1}" stroke="#e6e6e6"/><text x="{}" y="{:.1}" text-anchor="end" fill="#666">{}{}</text>"##,
            left + plot_w,
            left - 8.0,
            y + 4.0,
            short(v),
            escape(unit)
        );
    }
    let slot = plot_w / count as f64;
    for (n, label) in labels.iter().enumerate().take(count) {
        let _ = write!(
            svg,
            r##"<text x="{:.1}" y="{:.1}" text-anchor="middle" fill="#666">{}</text>"##,
            left + slot * (n as f64 + 0.5),
            top_pad + plot_h + 18.0,
            escape(label)
        );
    }
    for (s, (_, values)) in series.iter().enumerate() {
        let color = PALETTE[s % PALETTE.len()];
        if kind == "line" {
            let points: Vec<String> = values
                .iter()
                .enumerate()
                .map(|(n, v)| format!("{:.1},{:.1}", left + slot * (n as f64 + 0.5), y_of(*v)))
                .collect();
            let _ = write!(
                svg,
                r#"<polyline points="{}" fill="none" stroke="{color}" stroke-width="2.5" stroke-linejoin="round"/>"#,
                points.join(" ")
            );
            for p in &points {
                let (x, y) = p.split_once(',').unwrap_or_default();
                let _ = write!(svg, r#"<circle cx="{x}" cy="{y}" r="3" fill="{color}"/>"#);
            }
        } else {
            let group = slot * 0.72;
            let bar = group / series.len() as f64;
            for (n, v) in values.iter().enumerate() {
                let x = left + slot * n as f64 + (slot - group) / 2.0 + bar * s as f64;
                let (y0, y1) = (y_of(v.max(0.0)), y_of(v.min(0.0)));
                let _ = write!(
                    svg,
                    r#"<rect x="{x:.1}" y="{y0:.1}" width="{:.1}" height="{:.1}" rx="2" fill="{color}"/>"#,
                    (bar - 2.0).max(1.0),
                    (y1 - y0).max(0.5)
                );
            }
        }
    }
    let _ = write!(
        svg,
        r##"<line x1="{left}" x2="{}" y1="{:.1}" y2="{:.1}" stroke="#999"/>"##,
        left + plot_w,
        y_of(0.0),
        y_of(0.0)
    );
    if legend {
        let mut x = left;
        for (s, (name, _)) in series.iter().enumerate() {
            let _ = write!(
                svg,
                r##"<rect x="{x}" y="{}" width="12" height="12" rx="2" fill="{}"/><text x="{}" y="{}" fill="#333">{}</text>"##,
                height - 22.0,
                PALETTE[s % PALETTE.len()],
                x + 18.0,
                height - 11.5,
                escape(name)
            );
            x += 30.0 + name.chars().count() as f64 * 7.0;
        }
    }
    svg.push_str("</svg>");
    Ok(svg)
}

/// Loads `page` in a tab of its own at `width` by `height` and saves a PNG of it to `png`.
fn photograph(
    cx: &Cx<'_>,
    page: &Path,
    png: &Path,
    width: u32,
    height: u32,
    wait_for: Option<&str>,
) -> Result<(), Error> {
    let bytes = with_session(cx, |s| {
        let tab = s.tab("media")?;
        tab.resize(width, height)?;
        tab.navigate(&format!("file://{}", page.display()))?;
        if let Some(check) = wait_for {
            for _ in 0..50 {
                if tab.eval(check)?.as_bool().unwrap_or(false) {
                    break;
                }
                tab.pump(std::time::Duration::from_millis(200))?;
            }
        }
        tab.png(true)
    })?;
    std::fs::write(png, bytes).map_err(|e| format!("Could not save the picture: {e}").into())
}

fn image_card(title: &str, png: &Path, source: Option<&Path>) -> String {
    let mut card = ToolCard::new(CardKind::Image, title)
        .image(png.to_string_lossy())
        .action(open("Open", png))
        .action(CardAction::SaveAs {
            label: "Save as".into(),
            path: png.to_string_lossy().into_owned(),
        });
    if let Some(source) = source {
        card = card.row(row("Source", source.to_string_lossy()));
    }
    card.data(json!({"path": png})).to_json()
}

fn visualize(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let title = text(args, "title");
    let width = number(args, "width", 760).clamp(200, 2400);
    let height = number(args, "height", 440).clamp(150, 2400);
    let dir = cx.out_dir("visuals")?;
    let name = slug(if title.is_empty() { "visual" } else { title });
    let (source, page) = if args["chart"].is_object() {
        let svg = chart_svg(&args["chart"], title, width as f64, height as f64)?;
        let source = dir.join(format!("{name}.svg"));
        std::fs::write(&source, &svg).map_err(|e| e.to_string())?;
        (source.clone(), wrap(&svg))
    } else if !text(args, "svg").is_empty() {
        let svg = args["svg"].as_str().unwrap_or_default();
        let source = dir.join(format!("{name}.svg"));
        std::fs::write(&source, svg).map_err(|e| e.to_string())?;
        (source, wrap(svg))
    } else if !text(args, "html").is_empty() {
        let html = args["html"].as_str().unwrap_or_default().to_string();
        let source = dir.join(format!("{name}.html"));
        std::fs::write(&source, &html).map_err(|e| e.to_string())?;
        (source, html)
    } else {
        return Err("Give chart, svg or html".into());
    };
    let page_path = dir.join(format!("{name}.page.html"));
    std::fs::write(&page_path, page).map_err(|e| e.to_string())?;
    let png = dir.join(format!("{name}.png"));
    photograph(
        cx,
        &page_path,
        &png,
        u32::try_from(width).unwrap_or(760),
        u32::try_from(height).unwrap_or(440),
        None,
    )?;
    let _ = std::fs::remove_file(&page_path);
    Ok(image_card(
        if title.is_empty() { "Visual" } else { title },
        &png,
        Some(&source),
    ))
}

/// A page showing only `svg`.
fn wrap(svg: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>html,body{{margin:0;background:#fff}}svg{{display:block}}</style></head><body>{svg}</body></html>"
    )
}

/// The first LaTeX compiler on PATH, with the arguments that build `doc.tex` into a PDF.
fn compiler() -> Option<(&'static str, Vec<&'static str>)> {
    let on_path = |p: &str| {
        std::env::var_os("PATH")
            .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(p).is_file()))
    };
    [
        ("tectonic", vec!["--keep-logs", "doc.tex"]),
        (
            "latexmk",
            vec![
                "-pdf",
                "-no-shell-escape",
                "-interaction=nonstopmode",
                "doc.tex",
            ],
        ),
        (
            "pdflatex",
            vec!["-no-shell-escape", "-interaction=nonstopmode", "doc.tex"],
        ),
        (
            "lualatex",
            vec!["-no-shell-escape", "-interaction=nonstopmode", "doc.tex"],
        ),
        (
            "xelatex",
            vec!["-no-shell-escape", "-interaction=nonstopmode", "doc.tex"],
        ),
    ]
    .into_iter()
    .find(|(p, _)| on_path(p))
}

fn latex(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let source = required(args, "source")?;
    let dir = cx
        .out_dir("latex")?
        .join(format!("tex-{}", crate::core::system::now_ms()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if source.contains("\\documentclass") {
        return latex_document(cx, &dir, source);
    }
    // An equation is typeset by KaTeX in the chat's browser, which needs no TeX install.
    let display = args["display"].as_bool().unwrap_or(true);
    let page = format!(
        r#"<!doctype html><html><head><meta charset="utf-8">
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.css">
<script src="https://cdn.jsdelivr.net/npm/katex@0.16.11/dist/katex.min.js"></script>
<style>html,body{{margin:0;background:#fff}}#m{{display:inline-block;padding:18px 24px;font-size:{}px}}#m .katex-display{{margin:0}}</style></head>
<body><div id="m"></div><script>
try {{ katex.render({}, document.getElementById('m'), {{displayMode: {display}, throwOnError: true}}); window.__done = true; }}
catch (e) {{ document.getElementById('m').textContent = e.message; window.__done = true; window.__error = e.message; }}
</script></body></html>"#,
        if display { 28 } else { 20 },
        Value::from(source)
    );
    let page_path = dir.join("equation.html");
    std::fs::write(&page_path, page).map_err(|e| e.to_string())?;
    let png = dir.join("equation.png");
    let error = with_session(cx, |s| {
        let tab = s.tab("media")?;
        tab.resize(900, 200)?;
        tab.navigate(&format!("file://{}", page_path.display()))?;
        for _ in 0..50 {
            if tab
                .eval("window.__done === true")?
                .as_bool()
                .unwrap_or(false)
            {
                break;
            }
            tab.pump(std::time::Duration::from_millis(200))?;
        }
        if tab
            .eval("typeof katex === 'undefined'")?
            .as_bool()
            .unwrap_or(false)
        {
            return Err("KaTeX did not load; the browser needs to reach cdn.jsdelivr.net".into());
        }
        let error = tab
            .eval("window.__error || ''")?
            .as_str()
            .unwrap_or_default()
            .to_string();
        // Only the equation's box, at twice the size so it stays sharp on the card. A narrow
        // viewport would switch Chrome to its phone layout, which shrinks the page.
        let r = tab.eval("(() => { const r = document.getElementById('m').getBoundingClientRect(); return [r.x, r.y, Math.ceil(r.width), Math.ceil(r.height)]; })()")?;
        let at = |i: usize, or: f64| r[i].as_f64().unwrap_or(or);
        let region = [
            at(0, 0.0),
            at(1, 0.0),
            at(2, 400.0).clamp(40.0, 3000.0),
            at(3, 100.0).clamp(20.0, 2000.0),
        ];
        std::fs::write(&png, tab.png_region(region, 2.0)?).map_err(|e| e.to_string())?;
        Ok(error)
    })?;
    if !error.is_empty() {
        return Err(format!("The LaTeX did not typeset: {error}").into());
    }
    std::fs::write(dir.join("equation.tex"), source).map_err(|e| e.to_string())?;
    Ok(image_card(
        "Equation",
        &png,
        Some(&dir.join("equation.tex")),
    ))
}

/// Compiles a whole document to a PDF, with a picture of its first page when `pdftoppm` is there.
fn latex_document(cx: &Cx<'_>, dir: &Path, source: &str) -> Result<String, Error> {
    let (program, args) = compiler().ok_or("Typesetting a whole document needs a TeX compiler: install tectonic (pacman -S tectonic, brew install tectonic or apt install tectonic) or TeX Live")?;
    cx.authorize_command(
        program,
        "Compile LaTeX document?",
        &format!("Run {program} on doc.tex in {}", dir.display()),
    )?;
    std::fs::write(dir.join("doc.tex"), source).map_err(|e| e.to_string())?;
    let out = crate::platform::command(program)
        .args(&args)
        .current_dir(dir)
        // Paranoid TeX file I/O: restrict \input / \openin / \openout to the temp folder.
        .env("openin_any", "p")
        .env("openout_any", "p")
        .output()
        .map_err(|e| format!("Could not run {program}: {e}"))?;
    let pdf = dir.join("doc.pdf");
    if !pdf.is_file() {
        let log = String::from_utf8_lossy(&out.stdout);
        let errors: Vec<&str> = log
            .lines()
            .filter(|l| l.starts_with('!') || l.contains("error"))
            .take(12)
            .collect();
        return Err(format!(
            "{program} made no PDF:\n{}",
            if errors.is_empty() {
                log.lines().rev().take(12).collect::<Vec<_>>().join("\n")
            } else {
                errors.join("\n")
            }
        )
        .into());
    }
    let page = dir.join("page");
    let png: Option<PathBuf> = crate::platform::command("pdftoppm")
        .args(["-png", "-r", "110", "-singlefile", "-f", "1", "-l", "1"])
        .arg(&pdf)
        .arg(&page)
        .status()
        .ok()
        .filter(std::process::ExitStatus::success)
        .map(|_| dir.join("page.png"));
    let mut card = ToolCard::new(CardKind::File, "doc.pdf")
        .row(row(
            format!("Typeset with {program}"),
            pdf.to_string_lossy(),
        ))
        .action(open("Open", &pdf))
        .action(CardAction::SaveAs {
            label: "Save as".into(),
            path: pdf.to_string_lossy().into_owned(),
        });
    if let Some(png) = png.filter(|p| p.is_file()) {
        card = card.image(png.to_string_lossy());
    }
    Ok(card.data(json!({"path": pdf})).to_json())
}

fn image_gen(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let prompt = required(args, "prompt")?;
    let size = match text(args, "size") {
        "" => "1024x1024",
        s => s,
    };
    let quality = match text(args, "quality") {
        "" => "medium",
        q => q,
    };
    let png = cx.out_dir("images")?.join(format!("{}.png", slug(prompt)));
    // A ChatGPT sign-in makes images on the person's plan, as the ChatGPT app does, so it
    // comes first; an API key is billed per image.
    if let Some(codex) = codex_signed_in() {
        cx.confirm(
            "Make an image with ChatGPT?",
            &format!("{prompt}\n{size}, {quality} quality, counts toward your ChatGPT plan"),
        )?;
        let made = codex_image(&codex, prompt, size, quality, &cx.out_dir("images")?)?;
        std::fs::copy(&made, &png).map_err(|e| format!("Could not save the image: {e}"))?;
        return Ok(image_card(prompt, &png, None));
    }
    let key = crate::core::provider::api::read_secret("OPENAI_API_KEY")
        .or_else(|| std::env::var("OPENAI_API_KEY").ok())
        .filter(|k| !k.trim().is_empty())
        .ok_or(
            "Making images needs Codex signed in with ChatGPT, or an OpenAI API key in Settings, Providers",
        )?;
    cx.confirm(
        "Make an image with OpenAI?",
        &format!("{prompt}\n{size}, {quality} quality, billed to your OpenAI account"),
    )?;
    // OPENAI_BASE_URL is the variable OpenAI's own SDKs read, for proxies and compatible gateways.
    let base = std::env::var("OPENAI_BASE_URL")
        .ok()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| "https://api.openai.com/v1".into());
    let mut response = ureq::post(&format!(
        "{}/images/generations",
        base.trim().trim_end_matches('/')
    ))
    .header("Authorization", &format!("Bearer {}", key.trim()))
    .send_json(
        json!({"model": "gpt-image-1", "prompt": prompt, "size": size, "quality": quality, "n": 1}),
    )
    .map_err(|e| format!("OpenAI did not make the image: {e}"))?;
    let body: Value = response
        .body_mut()
        .read_json()
        .map_err(|e| format!("OpenAI's answer was unreadable: {e}"))?;
    let data = body["data"][0]["b64_json"].as_str().ok_or_else(|| {
        format!(
            "OpenAI sent no image: {}",
            body["error"]["message"]
                .as_str()
                .unwrap_or("no reason given")
        )
    })?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| format!("The image was unreadable: {e}"))?;
    std::fs::write(&png, bytes).map_err(|e| format!("Could not save the image: {e}"))?;
    Ok(image_card(prompt, &png, None))
}

/// The Codex CLI and its home folder, when Codex is signed in with a `ChatGPT` account.
fn codex_signed_in() -> Option<(PathBuf, PathBuf)> {
    let home = crate::providers::codex::home()?;
    let auth: Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("auth.json")).ok()?).ok()?;
    let chatgpt =
        auth["auth_mode"].as_str() == Some("chatgpt") && auth["tokens"]["access_token"].is_string();
    let binary = crate::providers::codex::cli::binary()?;
    chatgpt.then_some((binary, home))
}

/// How long Codex may take to make one image before it is stopped.
const CODEX_IMAGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// Has Codex make one image with its built-in image tool and returns where Codex saved it.
///
/// Codex runs read-only in `dir`, with no stdin, so it can do nothing but answer.
fn codex_image(
    (binary, home): &(PathBuf, PathBuf),
    prompt: &str,
    size: &str,
    quality: &str,
    dir: &Path,
) -> Result<PathBuf, Error> {
    let shape = match size {
        "1536x1024" => "landscape (1536x1024)",
        "1024x1536" => "portrait (1024x1536)",
        _ => "square (1024x1024)",
    };
    let ask = format!(
        "Use your built-in image generation tool exactly once to make this image, {shape}, {quality} quality. \
         Do not run commands or edit files. Then reply with only the word done.\n\nImage: {prompt}"
    );
    let log = dir.join(".codex-image.jsonl");
    let out = std::fs::File::create(&log).map_err(|e| format!("Could not start Codex: {e}"))?;
    let mut child = crate::platform::command(binary)
        .args([
            "exec",
            "--json",
            "--ephemeral",
            "--skip-git-repo-check",
            "--color",
            "never",
        ])
        .args([
            "--sandbox",
            "read-only",
            "--enable",
            "image_generation",
            "--cd",
        ])
        .arg(dir)
        .arg(&ask)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start Codex: {e}"))?;
    let started = std::time::Instant::now();
    loop {
        if child
            .try_wait()
            .map_err(|e| format!("Codex stopped: {e}"))?
            .is_some()
        {
            break;
        }
        if started.elapsed() > CODEX_IMAGE_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Codex took too long to make the image".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let events = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let thread = codex_thread(&events)?;
    newest_png(&home.join("generated_images").join(thread))
        .ok_or_else(|| "Codex finished without making an image".into())
}

/// The thread `codex exec --json` ran in, or the reason its turn failed.
pub(super) fn codex_thread(events: &str) -> Result<String, String> {
    let mut thread = None;
    for event in events
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        match event["type"].as_str() {
            Some("thread.started") => thread = event["thread_id"].as_str().map(str::to_string),
            Some("turn.failed") => {
                let why = event["error"]["message"]
                    .as_str()
                    .unwrap_or("no reason given");
                return Err(format!("Codex could not make the image: {why}"));
            }
            Some("error") => {
                let why = event["message"].as_str().unwrap_or("no reason given");
                return Err(format!("Codex could not make the image: {why}"));
            }
            _ => {}
        }
    }
    thread
        .filter(|t| !t.is_empty() && !t.contains(['/', '\\', '.']))
        .ok_or_else(|| "Codex did not start".to_string())
}

/// The most recently written PNG in `dir`.
fn newest_png(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")))
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

/// A number from `seed` that stays the same for the same seed.
fn hash(seed: &str, salt: u64) -> u64 {
    seed.bytes().fold(0xcbf2_9ce4_8422_2325 ^ salt, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The pet named `name` as SVG, and what kind it is.
pub(super) fn pet_svg(name: &str) -> (String, &'static str) {
    let kinds = ["cat", "fox", "bunny", "owl", "blob"];
    let kind = kinds[usize::try_from(hash(name, 1) % kinds.len() as u64).unwrap_or(0)];
    let hue = hash(name, 2) % 360;
    let body = format!("hsl({hue},55%,62%)");
    let dark = format!("hsl({hue},45%,38%)");
    let belly = format!("hsl({hue},60%,84%)");
    let eye_gap = 22 + hash(name, 3) % 10;
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="240" viewBox="0 0 240 240"><ellipse cx="120" cy="214" rx="64" ry="10" fill="#000" opacity="0.12"/>"##,
    );
    let ears = match kind {
        "cat" => format!(
            r#"<path d="M70 92 L82 44 L108 80 Z" fill="{body}"/><path d="M170 92 L158 44 L132 80 Z" fill="{body}"/>"#
        ),
        "fox" => format!(
            r#"<path d="M66 96 L74 34 L112 78 Z" fill="{dark}"/><path d="M174 96 L166 34 L128 78 Z" fill="{dark}"/>"#
        ),
        "bunny" => format!(
            r#"<ellipse cx="96" cy="50" rx="13" ry="40" fill="{body}"/><ellipse cx="144" cy="50" rx="13" ry="40" fill="{body}"/><ellipse cx="96" cy="52" rx="6" ry="28" fill="{belly}"/><ellipse cx="144" cy="52" rx="6" ry="28" fill="{belly}"/>"#
        ),
        "owl" => format!(
            r#"<path d="M76 84 L86 56 L104 76 Z" fill="{dark}"/><path d="M164 84 L154 56 L136 76 Z" fill="{dark}"/>"#
        ),
        _ => String::new(),
    };
    svg.push_str(&ears);
    let _ = write!(
        svg,
        r#"<ellipse cx="120" cy="140" rx="70" ry="68" fill="{body}"/><ellipse cx="120" cy="162" rx="40" ry="34" fill="{belly}"/>"#
    );
    let (lx, rx) = (120 - eye_gap, 120 + eye_gap);
    let eye_r = if kind == "owl" { 15 } else { 9 };
    if kind == "owl" {
        let _ = write!(
            svg,
            r##"<circle cx="{lx}" cy="122" r="{eye_r}" fill="#fff"/><circle cx="{rx}" cy="122" r="{eye_r}" fill="#fff"/>"##
        );
    }
    let _ = write!(
        svg,
        r##"<circle cx="{lx}" cy="122" r="7" fill="#222"/><circle cx="{rx}" cy="122" r="7" fill="#222"/><circle cx="{}" cy="119" r="2.4" fill="#fff"/><circle cx="{}" cy="119" r="2.4" fill="#fff"/>"##,
        lx + 2,
        rx + 2
    );
    let mouth = if kind == "owl" {
        r##"<path d="M113 138 L127 138 L120 148 Z" fill="#E9A03B"/>"##.to_string()
    } else {
        r##"<path d="M110 142 Q120 150 130 142" stroke="#222" stroke-width="3" fill="none" stroke-linecap="round"/>"##.to_string()
    };
    svg.push_str(&mouth);
    let _ = write!(
        svg,
        r##"<ellipse cx="{}" cy="140" rx="9" ry="5" fill="#F28B9B" opacity="0.6"/><ellipse cx="{}" cy="140" rx="9" ry="5" fill="#F28B9B" opacity="0.6"/>"##,
        lx - 14,
        rx + 14
    );
    svg.push_str("</svg>");
    (svg, kind)
}

fn hatch_pet(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let name = match text(args, "name") {
        "" => cx.chat.title.clone(),
        n => n.to_string(),
    };
    let name = if name.trim().is_empty() {
        "Patch".to_string()
    } else {
        name
    };
    let (svg, kind) = pet_svg(&name);
    let dir = cx.out_dir("pet")?;
    let source = dir.join(format!("{}.svg", slug(&name)));
    std::fs::write(&source, &svg).map_err(|e| e.to_string())?;
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
        .map_err(|e| format!("The pet did not draw: {e}"))?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(480, 480).ok_or("No room to draw the pet")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(2.0, 2.0),
        &mut pixmap.as_mut(),
    );
    let png = source.with_extension("png");
    pixmap
        .save_png(&png)
        .map_err(|e| format!("Could not save the pet: {e}"))?;
    let card = ToolCard::new(CardKind::Image, format!("{name} hatched"))
        .body(format!("A {kind}"))
        .image(png.to_string_lossy())
        .action(open("Open", &png))
        .data(json!({"name": name, "kind": kind, "path": png}));
    Ok(card.to_json())
}
