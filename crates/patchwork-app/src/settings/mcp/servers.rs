//! Settings → MCP's state: each server as a card, merged from Patchwork's and the CLIs' lists.

use std::collections::VecDeque;

use patchwork_ui::logos::agent_label;
use gpui::Hsla;
use patchwork_domain::provider::AgentKind;
use patchwork_client::local::core::mcp::clis::CliGroup;
use patchwork_client::local::core::mcp::{
    McpServer, PromptInfo, ResourceInfo, ResourceTemplateInfo, ServerView, ToolInfo,
};
use patchwork_ui::Theme;
use super::form::Draft;

/// Who runs a server: Patchwork itself, or a CLI from its own config.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Client {
    Patchwork,
    Provider(AgentKind),
}

impl Client {
    pub(super) fn label(self) -> &'static str {
        match self {
            Client::Patchwork => "Patchwork",
            Client::Provider(agent) => agent_label(agent),
        }
    }

    /// The CLI it is, or None for Patchwork.
    pub(super) fn agent(self) -> Option<AgentKind> {
        match self {
            Client::Patchwork => None,
            Client::Provider(agent) => Some(agent),
        }
    }
}

/// Which status a server shared by several clients shows: the best one.
pub(super) const RANK: [&str; 8] = [
    "ready",
    "signin",
    "starting",
    "listing",
    "error",
    "unapproved",
    "cli",
    "off",
];

pub(super) fn rank(status: &str) -> usize {
    RANK.iter().position(|s| *s == status).unwrap_or(RANK.len())
}

/// A status's dot (`DOT`).
pub(super) fn dot(status: &str, t: &Theme) -> Hsla {
    match status {
        "ready" | "signin" => t.success,
        "starting" | "listing" => t.warning,
        "error" => t.danger,
        _ => t.text_subtle,
    }
}

/// Patchwork's own entry for a server: its name and its config, without secret values.
#[derive(Clone)]
pub(super) struct Own {
    pub(super) protocol_summary: Option<String>,
    pub(super) name: String,
    pub(super) server: McpServer,
    pub(super) status: &'static str,
}

/// What OAuth sign-in actions a client supports from Settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AuthSupport {
    None,
    SignInOnly,
    SignInAndOut,
}

impl AuthSupport {
    fn from_flags(sign_in: bool, sign_out: bool) -> Self {
        match (sign_in, sign_out) {
            (true, true) => Self::SignInAndOut,
            (true, false) => Self::SignInOnly,
            (false, _) => Self::None,
        }
    }
}

/// One client's entry for a server.
#[derive(Clone)]
pub(super) struct Use {
    pub(super) client: Client,
    pub(super) name: String,
    pub(super) scope: Option<String>,
    pub(super) file: String,
    pub(super) status: &'static str,
    pub(super) error: Option<String>,
    pub(super) own: Option<Own>,
    /// A CLI's entry: its key, and whether its turns use Patchwork's copy.
    pub(super) cli: Option<(String, bool)>,
    /// The client holds a sign-in to it: the CLI its own, or Patchwork one it made.
    pub(super) signed_in: bool,
    /// It is at a URL, so the client can sign in to it.
    pub(super) at_url: bool,
    /// OAuth sign-in/out actions supported by this client from Settings.
    pub(super) auth_support: AuthSupport,
    /// Explicit upstream limitation note for this provider, if any.
    pub(super) limitation: Option<&'static str>,
}

impl Use {
    /// What a sign-in to this entry is known by: a CLI's key for it, or Patchwork's name for its
    /// own.
    pub(super) fn sign_in_key(&self) -> Option<String> {
        match (&self.cli, &self.own) {
            (Some((key, _)), _) => Some(key.clone()),
            (None, Some(own)) => Some(own.name.clone()),
            (None, None) => None,
        }
    }

    pub(super) fn supports_cli_sign_in(&self) -> bool {
        self.auth_support != AuthSupport::None
    }

    /// Whether this client can sign in to it from Settings: it is at a URL, supports sign-in, and
    /// the client runs it.
    pub(super) fn can_sign_in(&self) -> bool {
        self.at_url
            && self.supports_cli_sign_in()
            && self.sign_in_key().is_some()
            && !matches!(self.status, "off" | "unapproved" | "cli")
    }

