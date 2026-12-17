use patchwork_domain::chats::{CardKind, ToolCard};
use serde_json::json;

use super::{all_tools, is_tool, names};

#[test]
fn every_tool_has_a_unique_name_and_an_object_schema() {
    let names = names();
    let unique: std::collections::HashSet<&String> = names.iter().collect();
    assert_eq!(unique.len(), names.len(), "a tool name is listed twice");
    for tool in all_tools() {
        assert_eq!(tool["inputSchema"]["type"], "object", "{}", tool["name"]);
        assert!(
            !tool["description"].as_str().unwrap_or_default().is_empty(),
            "{}",
            tool["name"]
        );
    }
}

#[test]
fn lists_the_tools_from_both_desktop_apps() {
    for name in [
        "send_user_file",
        "push_notification",
        "send_message_to_user",
        "create_artifact",
        "update_artifact",
        "render_artifact",
        "verify_artifact",
        "screenshot_artifact",
        "list_artifacts",
        "get_artifact",
        "duplicate_artifact",
        "rename_artifact",
        "delete_artifact",
        "list_artifact_templates",
        "run_artifact_code",
        "create_scheduled_task",
        "update_scheduled_task",
        "remote_trigger",
        "cron_create",
        "schedule_wakeup",
        "suggest_automation",
        "preview_start",
        "preview_stop",
        "preview_list",
        "preview_screenshot",
        "preview_snapshot",
        "preview_click",
        "preview_fill",
        "preview_inspect",
        "preview_resize",
        "preview_console_logs",
        "preview_network",
        "preview_eval",
        "preview_logs",
        "spawn_task",
        "send_to_draft",
        "show_draft",
        "discard_drafts",
        "try_drafts",
        "mark_chapter",
        "dismiss_task",
        "set_session_model",
        "set_session_effort",
        "set_session_fast_mode",
        "set_auto_merge",
        "handoff_thread",
        "subagent_handback",
        "browser_get_page_text",
        "browser_read_page",
        "browser_navigate",
        "browser_javascript",
        "browser_form_input",
        "browser_read_console_messages",
        "browser_read_network_requests",
        "browser_gif_creator",
        "browser_tabs",
        "browser_bookmarks",
        "computer_screenshot",
        "computer_click",
        "computer_actions",
        "report_findings",
        "run_workflow",
        "monitor",
        "mcp_events",
        "suggest_skills",
        "list_available_plugins_to_install",
        "request_plugin_install",
        "suggest_plugin_install",
        "load_workspace_dependencies",
        "deep_research",
        "visualize",
        "latex",
        "image_gen",
        "hatch_pet",
    ] {
        assert!(is_tool(name), "{name} is missing");
    }
}

#[test]
fn every_tool_draws_a_card() {
    for name in names() {
        assert!(
            patchwork_domain::chats::shows_card(&name),
            "{name} is not in CARD_TOOLS"
        );
    }
    assert!(!patchwork_domain::chats::shows_card("list_tasks"));
}

#[test]
fn cron_lines_become_schedules() {
    use crate::core::scheduled::Schedule;
    let daily = super::schedule::cron_schedule("30 9 * * *").unwrap();
    assert!(
        matches!(daily, Schedule::Daily { ref time } if time == "09:30"),
        "{daily:?}"
    );
    let weekdays = super::schedule::cron_schedule("0 8 * * 1-5").unwrap();
    assert!(
        matches!(weekdays, Schedule::Weekdays { .. }),
        "{weekdays:?}"
    );
    let hourly = super::schedule::cron_schedule("0 */3 * * *").unwrap();
    assert!(
        matches!(hourly, Schedule::Hourly { interval_hours: 3 }),
        "{hourly:?}"
    );
    super::schedule::cron_schedule("not cron").unwrap_err();
}

