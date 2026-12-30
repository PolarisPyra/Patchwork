//! The artifact tools: pages, documents, drawings and data the agent makes for the person,
//! kept with the chat, versioned on each change, opened in the canvas and photographed in
//! the chat's browser.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use patchwork_domain::chats::{CardAction, CardKind, ToolCard};
use serde_json::{Value, json};

use super::browser::{self, with_session};
use super::{Cx, open, required, row, spec, text};
use crate::core::Error;

const CREATE: &str = "create_artifact";
const UPDATE: &str = "update_artifact";
const GET: &str = "get_artifact";
const LIST: &str = "list_artifacts";
const RENAME: &str = "rename_artifact";
const DUPLICATE: &str = "duplicate_artifact";
const DELETE: &str = "delete_artifact";
const RENDER: &str = "render_artifact";
const VERIFY: &str = "verify_artifact";
const SCREENSHOT: &str = "screenshot_artifact";
const TEMPLATES: &str = "list_artifact_templates";
const RUN_CODE: &str = "run_artifact_code";

/// The kinds of artifact, with the file extension each is saved under.
const KINDS: [(&str, &str); 8] = [
    ("html", "html"),
    ("markdown", "md"),
    ("presentation", "md"),
    ("spreadsheet", "csv"),
    ("svg", "svg"),
    ("json", "json"),
    ("code", "txt"),
    ("text", "txt"),
];

/// The most versions kept of an artifact.
const VERSIONS: usize = 30;

/// Starting points, by name: kind, what it is for, and its content.
const TEMPLATES_LIST: [(&str, &str, &str, &str); 7] = [
    (
        "slides",
        "presentation",
        "A short deck: a title slide, then a slide per point.",
        "# Untitled\n\nWhat this deck is about\n\n---\n\n## First point\n\n- One\n- Two\n\n---\n\n## Next steps\n\n- One\n",
    ),
    (
        "sheet",
        "spreadsheet",
        "A table with a header row.",
        "Item,Owner,Due,Amount\nFirst,,2027-01-01,0\n",
    ),
    (
        "page",
        "html",
        "A single page with a heading and readable text.",
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Untitled</title>\n<style>\n  :root { color-scheme: light dark; font-family: system-ui, sans-serif; line-height: 1.5; }\n  body { max-width: 44rem; margin: 3rem auto; padding: 0 1.25rem; }\n</style>\n</head>\n<body>\n<h1>Untitled</h1>\n<p></p>\n</body>\n</html>\n",
    ),
    (
        "dashboard",
        "html",
        "A grid of figures with a chart area.",
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Dashboard</title>\n<style>\n  :root { color-scheme: light dark; font-family: system-ui, sans-serif; }\n  body { margin: 2rem; }\n  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr)); gap: 1rem; }\n  .figure { padding: 1rem; border-radius: 8px; background: color-mix(in srgb, currentColor 6%, transparent); }\n  .figure b { display: block; font-size: 1.8rem; font-variant-numeric: tabular-nums; }\n</style>\n</head>\n<body>\n<h1>Dashboard</h1>\n<div class=\"grid\">\n  <div class=\"figure\">Users<b>0</b></div>\n  <div class=\"figure\">Revenue<b>0</b></div>\n  <div class=\"figure\">Growth<b>0%</b></div>\n</div>\n<svg id=\"chart\" width=\"100%\" height=\"240\"></svg>\n</body>\n</html>\n",
    ),
    (
        "document",
        "markdown",
        "A document with a title, summary and sections.",
        "# Title\n\nOne paragraph on what this is and why it matters.\n\n## Background\n\n## Proposal\n\n## Open questions\n",
    ),
    (
        "diagram",
        "svg",
        "An empty drawing with a box and an arrow.",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"640\" height=\"360\" viewBox=\"0 0 640 360\">\n  <rect width=\"640\" height=\"360\" fill=\"#ffffff\"/>\n  <rect x=\"60\" y=\"140\" width=\"160\" height=\"80\" rx=\"8\" fill=\"none\" stroke=\"#333\" stroke-width=\"2\"/>\n  <line x1=\"220\" y1=\"180\" x2=\"400\" y2=\"180\" stroke=\"#333\" stroke-width=\"2\"/>\n</svg>\n",
    ),
    (
        "data",
        "json",
        "A list of records.",
        "{\n  \"records\": []\n}\n",
    ),
];

