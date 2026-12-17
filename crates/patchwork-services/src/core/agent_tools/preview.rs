//! The preview tools: a dev server the agent starts in the chat's folder, watched in a tab of
//! the chat's browser so it can look at, click and measure what it builds.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::process::Command;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use patchwork_domain::chats::{CardAction, CardKind, CardRow, ToolCard};
use serde_json::{Value, json};

use super::browser::{self, cut, with_session};
use super::{Cx, number, required, row, spec, text};
use crate::core::Error;

const START: &str = "preview_start";
const STOP: &str = "preview_stop";
const LIST: &str = "preview_list";
const SCREENSHOT: &str = "preview_screenshot";
const SNAPSHOT: &str = "preview_snapshot";
const CLICK: &str = "preview_click";
const FILL: &str = "preview_fill";
const INSPECT: &str = "preview_inspect";
const RESIZE: &str = "preview_resize";
const CONSOLE: &str = "preview_console_logs";
const NETWORK: &str = "preview_network";
const EVAL: &str = "preview_eval";
const LOGS: &str = "preview_logs";

/// The most server output lines kept per preview.
const LOG_LINES: usize = 2000;

/// How long a server has to print its address or open its port.
const READY_WAIT: Duration = Duration::from_secs(45);

/// The files a project names its servers in, Patchwork's first; Claude's desktop app reads the
/// second, so projects set up for it work unchanged.
const LAUNCH_FILES: [&str; 2] = [".patchwork/launch.json", ".claude/launch.json"];

/// A server a project names in a launch file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Launch {
    name: String,
    command: String,
    /// The folder it runs in, relative to the project's.
    cwd: Option<String>,
    port: Option<u16>,
    url: Option<String>,
    env: Vec<(String, String)>,
}

/// The servers the launch files in `dir` name, the first of each name kept.
fn launches(dir: &std::path::Path) -> Vec<Launch> {
    let mut all: Vec<Launch> = Vec::new();
    for path in LAUNCH_FILES {
        let Ok(text) = std::fs::read_to_string(dir.join(path)) else {
            continue;
        };
        for launch in parse_launches(&text) {
            if !all.iter().any(|l| l.name == launch.name) {
                all.push(launch);
            }
        }
    }
    all
}

/// The servers a launch file names: `configurations` with a `name` and either a `command` or
/// a `runtimeExecutable` with `runtimeArgs`, and optionally `cwd`, `port`, `url` and `env`.
/// Comment lines are allowed, as in editors' launch files; entries without a command are left
/// out.
fn parse_launches(text: &str) -> Vec<Launch> {
    let value = serde_json::from_str::<Value>(text).or_else(|_| {
        let kept: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        serde_json::from_str::<Value>(&kept.join("\n"))
    });
    let Ok(value) = value else {
        return Vec::new();
    };
    let Some(entries) = value["configurations"].as_array() else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|e| {
            let command = if let Some(c) = e["command"].as_str() {
                c.trim().to_string()
            } else {
                let program = e["runtimeExecutable"].as_str()?;
                let args = e["runtimeArgs"].as_array().into_iter().flatten();
                std::iter::once(program)
                    .chain(args.filter_map(Value::as_str))
                    .map(shell_word)
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let name = e["name"].as_str().unwrap_or_default().trim();
            if command.is_empty() || name.is_empty() {
                return None;
            }
            let port = e["port"]
                .as_u64()
                .or_else(|| e["port"].as_str().and_then(|p| p.parse().ok()))
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p > 0);
            let env = e["env"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| {
                    let v = v.as_str().map_or_else(|| v.to_string(), str::to_string);
                    (k.clone(), v)
                })
                .collect();
            Some(Launch {
                name: name.to_string(),
                command,
                cwd: e["cwd"]
                    .as_str()
                    .map(str::to_string)
                    .filter(|c| !c.is_empty()),
                port,
                url: e["url"]
                    .as_str()
                    .map(str::to_string)
                    .filter(|u| !u.is_empty()),
                env,
            })
        })
        .collect()
}

/// `word` quoted for `sh` when it holds anything a shell would read.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Whether something accepts connections on `port` of this machine.
fn listening(port: u16) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}