#[test]
fn preview_finds_the_address_servers_print() {
    use super::preview::url_in_for_test as url_in;
    assert_eq!(
        url_in("  ➜  Local:   http://localhost:5173/").as_deref(),
        Some("http://localhost:5173/")
    );
    assert_eq!(
        url_in("Serving HTTP on 127.0.0.1 port 8000 (http://127.0.0.1:8000/) ...").as_deref(),
        Some("http://127.0.0.1:8000/")
    );
    assert_eq!(
        url_in("\u{1b}[32mready\u{1b}[0m started server on 0.0.0.0:3000, url: http://0.0.0.0:3000")
            .as_deref(),
        Some("http://localhost:3000")
    );
    assert_eq!(url_in("compiling..."), None);
}

#[test]
fn charts_draw_every_series() {
    let svg = super::media::chart_svg(&json!({"type": "bar", "labels": ["A", "B"], "series": [{"name": "x", "values": [1, 2]}, {"name": "y", "values": [3, 4]}]}), "T", 600.0, 400.0).unwrap();
    assert_eq!(
        svg.matches("<rect x=").count() - 2,
        4,
        "two bars per series plus two legend swatches"
    );
    resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).unwrap();
    let pie = super::media::chart_svg(
        &json!({"type": "pie", "labels": ["A", "B"], "series": [{"values": [1, 3]}]}),
        "",
        600.0,
        400.0,
    )
    .unwrap();
    assert!(pie.contains("75%"));
}

#[test]
fn pets_are_the_same_for_the_same_name() {
    let (a, kind_a) = super::media::pet_svg("Biscuit");
    let (b, kind_b) = super::media::pet_svg("Biscuit");
    assert_eq!((a.as_str(), kind_a), (b.as_str(), kind_b));
    resvg::usvg::Tree::from_str(&a, &resvg::usvg::Options::default()).unwrap();
}

#[test]
fn markdown_artifacts_become_pages() {
    let page = super::artifacts::markdown_page(
        "T",
        "# Hi\n\nSome **bold** text.\n\n- one\n- two\n\n```\nlet x = 1 < 2;\n```\n",
    );
    assert!(page.contains("<h1>Hi</h1>"));
    assert!(page.contains("<b>bold</b>"));
    assert!(page.contains("<ul>\n<li>one</li>\n<li>two</li>\n</ul>"));
    assert!(page.contains("let x = 1 &lt; 2;"));
}

