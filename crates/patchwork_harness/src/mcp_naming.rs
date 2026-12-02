use serde_json::Value;

pub const OWN_SERVER: &str = "patchwork";

const CALL_MCP_TOOL: &str = "call_mcp_tool";
const SERVER_KEYS: [&str; 3] = ["ServerName", "serverName", "server_name"];
const TOOL_KEYS: [&str; 3] = ["ToolName", "toolName", "tool_name"];

#[must_use]
pub fn is_own_server(server: &str) -> bool {
    server == OWN_SERVER
}

#[must_use]
pub fn parse_prefixed(name: &str) -> Option<(&str, &str)> {
    let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

#[must_use]
pub fn parse_antigravity_own(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("mcp_")?;
    let tool = rest.strip_prefix(OWN_SERVER)?.strip_prefix('_')?;
    (!tool.is_empty()).then_some((OWN_SERVER, tool))
}

#[must_use]
pub fn parse_call_mcp_tool<'a>(name: &str, input: &'a Value) -> Option<(&'a str, &'a str)> {
    if name != CALL_MCP_TOOL {
        return None;
    }
    let server = SERVER_KEYS
        .iter()
        .find_map(|key| input[*key].as_str())
        .filter(|s| !s.is_empty())?;
    let tool = TOOL_KEYS
        .iter()
        .find_map(|key| input[*key].as_str())
        .filter(|s| !s.is_empty())?;
    Some((server, tool))
}

#[must_use]
pub fn parse_cli_name(name: &str) -> Option<(&str, &str)> {
    parse_prefixed(name).or_else(|| parse_antigravity_own(name))
}

#[must_use]
pub fn parse_cli_tool<'a>(name: &'a str, input: &'a Value) -> Option<(&'a str, &'a str)> {
    parse_prefixed(name)
        .or_else(|| parse_call_mcp_tool(name, input))
        .or_else(|| parse_antigravity_own(name))
}

#[must_use]
pub fn claude_server(server: &str) -> String {
    format!("mcp__{server}")
}

#[must_use]
pub fn claude_server_wildcard(server: &str) -> String {
    format!("mcp__{server}__*")
}

#[must_use]
pub fn claude_tool(server: &str, tool: &str) -> String {
    format!("mcp__{server}__{tool}")
}

#[must_use]
pub fn resource_id(server: &str, tool: &str) -> String {
    format!("{server}/{tool}")
}

#[must_use]
pub fn opencode_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[must_use]
pub fn opencode_wildcard(server: &str) -> String {
    format!("{server}_*")
}

#[must_use]
pub fn is_own_resource(resource: &str) -> bool {
    resource == OWN_SERVER
        || resource.strip_prefix(OWN_SERVER).is_some_and(|rest| {
            rest.starts_with('/') || (!resource.contains('/') && rest.starts_with('_'))
        })
}

#[must_use]
pub fn is_own_pattern(pattern: &str) -> bool {
    let p = pattern.trim();
    p == "*"
        || p == OWN_SERVER
        || p.strip_prefix(OWN_SERVER)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parses_prefixed_and_antigravity_names() {
        assert_eq!(
            parse_cli_name("mcp__patchwork__list_chats"),
            Some(("patchwork", "list_chats"))
        );
        assert_eq!(
            parse_cli_name("mcp_patchwork_quilt"),
            Some(("patchwork", "quilt"))
        );
        assert_eq!(parse_cli_name("mcp____tool"), None);
        assert_eq!(parse_cli_name("mcp_github_issue"), None);
    }

    #[test]
    fn parses_call_mcp_tool_variants() {
        assert_eq!(
            parse_cli_tool(
                "call_mcp_tool",
                &json!({"ServerName": "patchwork", "ToolName": "board_list"})
            ),
            Some(("patchwork", "board_list"))
        );
        assert_eq!(
            parse_cli_tool(
                "call_mcp_tool",
                &json!({"server_name": "github", "tool_name": "get_issue"})
            ),
            Some(("github", "get_issue"))
        );
        assert_eq!(
            parse_cli_tool("call_mcp_tool", &json!({"serverName": ""})),
            None
        );
    }

    #[test]
    fn formats_and_matches_own_mcp_resources_and_patterns() {
        assert_eq!(claude_server(OWN_SERVER), "mcp__patchwork");
        assert_eq!(claude_server_wildcard(OWN_SERVER), "mcp__patchwork__*");
        assert_eq!(claude_tool(OWN_SERVER, "quilt"), "mcp__patchwork__quilt");
        assert_eq!(resource_id(OWN_SERVER, "quilt"), "patchwork/quilt");
        assert_eq!(opencode_name("my.server/v1"), "my_server_v1");
        assert_eq!(opencode_wildcard(OWN_SERVER), "patchwork_*");

        for own in ["patchwork", "patchwork/list_chats", "patchwork_quilt"] {
            assert!(is_own_resource(own), "{own}");
        }
        for other in [
            "github",
            "github/patchwork",
            "patchwork-other/tool",
            "patchwork_other/tool",
        ] {
            assert!(!is_own_resource(other), "{other}");
        }
        assert!(is_own_pattern("*"));
        assert!(is_own_pattern(" patchwork "));
        assert!(is_own_pattern("patchwork/quilt"));
        assert!(!is_own_pattern("github/*"));
    }
}