/// A dev server and what it printed.
struct Server {
    chat_id: String,
    name: String,
    command: String,
    child: Option<Child>,
    url: Option<String>,
    log: Arc<Mutex<VecDeque<String>>>,
    started: Instant,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            kill_group(child);
        }
    }
}

/// Ends `child` and what it started.
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    {
        if let Ok(pid) = i32::try_from(child.id()) {
            // The server runs in its own process group so its children end with it.
            let _ = crate::platform::command("kill")
                .args(["-TERM", &format!("-{pid}")])
                .status();
        }
    }
    // The shell's job holds the server it started, which would otherwise keep running and hold
    // its port.
    #[cfg(windows)]
    crate::platform::processes::running::signal_process_group(
        child.id(),
        crate::platform::processes::running::SIGKILL,
    );
    let _ = child.kill();
    let _ = child.wait();
}

fn servers() -> &'static Mutex<HashMap<String, Server>> {
    static SERVERS: OnceLock<Mutex<HashMap<String, Server>>> = OnceLock::new();
    SERVERS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The id of the preview `name` of chat `chat_id`.
fn id(chat_id: &str, name: &str) -> String {
    format!("{chat_id}/{name}")
}

/// The tab a preview is shown in.
fn tab_name(name: &str) -> String {
    format!("preview:{name}")
}

/// The command that serves the folder `dir`, its package's dev script or a plain file server,
/// with the port it serves on when the command sets it.
fn guess_command(dir: &std::path::Path) -> (String, Option<u16>) {
    if let Ok(text) = std::fs::read_to_string(dir.join("package.json"))
        && let Ok(package) = serde_json::from_str::<Value>(&text)
    {
        let runner = if dir.join("pnpm-lock.yaml").exists() {
            "pnpm"
        } else if dir.join("yarn.lock").exists() {
            "yarn"
        } else if dir.join("bun.lockb").exists() || dir.join("bun.lock").exists() {
            "bun"
        } else {
            "npm"
        };
        for script in ["dev", "start", "serve", "preview"] {
            if package["scripts"][script].is_string() {
                return (format!("{runner} run {script}"), None);
            }
        }
    }
    if dir.join("Cargo.toml").exists() && dir.join("Trunk.toml").exists() {
        return ("trunk serve".into(), None);
    }
    let port = free_port().unwrap_or(8000);
    (
        format!("python3 -m http.server {port} --bind 127.0.0.1"),
        Some(port),
    )
}

/// A port nothing listens on.
fn free_port() -> Option<u16> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .ok()?
        .local_addr()
        .ok()
        .map(|a| a.port())
}

/// The first local address in `line`, which servers print when they are ready.
fn url_in(line: &str) -> Option<String> {
    static URL: OnceLock<regex::Regex> = OnceLock::new();
    let re = URL.get_or_init(|| {
        regex::Regex::new(r"https?://(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]|[a-zA-Z0-9.-]+\.local)(?::\d+)?[^\s'\x22]*")
            .unwrap_or_else(|_| unreachable!("the pattern is fixed"))
    });
    let clean = strip_ansi(line);
    if let Some(m) = re.find(&clean) {
        return Some(
            m.as_str()
                .replace("0.0.0.0", "localhost")
                .trim_end_matches(['.', ',', ')'])
                .to_string(),
        );
    }
    // python3 -m http.server prints "Serving HTTP on 127.0.0.1 port 8000".
    let words: Vec<&str> = clean.split_whitespace().collect();
    words.windows(4).find_map(|w| {
        (w[0] == "on" && w[2] == "port").then(|| {
            format!(
                "http://{}:{}",
                w[1].replace("0.0.0.0", "localhost")
                    .replace("::", "localhost"),
                w[3].trim_matches(|c: char| !c.is_ascii_digit())
            )
        })
    })
}

/// `line` without terminal color codes.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Keeps every line `from` prints in `log`.
fn follow(from: impl std::io::Read + Send + 'static, log: Arc<Mutex<VecDeque<String>>>) {
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
            if log.len() >= LOG_LINES {
                log.pop_front();
            }
            log.push_back(strip_ansi(&line));
        }
    });
}