/// What is known about an artifact besides its content.
fn meta_of(dir: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("meta.json")).ok()?).ok()
}

fn root(cx: &Cx<'_>) -> Result<PathBuf, Error> {
    cx.out_dir("artifacts")
}

/// The folder of the artifact `id` (or its title).
fn find(cx: &Cx<'_>, id: &str) -> Result<(PathBuf, Value), Error> {
    let root = root(cx)?;
    let direct = root.join(id);
    if let Some(meta) = (!id.contains(['/', '\\', '.']))
        .then(|| meta_of(&direct))
        .flatten()
    {
        return Ok((direct, meta));
    }
    for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        if let Some(meta) = meta_of(&entry.path())
            && meta["title"]
                .as_str()
                .is_some_and(|t| t.eq_ignore_ascii_case(id))
        {
            return Ok((entry.path(), meta));
        }
    }
    Err(format!("No artifact is called {id}; list_artifacts shows them").into())
}

/// The file holding the artifact's content.
fn content_path(dir: &Path, meta: &Value) -> PathBuf {
    dir.join(meta["file"].as_str().unwrap_or("content.txt"))
}

fn ext(kind: &str) -> Result<&'static str, Error> {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, e)| *e)
        .ok_or_else(|| format!("kind is one of {}", KINDS.map(|(k, _)| k).join(", ")).into())
}

/// Writes `content` as the artifact's newest version, keeping the one before.
fn save(dir: &Path, meta: &mut Value, content: &str) -> Result<(), Error> {
    let path = content_path(dir, meta);
    let version = meta["version"].as_u64().unwrap_or(0);
    if path.exists() && version > 0 {
        let old = dir.join("versions");
        std::fs::create_dir_all(&old).map_err(|e| e.to_string())?;
        let _ = std::fs::copy(
            &path,
            old.join(format!(
                "{version}-{}",
                meta["file"].as_str().unwrap_or("content.txt")
            )),
        );
        let mut kept: Vec<_> = std::fs::read_dir(&old)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        kept.sort_by_key(|p| {
            p.file_name()
                .and_then(|n| n.to_str()?.split('-').next()?.parse::<u64>().ok())
                .unwrap_or(0)
        });
        for stale in kept.iter().take(kept.len().saturating_sub(VERSIONS)) {
            let _ = std::fs::remove_file(stale);
        }
    }
    std::fs::write(&path, content).map_err(|e| format!("Could not save the artifact: {e}"))?;
    meta["version"] = Value::from(version + 1);
    meta["updated"] = Value::from(crate::core::system::now_ms());
    meta["bytes"] = Value::from(content.len());
    std::fs::write(
        dir.join("meta.json"),
        serde_json::to_string_pretty(meta).unwrap_or_default(),
    )
    .map_err(|e| format!("Could not save the artifact: {e}"))?;
    Ok(())
}

fn card(dir: &Path, meta: &Value, said: &str) -> String {
    let path = content_path(dir, meta);
    let id = meta["id"].as_str().unwrap_or_default();
    let kind = meta["kind"].as_str().unwrap_or_default();
    let shown = match kind {
        "presentation" | "spreadsheet" => page_of(dir, meta).unwrap_or_else(|_| path.clone()),
        _ => path.clone(),
    };
    let mut card = ToolCard::new(
        CardKind::Artifact,
        meta["title"].as_str().unwrap_or("Untitled"),
    )
    .row(row(format!("{kind}, version {}", meta["version"]), said))
    .action(open("Open", &shown))
    .action(CardAction::SaveAs {
        label: "Save as".into(),
        path: path.to_string_lossy().into_owned(),
    });
    if shows_in_browser(kind) {
        card = card.action(CardAction::RunTool {
            label: "Screenshot".into(),
            tool: SCREENSHOT.into(),
            args: json!({"id": id}).to_string(),
        });
    }
    if let Some(shot) = meta["screenshot"]
        .as_str()
        .filter(|s| Path::new(s).is_file())
    {
        card = card.image(shot);
    }
    card.data(json!({"id": id, "path": path, "kind": kind}))
        .to_json()
}

