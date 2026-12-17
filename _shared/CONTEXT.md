# _shared - reference for every stage

Stable material more than one stage reads. A stage's `CONTEXT.md` says which file to open; open
only that one.

| File | Open it when |
| --- | --- |
| `ui.md` | Anything the user sees will change, on the desktop or the phone |
| `agent-clis.md` | Changing how an agent CLI is detected, started, read, approved, steered or imported |
| `agent-clis-docs.md` | Checking a call to an agent CLI or API against its official docs |
| `tool-reference.md` | Changing the chat tools for artifacts, the browser, the computer, delivery, the desktop, history or media |
| `tool-reference-dev.md` | Changing the chat tools for plugins, previews, reviews, schedules, the session, terminals or upkeep |
| `tool-reference-workspace.md` | Changing the chat tools for the workspace, chat management, the project board, delegation or secrets |
| `tool-reference-dispatcher.md` | Changing a dispatcher capability |
| `artifacts-and-automation.md` | Changing scheduled tasks or hooks |
| `chat-app-replies.md` | Changing how chat apps read progress, the chat-app note or the personalities |
| `dispatcher.md` | Changing the dispatcher: who it asks, what it can do, slash commands |
| `android.md` | Changing the phone app: the Rust guest, the Kotlin host, the frame contract |
| `startup.md` | Measuring or changing how fast the app starts |
| `dependency-policy.md` | Adding, moving or auditing a third-party crate |
| `font-licenses/` | Adding or replacing a bundled font |

## Adding a reference file

Add it here only if more than one stage reads it; otherwise put it in that stage's `references/`.
Give it a short title as its first line, say what it covers in the first paragraph, then go
straight to the commands, tables and steps. Keep it to one topic, and link to code with
repo-relative paths so the links work in the GitHub viewer. Add a row above.