/// The preview to act on: the one named, or the chat's only one.
fn pick(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let name = text(args, "name");
    let all = servers().lock().unwrap_or_else(PoisonError::into_inner);
    if !name.is_empty() {
        return all
            .contains_key(&id(&cx.chat.id, name))
            .then(|| name.to_string())
            .ok_or_else(|| format!("No preview is called {name}; preview_list shows them").into());
    }
    let mine: Vec<&Server> = all.values().filter(|s| s.chat_id == cx.chat.id).collect();
    match mine.as_slice() {
        [one] => Ok(one.name.clone()),
        [] => Err("No preview is running; start one with preview_start".into()),
        _ => Err("Several previews run; give name".into()),
    }
}

/// Runs `f` on the tab showing the preview `args` picks, opened on its address when needed.
fn on_tab<T>(
    cx: &Cx<'_>,
    args: &Value,
    f: impl FnOnce(&mut browser::cdp::Tab) -> Result<T, Error>,
) -> Result<T, Error> {
    let name = pick(cx, args)?;
    let url = servers()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id(&cx.chat.id, &name))
        .and_then(|s| s.url.clone());
    let url = url.ok_or("The server has not printed its address yet; read preview_logs")?;
    with_session(cx, |s| {
        let fresh = !s.has(&tab_name(&name));
        let tab = s.tab(&tab_name(&name))?;
        if fresh {
            tab.navigate(&url)?;
        }
        let path = text(args, "path");
        if !path.is_empty() {
            tab.navigate(&format!(
                "{}/{}",
                url.trim_end_matches('/'),
                path.trim_start_matches('/')
            ))?;
        }
        f(tab)
    })
}

fn card(server: &Server) -> String {
    let url = server.url.clone().unwrap_or_default();
    let mut card = ToolCard::new(CardKind::Preview, server.name.clone())
        .body(server.command.clone())
        .data(json!({"name": server.name, "url": url, "command": server.command}));
    if !url.is_empty() {
        card = card
            .row(CardRow {
                label: url.clone(),
                url: Some(url.clone()),
                ..CardRow::default()
            })
            .action(CardAction::OpenBrowser {
                label: "Open in canvas".into(),
                url: url.clone(),
            })
            .action(CardAction::OpenUrl {
                label: "Open in browser".into(),
                url,
            })
            .action(CardAction::RunTool {
                label: "Screenshot".into(),
                tool: SCREENSHOT.into(),
                args: json!({"name": server.name}).to_string(),
            });
    }
    card.action(CardAction::RunTool {
        label: "Stop".into(),
        tool: STOP.into(),
        args: json!({"name": server.name}).to_string(),
    })
    .to_json()
}