#[test]
fn file_cards_round_trip() {
    let dir = std::env::temp_dir().join(format!("pw-agent-tools-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("report.txt");
    std::fs::write(&path, "hello").unwrap();
    let card = super::delivery::file_card(&path, "The report").unwrap();
    let parsed = ToolCard::parse(&card.to_json()).unwrap();
    assert_eq!(parsed.card, CardKind::File);
    assert_eq!(parsed.title, "report.txt");
    assert!(parsed.actions.len() >= 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn counts_read_as_words() {
    assert_eq!(super::count(1, "chat", "chats"), "1 chat");
    assert_eq!(super::count(0, "chat", "chats"), "0 chats");
    assert_eq!(
        super::count(3, "dependency", "dependencies"),
        "3 dependencies"
    );
}

#[test]
fn reads_the_thread_codex_made_an_image_in() {
    let ok = "Reading additional input from stdin.\n{\"type\":\"thread.started\",\"thread_id\":\"01a2-b\"}\n{\"type\":\"item.completed\",\"item\":{\"type\":\"error\",\"severity\":\"warning\"}}\n{\"type\":\"turn.completed\"}";
    assert_eq!(super::media::codex_thread(ok).as_deref(), Ok("01a2-b"));
    let failed = "{\"type\":\"thread.started\",\"thread_id\":\"t\"}\n{\"type\":\"turn.failed\",\"error\":{\"message\":\"usage limit reached\"}}";
    assert_eq!(
        super::media::codex_thread(failed),
        Err("Codex could not make the image: usage limit reached".to_string())
    );
    let bad = super::media::codex_thread("{\"type\":\"thread.started\",\"thread_id\":\"../x\"}");
    assert_eq!(bad, Err("Codex did not start".to_string()));
}

#[test]
fn presentations_and_spreadsheets_become_pages() {
    let deck = super::artifacts::deck_page("T", "# Title\n\n---\n\n## Point\n\n- one\n");
    assert_eq!(deck.matches("<section").count(), 2);
    assert!(deck.contains("<h2>Point</h2>"));
    assert!(deck.contains("2 / 2"));
    assert_eq!(super::artifacts::slides("a\n---\n\n---\nb").len(), 3);

    let rows = super::artifacts::csv_rows("Item,Note\r\nA,\"x, \"\"y\"\"\"\nB,\"two\nlines\"\n");
    assert_eq!(
        rows,
        vec![
            vec!["Item".to_string(), "Note".to_string()],
            vec!["A".to_string(), "x, \"y\"".to_string()],
            vec!["B".to_string(), "two\nlines".to_string()],
        ]
    );
    let sheet = super::artifacts::sheet_page("T", "Name,Amount\nTea,3.5\n<b>,1\n");
    assert!(sheet.contains("<th>A</th><th>B</th>"));
    assert!(sheet.contains("<td class=\"n\"><span>3.5</span></td>"));
    assert!(sheet.contains("&lt;b&gt;"));
}

#[test]
fn lists_the_workspace_tools() {
    for name in [
        "memory_list",
        "memory_read",
        "memory_write",
        "memory_append",
        "memory_str_replace",
        "memory_delete",
        "get_pr_status",
        "bind_pr",
        "unbind_pr",
        "open_in_editor",
        "reveal_path",
        "set_chat_title",
        "export_transcript",
        "list_task_runs",
        "browser_file_upload",
        "search_chats",
        "archive_chat",
        "get_usage",
        "open_terminal_tab",
        "run_in_terminal",
        "read_terminal",
        "list_terminal_tabs",
        "stop_terminal_tab",
        "read_clipboard",
        "write_clipboard",
        "request_keep_awake",
        "list_apps",
        "open_application",
        "sync_with_base_branch",
        "get_storage_usage",
    ] {
        assert!(is_tool(name), "{name} is missing");
        assert!(
            patchwork_domain::chats::shows_card(name),
            "{name} draws no card"
        );
    }
}

#[test]
fn a_note_changes_only_where_its_text_appears_once() {
    use super::workspace::replace_once;
    assert_eq!(
        replace_once("build with make", "make", "cargo").unwrap(),
        "build with cargo"
    );
    replace_once("a a", "a", "b").unwrap_err();
    replace_once("abc", "x", "b").unwrap_err();
    replace_once("abc", "", "b").unwrap_err();
}

#[test]
fn a_pull_request_card_reads_its_checks() {
    let pr = json!({
        "number": 7,
        "title": "Add tools",
        "state": "OPEN",
        "isDraft": false,
        "headRefName": "tools",
        "baseRefName": "main",
        "reviewDecision": "APPROVED",
        "mergeable": "MERGEABLE",
        "autoMergeRequest": null,
        "url": "https://github.com/o/r/pull/7",
        "statusCheckRollup": [
            {"name": "build", "conclusion": "SUCCESS"},
            {"name": "lint", "conclusion": "FAILURE"},
            {"context": "ci/other", "state": "PENDING"},
        ],
    });
    let card = super::workspace::pr_card(&pr, true);
    assert_eq!(card.title, "#7 Add tools");
    let rows: Vec<(String, String)> = card
        .rows
        .iter()
        .map(|r| (r.label.clone(), r.detail.clone()))
        .collect();
    assert!(rows.contains(&("Checks".into(), "1 failed: lint".into())));
    assert!(rows.contains(&("Review".into(), "Approved".into())));
    assert!(rows.contains(&("Auto-merge".into(), "Off".into())));
    assert!(rows.iter().any(|(l, _)| l == "Bound to this chat"));

    let merged = super::workspace::pr_card(&json!({"number": 8, "state": "MERGED"}), false);
    assert!(
        merged.rows.iter().all(|r| r.label != "Auto-merge"),
        "a merged pull request has nothing left to merge"
    );
}

#[test]
fn a_transcript_names_who_spoke_and_the_tools_used() {
    use patchwork_domain::chats::{Message, Role};
    use std::sync::Arc;
    let mut ask: Message = serde_json::from_value(json!({
        "id": "1", "role": "user", "text": "Fix the build", "createdAt": 0, "status": "complete"
    }))
    .unwrap();
    ask.role = Role::User;
    let mut reply = ask.clone();
    reply.role = Role::Assistant;
    reply.text = "Fixed it.".into();
    reply.tools = serde_json::from_value(json!([
        {"id": "t", "name": "Bash", "summary": "cargo build", "status": "done"}
    ]))
    .unwrap();
    let md = super::workspace::transcript("Build fix", &[Arc::new(ask), Arc::new(reply)]);
    assert_eq!(
        md,
        "# Build fix\n\n## You\n\nFix the build\n\n## Agent\n\nFixed it.\n\nTools used: Bash\n"
    );
    assert_eq!(super::workspace::slug("Build fix: v2!"), "build-fix-v2");
    assert_eq!(super::workspace::slug("!!"), "chat");
}

#[test]
fn a_search_quotes_the_words_it_found() {
    use super::history::snippet;
    let words = vec!["cargo".to_string(), "clippy".to_string()];
    assert_eq!(
        snippet("Run   cargo clippy\nbefore review", &words),
        "Run cargo clippy before review"
    );
    let long = format!("{} cargo clippy {}", "x ".repeat(100), "y ".repeat(100));
    let quote = snippet(&long, &words);
    assert!(
        quote.starts_with('\u{2026}') && quote.ends_with('\u{2026}'),
        "{quote}"
    );
    assert!(quote.contains("cargo clippy"), "{quote}");
    assert_eq!(snippet("| **cargo** | clippy |", &words), "cargo clippy");
}

#[test]
fn a_usage_card_has_a_row_a_limit() {
    use crate::core::provider::AgentKind;
    use crate::core::usage::{ProviderUsage, UsageWindow};
    let usage = ProviderUsage {
        kind: AgentKind::Claude,
        plan: Some("max".into()),
        windows: vec![
            UsageWindow {
                label: "Session (5h)".into(),
                group: None,
                used_percent: 41.6,
                resets_at: None,
            },
            UsageWindow {
                label: "Weekly".into(),
                group: Some("Opus".into()),
                used_percent: 12.0,
                resets_at: None,
            },
        ],
        error: None,
        updated_at: None,
        retry_at: None,
    };
    let card = ToolCard::parse(&super::history::usage_card(&usage)).unwrap();
    assert_eq!(card.title, "Claude usage, max plan");
    assert_eq!(card.rows[0].label, "Session (5h)");
    assert_eq!(card.rows[0].detail, "42% used");
    assert_eq!(card.rows[1].label, "Weekly, Opus");
    let empty = ProviderUsage {
        windows: Vec::new(),
        error: Some("Not signed in".into()),
        plan: None,
        ..usage
    };
    let card = ToolCard::parse(&super::history::usage_card(&empty)).unwrap();
    assert_eq!(card.title, "Claude usage");
    assert_eq!(card.body, "Not signed in");
}

#[test]
fn the_pointer_presses_and_releases_with_either_input_tool() {
    use super::computer::press_args;
    assert_eq!(press_args("xdotool", "left", true), ["mousedown", "1"]);
    assert_eq!(press_args("xdotool", "right", false), ["mouseup", "3"]);
    assert_eq!(press_args("ydotool", "left", true), ["click", "0x40"]);
    assert_eq!(press_args("ydotool", "right", false), ["click", "0x81"]);
}

#[test]
fn a_zoom_keeps_only_the_part_asked_for() {
    use super::computer::region;
    assert_eq!(
        region(&json!({"x": 10, "y": 20, "width": 300, "height": 200})),
        Some((10, 20, 300, 200))
    );
    assert_eq!(
        region(&json!({"width": 50, "height": 40})),
        Some((0, 0, 50, 40))
    );
    assert_eq!(region(&json!({})), None);
    assert_eq!(region(&json!({"width": 0, "height": 40})), None);
}

#[test]
fn a_terminal_reads_as_its_screen_shows_it() {
    let raw = "$ ls\r\n\x1b[1;34msrc\x1b[0m  Cargo.toml\r\nhalf\rwhole\r\n\r\n\r\n";
    assert_eq!(
        super::terminal::screen_text(raw),
        "$ ls\nsrc  Cargo.toml\nwhole"
    );
    assert_eq!(super::terminal::screen_text(""), "");
}

#[test]
fn a_desktop_entry_becomes_an_app_and_its_command() {
    use super::desktop::{exec_args, find_app, parse_entry};

    let entry = "[Desktop Entry]\nType=Application\nName=Text Editor\nComment=Edit text files\nExec=\"/opt/my editor/run\" --new-window %F --class=%c\nTerminal=false\n[Desktop Action new]\nName=Ignored\nExec=ignored\n";
    let app = parse_entry("org.example.Editor", entry).expect("an application");
    assert_eq!(app.name, "Text Editor");
    assert_eq!(app.comment, "Edit text files");
    let files = vec!["/tmp/a b.txt".to_string(), "/tmp/c.txt".to_string()];
    assert_eq!(
        exec_args(&app.exec, &files),
        [
            "/opt/my editor/run",
            "--new-window",
            "/tmp/a b.txt",
            "/tmp/c.txt",
            "--class="
        ]
    );
    assert_eq!(
        exec_args("sh -c \"date \\\\> /tmp/x; echo 100%%\" %u", &[]),
        ["sh", "-c", "date > /tmp/x; echo 100%"]
    );
    assert!(
        parse_entry(
            "hidden",
            "[Desktop Entry]\nType=Application\nName=H\nExec=h\nNoDisplay=true\n"
        )
        .is_none()
    );
    assert!(parse_entry("link", "[Desktop Entry]\nType=Link\nName=L\nURL=x\n").is_none());

    let other = parse_entry(
        "org.example.Viewer",
        "[Desktop Entry]\nType=Application\nName=Text Viewer\nExec=view %f\n",
    )
    .expect("an application");
    let apps = [app.clone(), other];
    assert_eq!(find_app(&apps, "text editor").expect("found").id, app.id);
    assert_eq!(
        find_app(&apps, "org.example.Editor.desktop")
            .expect("found")
            .name,
        "Text Editor"
    );
    let several = find_app(&apps, "Text").expect_err("two apps have Text in their name");
    assert_eq!(
        several.to_string(),
        "Several applications match Text: Text Editor, Text Viewer"
    );
    let none = find_app(&apps, "Calculator").expect_err("no app is called that");
    assert_eq!(
        none.to_string(),
        "No installed application is called Calculator"
    );
}

#[test]
fn a_clipboard_card_shows_only_the_start() {
    let long = "é".repeat(700);
    let shown = super::desktop::clip(&long, 600);
    assert_eq!(shown.chars().count(), 601);
    assert!(shown.ends_with('…'));
    assert_eq!(super::desktop::clip("short", 600), "short");
}

#[test]
fn storage_counts_every_file_under_a_folder() {
    let dir = std::env::temp_dir().join(format!("pw-size-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("inner")).expect("folders");
    std::fs::write(dir.join("a"), [0_u8; 100]).expect("a file");
    std::fs::write(dir.join("inner/b"), [0_u8; 28]).expect("a file");
    assert_eq!(super::upkeep::disk_size(&dir), 128);
    std::fs::remove_dir_all(&dir).expect("removed");
}
