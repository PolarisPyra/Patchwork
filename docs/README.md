# Patchwork docs

Notes for people building, changing, and shipping Patchwork. The [main README](../README.md) is
for people using it.

| Guide | What it covers |
| --- | --- |
| [Development](development.md) | Requirements, running the app, building, and checks |
| [Architecture](architecture.md) | Where to find things, the crate layers, the SQLite data model, and where tasks and chats run |
| [Adding a provider](adding-a-provider.md) | Registering a new coding agent provider across domain, runtime, engine, and UI |
| [Adding a setting](adding-a-setting.md) | Persisting a new setting with safe defaults and surfacing it in Settings |
| [Adding a command](adding-a-command.md) | Wiring actions into keyboard shortcuts, the Command Palette, and composer slash commands |
| [Dependency policy](dependency-policy.md) | Choosing, centralizing, and auditing third-party crates |
| [Android app](android.md) | The Rust guest and Kotlin host, the frame contract, and the checks before a phone change ships |
| [Agent CLIs](agent-clis.md) | How each agent is detected, run, approved, steered, and imported |
| [Tool reference](tool-reference.md) | Built-in chat tools and dispatcher capabilities by category |
| [Scheduled tasks and hooks](artifacts-and-automation.md) | The two features around the agents, and how each one decides what to do |
| [Chat app replies](chat-app-replies.md) | How a chat app's chats read other chats' progress, and the personalities they talk in |
| [CI and deploys](ci.md) | The workflows, what starts each, their caches and secrets, and how long they take |
| [Git sync](git-sync.md) | Syncing local `main` after PRs merge and releases land |
| [Releasing](release.md) | Versions, the changelog, the release workflow, and the GitHub releases |

## Adding a guide

Write a Markdown file in this folder with a short title as the first line (`# Title`), then link
it from the table above. Use the same tone as the existing guides: say what the page covers in
the first paragraph, then go straight to the commands, tables, and steps.

Keep a guide to one topic. If a page needs to explain how a feature works and how to change it,
split it into two pages and link them.

When a guide describes a command, file, or path, check that it still exists before you commit.
Link to code with repo-relative paths, such as `crates/patchwork-services/src/core/orchestration/output/ingest/read.rs`, so the links keep
working in the GitHub viewer.