pub(super) fn tools() -> Vec<Value> {
    let name =
        json!({"type": "string", "description": "The preview's name; left out when only one runs"});
    let target = json!({"type": "string", "description": "A reference from preview_snapshot such as e12, a CSS selector, or the element's visible text"});
    vec![
        spec(
            START,
            "Start a dev server in the chat's folder and open it in the chat's browser; use this rather than starting servers in the shell. Without command it runs the server named in .patchwork/launch.json or .claude/launch.json, else the package's dev script, else serves the folder.",
            json!({
                "name": {"type": "string", "description": "A launch file entry's name, or a short name for a command; the launch file's first entry, or app, when left out"},
                "command": {"type": "string"},
                "cwd": {"type": "string", "description": "A folder under the chat's folder"},
                "port": {"type": "integer", "description": "The port it serves on; it is ready once the port opens"},
                "url": {"type": "string", "description": "The address, when the server does not print it"},
            }),
            &[],
        ),
        spec(STOP, "Stop a preview's server.", json!({"name": name}), &[]),
        spec(LIST, "List the chat's previews.", json!({}), &[]),
        spec(
            SCREENSHOT,
            "Take a screenshot of a preview, shown to the person and returned to you.",
            json!({"name": name, "path": {"type": "string"}, "full_page": {"type": "boolean"}}),
            &[],
        ),
        spec(
            SNAPSHOT,
            "List what is on a preview that a person can see and use, each with a reference.",
            json!({"name": name, "path": {"type": "string"}}),
            &[],
        ),
        spec(
            CLICK,
            "Click an element of a preview.",
            json!({"name": name, "target": target, "x": {"type": "number"}, "y": {"type": "number"}}),
            &[],
        ),
        spec(
            FILL,
            "Set a preview's form fields as typing would.",
            json!({"name": name, "target": target, "value": {}, "fields": {"type": "array", "items": {"type": "object"}}}),
            &[],
        ),
        spec(
            INSPECT,
            "Read an element's box, computed styles and markup.",
            json!({"name": name, "target": target}),
            &["target"],
        ),
        spec(
            RESIZE,
            "Set a preview's size, as a phone (390 by 844), tablet or desktop.",
            json!({"name": name, "width": {"type": "integer"}, "height": {"type": "integer"}}),
            &["width", "height"],
        ),
        spec(
            CONSOLE,
            "Read a preview's console messages and errors.",
            json!({"name": name, "pattern": {"type": "string"}, "clear": {"type": "boolean"}}),
            &[],
        ),
        spec(
            NETWORK,
            "Read the requests a preview made.",
            json!({"name": name, "url_contains": {"type": "string"}, "clear": {"type": "boolean"}}),
            &[],
        ),
        spec(
            EVAL,
            "Run JavaScript in a preview and return its value.",
            json!({"name": name, "code": {"type": "string"}}),
            &["code"],
        ),
        spec(
            LOGS,
            "Read what a preview's server printed.",
            json!({"name": name, "lines": {"type": "integer"}, "pattern": {"type": "string"}}),
            &[],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        START => start(cx, args),
        STOP => stop(cx, args),
        LIST => Ok(list(cx)),
        SCREENSHOT => on_tab(cx, args, |tab| {
            browser::screenshot(cx, tab, args["full_page"].as_bool().unwrap_or(false), "")
        }),
        SNAPSHOT => on_tab(cx, args, |tab| {
            browser::snapshot(tab).map(|t| cut(&t, 40_000))
        }),
        CLICK => on_tab(cx, args, |tab| browser::click(tab, args)),
        FILL => on_tab(cx, args, |tab| browser::fill(tab, args)),
        INSPECT => on_tab(cx, args, |tab| browser::inspect(tab, args)),
        RESIZE => on_tab(cx, args, |tab| {
            let (w, h) = (
                number(args, "width", 1280).clamp(200, 4000),
                number(args, "height", 800).clamp(200, 4000),
            );
            tab.resize(
                u32::try_from(w).unwrap_or(1280),
                u32::try_from(h).unwrap_or(800),
            )?;
            Ok(format!("The preview is {w} by {h} now"))
        }),
        CONSOLE => on_tab(cx, args, |tab| {
            browser::console(
                tab,
                text(args, "pattern"),
                args["clear"].as_bool().unwrap_or(false),
            )
        }),
        NETWORK => on_tab(cx, args, |tab| {
            browser::network(
                tab,
                text(args, "url_contains"),
                args["clear"].as_bool().unwrap_or(false),
            )
        }),
        EVAL => on_tab(cx, args, |tab| {
            let value = tab.eval(required(args, "code")?)?;
            Ok(cut(
                &value.as_str().map_or_else(
                    || serde_json::to_string_pretty(&value).unwrap_or_default(),
                    str::to_string,
                ),
                40_000,
            ))
        }),
        LOGS => logs(cx, args),
        _ => return None,
    })
}

fn open_launch(session: &mut browser::Session, name: &str, url: &str) -> Result<(), Error> {
    let target = tab_name(name);
    if let Err(error) = session.tab(&target)?.navigate(url) {
        session.close(&target);
        return Err(error);
    }
    Ok(())
}