    /// Whether this client can sign out of it from Settings.
    pub(super) fn can_sign_out(&self) -> bool {
        self.at_url
            && self.auth_support == AuthSupport::SignInAndOut
            && self.sign_in_key().is_some()
    }
}

/// A server, once for every client that runs the same command or URL.
#[derive(Clone)]
pub(super) struct Card {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) target: String,
    pub(super) env: Vec<String>,
    pub(super) tools: Vec<ToolInfo>,
    pub(super) resources: Vec<ResourceInfo>,
    pub(super) resource_templates: Vec<ResourceTemplateInfo>,
    pub(super) prompts: Vec<PromptInfo>,
    pub(super) status: &'static str,
    pub(super) uses: Vec<Use>,
    /// Patchwork's own entry for it, whose tools can be turned off.
    pub(super) own: Option<Own>,
}

impl Card {
    /// The tools API turns get.
    pub(super) fn on_tools(&self) -> Vec<&ToolInfo> {
        let off = self
            .own
            .as_ref()
            .map(|o| o.server.disabled_tools.as_slice())
            .unwrap_or_default();
        self.tools
            .iter()
            .filter(|t| !off.contains(&t.name))
            .collect()
    }

    /// No client can use it until one signs in: it asks for a sign-in, or it refused Patchwork's
    /// and waits on a CLI's. A sign-in Patchwork holds that the server still refuses has run out,
    /// and counts as none.
    pub(super) fn sign_in_needed(&self) -> bool {
        matches!(self.status, "signin" | "cli")
            && self.tools.is_empty()
            && !self
                .uses
                .iter()
                .any(|u| u.signed_in && !(u.own.is_some() && u.status == "signin"))
    }

    /// The client the list's Sign in signs in, with its key: Patchwork first, then the first
    /// CLI that supports sign-in and waits on one.
    pub(super) fn sign_in_target(&self) -> Option<(Client, String)> {
        if let Some(target) = self
            .uses
            .iter()
            .filter(|u| u.client == Client::Patchwork && u.status == "signin" && u.can_sign_in())
            .find_map(|u| u.sign_in_key().map(|key| (u.client, key)))
        {
            return Some(target);
        }
        self.uses
            .iter()
            .filter(|u| u.client != Client::Patchwork && u.status == "signin" && u.can_sign_in())
            .find_map(|u| u.sign_in_key().map(|key| (u.client, key)))
    }
}

#[derive(Default)]
pub struct McpState {
    pub(super) servers: Option<Vec<ServerView>>,
    pub(super) clis: Vec<CliGroup>,
    /// How many tools an API request takes.
    pub(super) budget: Option<usize>,
    pub(super) asked: bool,
    /// Whether the list is read again each second, while a server starts or lists its tools.
    pub(super) polling: bool,
    pub(super) editing: Option<Draft>,
    pub(super) filter: Option<Client>,
    pub(super) query: String,
    pub(super) open_id: Option<String>,
    pub(super) tool_query: String,
    pub(super) error: Option<String>,
    /// The client signing in to a server, waiting on the browser, with the server: a CLI's key
    /// for it, or Patchwork's name for its own.
    pub(super) signing_in: Option<(Client, String)>,
    /// What just worked, such as a sign-in, shown for a few seconds.
    pub(super) notice: Option<String>,
    /// The form Back closed, kept for Forward to open again.
    pub(super) set_aside: Option<Draft>,
    pub(super) reload_gen: u64,
    pub(super) saving: bool,
    pub(super) pending_saves: VecDeque<(String, McpServer)>,
}

/// Where a status puts a server in the list: a failure first, to be seen; one that works or is
/// on its way next; one no client runs here, and then one turned off, last.
fn group(status: &str) -> u8 {
    match status {
        "error" => 0,
        "ready" | "signin" | "starting" | "listing" => 1,
        "unapproved" | "cli" => 2,
        _ => 3,
    }
}

/// Puts the cards in the list's order, by [`group`], keeping the config's order within one.
pub(super) fn order(cards: &mut [Card]) {
    cards.sort_by_key(|c| group(c.status));
}

