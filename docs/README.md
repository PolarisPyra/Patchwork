# Patchwork docs

Notes for people building, changing, and shipping Patchwork. The [main README](../README.md) is
for people using it.

| Guide | What it covers |
| --- | --- |
| [Development](development.md) | Requirements, running the app, building, and checks |
| [Architecture](architecture.md) | Repo layout, the SQLite data model, and where tasks and chats run |
| [Agent CLIs](agent-clis.md) | How each agent is detected, run, approved, steered, and imported |
| [Scheduled tasks, hooks, computer use](artifacts-and-automation.md) | The three features around the agents, and how each one decides what to do |
| [Chat app replies](chat-app-replies.md) | How a chat app's chats read other chats' progress, and the personalities they talk in |
| [CI and deploys](ci.md) | The workflows, what starts each, their caches and secrets, and how long they take |
| [Git sync](git-sync.md) | Syncing local `main` after PRs merge and releases land |
| [Releasing](release.md) | Versions, the changelog, the release workflow, and the GitHub releases |
| [GPUI Kit design guides](gpui-kit/design-guides.md) | The UI rules: look, layout, interaction, cursors and copy |
| [GPUI Kit coding guides](gpui-kit/coding-guides.md) | The UI coding rules: state, tokens, focus, scrolling and tests |

## Adding a guide

Write a Markdown file in this folder with a short title as the first line (`# Title`), then link
it from the table above. Use the same tone as the existing guides: say what the page covers in
the first paragraph, then go straight to the commands, tables, and steps.

Keep a guide to one topic. If a page needs to explain how a feature works and how to change it,
split it into two pages and link them.

When a guide describes a command, file, or path, check that it still exists before you commit.
Link to code with repo-relative paths, such as `crates/patchwork_core/src/orchestration/output/ingest/read.rs`, so the links keep
working in the GitHub viewer.