fn start(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let asked = text(args, "name");
    let command_arg = text(args, "command");
    // A launch file's server, by name, or its first when no name or command is given.
    let launch = if command_arg.is_empty() {
        let all = launches(&cx.workdir());
        if asked.is_empty() {
            all.into_iter().next()
        } else {
            all.into_iter().find(|l| l.name == asked)
        }
    } else {
        None
    };
    let name = match (asked, &launch) {
        ("", Some(l)) => l.name.clone(),
        ("", None) => "app".to_string(),
        (n, _) => n.to_string(),
    };
    let key = id(&cx.chat.id, &name);
    if let Some(server) = servers()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut(&key)
        && server
            .child
            .as_mut()
            .is_some_and(|c| c.try_wait().ok().flatten().is_none())
    {
        return Ok(card(server));
    }
    let dir = match (
        text(args, "cwd"),
        launch.as_ref().and_then(|l| l.cwd.as_deref()),
    ) {
        ("", None) => cx.workdir(),
        ("", Some(d)) | (d, _) => cx.resolve(d),
    };
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()).into());
    }
    let (command, guessed_port) = match (command_arg, &launch) {
        ("", Some(l)) => (l.command.clone(), None),
        ("", None) => guess_command(&dir),
        (c, _) => (c.to_string(), None),
    };
    let given_url = match (
        text(args, "url"),
        launch.as_ref().and_then(|l| l.url.as_deref()),
    ) {
        ("", None) => None,
        ("", Some(u)) | (u, _) => Some(u.to_string()),
    };
    let port = u16::try_from(number(args, "port", 0))
        .ok()
        .filter(|p| *p > 0)
        .or_else(|| launch.as_ref().and_then(|l| l.port))
        .or(guessed_port);
    cx.confirm(
        "Start a dev server?",
        &format!("{command}\nin {}", dir.display()),
    )?;
    // The shell agents' commands run in: on Windows, which has no `sh`, Git Bash, PowerShell or
    // cmd, any of which runs a package script such as `npm run dev`.
    let mut shell = crate::platform::shell_command(&command)
        .ok_or_else(|| format!("No shell was found to run {command} in"))?;
    shell
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("BROWSER", "none")
        .env("FORCE_COLOR", "0")
        // Python holds back what it prints to a pipe, such as the address its server is on.
        .env("PYTHONUNBUFFERED", "1");
    if let Some(port) = port {
        // Most dev servers take their port from PORT; a launch file's env can still set it.
        shell.env("PORT", port.to_string());
    }
    for (k, v) in launch.iter().flat_map(|l| &l.env) {
        shell.env(k, v);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        shell.process_group(0)
    };
    // Tied to Patchwork, so the server ends with its shell when stopped, and with Patchwork.
    let mut child = crate::platform::processes::tied::spawn(&mut shell)
        .map_err(|e| format!("Could not run {command}: {e}"))?;
    let log = Arc::new(Mutex::new(VecDeque::new()));
    if let Some(out) = child.stdout.take() {
        follow(out, Arc::clone(&log));
    }
    if let Some(err) = child.stderr.take() {
        follow(err, Arc::clone(&log));
    }
    // Ready once the server prints its address or, when its port is known, opens it.
    let wait_port = port.or_else(|| given_url.as_deref().and_then(port_of));
    let mut url = given_url.clone().filter(|_| wait_port.is_none());
    let began = Instant::now();
    while url.is_none() && began.elapsed() < READY_WAIT && !(cx.stopped)() {
        if let Ok(Some(status)) = child.try_wait() {
            let printed: Vec<String> = log
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .rev()
                .take(40)
                .rev()
                .cloned()
                .collect();
            return Err(format!(
                "{command} ended ({status}) before serving:\n{}",
                printed.join("\n")
            )
            .into());
        }
        url = match wait_port {
            Some(p) if listening(p) => Some(
                given_url
                    .clone()
                    .unwrap_or_else(|| format!("http://localhost:{p}")),
            ),
            Some(_) => None,
            None => log
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .find_map(|l| url_in(l)),
        };
        if url.is_none() {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let server = Server {
        chat_id: cx.chat.id.clone(),
        name: name.clone(),
        command,
        child: Some(child),
        url,
        log,
        started: Instant::now(),
    };
    let address = server.url.clone();
    let shown = card(&server);
    servers()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, server);
    if let Some(url) = address {
        // A previous process may have exited without preview_stop. Its named tab
        // still exists, but this launch can have a different port.
        // The server is running even if the browser cannot load it yet. Discard
        // a failed tab so the next preview action opens the current address.
        if let Err(error) = with_session(cx, |session| open_launch(session, &name, &url)) {
            log::warn!("Could not open the started preview: {error}");
        }
    }
    Ok(shown)
}