/// Whether an artifact of `kind` has a page the browser can draw.
fn shows_in_browser(kind: &str) -> bool {
    matches!(
        kind,
        "html" | "svg" | "markdown" | "presentation" | "spreadsheet"
    )
}

/// `text` with HTML's special characters escaped.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The inline parts of a Markdown line as HTML: code, bold, italics and links.
fn inline(line: &str) -> String {
    let mut out = escape(line);
    for (pattern, with) in [
        (r"`([^`]+)`", "<code>$1</code>"),
        (r"\*\*([^*]+)\*\*", "<b>$1</b>"),
        (r"\*([^*]+)\*", "<i>$1</i>"),
        (r"\[([^\]]+)\]\(([^)]+)\)", "<a href=\"$2\">$1</a>"),
    ] {
        if let Ok(re) = regex::Regex::new(pattern) {
            out = re.replace_all(&out, with).into_owned();
        }
    }
    out
}

/// A Markdown document as a page: headings, paragraphs, lists, quotes and code blocks.
pub(super) fn markdown_page(title: &str, source: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title><style>:root{{color-scheme:light;font-family:system-ui,sans-serif;line-height:1.55}}body{{max-width:46rem;margin:2.5rem auto;padding:0 1.25rem}}pre{{background:#f4f4f4;padding:.8rem;border-radius:6px;overflow:auto}}code{{font-family:ui-monospace,monospace}}blockquote{{margin:0;padding-left:1rem;color:#555}}</style></head><body>{}</body></html>",
        escape(title),
        markdown_body(source)
    )
}

/// The slides of a presentation's Markdown, split at lines that are only `---`.
pub(super) fn slides(source: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for line in source.lines() {
        if line.trim() == "---" {
            out.push(String::new());
        } else if let Some(last) = out.last_mut() {
            last.push_str(line);
            last.push('\n');
        }
    }
    out
}

/// A presentation as a deck of 16:9 slides, one after another; arrow keys move between them.
pub(super) fn deck_page(title: &str, source: &str) -> String {
    let all = slides(source);
    let mut body = String::new();
    for (n, slide) in all.iter().enumerate() {
        let _ = write!(
            body,
            "<section id=\"s{}\"><div class=\"in\">{}</div><footer>{} / {}</footer></section>",
            n + 1,
            markdown_body(slide),
            n + 1,
            all.len()
        );
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title><style>:root{{color-scheme:light;font-family:system-ui,sans-serif;line-height:1.4}}body{{margin:0;padding:24px 0;background:#e8e8ec}}section{{position:relative;width:960px;aspect-ratio:16/9;margin:0 auto 24px;background:#fff;border-radius:8px;box-sizing:border-box;padding:64px 80px;overflow:hidden;display:flex;align-items:center}}section .in{{width:100%}}section:first-child .in{{text-align:center}}h1{{font-size:48px;margin:0 0 16px}}h2{{font-size:36px;margin:0 0 24px}}p,li{{font-size:24px}}footer{{position:absolute;right:32px;bottom:20px;font-size:14px;color:#777}}pre{{background:#f4f4f4;padding:.8rem;border-radius:6px}}@media print{{body{{padding:0;background:none}}section{{margin:0;border-radius:0;break-after:page}}}}</style></head><body>{body}<script>let at=0;const all=[...document.querySelectorAll('section')];addEventListener('keydown',e=>{{const d={{ArrowRight:1,ArrowDown:1,PageDown:1,' ':1,ArrowLeft:-1,ArrowUp:-1,PageUp:-1}}[e.key];if(!d)return;e.preventDefault();at=Math.max(0,Math.min(all.length-1,at+d));all[at].scrollIntoView({{behavior:'smooth',block:'center'}});}});</script></body></html>",
        escape(title)
    )
}

/// The rows of comma separated values, with quoted fields that may hold commas, quotes and
/// line breaks.
pub(super) fn csv_rows(source: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', true) => quoted = false,
            ('"', false) if field.is_empty() => quoted = true,
            (',', false) => row.push(std::mem::take(&mut field)),
            ('\r', false) => {}
            ('\n', false) => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// The name of the zero-based column `n` as a spreadsheet writes it: A to Z, then AA.
fn column_name(mut n: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(char::from(b'A' + u8::try_from(n % 26).unwrap_or(0)));
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    name.iter().rev().collect()
}

/// A spreadsheet as a grid with column letters and row numbers; the first row reads as headers.
pub(super) fn sheet_page(title: &str, source: &str) -> String {
    let rows = csv_rows(source);
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut body = String::from("<table><thead><tr><th></th>");
    for c in 0..width {
        let _ = write!(body, "<th>{}</th>", column_name(c));
    }
    body.push_str("</tr></thead><tbody>");
    for (n, cells) in rows.iter().enumerate() {
        let _ = write!(body, "<tr><th>{}</th>", n + 1);
        for c in 0..width {
            let cell = cells.get(c).map_or("", String::as_str);
            let number = cell.trim().parse::<f64>().is_ok();
            let tag = if n == 0 { "b" } else { "span" };
            let _ = write!(
                body,
                "<td{}><{tag}>{}</{tag}></td>",
                if number { " class=\"n\"" } else { "" },
                escape(cell)
            );
        }
        body.push_str("</tr>");
    }
    body.push_str("</tbody></table>");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{}</title><style>:root{{color-scheme:light;font-family:system-ui,sans-serif;font-size:13px}}body{{margin:0}}table{{border-collapse:collapse}}th,td{{border:1px solid #d6d6db;padding:4px 8px;min-width:64px;white-space:nowrap}}thead th,tbody th{{background:#f1f1f4;color:#666;font-weight:normal;position:sticky}}thead th{{top:0}}thead th:first-child{{min-width:32px}}tbody th{{left:0;min-width:32px;text-align:right}}td.n{{text-align:right;font-variant-numeric:tabular-nums}}</style></head><body>{body}</body></html>",
        escape(title)
    )
}

/// The body of a Markdown document as HTML.
fn markdown_body(source: &str) -> String {
    let mut body = String::new();
    let mut code = false;
    let mut list: Option<&str> = None;
    let mut para: Vec<String> = Vec::new();
    let flush = |body: &mut String, para: &mut Vec<String>| {
        if !para.is_empty() {
            let _ = writeln!(body, "<p>{}</p>", para.join(" "));
            para.clear();
        }
    };
    for line in source.lines() {
        if line.trim_start().starts_with("```") {
            flush(&mut body, &mut para);
            body.push_str(if code {
                "</code></pre>\n"
            } else {
                "<pre><code>"
            });
            code = !code;
            continue;
        }
        if code {
            body.push_str(&escape(line));
            body.push('\n');
            continue;
        }
        let trimmed = line.trim();
        let item = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .map(|t| ("ul", t))
            .or_else(|| {
                let (n, rest) = trimmed.split_once(". ")?;
                n.chars()
                    .all(|c| c.is_ascii_digit())
                    .then_some(("ol", rest))
            });
        if let Some(open) = list
            && item.is_none_or(|(tag, _)| tag != open)
        {
            let _ = writeln!(body, "</{open}>");
            list = None;
        }
        if let Some((tag, rest)) = item {
            flush(&mut body, &mut para);
            if list.is_none() {
                let _ = writeln!(body, "<{tag}>");
                list = Some(tag);
            }
            let _ = writeln!(body, "<li>{}</li>", inline(rest));
        } else if let Some(level) = (1..=6)
            .rev()
            .find(|n| trimmed.starts_with(&format!("{} ", "#".repeat(*n))))
        {
            flush(&mut body, &mut para);
            let _ = writeln!(
                body,
                "<h{level}>{}</h{level}>",
                inline(trimmed[level + 1..].trim())
            );
        } else if let Some(quote) = trimmed.strip_prefix("> ") {
            flush(&mut body, &mut para);
            let _ = writeln!(body, "<blockquote>{}</blockquote>", inline(quote));
        } else if trimmed == "---" {
            flush(&mut body, &mut para);
            body.push_str("<hr>\n");
        } else if trimmed.is_empty() {
            flush(&mut body, &mut para);
        } else {
            para.push(inline(trimmed));
        }
    }
    flush(&mut body, &mut para);
    if code {
        body.push_str("</code></pre>\n");
    }
    if let Some(open) = list {
        let _ = writeln!(body, "</{open}>");
    }
    body
}

/// A page that shows the artifact, written next to it, for the browser to load.
fn page_of(dir: &Path, meta: &Value) -> Result<PathBuf, Error> {
    let path = content_path(dir, meta);
    match meta["kind"].as_str().unwrap_or_default() {
        "html" | "svg" => Ok(path),
        kind @ ("markdown" | "presentation" | "spreadsheet") => {
            let source = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let title = meta["title"].as_str().unwrap_or_default();
            let page = dir.join("rendered.html");
            let html = match kind {
                "presentation" => deck_page(title, &source),
                "spreadsheet" => sheet_page(title, &source),
                _ => markdown_page(title, &source),
            };
            std::fs::write(&page, html).map_err(|e| e.to_string())?;
            Ok(page)
        }
        other => Err(format!("A {other} artifact has nothing to show in a browser").into()),
    }
}

/// Opens the artifact in a tab of its own and runs `f` there.
fn on_page<T>(
    cx: &Cx<'_>,
    dir: &Path,
    meta: &Value,
    f: impl FnOnce(&mut browser::cdp::Tab) -> Result<T, Error>,
) -> Result<T, Error> {
    let page = page_of(dir, meta)?;
    with_session(cx, |s| {
        let tab = s.tab(&format!(
            "artifact:{}",
            meta["id"].as_str().unwrap_or_default()
        ))?;
        tab.notes.console.clear();
        tab.notes.requests.clear();
        tab.navigate(&format!("file://{}", page.display()))?;
        f(tab)
    })
}

pub(super) fn tools() -> Vec<Value> {
    let id = json!({"type": "string", "description": "The artifact's id, or its title"});
    let kinds: Vec<&str> = KINDS.iter().map(|(k, _)| *k).collect();
    vec![
        spec(
            CREATE,
            "Make an artifact the person can open, keep and save: a page (html), a document (markdown), a presentation (Markdown slides separated by lines of ---), a spreadsheet (comma separated values, first row the headers), a drawing (svg), data (json), code or text. It opens in the canvas from the chat.",
            json!({
                "title": {"type": "string"},
                "kind": {"type": "string", "enum": kinds},
                "content": {"type": "string"},
                "template": {"type": "string", "description": "Start from a template in list_artifact_templates instead of content"},
                "language": {"type": "string", "description": "For code: the language, such as rust"},
            }),
            &["title"],
        ),
        spec(
            UPDATE,
            "Change an artifact: give content to replace it all, or old and new to replace one passage. The version before is kept.",
            json!({
                "id": id, "content": {"type": "string"}, "old": {"type": "string"}, "new": {"type": "string"},
            }),
            &["id"],
        ),
        spec(
            GET,
            "Read an artifact's content, or an older version of it.",
            json!({"id": id, "version": {"type": "integer"}}),
            &["id"],
        ),
        spec(LIST, "List the chat's artifacts.", json!({}), &[]),
        spec(
            RENAME,
            "Give an artifact a new title.",
            json!({"id": id, "title": {"type": "string"}}),
            &["id", "title"],
        ),
        spec(
            DUPLICATE,
            "Copy an artifact under a new title.",
            json!({"id": id, "title": {"type": "string"}}),
            &["id"],
        ),
        spec(
            DELETE,
            "Delete an artifact and its versions, after the person agrees.",
            json!({"id": id}),
            &["id"],
        ),
        spec(
            RENDER,
            "Show an artifact to the person in the canvas.",
            json!({"id": id}),
            &["id"],
        ),
        spec(
            VERIFY,
            "Check an artifact works: pages load without console errors or failed requests, drawings and data parse.",
            json!({"id": id}),
            &["id"],
        ),
        spec(
            SCREENSHOT,
            "Take a screenshot of a page, document or drawing artifact as the browser draws it.",
            json!({"id": id, "width": {"type": "integer"}, "full_page": {"type": "boolean"}}),
            &["id"],
        ),
        spec(
            RUN_CODE,
            "Run JavaScript in an artifact as the browser draws it, to read or check what it shows, such as counting slides or rows or reading a computed value. Returns what the code evaluates to.",
            json!({"id": id, "code": {"type": "string", "description": "A JavaScript expression; wrap statements in a function and call it."}}),
            &["id", "code"],
        ),
        spec(
            TEMPLATES,
            "List the templates create_artifact can start from.",
            json!({}),
            &[],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        CREATE => create(cx, args),
        UPDATE => update(cx, args),
        GET => get(cx, args),
        LIST => list(cx),
        RENAME => find(cx, required(args, "id").unwrap_or_default()).and_then(|(dir, mut meta)| {
            meta["title"] = Value::from(required(args, "title")?);
            std::fs::write(
                dir.join("meta.json"),
                serde_json::to_string_pretty(&meta).unwrap_or_default(),
            )
            .map_err(|e| e.to_string())?;
            Ok(card(&dir, &meta, "Renamed"))
        }),
        DUPLICATE => duplicate(cx, args),
        DELETE => delete(cx, args),
        RENDER => find(cx, required(args, "id").unwrap_or_default())
            .map(|(dir, meta)| card(&dir, &meta, "Opened in the canvas")),
        VERIFY => verify(cx, args),
        SCREENSHOT => screenshot(cx, args),
        RUN_CODE => run_code(cx, args),
        TEMPLATES => Ok(TEMPLATES_LIST
            .iter()
            .map(|(name, kind, about, _)| format!("{name} ({kind}): {about}"))
            .collect::<Vec<_>>()
            .join("\n")),
        _ => return None,
    })
}

fn create(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let title = required(args, "title")?;
    let (kind, content) = match text(args, "template") {
        "" => (
            match text(args, "kind") {
                "" => "markdown",
                k => k,
            }
            .to_string(),
            args["content"].as_str().unwrap_or_default().to_string(),
        ),
        name => {
            let (_, kind, _, body) = TEMPLATES_LIST
                .iter()
                .find(|(n, ..)| *n == name)
                .ok_or_else(|| format!("No template {name}; list_artifact_templates shows them"))?;
            (kind.to_string(), body.replace("Untitled", title))
        }
    };
    let ext = match (kind.as_str(), text(args, "language")) {
        ("code", lang) if !lang.is_empty() => lang
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>(),
        _ => ext(&kind)?.to_string(),
    };
    let id = format!("a{}", &crate::core::system::new_id().replace('-', "")[..10]);
    let dir = root(cx)?.join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not make the artifact: {e}"))?;
    let stem: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let file = format!("{}.{ext}", if stem.is_empty() { "artifact" } else { &stem });
    let mut meta = json!({"id": id, "title": title, "kind": kind, "file": file, "created": crate::core::system::now_ms(), "version": 0});
    save(&dir, &mut meta, &content)?;
    Ok(card(&dir, &meta, "Created"))
}

fn update(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (dir, mut meta) = find(cx, required(args, "id")?)?;
    let path = content_path(&dir, &meta);
    let now = std::fs::read_to_string(&path).unwrap_or_default();
    let next = if let Some(content) = args["content"].as_str() {
        content.to_string()
    } else {
        let old = args["old"]
            .as_str()
            .filter(|o| !o.is_empty())
            .ok_or("Give content, or old and new")?;
        match now.matches(old).count() {
            0 => return Err("old is not in the artifact".into()),
            1 => now.replacen(old, args["new"].as_str().unwrap_or_default(), 1),
            n => return Err(format!("old is in the artifact {n} times; give more of it").into()),
        }
    };
    save(&dir, &mut meta, &next)?;
    meta["screenshot"] = Value::Null;
    std::fs::write(
        dir.join("meta.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;
    Ok(card(&dir, &meta, "Updated"))
}

fn get(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (dir, meta) = find(cx, required(args, "id")?)?;
    let path = match args["version"].as_u64() {
        Some(v) if Some(v) != meta["version"].as_u64() => dir
            .join("versions")
            .join(format!("{v}-{}", meta["file"].as_str().unwrap_or_default())),
        _ => content_path(&dir, &meta),
    };
    let content =
        std::fs::read_to_string(&path).map_err(|e| format!("That version is not kept: {e}"))?;
    Ok(format!(
        "{} ({}, version {})\n\n{content}",
        meta["title"].as_str().unwrap_or_default(),
        meta["kind"].as_str().unwrap_or_default(),
        args["version"]
            .as_u64()
            .unwrap_or(meta["version"].as_u64().unwrap_or(1))
    ))
}

fn list(cx: &Cx<'_>) -> Result<String, Error> {
    let mut all: Vec<(PathBuf, Value)> = std::fs::read_dir(root(cx)?)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.path(), meta_of(&e.path())?)))
        .collect();
    if all.is_empty() {
        return Ok("The chat has no artifacts.".into());
    }
    all.sort_by_key(|(_, m)| std::cmp::Reverse(m["updated"].as_u64().unwrap_or(0)));
    let mut card = ToolCard::new(
        CardKind::List,
        super::count(all.len(), "artifact", "artifacts"),
    );
    for (dir, meta) in &all {
        card = card.row(patchwork_domain::chats::CardRow {
            path: Some(content_path(dir, meta).to_string_lossy().into_owned()),
            ..row(
                meta["title"].as_str().unwrap_or_default(),
                format!(
                    "{} {}, version {}",
                    meta["id"].as_str().unwrap_or_default(),
                    meta["kind"].as_str().unwrap_or_default(),
                    meta["version"]
                ),
            )
        });
    }
    Ok(card.to_json())
}

fn duplicate(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (dir, meta) = find(cx, required(args, "id")?)?;
    let content = std::fs::read_to_string(content_path(&dir, &meta)).unwrap_or_default();
    let title = match text(args, "title") {
        "" => format!("{} copy", meta["title"].as_str().unwrap_or_default()),
        t => t.to_string(),
    };
    create(
        cx,
        &json!({"title": title, "kind": meta["kind"], "content": content}),
    )
}

fn delete(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (dir, meta) = find(cx, required(args, "id")?)?;
    let title = meta["title"].as_str().unwrap_or_default().to_string();
    cx.confirm(&format!("Delete {title}?"), "Its versions go with it.")?;
    std::fs::remove_dir_all(&dir).map_err(|e| format!("Could not delete it: {e}"))?;
    Ok(format!("Deleted {title}."))
}

fn verify(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (dir, meta) = find(cx, required(args, "id")?)?;
    let path = content_path(&dir, &meta);
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    let mut problems = Vec::new();
    match meta["kind"].as_str().unwrap_or_default() {
        "json" => {
            if let Err(e) = serde_json::from_str::<Value>(&content) {
                problems.push(format!("Not valid JSON: {e}"));
            }
        }
        "presentation" => {
            for (n, slide) in slides(&content).iter().enumerate() {
                if slide.trim().is_empty() {
                    problems.push(format!("Slide {} is empty", n + 1));
                }
            }
        }
        "spreadsheet" => {
            let rows = csv_rows(&content);
            let width = rows.first().map_or(0, Vec::len);
            for (n, cells) in rows.iter().enumerate().skip(1) {
                if cells.len() != width {
                    problems.push(format!(
                        "Row {} has {} cells, the header has {width}",
                        n + 1,
                        cells.len()
                    ));
                }
            }
        }
        "svg" => {
            if let Err(e) = resvg::usvg::Tree::from_str(
                &content,
                &resvg::usvg::Options::default(),
                &resvg::usvg::Resolvers::default(),
            ) {
                problems.push(format!("Not a valid drawing: {e}"));
            }
        }
        _ => {}
    }
    if shows_in_browser(meta["kind"].as_str().unwrap_or_default()) {
        let (console, network) = on_page(cx, &dir, &meta, |tab| {
            tab.pump(std::time::Duration::from_millis(600))?;
            Ok((
                browser::console(tab, "(?i)error|uncaught|failed|warn", false)?,
                browser::network(tab, "", false)?,
            ))
        })?;
        if !console.starts_with("No console") {
            problems.extend(console.lines().map(str::to_string));
        }
        problems.extend(
            network
                .lines()
                .filter(|l| {
                    l.contains(" net::")
                        || l.split_whitespace()
                            .nth(1)
                            .and_then(|s| s.parse::<u16>().ok())
                            .is_some_and(|s| s >= 400)
                })
                .map(|l| format!("Request failed: {l}")),
        );
    }
    let mut card = ToolCard::new(
        CardKind::Findings,
        if problems.is_empty() {
            format!("{} works", meta["title"].as_str().unwrap_or_default())
        } else {
            format!(
                "{} in {}",
                super::count(problems.len(), "problem", "problems"),
                meta["title"].as_str().unwrap_or_default()
            )
        },
    );
    for problem in &problems {
        card = card.row(patchwork_domain::chats::CardRow {
            level: "warning".into(),
            ..row(problem.clone(), "")
        });
    }
    Ok(card
        .action(open("Open", &path))
        .data(json!({"ok": problems.is_empty()}))
        .to_json())
}

fn screenshot(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (dir, mut meta) = find(cx, required(args, "id")?)?;
    let width = u32::try_from(super::number(args, "width", 1280).clamp(320, 3000)).unwrap_or(1280);
    let full = args["full_page"].as_bool().unwrap_or(true);
    let sheet = meta["kind"].as_str() == Some("spreadsheet");
    let png = on_page(cx, &dir, &meta, |tab| {
        tab.resize(width, 800)?;
        if sheet {
            // A grid is pictured to its edges, not with the empty page around it.
            let edge = tab.eval("(()=>{const r=document.querySelector('table').getBoundingClientRect();return [r.width,r.height]})()")?;
            let size = |i: usize| edge[i].as_f64().unwrap_or(1.0).max(1.0);
            return tab.png_region([0.0, 0.0, size(0), size(1)], 2.0);
        }
        tab.png(full)
    })?;
    let shot = dir.join(format!("screenshot-{}.png", meta["version"]));
    std::fs::write(&shot, png).map_err(|e| format!("Could not save the screenshot: {e}"))?;
    meta["screenshot"] = Value::from(shot.to_string_lossy());
    std::fs::write(
        dir.join("meta.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;
    Ok(card(&dir, &meta, "Screenshot taken"))
}

fn run_code(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let (dir, meta) = find(cx, required(args, "id")?)?;
    let code = required(args, "code")?;
    let value = on_page(cx, &dir, &meta, |tab| {
        tab.pump(std::time::Duration::from_millis(300))?;
        tab.eval(code)
    })?;
    Ok(browser::cut(
        &value.as_str().map_or_else(
            || serde_json::to_string_pretty(&value).unwrap_or_default(),
            str::to_string,
        ),
        4000,
    ))
}
