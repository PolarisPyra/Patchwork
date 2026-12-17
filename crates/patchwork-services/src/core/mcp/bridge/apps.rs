//! App views of MCP tools: the page a tool names in its \`_meta\` to show its result.
//!
//! A tool made for the OpenAI Apps SDK names an \`openai/outputTemplate\`, and one made for MCP Apps
//! names a \`ui\` \`resourceUri\`. Either way, after a call through Patchwork's relay the template is
//! read from the server and saved as a page with a small host around it, which hands the page the
//! call's input and result the way each kind of app expects. A line naming the page is added to
//! the result, and the transcript shows it as a card that opens the page in the canvas's browser.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::core::mcp::client::{Conn, REQUEST_TIMEOUT};
use patchwork_domain::chats::APP_VIEW;

/// Where the pages are saved, set once at start.
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Saves app views under \`data\`, Patchwork's data folder.
pub(crate) fn init(data: &Path) {
    let _ = DIR.set(data.join("mcp-apps"));
}

/// The template a tool's or a result's \`_meta\` names, in any of the ways apps name it.
pub(crate) fn template_uri(meta: &Value) -> Option<&str> {
    meta["ui"]["resourceUri"]
        .as_str()
        .or_else(|| meta["ui/resourceUri"].as_str())
        .or_else(|| meta["openai/outputTemplate"].as_str())
        .filter(|uri| !uri.is_empty())
}

/// Adds the app view of a finished \`tools/call\` to \`result\`, when the tool has one.
///
/// A template that cannot be read leaves the result as it was; the call itself worked.
pub(crate) fn attach(conn: &Conn, server: &str, params: &Value, result: &mut Value) {
    if result["isError"] == true {
        return;
    }
    let tool = params["name"].as_str().unwrap_or_default();
    let Some(uri) = template_uri(&result["_meta"])
        .or_else(|| conn.ui_template(tool))
        .map(str::to_string)
    else {
        return;
    };
    let Some(dir) = DIR.get() else {
        return;
    };
    let read = conn.request(
        "resources/read",
        json!({"uri": uri}),
        REQUEST_TIMEOUT,
        &|| false,
    );
    let template = match read {
        Ok(read) => read["contents"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|c| c["text"].as_str().map(str::to_string)),
        Err(e) => {
            log::warn!(server:% = server, uri:% = uri, error:% = e; "could not read an MCP app view");
            None
        }
    };
    let Some(template) = template else {
        return;
    };
    let page = host_page(&template, &params["arguments"], result);
    let digest = Sha256::digest(page.as_bytes());
    let name = digest.iter().take(8).fold(String::new(), |mut name, b| {
        let _ = write!(name, "{b:02x}");
        name
    });
    let path = dir.join(format!("{name}.html"));
    if let Err(e) = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, page)) {
        log::warn!(path:? = path, error:% = e; "could not save an MCP app view");
        return;
    }
    let line = json!({"type": "text", "text": format!("{APP_VIEW}{}", path.display())});
    match result["content"].as_array_mut() {
        Some(content) => content.push(line),
        None => result["content"] = json!([line]),
    }
}

/// The template with a host before it that gives it \`input\` and \`result\`.
///
/// An Apps SDK view reads \`window.openai\`; an MCP Apps view talks JSON-RPC over \`postMessage\` to
/// its parent, which for a page of its own is the page itself, so the host answers it there.
pub(crate) fn host_page(template: &str, input: &Value, result: &Value) -> String {
    let safe = |v: &Value| {
        v.to_string()
            .replace("</", "<\\/")
            .replace("<!--", "<\\!--")
    };
    let host = HOST
        .replace("__INPUT__", &safe(input))
        .replace("__RESULT__", &safe(result));
    let script = format!("<script>{host}</script>");
    match template.find("<head>") {
        Some(at) => {
            let at = at + "<head>".len();
            format!("{}{script}{}", &template[..at], &template[at..])
        }
        None => format!("<!doctype html><meta charset=\"utf-8\">{script}{template}"),
    }
}

/// The host script; \`__INPUT__\` and \`__RESULT__\` stand for the call's arguments and result.
const HOST: &str = r"(() => {
const input = __INPUT__ ?? {}, result = __RESULT__ ?? {};
const asked = new URLSearchParams(location.search).get('theme');
const theme = asked === 'dark' || asked === 'light' ? asked
  : matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
document.documentElement.dataset.theme = theme;
document.documentElement.style.colorScheme = theme;
const unsupported = what => Promise.reject(new Error('Patchwork app views cannot ' + what + ' yet'));
window.openai = {
  toolInput: input, toolOutput: result.structuredContent ?? null,
  toolResponseMetadata: result._meta ?? null, widgetState: null, theme,
  locale: navigator.language, displayMode: 'inline', maxHeight: innerHeight,
  userAgent: {device: {type: 'desktop'}, capabilities: {hover: true, touch: false}},
  safeArea: {insets: {top: 0, bottom: 0, left: 0, right: 0}},
  setWidgetState(state) { this.widgetState = state; return Promise.resolve(); },
  callTool: () => unsupported('call tools'),
  sendFollowUpMessage: () => unsupported('send messages'),
  openExternal({href}) { open(href, '_blank'); },
  requestDisplayMode: ({mode}) => Promise.resolve({mode: 'inline'}),
};
const post = m => postMessage(Object.assign({jsonrpc: '2.0'}, m), '*');
addEventListener('message', e => {
  const m = e.data;
  if (!m || m.jsonrpc !== '2.0' || typeof m.method !== 'string') return;
  if (m.method === 'ui/initialize') {
    post({id: m.id, result: {
      protocolVersion: (m.params && m.params.protocolVersion) || '2026-01-26',
      hostInfo: {name: 'Patchwork', version: '1'},
      hostCapabilities: {openLinks: {}},
      hostContext: {theme, displayMode: 'inline', availableDisplayModes: ['inline'],
        locale: navigator.language, platform: 'desktop'},
    }});
  } else if (m.method === 'ui/notifications/initialized') {
    post({method: 'ui/notifications/tool-input', params: {arguments: input}});
    post({method: 'ui/notifications/tool-result', params: result});
  } else if (m.method === 'ui/open-link' && m.id != null) {
    open(m.params && m.params.url, '_blank');
    post({id: m.id, result: {}});
  } else if (m.id != null) {
    post({id: m.id, error: {code: -32601, message: 'Patchwork app views do not support ' + m.method + ' yet'}});
  }
});
})();";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_template_in_each_way_apps_name_it() {
        assert_eq!(
            template_uri(&json!({"ui": {"resourceUri": "ui://a"}})),
            Some("ui://a")
        );
        assert_eq!(
            template_uri(&json!({"ui/resourceUri": "ui://b"})),
            Some("ui://b")
        );
        assert_eq!(
            template_uri(&json!({"openai/outputTemplate": "ui://c"})),
            Some("ui://c")
        );
        assert_eq!(template_uri(&json!({"ui": {"resourceUri": ""}})), None);
        assert_eq!(template_uri(&Value::Null), None);
    }

    #[test]
    fn the_host_comes_first_and_cannot_end_its_script_early() {
        let result = json!({"structuredContent": {"note": "</script><b>x"}});
        let page = host_page(
            "<html><head><title>t</title></head><body></body></html>",
            &json!({"q": 1}),
            &result,
        );
        assert!(page.starts_with("<html><head><script>"));
        assert!(page.contains(r#"{"q":1}"#));
        assert!(page.contains(r"<\/script><b>x"));
        assert_eq!(page.matches("</script>").count(), 1);
        let bare = host_page("<div id=root></div>", &Value::Null, &Value::Null);
        assert!(bare.starts_with("<!doctype html>"));
        assert!(bare.ends_with("<div id=root></div>"));
    }
}