/// The port of a local address such as `http://localhost:5173/app`, or 80 or 443 by scheme.
fn port_of(url: &str) -> Option<u16> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    match host.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !p.contains(']') => p.parse().ok(),
        _ => match scheme {
            "http" => Some(80),
            "https" => Some(443),
            _ => None,
        },
    }
}

/// Stops the previews of chat `chat_id`, for when it is archived or deleted, and closes its
/// browser, which only its agent's tools use.
pub(crate) fn stop_chat(chat_id: &str) {
    let ended: Vec<Server> = {
        let mut all = servers().lock().unwrap_or_else(PoisonError::into_inner);
        let keys: Vec<String> = all
            .iter()
            .filter(|(_, s)| s.chat_id == chat_id)
            .map(|(k, _)| k.clone())
            .collect();
        keys.into_iter().filter_map(|k| all.remove(&k)).collect()
    };
    // Dropping a server ends it; outside the lock, since that waits for it.
    drop(ended);
    browser::end_session(chat_id);
}

/// Stops every preview, for quitting the app.
pub(crate) fn stop_all() {
    let ended: Vec<Server> = servers()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain()
        .map(|(_, s)| s)
        .collect();
    drop(ended);
}

fn stop(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let name = pick(cx, args)?;
    let server = servers()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id(&cx.chat.id, &name));
    drop(server);
    let _ = with_session(cx, |s| {
        s.close(&tab_name(&name));
        Ok(())
    });
    Ok(format!("Stopped the preview {name}."))
}

fn list(cx: &Cx<'_>) -> String {
    let mut all = servers().lock().unwrap_or_else(PoisonError::into_inner);
    let mut card = ToolCard::new(CardKind::List, "Previews");
    let mut any = false;
    for server in all.values_mut().filter(|s| s.chat_id == cx.chat.id) {
        any = true;
        let alive = server
            .child
            .as_mut()
            .is_some_and(|c| c.try_wait().ok().flatten().is_none());
        let state = if alive {
            format!("running {} min", server.started.elapsed().as_secs() / 60)
        } else {
            "ended".into()
        };
        card = card.row(CardRow {
            url: server.url.clone(),
            ..row(
                server.name.clone(),
                format!("{} {state}", server.url.clone().unwrap_or_default()),
            )
        });
    }
    drop(all);
    let running: Vec<String> = servers()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .filter(|s| s.chat_id == cx.chat.id)
        .map(|s| s.name.clone())
        .collect();
    for launch in launches(&cx.workdir()) {
        if running.contains(&launch.name) {
            continue;
        }
        any = true;
        card = card.row(row(
            launch.name.clone(),
            format!("{} not started", launch.command),
        ));
    }
    if any {
        card.to_json()
    } else {
        "No previews are running, and the project has no launch file.".into()
    }
}

fn logs(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let name = pick(cx, args)?;
    let all = servers().lock().unwrap_or_else(PoisonError::into_inner);
    let server = all
        .get(&id(&cx.chat.id, &name))
        .ok_or("The preview is gone")?;
    let pattern = text(args, "pattern");
    let lines: Vec<String> = server
        .log
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|l| pattern.is_empty() || l.contains(pattern))
        .cloned()
        .collect();
    let take = usize::try_from(number(args, "lines", 200)).unwrap_or(200);
    let shown = &lines[lines.len().saturating_sub(take)..];
    Ok(if shown.is_empty() {
        "The server printed nothing yet.".into()
    } else {
        shown.join("\n")
    })
}

#[cfg(test)]
pub(super) fn url_in_for_test(line: &str) -> Option<String> {
    url_in(line)
}

#[cfg(test)]
mod tests {
    use super::{Launch, guess_command, launches, parse_launches, port_of};