pub(super) fn scope_label(scope: &str) -> &'static str {
    match scope {
        "user" => "User",
        "project" => "Project",
        "plugin" => "Plugin",
        _ => "Local",
    }
}

/// Patchwork's servers and the CLIs', one card per server: the same command, arguments and
/// environment, or URL and headers, wherever it is configured.
pub(super) fn merge(own: &[ServerView], clis: &[CliGroup]) -> Vec<Card> {
    let mut cards: Vec<Card> = Vec::new();
    let mut add = |id: &str,
                   target: String,
                   env: Vec<String>,
                   tools: &[ToolInfo],
                   resources: &[ResourceInfo],
                   resource_templates: &[ResourceTemplateInfo],
                   prompts: &[PromptInfo],
                   u: Use| {
        let Some(card) = cards.iter_mut().find(|c| c.id == id) else {
            cards.push(Card {
                id: id.to_string(),
                name: u.name.clone(),
                target,
                env,
                tools: tools.to_vec(),
                resources: resources.to_vec(),
                resource_templates: resource_templates.to_vec(),
                prompts: prompts.to_vec(),
                status: u.status,
                own: u.own.clone(),
                uses: vec![u],
            });
            return;
        };
        if card.own.is_none() {
            card.own.clone_from(&u.own);
        }
        if card.tools.is_empty() {
            card.tools = tools.to_vec();
        }
        if card.resources.is_empty() {
            card.resources = resources.to_vec();
        }
        if card.resource_templates.is_empty() {
            card.resource_templates = resource_templates.to_vec();
        }
        if card.prompts.is_empty() {
            card.prompts = prompts.to_vec();
        }
        if rank(u.status) < rank(card.status) {
            card.status = u.status;
        }
        card.uses.push(u);
    };
    for s in own {
        let env = if s.server.url.is_some() {
            &s.server.headers
        } else {
            &s.server.env
        };
        let own = Own {
            protocol_summary: s.protocol_summary.clone(),
            name: s.name.clone(),
            server: s.server.clone(),
            status: s.status,
        };
        add(
            &s.identity,
            target(&s.server),
            env.keys().cloned().collect(),
            &s.tools,
            &s.resources,
            &s.resource_templates,
            &s.prompts,
            Use {
                client: Client::Patchwork,
                name: s.name.clone(),
                scope: None,
                file: s.file.clone(),
                status: s.status,
                error: s.error.clone(),
                own: Some(own),
                cli: None,
                signed_in: s.signed_in,
                at_url: s.server.url.is_some(),
                auth_support: AuthSupport::SignInAndOut,
                limitation: None,
            },
        );
    }
    for g in clis {
        let client = Client::Provider(g.agent);
        for s in &g.servers {
            let scope = scope_label(s.scope);
            let scope = match &s.project {
                Some(project) => format!("{scope} · {project}"),
                None => scope.to_string(),
            };
            let server = McpServer {
                command: s.command.clone(),
                args: s.args.clone(),
                url: s.url.clone(),
                ..Default::default()
            };
            add(
                &s.key,
                target(&server),
                s.env.clone(),
                &s.tools,
                &[],
                &[],
                &[],
                Use {
                    client,
                    name: s.name.clone(),
                    scope: Some(scope),
                    file: s.file.clone(),
                    status: s.status,
                    error: s.error.clone(),
                    own: None,
                    cli: Some((s.key.clone(), s.relayed)),
                    signed_in: s.signed_in,
                    at_url: s.url.is_some(),
                    auth_support: AuthSupport::from_flags(
                        g.capabilities.cli_sign_in,
                        g.capabilities.cli_sign_out,
                    ),
                    limitation: g.capabilities.limitation,
                },
            );
        }
    }
    cards
}

/// The command line or URL a server runs at.
pub(super) fn target(server: &McpServer) -> String {
    if let Some(url) = &server.url {
        return url.clone();
    }
    std::iter::once(server.command.clone().unwrap_or_default())
        .chain(server.args.iter().cloned())
        .map(|w| quote(&w))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || "@%+=:,./~-".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
    }
}