    #[test]
    #[ignore = "starts a real browser"]
    fn restarted_preview_uses_the_new_port() {
        use std::io::{Read as _, Write as _};
        use super::browser;
        const CHAT: &str = "preview-port-change-test";
        struct Cleanup;
        impl Drop for Cleanup {
            fn drop(&mut self) {
                browser::end_session(CHAT);
            }
        }
        let _cleanup = Cleanup;
        let session = browser::session_for(CHAT).expect("browser");
        let mut session = session.lock().expect("session");
        let bind = || std::net::TcpListener::bind("127.0.0.1:0").expect("local port");
        for listener in [bind(), bind()] {
            let url = format!("http://{}/", listener.local_addr().expect("address"));
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("connection");
                let _ = stream.read(&mut [0; 2048]);
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<h1>Ready</h1>").expect("response");
            });
            super::open_launch(&mut session, "app", &url).expect("launch");
            server.join().expect("served");
            let tab = session.tab(&super::tab_name("app")).expect("tab");
            assert_eq!(tab.eval("location.href").expect("address"), url);
            assert_eq!(
                tab.eval("document.body.innerText.trim()").expect("page"),
                "Ready"
            );
        }
    }

    #[test]
    fn reads_claude_launch_files() {
        let text = r#"{
          "version": "0.0.1",
          // Claude's desktop app writes these.
          "configurations": [
            {"name": "web", "runtimeExecutable": "npm", "runtimeArgs": ["run", "dev", "--", "--host", "it's"], "port": 5173},
            {"name": "api", "command": "cargo run -p api", "cwd": "server", "port": "8080", "env": {"RUST_LOG": "info", "WORKERS": 2}},
            {"name": "broken"},
            {"runtimeExecutable": "npm"}
          ]
        }"#;
        assert_eq!(
            parse_launches(text),
            vec![
                Launch {
                    name: "web".into(),
                    command: "npm run dev -- --host 'it'\\''s'".into(),
                    port: Some(5173),
                    ..Launch::default()
                },
                Launch {
                    name: "api".into(),
                    command: "cargo run -p api".into(),
                    cwd: Some("server".into()),
                    port: Some(8080),
                    env: vec![
                        ("RUST_LOG".into(), "info".into()),
                        ("WORKERS".into(), "2".into())
                    ],
                    ..Launch::default()
                },
            ]
        );
        assert!(parse_launches("not json").is_empty());
    }

    #[test]
    fn patchwork_launch_file_wins_by_name() {
        let dir = std::env::temp_dir().join(format!("pw-launch-{}", std::process::id()));
        let write = |path: &str, text: &str| {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            ".claude/launch.json",
            r#"{"configurations": [{"name": "web", "command": "claude-web"}, {"name": "docs", "command": "mkdocs serve"}]}"#,
        );
        write(
            ".patchwork/launch.json",
            r#"{"configurations": [{"name": "web", "command": "patchwork-web"}]}"#,
        );
        let found: Vec<(String, String)> = launches(&dir)
            .into_iter()
            .map(|l| (l.name, l.command))
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found,
            [
                ("web".to_string(), "patchwork-web".to_string()),
                ("docs".to_string(), "mkdocs serve".to_string()),
            ]
        );
    }

    #[test]
    fn ports_of_addresses() {
        assert_eq!(port_of("http://localhost:5173/app"), Some(5173));
        assert_eq!(port_of("http://[::1]:3000"), Some(3000));
        assert_eq!(port_of("http://localhost/"), Some(80));
        assert_eq!(port_of("https://app.local"), Some(443));
        assert_eq!(port_of("localhost:80"), None);
    }

    /// A folder without a dev script is served on a port the start waits for.
    #[test]
    fn guessed_servers_name_their_port() {
        let dir = std::env::temp_dir().join(format!("patchwork-guess-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (command, port) = guess_command(&dir);
        let port = port.expect("a file server's port");
        assert!(
            command.ends_with(&format!("http.server {port} --bind 127.0.0.1")),
            "{command}"
        );
        std::fs::write(dir.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
        assert_eq!(guess_command(&dir), ("npm run dev".to_string(), None));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
